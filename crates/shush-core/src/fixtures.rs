//! Builders for fake plugin trees, used by unit tests, integration tests and
//! manual demos. The "binaries" are just valid headers; nothing is executable.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::{Config, ExtraPaths};
use crate::metadata::{binary::fake, moduleinfo, plist};

/// Config that scans only `<base>/{vst3,clap,vst2,au}` and keeps all state under `base`.
pub fn config(base: &Path) -> Config {
    Config {
        default_roots: false,
        paths: ExtraPaths {
            vst3: vec![base.join("vst3")],
            clap: vec![base.join("clap")],
            vst2: vec![base.join("vst2")],
            au: vec![base.join("au")],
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

fn write(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, bytes)
}

/// Minimal Info.plist for a non-AU bundle.
pub fn bundle_plist(name: &str, version: &str, copyright: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>com.example.{name}</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>NSHumanReadableCopyright</key><string>{copyright}</string>
</dict></plist>"#
    )
}

/// macOS bundle `Name.<ext>` with Info.plist and a universal binary.
pub fn mac_bundle(root: &Path, name: &str, ext: &str, plist_text: &str) -> io::Result<PathBuf> {
    let b = root.join(format!("{name}.{ext}"));
    write(&b.join("Contents/Info.plist"), plist_text)?;
    write(
        &b.join("Contents/MacOS").join(name),
        fake::macho_universal(),
    )?;
    Ok(b)
}

/// AU bundle with one AudioComponent.
pub fn au_component(root: &Path, name: &str, vendor: &str, kind: &str) -> io::Result<PathBuf> {
    mac_bundle(
        root,
        name,
        "component",
        &plist::sample_au_plist(name, vendor, kind, 0x0001_0402),
    )
}

/// Linux VST2 `.so`; with `entry`, the VSTPluginMain symbol name is present.
pub fn vst2_so(root: &Path, name: &str, entry: bool) -> io::Result<PathBuf> {
    let f = root.join(format!("{name}.so"));
    let mut bytes = fake::elf_x86_64();
    if entry {
        bytes.extend_from_slice(b"\0VSTPluginMain\0");
    }
    write(&f, bytes)?;
    Ok(f)
}

/// AU, VST2 and macOS-bundle cases (complements `sample_tree`).
pub fn formats_tree(base: &Path) -> io::Result<()> {
    let au = base.join("au");
    au_component(&au, "Wobble", "Acme Audio", "aufx")?;
    let multi = plist::sample_au_plist("MultiSynth", "Other Co", "aumu", 0x0002_0000).replace(
        "</array>",
        "<dict><key>type</key><string>aumf</string><key>subtype</key><string>Mfx2</string>\
         <key>manufacturer</key><string>Othr</string><key>name</key><string>Other Co: MultiSynth FX</string></dict></array>",
    );
    mac_bundle(&au, "MultiSynth", "component", &multi)?;
    mac_bundle(
        &au,
        "Legacy",
        "component",
        &bundle_plist("Legacy", "1.0", "Copyright 2009 Old Labs"),
    )?;
    fs::create_dir_all(au.join("NoPlist.component/Contents/MacOS"))?;

    let vst2 = base.join("vst2");
    vst2_so(&vst2, "Wobble", true)?;
    vst2_so(&vst2, "libhelper", false)?;
    vst2_so(&vst2, "Bridged", true)?;
    write(&vst2.join("Bridged.dll"), fake::pe(0x8664))?;
    write(&vst2.join("Lone.dll"), fake::pe(0x014c))?;
    // Carla-style folder named *.vst without Contents/: descended into.
    vst2_so(&vst2.join("carla.vst"), "CarlaRack", true)?;
    mac_bundle(
        &vst2,
        "MacVst",
        "vst",
        &bundle_plist(
            "MacVst",
            "3.1",
            "© 2020 Mac Vendor Inc. All rights reserved.",
        ),
    )?;
    // A VST3 bundle in a VST2 root: neither listed nor descended into.
    vst3_bundle(&vst2, "Stray", None)?;

    mac_bundle(
        &base.join("vst3"),
        "PlistOnly",
        "vst3",
        &bundle_plist("PlistOnly", "5.0.1", "© 2022 Plist Audio"),
    )?;
    mac_bundle(
        &base.join("clap"),
        "MacClap",
        "clap",
        &bundle_plist("MacClap", "0.9", ""),
    )?;
    Ok(())
}
