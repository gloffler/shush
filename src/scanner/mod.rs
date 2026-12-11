//! Plugin discovery and analysis.
//!
//! `discover` lists candidate paths in every root (plus the disabled dir);
//! `scan` analyzes them in parallel, reusing cached results whose tree stats
//! are unchanged. Analysis never fails: problems become `Status::Broken`.

pub mod cache;
pub mod clap;
pub mod vst3;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::config::{Config, enabled_formats, scope_of};
use crate::metadata::binary::{self, BinInfo};
use crate::metadata::hash::{self, TreeStats};
use crate::model::{Arch, Format, Platform, Plugin, Status, plugin_id};
use crate::ops::manifest::Manifest;
use cache::{Cache, CacheEntry};

/// Max directory depth searched below a root for plugins.
const MAX_DISCOVERY_DEPTH: usize = 6;

/// Metadata extracted from one plugin by a format parser.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parsed {
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub version: Option<String>,
    pub archs: Vec<Arch>,
    pub platforms: Vec<Platform>,
    pub categories: Vec<String>,
    pub uid: Option<String>,
    pub broken: Option<String>,
    pub notes: Vec<String>,
}

impl Parsed {
    pub fn broken(reason: impl Into<String>) -> Parsed {
        Parsed {
            broken: Some(reason.into()),
            ..Parsed::default()
        }
    }

    pub fn add_bin(&mut self, info: BinInfo) {
        if !self.platforms.contains(&info.platform) {
            self.platforms.push(info.platform);
        }
        for a in info.archs {
            if !self.archs.contains(&a) {
                self.archs.push(a);
            }
        }
    }

    /// Sniff one file and record its architecture; unrecognized files become notes.
    pub fn sniff_into(&mut self, f: &Path) {
        match binary::sniff_file(f) {
            Ok(Some(info)) => self.add_bin(info),
            Ok(None) => self
                .notes
                .push(format!("unrecognized binary: {}", file_name(f))),
            Err(e) => self
                .notes
                .push(format!("cannot read {}: {e}", file_name(f))),
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// A path that looks like a plugin, before analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub format: Format,
    pub path: PathBuf,
    pub original_path: PathBuf,
    pub disabled: bool,
}

/// File extension (bundle suffix) used by a format, if it is scanned yet.
pub fn extension(format: Format) -> Option<&'static str> {
    match format {
        Format::Vst3 => Some("vst3"),
        Format::Clap => Some("clap"),
        // VST2, AU and LV2 arrive in later phases.
        Format::Vst2 | Format::Au | Format::Lv2 => None,
    }
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub candidates: Vec<Candidate>,
    pub warnings: Vec<String>,
}

pub fn discover(cfg: &Config, manifest: &Manifest) -> Discovery {
    let mut d = Discovery::default();
    let disabled_dir = cfg.disabled_dir();
    for root in cfg.roots() {
        let Some(ext) = extension(root.format) else {
            continue;
        };
        if fs::symlink_metadata(&root.path).is_err() {
            continue;
        }
        discover_in(cfg, &disabled_dir, root.format, ext, &root.path, 0, &mut d);
    }
    discover_disabled(&disabled_dir, manifest, &mut d);
    d
}

fn discover_in(
    cfg: &Config,
    disabled_dir: &Path,
    format: Format,
    ext: &str,
    dir: &Path,
    depth: usize,
    d: &mut Discovery,
) {
    let mut entries: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(e) => {
            d.warnings
                .push(format!("cannot read {}: {e}", dir.display()));
            return;
        }
    };
    entries.sort();
    for path in entries {
        if cfg.is_ignored(&path) || path.starts_with(disabled_dir) {
            continue;
        }
        if file_name(&path).ends_with(".shush-tmp") {
            continue;
        }
        if has_ext(&path, ext) {
            d.candidates.push(Candidate {
                format,
                original_path: path.clone(),
                path,
                disabled: false,
            });
            continue;
        }
        // Descend into plain folders only; never through symlinks.
        let is_dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        if is_dir && depth < MAX_DISCOVERY_DEPTH {
            discover_in(cfg, disabled_dir, format, ext, &path, depth + 1, d);
        }
    }
}

/// Disabled layout: `<disabled_dir>/<format>/<id>/<original file name>`.
fn discover_disabled(disabled_dir: &Path, manifest: &Manifest, d: &mut Discovery) {
    for format in enabled_formats() {
        let fdir = disabled_dir.join(format.as_str());
        let Ok(rd) = fs::read_dir(&fdir) else {
            continue;
        };
        let mut id_dirs: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        id_dirs.sort();
        for id_dir in id_dirs {
            let id = file_name(&id_dir);
            let Ok(rd) = fs::read_dir(&id_dir) else {
                continue;
            };
            for entry in rd.filter_map(|e| e.ok().map(|e| e.path())) {
                if file_name(&entry).ends_with(".shush-tmp") {
                    continue;
                }
                let original_path = match manifest.get(&id) {
                    Some(m) => m.original_path.clone(),
                    None => {
                        d.warnings.push(format!(
                            "{} is not in the manifest; its original location is unknown",
                            entry.display()
                        ));
                        entry.clone()
                    }
                };
                d.candidates.push(Candidate {
                    format,
                    path: entry,
                    original_path,
                    disabled: true,
                });
            }
        }
    }
}

/// Progress notification during a scan.
#[derive(Debug, Clone)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub current: PathBuf,
}

#[derive(Debug, Default)]
pub struct ScanResult {
    pub plugins: Vec<Plugin>,
    pub warnings: Vec<String>,
    pub cache: Cache,
}

/// Discover and analyze every plugin. Uses all CPU cores.
pub fn scan(cfg: &Config, cache: &Cache, progress: &(dyn Fn(Progress) + Sync)) -> ScanResult {
    let mut warnings = Vec::new();
    let manifest = match Manifest::load(&cfg.manifest_path()) {
        Ok(m) => m,
        Err(e) => {
            warnings.push(format!("{e:#}"));
            Manifest::default()
        }
    };
    let disc = discover(cfg, &manifest);
    warnings.extend(disc.warnings);
    let candidates = disc.candidates;
    let total = candidates.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<CacheEntry>>> = Mutex::new(vec![None; total]);
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(total.max(1));

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(c) = candidates.get(i) else { break };
                    let entry = analyze(c, cache);
                    if let Ok(mut r) = results.lock() {
                        r[i] = Some(entry);
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress(Progress {
                        done: n,
                        total,
                        current: c.path.clone(),
                    });
                }
            });
        }
    });

    let entries: Vec<CacheEntry> = results
        .into_inner()
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect();
    ScanResult {
        plugins: entries.iter().map(|e| e.plugin.clone()).collect(),
        warnings,
        cache: Cache::new(entries),
    }
}

/// Analyze one candidate. Never panics or errors: problems become a broken entry.
pub fn analyze(c: &Candidate, cache: &Cache) -> CacheEntry {
    let id = plugin_id(c.format, &c.original_path);
    let stem = c
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| id.clone());

    let mut notes = Vec::new();
    let (target, stats, early_broken) = match resolve(&c.path, &mut notes) {
        Ok(target) => match hash::tree_stats(&target) {
            Ok(stats) => (Some(target), stats, None),
            Err(e) => (None, TreeStats::default(), Some(format!("unreadable: {e}"))),
        },
        Err(reason) => (None, TreeStats::default(), Some(reason)),
    };

    if early_broken.is_none()
        && let Some(hit) = cache.lookup(&c.path, &stats)
        && hit.original_path == c.original_path
        && hit.is_disabled() == c.disabled
    {
        return CacheEntry {
            stats,
            plugin: hit.clone(),
        };
    }
    if early_broken.is_none()
        && let Some(hit) = cache.lookup_moved(&id, &stats)
    {
        let mut plugin = hit.clone();
        plugin.path = c.path.clone();
        plugin.original_path = c.original_path.clone();
        plugin.status = if c.disabled {
            Status::Disabled
        } else {
            Status::Active
        };
        return CacheEntry { stats, plugin };
    }

    let parsed = match (&target, early_broken) {
        (_, Some(reason)) => Parsed::broken(reason),
        (Some(t), None) => catch_unwind(AssertUnwindSafe(|| parse_format(c.format, t)))
            .unwrap_or_else(|_| {
                Parsed::broken("internal parser error (please report this plugin)")
            }),
        (None, None) => Parsed::broken("unreadable"),
    };
    let hash = target.as_deref().and_then(|t| hash::hash_tree(t).ok());
    notes.extend(parsed.notes);

    let status = match (c.disabled, parsed.broken) {
        (true, Some(reason)) => {
            notes.push(format!("broken: {reason}"));
            Status::Disabled
        }
        (true, None) => Status::Disabled,
        (false, Some(reason)) => Status::Broken { reason },
        (false, None) => Status::Active,
    };

    CacheEntry {
        stats,
        plugin: Plugin {
            id,
            name: parsed.name.unwrap_or(stem),
            vendor: parsed.vendor,
            version: parsed.version,
            format: c.format,
            archs: parsed.archs,
            platforms: parsed.platforms,
            path: c.path.clone(),
            original_path: c.original_path.clone(),
            status,
            scope: scope_of(&c.original_path),
            size: stats.size,
            mtime: stats.mtime,
            hash,
            categories: parsed.categories,
            uid: parsed.uid,
            bridged: false,
            notes,
        },
    }
}

/// Resolve a candidate to the path that is read. Symlinks are resolved for
/// reading only; operations always act on the link itself.
fn resolve(path: &Path, notes: &mut Vec<String>) -> Result<PathBuf, String> {
    let md = fs::symlink_metadata(path).map_err(|e| format!("unreadable: {e}"))?;
    if !md.file_type().is_symlink() {
        return Ok(path.to_path_buf());
    }
    let link = fs::read_link(path)
        .map(|t| t.display().to_string())
        .unwrap_or_default();
    match fs::canonicalize(path) {
        Ok(t) => {
            notes.push(format!("symlink → {}", t.display()));
            Ok(t)
        }
        Err(_) => Err(format!("dangling symlink → {link}")),
    }
}

fn parse_format(format: Format, path: &Path) -> Parsed {
    match format {
        Format::Vst3 => vst3::parse(path),
        Format::Clap => clap::parse(path),
        other => Parsed::broken(format!("{other} scanning is not implemented yet")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn scan_dir(base: &Path) -> ScanResult {
        scan(&fixtures::config(base), &Cache::default(), &|_| {})
    }

    fn by_name<'a>(r: &'a ScanResult, name: &str, f: Format) -> &'a Plugin {
        r.plugins
            .iter()
            .find(|p| p.name == name && p.format == f)
            .unwrap_or_else(|| panic!("{name} {f} not found"))
    }

    #[test]
    fn scans_sample_tree() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let r = scan_dir(t.path());
        assert_eq!(r.plugins.len(), 8, "{:#?}", r.plugins);

        let w = by_name(&r, "Wobble", Format::Vst3);
        assert_eq!(w.vendor.as_deref(), Some("Acme Audio"));
        assert_eq!(w.version.as_deref(), Some("1.4.2"));
        assert_eq!(w.archs, vec![Arch::X86_64]);
        assert_eq!(w.platforms, vec![Platform::Linux]);
        assert_eq!(w.status, Status::Active);
        assert!(w.hash.is_some());
        assert!(w.size > 0);

        let n = by_name(&r, "Nested Synth", Format::Vst3);
        assert!(n.path.ends_with("Vendor Folder/Nested.vst3"));

        let ni = by_name(&r, "NoInfo", Format::Vst3);
        assert!(ni.vendor.is_none());
        assert_eq!(ni.status, Status::Active);

        assert_eq!(
            by_name(&r, "MacOnly", Format::Vst3).arch_label(),
            "universal"
        );
        assert!(by_name(&r, "Empty", Format::Vst3).status.is_broken());
        assert_eq!(by_name(&r, "Old32", Format::Clap).archs, vec![Arch::X86]);
        assert!(by_name(&r, "Garbage", Format::Clap).status.is_broken());
        assert_eq!(by_name(&r, "Wobble", Format::Clap).status, Status::Active);
    }

    #[test]
    fn malformed_moduleinfo_is_noted_not_fatal() {
        let t = tempfile::tempdir().unwrap();
        fixtures::vst3_bundle(&t.path().join("vst3"), "Bad", Some("{ not json")).unwrap();
        let r = scan_dir(t.path());
        let p = by_name(&r, "Bad", Format::Vst3);
        assert_eq!(p.status, Status::Active);
        assert!(
            p.notes
                .iter()
                .any(|n| n.contains("moduleinfo.json invalid"))
        );
    }

    #[test]
    fn ignored_paths_are_skipped() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let mut cfg = fixtures::config(t.path());
        cfg.ignore = vec![t.path().join("vst3/Vendor Folder")];
        let r = scan(&cfg, &Cache::default(), &|_| {});
        assert!(r.plugins.iter().all(|p| p.name != "Nested Synth"));
    }

    #[test]
    fn cache_hits_and_invalidates() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let cfg = fixtures::config(t.path());
        let first = scan(&cfg, &Cache::default(), &|_| {});

        // Poison the cached name to prove the cache is used when nothing changed.
        let mut entries = first.cache.entries.clone();
        for e in &mut entries {
            e.plugin.name = format!("cached-{}", e.plugin.name);
        }
        let poisoned = Cache::new(entries);
        let second = scan(&cfg, &poisoned, &|_| {});
        assert!(second.plugins.iter().all(|p| p.name.starts_with("cached-")));

        // Changing a file's size invalidates just that entry.
        fs::write(
            t.path().join("clap/Wobble.clap"),
            [binary::fake::elf_x86_64(), vec![0; 10]].concat(),
        )
        .unwrap();
        let third = scan(&cfg, &poisoned, &|_| {});
        let w = third
            .plugins
            .iter()
            .find(|p| p.format == Format::Clap && p.path.ends_with("Wobble.clap"))
            .unwrap();
        assert_eq!(w.name, "Wobble");
        assert_eq!(
            third
                .plugins
                .iter()
                .filter(|p| p.name.starts_with("cached-"))
                .count(),
            7
        );
    }

    #[test]
    fn cache_survives_save_load() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let cfg = fixtures::config(t.path());
        let r = scan(&cfg, &Cache::default(), &|_| {});
        r.cache.save(&cfg.cache_path()).unwrap();
        let loaded = Cache::load(&cfg.cache_path());
        assert_eq!(loaded.plugins(), r.plugins);
        fs::write(cfg.cache_path(), b"garbage").unwrap();
        assert!(Cache::load(&cfg.cache_path()).entries.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_broken_and_dirs_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let vst3 = t.path().join("vst3");
        fs::create_dir_all(&vst3).unwrap();
        std::os::unix::fs::symlink(t.path().join("missing.vst3"), vst3.join("Dangle.vst3"))
            .unwrap();
        // A symlinked folder pointing outside the root must not be descended into.
        let outside = t.path().join("outside");
        fixtures::vst3_bundle(&outside, "Outside", None).unwrap();
        std::os::unix::fs::symlink(&outside, vst3.join("linkdir")).unwrap();
        let r = scan_dir(t.path());
        assert_eq!(r.plugins.len(), 1);
        match &r.plugins[0].status {
            Status::Broken { reason } => assert!(reason.contains("dangling symlink")),
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn progress_reports_every_candidate() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let count = AtomicUsize::new(0);
        let r = scan(&fixtures::config(t.path()), &Cache::default(), &|p| {
            assert_eq!(p.total, 8);
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(count.load(Ordering::Relaxed), r.plugins.len());
    }
}
