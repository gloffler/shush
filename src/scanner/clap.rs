//! CLAP: a single `.clap` shared object on Linux/Windows, a bundle on macOS.

use std::fs;
use std::path::Path;

use super::Parsed;

pub fn parse(path: &Path) -> Parsed {
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Parsed::broken(format!("unreadable: {e}")),
    };
    let mut p = Parsed::default();
    if md.is_file() {
        p.sniff_into(path);
        if p.archs.is_empty() {
            p.broken = Some("not a recognized plugin binary".into());
        }
        return p;
    }
    let info = p.apply_info_plist(path);
    p.sniff_macos_bundle(path, info.as_ref().and_then(|i| i.executable.as_deref()));
    if p.archs.is_empty() {
        p.broken = Some("no plugin binary found in Contents/MacOS/".into());
    }
    p
}
