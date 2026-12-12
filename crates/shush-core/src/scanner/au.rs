//! Audio Units: `Foo.component` bundles, described by `AudioComponents` in Info.plist.

use std::fs;
use std::path::Path;

use super::Parsed;
use crate::metadata::plist;

pub fn parse(path: &Path) -> Parsed {
    match fs::metadata(path) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Parsed::broken("not a bundle directory"),
        Err(e) => return Parsed::broken(format!("unreadable: {e}")),
    }
    let plist_path = path.join("Contents/Info.plist");
    if !plist_path.is_file() {
        return Parsed::broken("missing Contents/Info.plist");
    }
    let info = match plist::read(&plist_path) {
        Ok(i) => i,
        Err(e) => return Parsed::broken(format!("Info.plist invalid: {e}")),
    };

    let mut p = Parsed::default();
    match info.audio_components.split_first() {
        Some((first, rest)) => {
            let (vendor, name) = first.vendor_and_name();
            p.name = Some(name);
            p.vendor = vendor;
            p.version = first.version.clone().or_else(|| info.version.clone());
            p.uid = Some(first.uid());
            for c in &info.audio_components {
                let cat = c.category().to_string();
                if !p.categories.contains(&cat) {
                    p.categories.push(cat);
                }
            }
            if !rest.is_empty() {
                let others: Vec<String> = rest.iter().map(|c| c.vendor_and_name().1).collect();
                p.notes
                    .push(format!("bundle also provides: {}", others.join(", ")));
            }
        }
        None => {
            p.name = info.name.clone();
            p.version = info.version.clone();
            p.uid = info.identifier.clone();
            p.notes.push(
                "no AudioComponents entry (legacy Component Manager AU; may not load on current macOS)"
                    .into(),
            );
        }
    }
    if p.vendor.is_none()
        && let Some(v) = info
            .copyright
            .as_deref()
            .and_then(plist::vendor_from_copyright)
    {
        p.vendor = Some(v);
        p.notes
            .push("vendor guessed from the copyright string".into());
    }

    p.sniff_macos_bundle(path, info.executable.as_deref());
    if p.archs.is_empty() {
        p.broken = Some("no plugin binary found in Contents/MacOS/".into());
    }
    p
}
