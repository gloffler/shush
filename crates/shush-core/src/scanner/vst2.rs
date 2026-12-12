//! VST2: a `.so` on Linux, a `.vst` bundle on macOS, a `.dll` on Windows.
//!
//! A Linux `.so` next to a `.dll` of the same name is a yabridge bridge for a
//! Windows plugin and is marked as bridged.

use std::fs;
use std::path::Path;

use super::Parsed;
use crate::metadata::binary;
use crate::model::Platform;

/// Bytes scanned for the VST2 entry point symbol name.
const ENTRY_SCAN_LIMIT: u64 = 256 * 1024 * 1024;

pub fn parse(path: &Path) -> Parsed {
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Parsed::broken(format!("unreadable: {e}")),
    };
    let mut p = Parsed::default();
    if md.is_dir() {
        p.apply_info_plist(path);
        p.sniff_macos_bundle(path, None);
        if p.archs.is_empty() {
            p.broken = Some("no plugin binary found in Contents/MacOS/".into());
        }
        return p;
    }

    p.sniff_into(path);
    if p.archs.is_empty() {
        p.broken = Some("not a recognized plugin binary".into());
        return p;
    }
    if p.platforms.contains(&Platform::Linux) {
        // Exported symbol names live in .dynstr; finding the name is a cheap,
        // load-free hint that this shared object is a VST2 plugin.
        match binary::file_contains(path, &[b"VSTPluginMain", b"main_plugin"], ENTRY_SCAN_LIMIT) {
            Ok(true) => {}
            Ok(false) => {
                p.broken = Some("no VST2 entry point (VSTPluginMain); not a VST2 plugin".into())
            }
            Err(e) => p.notes.push(format!("could not check entry point: {e}")),
        }
        let dll = path.with_extension("dll");
        if fs::symlink_metadata(&dll).is_ok() {
            p.bridged = true;
            p.notes
                .push(format!("yabridge bridge for {}", dll.display()));
        }
    }
    if p.platforms == [Platform::Windows] && Platform::host() != Platform::Windows {
        p.notes
            .push("Windows plugin: needs a bridge such as yabridge to load here".into());
    }
    p
}
