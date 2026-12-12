//! Configuration: TOML at the XDG config path (or the macOS equivalent).
//!
//! Resolution order for the config file: `--config` flag, `$SHUSH_CONFIG`,
//! then `<config_dir>/shush/config.toml`. A missing file means "all defaults".

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::{Format, Scope};

/// Column used for sorting the plugin table.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Vendor,
    Format,
    Version,
    Arch,
    Status,
    Size,
    Path,
}

impl SortKey {
    pub const ALL: [SortKey; 8] = [
        SortKey::Name,
        SortKey::Vendor,
        SortKey::Format,
        SortKey::Version,
        SortKey::Arch,
        SortKey::Status,
        SortKey::Size,
        SortKey::Path,
    ];

    pub fn next(self) -> SortKey {
        let i = Self::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Vendor => "vendor",
            SortKey::Format => "format",
            SortKey::Version => "version",
            SortKey::Arch => "arch",
            SortKey::Status => "status",
            SortKey::Size => "size",
            SortKey::Path => "path",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    /// 16 named ANSI colors, adapts to dark and light terminal palettes.
    #[default]
    Auto,
    /// No colors, only bold / reverse / dim.
    Mono,
}

/// Extra scan paths per format.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ExtraPaths {
    pub vst3: Vec<PathBuf>,
    pub clap: Vec<PathBuf>,
    pub vst2: Vec<PathBuf>,
    pub au: Vec<PathBuf>,
    pub lv2: Vec<PathBuf>,
}

impl ExtraPaths {
    fn get(&self, f: Format) -> &[PathBuf] {
        match f {
            Format::Vst3 => &self.vst3,
            Format::Clap => &self.clap,
            Format::Vst2 => &self.vst2,
            Format::Au => &self.au,
            Format::Lv2 => &self.lv2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Scan the standard OS locations (set to false to scan only `paths`).
    pub default_roots: bool,
    /// Extra scan roots per format.
    pub paths: ExtraPaths,
    /// Paths (and everything below them) that are never scanned or touched.
    pub ignore: Vec<PathBuf>,
    /// Where disabled plugins are moved. Default: `<data_dir>/disabled`.
    pub disabled_dir: Option<PathBuf>,
    /// Journal + manifest location. Default: XDG data dir.
    pub data_dir: Option<PathBuf>,
    /// Scan cache location. Default: XDG cache dir.
    pub cache_dir: Option<PathBuf>,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub theme: ThemeName,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            default_roots: true,
            paths: ExtraPaths::default(),
            ignore: Vec::new(),
            disabled_dir: None,
            data_dir: None,
            cache_dir: None,
            sort: SortKey::Name,
            sort_desc: false,
            theme: ThemeName::Auto,
        }
    }
}

/// A directory that gets scanned for one plugin format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub format: Format,
    pub path: PathBuf,
    pub scope: Scope,
}

impl Config {
    /// Path of the config file that `load` reads when no explicit path is given.
    pub fn default_path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("SHUSH_CONFIG") {
            return Some(PathBuf::from(p));
        }
        project_dirs().map(|d| d.config_dir().join("config.toml"))
    }

    /// Load the config. A missing file yields defaults; a malformed one is an error.
    pub fn load(explicit: Option<&Path>) -> Result<Config> {
        let path = match explicit {
            Some(p) => Some(p.to_path_buf()),
            None => Self::default_path(),
        };
        let Some(path) = path else {
            return Ok(Config::default());
        };
        match fs::read_to_string(&path) {
            Ok(text) => Self::from_toml(&text)
                .with_context(|| format!("invalid config file {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && explicit.is_none() => {
                Ok(Config::default())
            }
            Err(e) => Err(e).with_context(|| format!("cannot read config {}", path.display())),
        }
    }

    pub fn from_toml(text: &str) -> Result<Config> {
        let mut cfg: Config = toml::from_str(text)?;
        cfg.expand_paths();
        Ok(cfg)
    }

    fn expand_paths(&mut self) {
        for list in [
            &mut self.paths.vst3,
            &mut self.paths.clap,
            &mut self.paths.vst2,
            &mut self.paths.au,
            &mut self.paths.lv2,
            &mut self.ignore,
        ] {
            for p in list.iter_mut() {
                *p = expand_tilde(p);
            }
        }
        for p in [
            &mut self.disabled_dir,
            &mut self.data_dir,
            &mut self.cache_dir,
        ]
        .into_iter()
        .flatten()
        {
            *p = expand_tilde(p);
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir
            .clone()
            .or_else(|| project_dirs().map(|d| d.data_dir().to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(".shush"))
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.cache_dir
            .clone()
            .or_else(|| project_dirs().map(|d| d.cache_dir().to_path_buf()))
            .unwrap_or_else(|| self.data_dir().join("cache"))
    }

    pub fn disabled_dir(&self) -> PathBuf {
        self.disabled_dir
            .clone()
            .unwrap_or_else(|| self.data_dir().join("disabled"))
    }

    pub fn journal_path(&self) -> PathBuf {
        self.data_dir().join("journal.jsonl")
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.data_dir().join("manifest.json")
    }

    pub fn cache_path(&self) -> PathBuf {
        self.cache_dir().join("index.json")
    }

    /// All roots to scan: OS defaults (when enabled) plus configured extra paths.
    pub fn roots(&self) -> Vec<Root> {
        let mut roots = Vec::new();
        for format in enabled_formats() {
            let defaults = if self.default_roots {
                default_roots(format)
            } else {
                Vec::new()
            };
            for path in defaults
                .into_iter()
                .chain(self.paths.get(format).iter().cloned())
            {
                if self.is_ignored(&path) {
                    continue;
                }
                let root = Root {
                    format,
                    scope: scope_of(&path),
                    path,
                };
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
        }
        roots
    }

    pub fn is_ignored(&self, path: &Path) -> bool {
        self.ignore.iter().any(|ig| path.starts_with(ig))
    }
}

/// Formats compiled into this build.
pub fn enabled_formats() -> Vec<Format> {
    Format::ALL
        .into_iter()
        .filter(|f| *f != Format::Lv2 || cfg!(feature = "lv2"))
        .collect()
}

fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "shush")
}

pub fn home_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf())
}

pub fn expand_tilde(p: &Path) -> PathBuf {
    let mut comps = p.components();
    if let Some(Component::Normal(first)) = comps.next()
        && first == "~"
        && let Some(home) = home_dir()
    {
        return home.join(comps.as_path());
    }
    p.to_path_buf()
}

/// System-wide prefixes that are never touched without an explicit flag.
pub fn system_prefixes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "/usr",
        "/lib",
        "/lib64",
        "/opt",
        "/etc",
        "/bin",
        "/sbin",
        "/var/lib",
        "/Library",
        "/System",
        "/Applications",
        "/Network",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    for var in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "CommonProgramFiles",
        "CommonProgramFiles(x86)",
        "SystemRoot",
    ] {
        if let Some(p) = std::env::var_os(var) {
            v.push(PathBuf::from(p));
        }
    }
    v
}

pub fn scope_of(path: &Path) -> Scope {
    if system_prefixes().iter().any(|pre| path.starts_with(pre)) {
        Scope::System
    } else {
        Scope::User
    }
}

/// Standard plugin locations for the current OS.
pub fn default_roots(format: Format) -> Vec<PathBuf> {
    let home = home_dir().unwrap_or_default();
    let h = |s: &str| home.join(s);
    let p = |s: &str| PathBuf::from(s);
    if cfg!(target_os = "macos") {
        let sub = match format {
            Format::Vst3 => "VST3",
            Format::Vst2 => "VST",
            Format::Au => "Components",
            Format::Clap => "CLAP",
            Format::Lv2 => "LV2",
        };
        vec![
            h(&format!("Library/Audio/Plug-Ins/{sub}")),
            p(&format!("/Library/Audio/Plug-Ins/{sub}")),
        ]
    } else if cfg!(windows) {
        let common = std::env::var_os("CommonProgramFiles").map(PathBuf::from);
        match (format, common) {
            (Format::Vst3, Some(c)) => vec![c.join("VST3")],
            (Format::Clap, Some(c)) => vec![c.join("CLAP")],
            _ => Vec::new(),
        }
    } else {
        match format {
            Format::Vst3 => vec![h(".vst3"), p("/usr/lib/vst3"), p("/usr/local/lib/vst3")],
            Format::Vst2 => vec![h(".vst"), p("/usr/lib/vst"), p("/usr/local/lib/vst")],
            Format::Clap => vec![h(".clap"), p("/usr/lib/clap"), p("/usr/local/lib/clap")],
            Format::Lv2 => vec![h(".lv2"), p("/usr/lib/lv2"), p("/usr/local/lib/lv2")],
            Format::Au => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_config() {
        let cfg = Config::from_toml(
            r#"
            default_roots = false
            ignore = ["/x/ignored"]
            disabled_dir = "/x/disabled"
            sort = "vendor"
            sort_desc = true
            theme = "mono"
            [paths]
            vst3 = ["/x/vst3"]
            clap = ["/x/clap"]
            "#,
        )
        .unwrap();
        assert!(!cfg.default_roots);
        assert_eq!(cfg.sort, SortKey::Vendor);
        assert_eq!(cfg.theme, ThemeName::Mono);
        assert_eq!(cfg.disabled_dir(), PathBuf::from("/x/disabled"));
        let roots = cfg.roots();
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].format, Format::Vst3);
        assert_eq!(roots[1].path, PathBuf::from("/x/clap"));
    }

    #[test]
    fn empty_config_is_default() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
    }

    #[test]
    fn unknown_sort_is_error() {
        assert!(Config::from_toml("sort = \"bogus\"").is_err());
    }

    #[test]
    fn ignored_roots_are_skipped() {
        let cfg = Config::from_toml(
            "default_roots = false\nignore=[\"/a\"]\n[paths]\nvst3=[\"/a/b\",\"/c\"]",
        )
        .unwrap();
        let roots = cfg.roots();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].path, PathBuf::from("/c"));
    }

    #[test]
    fn tilde_expands() {
        if let Some(home) = home_dir() {
            assert_eq!(expand_tilde(Path::new("~/.vst3")), home.join(".vst3"));
        }
        assert_eq!(expand_tilde(Path::new("/abs")), PathBuf::from("/abs"));
    }

    #[test]
    fn scope_detection() {
        assert_eq!(scope_of(Path::new("/usr/lib/vst3/A.vst3")), Scope::System);
        assert_eq!(scope_of(Path::new("/Library/Audio/X")), Scope::System);
        assert_eq!(scope_of(Path::new("/home/u/Library/Audio/X")), Scope::User);
    }

    #[test]
    fn missing_default_config_is_ok() {
        let dir = tempfile::tempdir().unwrap();
        // Explicit missing path is an error; it signals a typo.
        assert!(Config::load(Some(&dir.path().join("nope.toml"))).is_err());
    }
}
