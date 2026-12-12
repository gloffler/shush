//! Architecture detection from binary headers (ELF, Mach-O incl. fat, PE).
//!
//! Only the first few KiB of a file are read and every access is bounds
//! checked, so malformed input yields `None` and never panics.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::model::{Arch, Platform};

/// Bytes read from the start of a file for sniffing.
pub const HEADER_LEN: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinInfo {
    pub platform: Platform,
    pub archs: Vec<Arch>,
}

fn u16_at(b: &[u8], off: usize, le: bool) -> Option<u16> {
    let s: [u8; 2] = b.get(off..off.checked_add(2)?)?.try_into().ok()?;
    Some(if le {
        u16::from_le_bytes(s)
    } else {
        u16::from_be_bytes(s)
    })
}

fn u32_at(b: &[u8], off: usize, le: bool) -> Option<u32> {
    let s: [u8; 4] = b.get(off..off.checked_add(4)?)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(s)
    } else {
        u32::from_be_bytes(s)
    })
}

/// Identify the platform and architecture(s) of a binary from its header bytes.
pub fn sniff(b: &[u8]) -> Option<BinInfo> {
    match b.get(..4)? {
        [0x7f, b'E', b'L', b'F'] => elf(b),
        [0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe] => macho_thin(b, true),
        [0xfe, 0xed, 0xfa, 0xcf] | [0xfe, 0xed, 0xfa, 0xce] => macho_thin(b, false),
        [0xca, 0xfe, 0xba, 0xbe] => macho_fat(b, 20),
        [0xca, 0xfe, 0xba, 0xbf] => macho_fat(b, 32),
        [b'M', b'Z', ..] => pe(b),
        _ => None,
    }
}

pub fn sniff_file(path: &Path) -> io::Result<Option<BinInfo>> {
    let mut buf = Vec::with_capacity(HEADER_LEN);
    File::open(path)?
        .take(HEADER_LEN as u64)
        .read_to_end(&mut buf)?;
    Ok(sniff(&buf))
}

/// Does the file contain any of `needles` within its first `limit` bytes?
/// Streams in chunks with overlap, so memory stays small for large binaries.
pub fn file_contains(path: &Path, needles: &[&[u8]], limit: u64) -> io::Result<bool> {
    let longest = needles.iter().map(|n| n.len()).max().unwrap_or(0);
    if longest == 0 {
        return Ok(false);
    }
    let mut f = File::open(path)?.take(limit);
    let mut buf = vec![0u8; 256 * 1024];
    let mut carry = 0usize;
    loop {
        let n = f.read(&mut buf[carry..])?;
        if n == 0 {
            return Ok(false);
        }
        let window = &buf[..carry + n];
        if needles
            .iter()
            .any(|nd| window.windows(nd.len()).any(|w| w == *nd))
        {
            return Ok(true);
        }
        carry = (longest - 1).min(window.len());
        let start = window.len() - carry;
        buf.copy_within(start..start + carry, 0);
    }
}

fn elf(b: &[u8]) -> Option<BinInfo> {
    let le = match *b.get(5)? {
        1 => true,
        2 => false,
        _ => return None,
    };
    let arch = match u16_at(b, 18, le)? {
        3 => Arch::X86,
        62 => Arch::X86_64,
        40 => Arch::Arm,
        183 => Arch::Arm64,
        _ => Arch::Other,
    };
    Some(BinInfo {
        platform: Platform::Linux,
        archs: vec![arch],
    })
}

fn macho_cpu(cpu: u32) -> Arch {
    match cpu {
        7 => Arch::X86,
        0x0100_0007 => Arch::X86_64,
        12 => Arch::Arm,
        0x0100_000c => Arch::Arm64,
        _ => Arch::Other,
    }
}

fn macho_thin(b: &[u8], le: bool) -> Option<BinInfo> {
    Some(BinInfo {
        platform: Platform::Macos,
        archs: vec![macho_cpu(u32_at(b, 4, le)?)],
    })
}

fn macho_fat(b: &[u8], entry_len: usize) -> Option<BinInfo> {
    let n = u32_at(b, 4, false)? as usize;
    // Java class files share the 0xCAFEBABE magic; their "count" is a large version number.
    if n == 0 || n > 32 {
        return None;
    }
    let mut archs = Vec::new();
    for i in 0..n {
        let off = 8 + i * entry_len;
        let arch = macho_cpu(u32_at(b, off, false)?);
        if !archs.contains(&arch) {
            archs.push(arch);
        }
    }
    Some(BinInfo {
        platform: Platform::Macos,
        archs,
    })
}

fn pe(b: &[u8]) -> Option<BinInfo> {
    let off = u32_at(b, 0x3c, true)? as usize;
    if b.get(off..off.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let arch = match u16_at(b, off + 4, true)? {
        0x014c => Arch::X86,
        0x8664 => Arch::X86_64,
        0xaa64 => Arch::Arm64,
        0x01c0 | 0x01c4 => Arch::Arm,
        _ => Arch::Other,
    };
    Some(BinInfo {
        platform: Platform::Windows,
        archs: vec![arch],
    })
}

/// Minimal fake headers, used by tests and fixtures.
pub mod fake {
    /// 64-bit little-endian ELF header for the given e_machine.
    pub fn elf(machine: u16) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        b[4] = 2;
        b[5] = 1;
        b[18..20].copy_from_slice(&machine.to_le_bytes());
        b
    }

    pub fn elf_x86_64() -> Vec<u8> {
        elf(62)
    }

    pub fn macho(cpu: u32) -> Vec<u8> {
        let mut b = vec![0u8; 32];
        b[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
        b[4..8].copy_from_slice(&cpu.to_le_bytes());
        b
    }

    pub fn macho_universal() -> Vec<u8> {
        let mut b = vec![0u8; 8 + 2 * 20];
        b[..4].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbe]);
        b[4..8].copy_from_slice(&2u32.to_be_bytes());
        b[8..12].copy_from_slice(&0x0100_0007u32.to_be_bytes());
        b[28..32].copy_from_slice(&0x0100_000cu32.to_be_bytes());
        b
    }

    pub fn pe(machine: u16) -> Vec<u8> {
        let mut b = vec![0u8; 0x100];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_elf() {
        let i = sniff(&fake::elf(62)).unwrap();
        assert_eq!(i.platform, Platform::Linux);
        assert_eq!(i.archs, vec![Arch::X86_64]);
        assert_eq!(sniff(&fake::elf(183)).unwrap().archs, vec![Arch::Arm64]);
        assert_eq!(sniff(&fake::elf(3)).unwrap().archs, vec![Arch::X86]);
    }

    #[test]
    fn detects_macho() {
        let i = sniff(&fake::macho(0x0100_000c)).unwrap();
        assert_eq!(i.platform, Platform::Macos);
        assert_eq!(i.archs, vec![Arch::Arm64]);
        let u = sniff(&fake::macho_universal()).unwrap();
        assert_eq!(u.archs, vec![Arch::X86_64, Arch::Arm64]);
    }

    #[test]
    fn detects_pe() {
        let i = sniff(&fake::pe(0x8664)).unwrap();
        assert_eq!(i.platform, Platform::Windows);
        assert_eq!(i.archs, vec![Arch::X86_64]);
        assert_eq!(sniff(&fake::pe(0x014c)).unwrap().archs, vec![Arch::X86]);
    }

    #[test]
    fn rejects_garbage_without_panicking() {
        assert!(sniff(b"").is_none());
        assert!(sniff(b"\x7fEL").is_none());
        assert!(sniff(b"\x7fELF").is_none());
        assert!(sniff(b"MZ").is_none());
        assert!(sniff(b"hello world, not a binary").is_none());
        // Java class file: CAFEBABE with a huge "arch count".
        assert!(sniff(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 0x34]).is_none());
        // Fat header claiming more entries than present.
        assert!(sniff(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 4, 1, 0, 0, 7]).is_none());
        // PE offset pointing past the end / near usize::MAX.
        let mut b = fake::pe(0x8664);
        b[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(sniff(&b).is_none());
    }

    #[test]
    fn file_contains_finds_needles_across_chunk_boundaries() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("bin");
        // Place the needle straddling the 256 KiB chunk boundary.
        let mut data = vec![0u8; 256 * 1024 - 5];
        data.extend_from_slice(b"VSTPluginMain");
        data.extend(vec![0u8; 100]);
        std::fs::write(&f, &data).unwrap();
        assert!(file_contains(&f, &[b"VSTPluginMain"], u64::MAX).unwrap());
        assert!(!file_contains(&f, &[b"nothere"], u64::MAX).unwrap());
        assert!(!file_contains(&f, &[b"VSTPluginMain"], 1000).unwrap());
    }

    #[test]
    fn every_truncation_is_safe() {
        for full in [
            fake::elf(62),
            fake::macho(7),
            fake::macho_universal(),
            fake::pe(0x8664),
        ] {
            for n in 0..full.len() {
                let _ = sniff(&full[..n]);
            }
        }
    }
}
