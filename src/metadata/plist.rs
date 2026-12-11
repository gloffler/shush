//! `Info.plist` parsing (XML or binary) for macOS bundles, including the
//! `AudioComponents` array of Audio Units. Read leniently: wrong types are
//! ignored. Size and nesting are capped before parsing.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use plist::{Dictionary, Value};

use super::moduleinfo::MAX_METADATA_BYTES;

/// Deeper nesting than this is rejected before parsing (stack safety).
const MAX_XML_DEPTH: usize = 64;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    pub name: Option<String>,
    pub identifier: Option<String>,
    pub version: Option<String>,
    pub executable: Option<String>,
    pub copyright: Option<String>,
    pub audio_components: Vec<AudioComponent>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AudioComponent {
    /// Four-char type code, e.g. `aufx`, `aumu`.
    pub kind: String,
    pub subtype: String,
    pub manufacturer: String,
    /// Usually "Manufacturer: Plugin Name".
    pub name: String,
    pub version: Option<String>,
}

impl AudioComponent {
    /// Split "Vendor: Name" into its parts.
    pub fn vendor_and_name(&self) -> (Option<String>, String) {
        match self.name.split_once(':') {
            Some((v, n)) if !v.trim().is_empty() && !n.trim().is_empty() => {
                (Some(v.trim().to_string()), n.trim().to_string())
            }
            _ => (None, self.name.trim().to_string()),
        }
    }

    pub fn category(&self) -> &'static str {
        match self.kind.as_str() {
            "aufx" => "Effect",
            "aumu" => "Instrument",
            "aumf" => "Music Effect",
            "aumi" => "MIDI Processor",
            "augn" => "Generator",
            "auol" => "Offline Effect",
            "aupn" => "Panner",
            "aumx" => "Mixer",
            "auou" => "Output",
            "aufc" => "Format Converter",
            _ => "Other",
        }
    }

    /// `type/subtype/manufacturer`, the AU's unique identity.
    pub fn uid(&self) -> String {
        format!("{}/{}/{}", self.kind, self.subtype, self.manufacturer)
    }
}

pub fn read(path: &Path) -> Result<BundleInfo, String> {
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_METADATA_BYTES {
        return Err(format!("too large ({size} bytes)"));
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<BundleInfo, String> {
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err("too large".into());
    }
    let too_deep = if bytes.starts_with(b"bplist") {
        !bplist_depth_ok(bytes, MAX_XML_DEPTH)
    } else {
        xml_depth(bytes) > MAX_XML_DEPTH
    };
    if too_deep {
        return Err("nesting too deep or malformed object table".into());
    }
    let value = Value::from_reader(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let dict = value
        .as_dictionary()
        .ok_or_else(|| "top level is not a dictionary".to_string())?;
    let s = |k: &str| str_of(dict, k);
    Ok(BundleInfo {
        name: s("CFBundleDisplayName").or_else(|| s("CFBundleName")),
        identifier: s("CFBundleIdentifier"),
        version: s("CFBundleShortVersionString").or_else(|| s("CFBundleVersion")),
        executable: s("CFBundleExecutable"),
        copyright: s("NSHumanReadableCopyright"),
        audio_components: dict
            .get("AudioComponents")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(component).collect())
            .unwrap_or_default(),
    })
}

fn str_of(d: &Dictionary, k: &str) -> Option<String> {
    d.get(k)
        .and_then(Value::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn component(v: &Value) -> Option<AudioComponent> {
    let d = v.as_dictionary()?;
    let version = d
        .get("version")
        .and_then(|v| {
            v.as_unsigned_integer()
                .or_else(|| v.as_signed_integer().map(|i| i as u64))
        })
        .map(au_version);
    Some(AudioComponent {
        kind: str_of(d, "type")?,
        subtype: str_of(d, "subtype").unwrap_or_default(),
        manufacturer: str_of(d, "manufacturer").unwrap_or_default(),
        name: str_of(d, "name").or_else(|| str_of(d, "description"))?,
        version,
    })
}

/// AU versions are packed as 0xMMMMmmbb.
pub fn au_version(v: u64) -> String {
    format!("{}.{}.{}", (v >> 16) & 0xffff, (v >> 8) & 0xff, v & 0xff)
}

fn uint_be(b: &[u8], off: usize, size: usize) -> Option<u64> {
    let s = b.get(off..off.checked_add(size)?)?;
    if size == 0 || size > 8 {
        return None;
    }
    Some(s.iter().fold(0u64, |acc, &x| (acc << 8) | u64::from(x)))
}

/// Check a binary plist's container nesting without recursion: walk the object
/// graph level by level from the top object. Cycles and malformed tables never
/// terminate early and are rejected at `max_depth`.
fn bplist_depth_ok(b: &[u8], max_depth: usize) -> bool {
    use std::collections::HashSet;
    let Some(trailer) = b.len().checked_sub(32).and_then(|o| b.get(o..)) else {
        return false;
    };
    let (off_size, ref_size) = (trailer[6] as usize, trailer[7] as usize);
    let (Some(num), Some(top), Some(table)) = (
        uint_be(trailer, 8, 8),
        uint_be(trailer, 16, 8),
        uint_be(trailer, 24, 8),
    ) else {
        return false;
    };
    if num > b.len() as u64 || top >= num {
        return false;
    }
    let offset = |i: u64| -> Option<usize> {
        let at = (table as usize).checked_add((i as usize).checked_mul(off_size)?)?;
        uint_be(b, at, off_size).map(|o| o as usize)
    };
    let children = |obj: u64| -> Option<Vec<u64>> {
        let off = offset(obj)?;
        let marker = *b.get(off)?;
        let (kind, mut count, mut pos) = (marker >> 4, u64::from(marker & 0x0f), off + 1);
        if !matches!(kind, 0xA | 0xC | 0xD) {
            return Some(Vec::new());
        }
        if count == 0x0f {
            let int_marker = *b.get(pos)?;
            if int_marker >> 4 != 0x1 || int_marker & 0x0f > 3 {
                return None;
            }
            let size = 1usize << (int_marker & 0x0f);
            count = uint_be(b, pos + 1, size)?;
            pos += 1 + size;
        }
        let refs = if kind == 0xD {
            count.checked_mul(2)?
        } else {
            count
        };
        if refs > num {
            return None;
        }
        (0..refs as usize)
            .map(|i| uint_be(b, pos.checked_add(i.checked_mul(ref_size)?)?, ref_size))
            .collect::<Option<Vec<u64>>>()
            .filter(|v| v.iter().all(|&r| r < num))
    };
    let mut level: HashSet<u64> = HashSet::from([top]);
    for _ in 0..=max_depth {
        let mut next = HashSet::new();
        for &obj in &level {
            match children(obj) {
                Some(c) => next.extend(c),
                None => return false,
            }
        }
        if next.is_empty() {
            return true;
        }
        level = next;
    }
    false
}

/// Rough nesting depth of `<dict>` / `<array>` elements in XML.
fn xml_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut max) = (0usize, 0usize);
    let mut i = 0;
    while let Some(off) = bytes[i..].iter().position(|&b| b == b'<') {
        i += off + 1;
        let rest = &bytes[i..];
        if rest.starts_with(b"dict>") || rest.starts_with(b"array>") {
            depth += 1;
            max = max.max(depth);
        } else if rest.starts_with(b"/dict>") || rest.starts_with(b"/array>") {
            depth = depth.saturating_sub(1);
        }
    }
    max
}

/// Best-effort vendor from a copyright line: "© 2023 Acme Audio GmbH. All rights reserved."
/// → "Acme Audio GmbH". Returns None when nothing plausible is left.
pub fn vendor_from_copyright(c: &str) -> Option<String> {
    let mut s = c.trim().to_string();
    for cut in ["all rights reserved", "alle rechte vorbehalten"] {
        if let Some(pos) = s.to_lowercase().find(cut) {
            s.truncate(pos);
        }
    }
    let is_noise = |w: &str| {
        let lw = w.to_lowercase();
        let lw = lw.trim_matches(|c: char| matches!(c, ',' | '.' | '|' | ';'));
        let rest = lw
            .trim_start_matches("copyright")
            .trim_start_matches('©')
            .trim_start_matches("(c)");
        lw.is_empty()
            || lw == "by"
            || rest
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c == '–')
    };
    let words: Vec<&str> = s.split_whitespace().filter(|w| !is_noise(w)).collect();
    let v = words
        .join(" ")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != ')')
        .to_string();
    (!v.is_empty() && v.len() <= 40).then_some(v)
}

/// Info.plist of an Audio Unit, used by tests and fixtures.
pub fn sample_au_plist(name: &str, vendor: &str, kind: &str, version: u32) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>com.example.{name}</string>
  <key>CFBundleShortVersionString</key><string>9.9.9</string>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>NSHumanReadableCopyright</key><string>© 2024 {vendor}. All rights reserved.</string>
  <key>AudioComponents</key>
  <array>
    <dict>
      <key>type</key><string>{kind}</string>
      <key>subtype</key><string>Wbl1</string>
      <key>manufacturer</key><string>Acme</string>
      <key>name</key><string>{vendor}: {name}</string>
      <key>version</key><integer>{version}</integer>
    </dict>
  </array>
</dict>
</plist>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_au_plist() {
        let info =
            parse(sample_au_plist("Wobble", "Acme Audio", "aufx", 0x0001_0402).as_bytes()).unwrap();
        assert_eq!(info.name.as_deref(), Some("Wobble"));
        assert_eq!(info.version.as_deref(), Some("9.9.9"));
        let c = &info.audio_components[0];
        assert_eq!(c.category(), "Effect");
        assert_eq!(c.version.as_deref(), Some("1.4.2"));
        assert_eq!(c.uid(), "aufx/Wbl1/Acme");
        assert_eq!(
            c.vendor_and_name(),
            (Some("Acme Audio".into()), "Wobble".into())
        );
    }

    #[test]
    fn parses_binary_plist() {
        let mut d = Dictionary::new();
        d.insert("CFBundleName".into(), Value::String("Bin".into()));
        let mut buf = Vec::new();
        Value::Dictionary(d).to_writer_binary(&mut buf).unwrap();
        assert_eq!(parse(&buf).unwrap().name.as_deref(), Some("Bin"));
    }

    #[test]
    fn lenient_and_safe_on_bad_input() {
        for bad in [
            &b""[..],
            b"not a plist",
            b"<plist><array></array></plist>",
            b"bplist00garbage",
            b"<?xml version=\"1.0\"?><plist><dict><key>a</key>",
        ] {
            assert!(parse(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
        // Wrong types are ignored.
        let p = br#"<plist><dict><key>CFBundleName</key><integer>5</integer>
            <key>AudioComponents</key><array><string>x</string><dict/></array></dict></plist>"#;
        assert_eq!(parse(p).unwrap(), BundleInfo::default());
    }

    #[test]
    fn deep_nesting_is_rejected_without_overflow() {
        let deep = format!(
            "<plist>{}{}</plist>",
            "<array>".repeat(10_000),
            "</array>".repeat(10_000)
        );
        assert!(parse(deep.as_bytes()).unwrap_err().contains("too deep"));
    }

    /// Binary plist of `n` arrays nested inside each other.
    fn deep_binary(n: u32) -> Vec<u8> {
        let mut b = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for i in 0..n {
            offsets.push(b.len() as u32);
            if i + 1 < n {
                b.push(0xA1);
                b.extend((i + 1).to_be_bytes());
            } else {
                b.push(0xA0);
            }
        }
        let table = b.len() as u64;
        for o in offsets {
            b.extend(o.to_be_bytes());
        }
        b.extend([0u8; 6]);
        b.extend([4u8, 4u8]);
        b.extend(u64::from(n).to_be_bytes());
        b.extend(0u64.to_be_bytes());
        b.extend(table.to_be_bytes());
        b
    }

    #[test]
    fn deep_binary_plist_does_not_overflow() {
        // Run on a small stack to be sure the depth guard, not luck, protects us.
        let r = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| parse(&deep_binary(100_000)))
            .unwrap()
            .join()
            .unwrap();
        assert!(r.is_err());
        assert!(
            parse(&deep_binary(3)).is_err(),
            "top level array is not a dict"
        );
    }

    #[test]
    fn truncations_never_panic() {
        let full = sample_au_plist("W", "V", "aumu", 1);
        for n in (0..full.len()).step_by(7) {
            let _ = parse(&full.as_bytes()[..n]);
        }
    }

    #[test]
    fn copyright_vendor() {
        let v = |s| vendor_from_copyright(s);
        assert_eq!(
            v("© 2024 Acme Audio GmbH. All rights reserved.").as_deref(),
            Some("Acme Audio GmbH")
        );
        assert_eq!(
            v("Copyright (c) 2019-2023 by Xfer Records").as_deref(),
            Some("Xfer Records")
        );
        assert_eq!(
            v("© Slate Digital | All Rights Reserved").as_deref(),
            Some("Slate Digital")
        );
        assert_eq!(v("Xfer Records ©2021").as_deref(), Some("Xfer Records"));
        assert_eq!(v("Copyright©2019 Foo").as_deref(), Some("Foo"));
        assert_eq!(v("Kilohearts (c)2020").as_deref(), Some("Kilohearts"));
        assert_eq!(v("2020"), None);
        assert_eq!(v(""), None);
    }
}
