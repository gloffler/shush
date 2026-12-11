//! Builders for fake plugin trees, used by unit tests, integration tests and
//! manual demos. The "binaries" are just valid headers; nothing is executable.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::{Config, ExtraPaths};
use crate::metadata::{binary::fake, moduleinfo};

/// Config that scans only `<base>/vst3` and `<base>/clap` and keeps all state under `base`.
pub fn config(base: &Path) -> Config {
    Config {
        default_roots: false,
        paths: ExtraPaths {
            vst3: vec![base.join("vst3")],
            clap: vec![base.join("clap")],
            ..ExtraPaths::default()
        },
        data_dir: Some(base.join("data")),
        cache_dir: Some(base.join("cache")),
        ..Config::default()
    }
}

/// `Name.vst3/Contents/x86_64-linux/Name.so` plus optional moduleinfo.json.
pub fn vst3_bundle(root: &Path, name: &str, moduleinfo: Option<&str>) -> io::Result<PathBuf> {
    let b = root.join(format!("{name}.vst3"));
    let bin = b.join("Contents/x86_64-linux");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join(format!("{name}.so")), fake::elf_x86_64())?;
    if let Some(mi) = moduleinfo {
        let res = b.join("Contents/Resources");
        fs::create_dir_all(&res)?;
        fs::write(res.join("moduleinfo.json"), mi)?;
    }
    Ok(b)
}

/// moduleinfo.json for a plugin with the given name, vendor and version.
pub fn moduleinfo_for(name: &str, vendor: &str, version: &str) -> String {
    moduleinfo::SAMPLE
        .replace("Wobble", name)
        .replace("Acme Audio", vendor)
        .replace("1.4.2", version)
}

/// macOS-style VST3 bundle with a universal Mach-O binary.
pub fn vst3_bundle_macos(root: &Path, name: &str) -> io::Result<PathBuf> {
    let b = root.join(format!("{name}.vst3"));
    let bin = b.join("Contents/MacOS");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join(name), fake::macho_universal())?;
    Ok(b)
}

/// Linux-style single-file `.clap` with the given header bytes.
pub fn clap_file(root: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let f = root.join(format!("{name}.clap"));
    fs::write(&f, bytes)?;
    Ok(f)
}

/// A small but varied tree: good, broken and nested plugins.
pub fn sample_tree(base: &Path) -> io::Result<()> {
    let vst3 = base.join("vst3");
    let clap = base.join("clap");
    vst3_bundle(
        &vst3,
        "Wobble",
        Some(&moduleinfo_for("Wobble", "Acme Audio", "1.4.2")),
    )?;
    vst3_bundle(
        &vst3.join("Vendor Folder"),
        "Nested",
        Some(&moduleinfo_for("Nested Synth", "Other Co", "2.0.0")),
    )?;
    vst3_bundle(&vst3, "NoInfo", None)?;
    vst3_bundle_macos(&vst3, "MacOnly")?;
    fs::create_dir_all(vst3.join("Empty.vst3"))?;
    clap_file(&clap, "Wobble", &fake::elf_x86_64())?;
    clap_file(&clap, "Old32", &fake::elf(3))?;
    clap_file(&clap, "Garbage", b"definitely not a plugin")?;
    Ok(())
}
