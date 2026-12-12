//! Plugin discovery and analysis.
//!
//! `discover` lists candidate paths in every root (plus the disabled dir);
//! `scan` analyzes them in parallel, reusing cached results whose tree stats
//! are unchanged. Analysis never fails: problems become `Status::Broken`.

pub mod au;
pub mod cache;
pub mod clap;
pub mod vst2;
pub mod vst3;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::config::{Config, enabled_formats, scope_of};
use crate::metadata::binary::{self, BinInfo};
use crate::metadata::hash::{self, TreeStats};
use crate::metadata::plist::{self as infoplist, BundleInfo};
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
    /// Windows plugin loaded through yabridge.
    pub bridged: bool,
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

    /// Sniff the binaries in a macOS-style bundle's `Contents/MacOS/`,
    /// preferring the declared `CFBundleExecutable`.
    pub fn sniff_macos_bundle(&mut self, bundle: &Path, executable: Option<&str>) {
        let dir = bundle.join("Contents/MacOS");
        if let Some(exe) = executable {
            let f = dir.join(exe);
            // Only a plain file name; never let the plist point elsewhere.
            if Path::new(exe).components().count() == 1 && f.is_file() {
                self.sniff_into(&f);
                if !self.archs.is_empty() {
                    return;
                }
            }
        }
        let mut files: Vec<_> = fs::read_dir(&dir)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        files.sort();
        for f in files.into_iter().take(8) {
            if f.is_file() {
                self.sniff_into(&f);
            }
        }
    }

    /// Fill missing fields from `Contents/Info.plist`, if the bundle has one.
    pub fn apply_info_plist(&mut self, bundle: &Path) -> Option<BundleInfo> {
        let f = bundle.join("Contents/Info.plist");
        if !f.is_file() {
            return None;
        }
        match infoplist::read(&f) {
            Ok(info) => {
                if self.name.is_none() {
                    self.name = info.name.clone();
                }
                if self.version.is_none() {
                    self.version = info.version.clone();
                }
                if self.uid.is_none() {
                    self.uid = info.identifier.clone();
                }
                if self.vendor.is_none()
                    && let Some(v) = info
                        .copyright
                        .as_deref()
                        .and_then(infoplist::vendor_from_copyright)
                {
                    self.vendor = Some(v);
                    self.notes
                        .push("vendor guessed from the copyright string".into());
                }
                Some(info)
            }
            Err(e) => {
                self.notes.push(format!("Info.plist invalid: {e}"));
                None
            }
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

/// File extensions / bundle suffixes of a format.
pub fn extensions(format: Format) -> &'static [&'static str] {
    match format {
        Format::Vst3 => &["vst3"],
        Format::Clap => &["clap"],
        Format::Au => &["component"],
        // Linux .so, macOS .vst bundle, Windows .dll.
        Format::Vst2 => &["so", "vst", "dll"],
        // LV2 arrives in a later phase.
        Format::Lv2 => &[],
    }
}

/// Bundles that discovery never descends into.
const BUNDLE_EXTS: [&str; 10] = [
    "vst3",
    "clap",
    "component",
    "vst",
    "lv2",
    "app",
    "bundle",
    "framework",
    "plugin",
    "aaxplugin",
];

fn ext_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

fn has_contents(path: &Path) -> bool {
    path.join("Contents").is_dir()
}

/// Does `path` (with link metadata `md`) look like a plugin of `format`?
fn is_candidate(format: Format, path: &Path, md: &fs::Metadata) -> bool {
    let Some(ext) = ext_lower(path) else {
        return false;
    };
    if !extensions(format).contains(&ext.as_str()) {
        return false;
    }
    if format != Format::Vst2 {
        return true;
    }
    let link = md.file_type().is_symlink();
    match ext.as_str() {
        // A real macOS bundle; Linux folders named `foo.vst` (e.g. Carla) are descended instead.
        "vst" => link || (md.is_dir() && has_contents(path)),
        // A yabridge pair: the `.so` stands for the plugin, the `.dll` is its payload.
        "dll" => !md.is_dir() && fs::symlink_metadata(path.with_extension("so")).is_err(),
        _ => !md.is_dir(),
    }
}

fn should_descend(path: &Path, md: &fs::Metadata) -> bool {
    if !md.is_dir() {
        return false;
    }
    match ext_lower(path) {
        Some(e) if e == "vst" => !has_contents(path),
        Some(e) => !BUNDLE_EXTS.contains(&e.as_str()),
        None => true,
    }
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
        if extensions(root.format).is_empty() || fs::symlink_metadata(&root.path).is_err() {
            continue;
        }
        discover_in(cfg, &disabled_dir, root.format, &root.path, 0, &mut d);
    }
    discover_disabled(&disabled_dir, manifest, &mut d);
    d
}

fn discover_in(
    cfg: &Config,
    disabled_dir: &Path,
    format: Format,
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
        let Ok(md) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_candidate(format, &path, &md) {
            d.candidates.push(Candidate {
                format,
                original_path: path.clone(),
                path,
                disabled: false,
            });
            continue;
        }
        // Descend into plain folders only (symlink_metadata: never through symlinks).
        if should_descend(&path, &md) && depth < MAX_DISCOVERY_DEPTH {
            discover_in(cfg, disabled_dir, format, &path, depth + 1, d);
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

    let work = || {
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
    };
    std::thread::scope(|s| {
        for _ in 0..workers {
            // Generous stacks: parsers are depth-guarded, this is extra margin.
            let spawned = std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn_scoped(s, work);
            if spawned.is_err() {
                // Could not start a thread: do the work here instead.
                work();
            }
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
    let version = parsed.version.map(|raw| {
        let raw = raw.trim().to_string();
        match crate::display::normalize_version(&raw) {
            Some(v) if v != raw => {
                notes.push(format!("version string: {raw}"));
                v
            }
            _ => raw,
        }
    });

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
            version,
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
            bridged: parsed.bridged,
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
        Format::Au => au::parse(path),
        Format::Vst2 => vst2::parse(path),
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

    fn formats_scan(base: &Path) -> ScanResult {
        fixtures::formats_tree(base).unwrap();
        scan_dir(base)
    }

    fn at<'a>(r: &'a ScanResult, rel: &str, base: &Path) -> &'a Plugin {
        let path = base.join(rel);
        r.plugins
            .iter()
            .find(|p| p.path == path)
            .unwrap_or_else(|| {
                panic!(
                    "{rel} not found in {:#?}",
                    r.plugins.iter().map(|p| &p.path).collect::<Vec<_>>()
                )
            })
    }

    #[test]
    fn scans_audio_units() {
        let t = tempfile::tempdir().unwrap();
        let r = formats_scan(t.path());
        let w = at(&r, "au/Wobble.component", t.path());
        assert_eq!(w.format, Format::Au);
        assert_eq!(w.name, "Wobble");
        assert_eq!(w.vendor.as_deref(), Some("Acme Audio"));
        assert_eq!(
            w.version.as_deref(),
            Some("1.4.2"),
            "component version wins"
        );
        assert_eq!(w.uid.as_deref(), Some("aufx/Wbl1/Acme"));
        assert_eq!(w.categories, vec!["Effect"]);
        assert_eq!(w.arch_label(), "universal");
        assert_eq!(w.status, Status::Active);

        let m = at(&r, "au/MultiSynth.component", t.path());
        assert_eq!(m.categories, vec!["Instrument", "Music Effect"]);
        assert!(
            m.notes
                .iter()
                .any(|n| n.contains("also provides: MultiSynth FX"))
        );

        let l = at(&r, "au/Legacy.component", t.path());
        assert_eq!(l.status, Status::Active);
        assert_eq!(l.vendor.as_deref(), Some("Old Labs"));
        assert!(l.notes.iter().any(|n| n.contains("no AudioComponents")));

        match &at(&r, "au/NoPlist.component", t.path()).status {
            Status::Broken { reason } => assert!(reason.contains("Info.plist")),
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn scans_vst2_variants() {
        let t = tempfile::tempdir().unwrap();
        let r = formats_scan(t.path());
        let vst2: Vec<&Plugin> = r
            .plugins
            .iter()
            .filter(|p| p.format == Format::Vst2)
            .collect();
        let mut names: Vec<&str> = vst2.iter().map(|p| p.name.as_str()).collect();
        names.sort();
        // Bridged.dll is represented by Bridged.so; Stray.vst3 is ignored.
        assert_eq!(
            names,
            [
                "Bridged",
                "CarlaRack",
                "Lone",
                "MacVst",
                "Wobble",
                "libhelper"
            ]
        );

        let w = at(&r, "vst2/Wobble.so", t.path());
        assert_eq!(w.status, Status::Active);
        assert_eq!(w.platforms, vec![Platform::Linux]);
        assert!(!w.bridged);

        assert!(at(&r, "vst2/libhelper.so", t.path()).status.is_broken());

        let b = at(&r, "vst2/Bridged.so", t.path());
        assert!(b.bridged);
        assert!(b.notes.iter().any(|n| n.contains("yabridge")));

        let lone = at(&r, "vst2/Lone.dll", t.path());
        assert_eq!(lone.platforms, vec![Platform::Windows]);
        assert_eq!(lone.archs, vec![Arch::X86]);

        assert_eq!(
            at(&r, "vst2/carla.vst/CarlaRack.so", t.path()).status,
            Status::Active
        );

        let mv = at(&r, "vst2/MacVst.vst", t.path());
        assert_eq!(mv.version.as_deref(), Some("3.1"));
        assert_eq!(mv.vendor.as_deref(), Some("Mac Vendor Inc"));
        assert_eq!(mv.arch_label(), "universal");
    }

    #[test]
    fn info_plist_fills_vst3_and_clap_bundles() {
        let t = tempfile::tempdir().unwrap();
        let r = formats_scan(t.path());
        let v = at(&r, "vst3/PlistOnly.vst3", t.path());
        assert_eq!(v.version.as_deref(), Some("5.0.1"));
        assert_eq!(v.vendor.as_deref(), Some("Plist Audio"));
        assert_eq!(v.uid.as_deref(), Some("com.example.PlistOnly"));
        assert_eq!(v.status, Status::Active);
        let c = at(&r, "clap/MacClap.clap", t.path());
        assert_eq!(c.version.as_deref(), Some("0.9"));
        assert!(c.vendor.is_none());
        assert_eq!(c.status, Status::Active);
    }

    #[test]
    fn hostile_plist_executable_cannot_escape_the_bundle() {
        let t = tempfile::tempdir().unwrap();
        let outside = t.path().join("secret");
        fs::write(&outside, binary::fake::elf_x86_64()).unwrap();
        let plist = fixtures::bundle_plist("../../../secret", "1", "");
        let b = t.path().join("au/Evil.component");
        fs::create_dir_all(b.join("Contents/MacOS")).unwrap();
        fs::write(b.join("Contents/Info.plist"), plist).unwrap();
        let r = scan_dir(t.path());
        let e = at(&r, "au/Evil.component", t.path());
        assert!(
            e.status.is_broken(),
            "must not read the binary outside the bundle"
        );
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
