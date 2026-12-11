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
    let macos = path.join("Contents/MacOS");
    let mut files: Vec<_> = fs::read_dir(&macos)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    for f in files.into_iter().take(8) {
        if f.is_file() {
            p.sniff_into(&f);
        }
    }
    if p.archs.is_empty() {
        p.broken = Some("no plugin binary found in Contents/MacOS/".into());
    }
    p
}
