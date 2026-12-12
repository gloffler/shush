//! VST3: `Foo.vst3/` bundles (Linux, macOS, Windows layouts) and legacy single-file `.vst3`.

use std::fs;
use std::path::Path;

use super::Parsed;
use crate::metadata::moduleinfo::{self, MAX_METADATA_BYTES};

/// Max binaries sniffed per architecture directory.
const MAX_BINS_PER_DIR: usize = 8;

pub fn parse(path: &Path) -> Parsed {
    let mut p = Parsed::default();
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Parsed::broken(format!("unreadable: {e}")),
    };
    if md.is_file() {
        p.notes.push("single-file VST3 (legacy layout)".into());
        p.sniff_into(path);
        if p.archs.is_empty() {
            p.broken = Some("not a recognized plugin binary".into());
        }
        return p;
    }

    let contents = path.join("Contents");
    if !contents.is_dir() {
        return Parsed::broken("missing Contents/ directory");
    }

    for rel in ["Resources/moduleinfo.json", "moduleinfo.json"] {
        let f = contents.join(rel);
        if f.is_file() {
            read_moduleinfo(&f, &mut p);
            break;
        }
    }

    let mut subdirs: Vec<_> = match fs::read_dir(&contents) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(e) => return Parsed::broken(format!("cannot read Contents/: {e}")),
    };
    subdirs.sort();
    for dir in subdirs {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_bin_dir = name == "MacOS" || name.ends_with("-linux") || name.ends_with("-win");
        if !is_bin_dir || !dir.is_dir() {
            continue;
        }
        let mut files: Vec<_> = fs::read_dir(&dir)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        files.sort();
        for f in files.into_iter().take(MAX_BINS_PER_DIR) {
            if f.is_file() {
                p.sniff_into(&f);
            }
        }
    }
    // macOS bundles (and older SDK builds without moduleinfo.json) describe
    // themselves in Info.plist; use it to fill whatever is still missing.
    p.apply_info_plist(path);
    if p.archs.is_empty() {
        p.broken = Some("no plugin binary found in Contents/".into());
    }
    p
}

fn read_moduleinfo(f: &Path, p: &mut Parsed) {
    let size = fs::metadata(f).map(|m| m.len()).unwrap_or(0);
    if size > MAX_METADATA_BYTES {
        p.notes
            .push(format!("moduleinfo.json ignored: too large ({size} bytes)"));
        return;
    }
    let text = match fs::read(f) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => {
            p.notes.push(format!("moduleinfo.json unreadable: {e}"));
            return;
        }
    };
    match moduleinfo::parse(&text) {
        Ok(m) => {
            p.name = m.name;
            p.vendor = m.vendor;
            p.version = m.version;
            p.categories = m.categories;
            p.uid = m.uid;
        }
        Err(e) => p.notes.push(format!("moduleinfo.json invalid: {e}")),
    }
}
