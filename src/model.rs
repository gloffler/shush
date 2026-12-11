//! Core data model shared by the scanner, the file operations and the UI.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Plugin format.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Vst3,
    Clap,
    Vst2,
    Au,
    Lv2,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Vst3,
        Format::Clap,
        Format::Vst2,
        Format::Au,
        Format::Lv2,
    ];

    /// Short lowercase id, also used as the disabled sub-directory name.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Vst3 => "vst3",
            Format::Clap => "clap",
            Format::Vst2 => "vst2",
            Format::Au => "au",
            Format::Lv2 => "lv2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Vst3 => "VST3",
            Format::Clap => "CLAP",
            Format::Vst2 => "VST2",
            Format::Au => "AU",
            Format::Lv2 => "LV2",
        }
    }

    pub fn parse(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().as_str() {
            "vst3" => Some(Format::Vst3),
            "clap" => Some(Format::Clap),
            "vst2" | "vst" => Some(Format::Vst2),
            "au" | "component" => Some(Format::Au),
            "lv2" => Some(Format::Lv2),
            _ => None,
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// CPU architecture of a plugin binary.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X86_64,
    Arm64,
    X86,
    Arm,
    Other,
}

impl Arch {
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Arm64 => "arm64",
            Arch::X86 => "x86",
            Arch::Arm => "arm",
            Arch::Other => "other",
        }
    }

    pub fn is_32bit(self) -> bool {
        matches!(self, Arch::X86 | Arch::Arm)
    }

    /// Architecture of the running host.
    pub fn host() -> Arch {
        match std::env::consts::ARCH {
            "x86_64" => Arch::X86_64,
            "aarch64" => Arch::Arm64,
            "x86" => Arch::X86,
            "arm" => Arch::Arm,
            _ => Arch::Other,
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Binary format / target OS of a plugin binary.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Linux,
    Macos,
    Windows,
}

impl Platform {
    pub fn host() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Macos
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Platform::Linux => "linux",
            Platform::Macos => "macos",
            Platform::Windows => "windows",
        })
    }
}

/// Whether a plugin lives in a user-owned or a system-wide location.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    User,
    System,
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Scope::User => "user",
            Scope::System => "system",
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Active,
    Disabled,
    Broken { reason: String },
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Disabled => "disabled",
            Status::Broken { .. } => "broken",
        }
    }

    pub fn is_broken(&self) -> bool {
        matches!(self, Status::Broken { .. })
    }
}

/// One installed (or disabled) plugin.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plugin {
    /// Stable id, derived from format + original path.
    pub id: String,
    pub name: String,
    pub vendor: Option<String>,
    pub version: Option<String>,
    pub format: Format,
    pub archs: Vec<Arch>,
    pub platforms: Vec<Platform>,
    /// Where the plugin is right now.
    pub path: PathBuf,
    /// Where the plugin was installed (equals `path` unless disabled).
    pub original_path: PathBuf,
    pub status: Status,
    pub scope: Scope,
    pub size: u64,
    /// Newest modification time in the bundle, seconds since the Unix epoch.
    pub mtime: u64,
    /// blake3 hash of the bundle contents (hex).
    pub hash: Option<String>,
    /// Plugin categories (e.g. "Fx", "Instrument").
    #[serde(default)]
    pub categories: Vec<String>,
    /// Format-specific unique id (VST3 class id, AU type/subtype/manufacturer, ...).
    pub uid: Option<String>,
    /// Windows plugin bridged through yabridge.
    #[serde(default)]
    pub bridged: bool,
    /// Non-fatal observations made while parsing.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Plugin {
    pub fn arch_label(&self) -> String {
        match self.archs.as_slice() {
            [] => "?".into(),
            [one] => one.to_string(),
            many if many.contains(&Arch::X86_64) && many.contains(&Arch::Arm64) => {
                "universal".into()
            }
            many => many
                .iter()
                .map(|a| a.as_str())
                .collect::<Vec<_>>()
                .join("+"),
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.status == Status::Disabled
    }
}

/// Stable plugin id: first 10 hex chars of blake3(format + original path).
pub fn plugin_id(format: Format, original_path: &Path) -> String {
    let mut h = blake3::Hasher::new();
    h.update(format.as_str().as_bytes());
    h.update(b"\0");
    h.update(original_path.as_os_str().as_encoded_bytes());
    h.finalize().to_hex()[..10].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_stable_and_format_sensitive() {
        let p = Path::new("/home/u/.vst3/Foo.vst3");
        assert_eq!(plugin_id(Format::Vst3, p), plugin_id(Format::Vst3, p));
        assert_ne!(plugin_id(Format::Vst3, p), plugin_id(Format::Clap, p));
        assert_eq!(plugin_id(Format::Vst3, p).len(), 10);
    }

    #[test]
    fn format_parse_roundtrip() {
        for f in Format::ALL {
            assert_eq!(Format::parse(f.as_str()), Some(f));
        }
        assert_eq!(Format::parse("nope"), None);
    }

    #[test]
    fn status_serializes_tagged() {
        let s = serde_json::to_string(&Status::Broken { reason: "x".into() }).unwrap();
        assert_eq!(s, r#"{"state":"broken","reason":"x"}"#);
    }
}
