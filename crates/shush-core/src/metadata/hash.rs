//! Tree walking, size/mtime stats and content hashing for plugin bundles.
//!
//! Symlinks are never followed: a link contributes its target string, not
//! the target's contents.

use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

/// Depth limit protecting against pathological trees.
const MAX_DEPTH: usize = 64;

/// Visit `root` and everything below it in sorted order, without following symlinks.
/// The callback receives the path relative to `root` (empty for the root itself).
pub fn walk(root: &Path, f: &mut dyn FnMut(&Path, &Path, &Metadata)) -> io::Result<()> {
    fn inner(
        root: &Path,
        path: &Path,
        depth: usize,
        f: &mut dyn FnMut(&Path, &Path, &Metadata),
    ) -> io::Result<()> {
        let md = fs::symlink_metadata(path)?;
        let rel = path.strip_prefix(root).unwrap_or(Path::new(""));
        f(path, rel, &md);
        if md.is_dir() && depth < MAX_DEPTH {
            let mut entries: Vec<PathBuf> = fs::read_dir(path)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            entries.sort();
            for e in entries {
                inner(root, &e, depth + 1, f)?;
            }
        }
        Ok(())
    }
    inner(root, root, 0, f)
}

/// Cheap stats used as the cache key.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeStats {
    pub size: u64,
    pub files: u64,
    /// Newest mtime in the tree, seconds since the epoch.
    pub mtime: u64,
}

pub fn mtime_secs(md: &Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn tree_stats(root: &Path) -> io::Result<TreeStats> {
    let mut s = TreeStats::default();
    walk(root, &mut |_, _, md| {
        s.files += 1;
        if md.is_file() {
            s.size += md.len();
        }
        s.mtime = s.mtime.max(mtime_secs(md));
    })?;
    Ok(s)
}

/// blake3 over the sorted (relative path, kind, contents | link target) of a tree.
/// Two copies of the same bundle in different places hash identically.
pub fn hash_tree(root: &Path) -> io::Result<String> {
    let mut h = blake3::Hasher::new();
    let mut err: Option<io::Error> = None;
    walk(root, &mut |path, rel, md| {
        if err.is_some() {
            return;
        }
        h.update(rel.as_os_str().as_encoded_bytes());
        h.update(b"\0");
        let ft = md.file_type();
        if ft.is_symlink() {
            h.update(b"L");
            match fs::read_link(path) {
                Ok(t) => {
                    h.update(t.as_os_str().as_encoded_bytes());
                }
                Err(e) => err = Some(e),
            }
        } else if ft.is_dir() {
            h.update(b"D");
        } else if ft.is_file() {
            h.update(b"F");
            h.update(&md.len().to_le_bytes());
            if let Err(e) = hash_file(&mut h, path) {
                err = Some(e);
            }
        } else {
            h.update(b"O");
        }
        h.update(b"\0");
    })?;
    match err {
        Some(e) => Err(e),
        None => Ok(h.finalize().to_hex().to_string()),
    }
}

fn hash_file(h: &mut blake3::Hasher, path: &Path) -> io::Result<()> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        h.update(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bundle(dir: &Path) {
        fs::create_dir_all(dir.join("Contents/x86_64-linux")).unwrap();
        fs::write(dir.join("Contents/x86_64-linux/A.so"), b"binary").unwrap();
        fs::write(dir.join("Contents/info.txt"), b"hello").unwrap();
    }

    #[test]
    fn identical_trees_hash_equal_regardless_of_location() {
        let t = tempfile::tempdir().unwrap();
        make_bundle(&t.path().join("a/A.vst3"));
        make_bundle(&t.path().join("b/elsewhere.vst3"));
        assert_eq!(
            hash_tree(&t.path().join("a/A.vst3")).unwrap(),
            hash_tree(&t.path().join("b/elsewhere.vst3")).unwrap()
        );
        fs::write(
            t.path().join("b/elsewhere.vst3/Contents/info.txt"),
            b"HELLO",
        )
        .unwrap();
        assert_ne!(
            hash_tree(&t.path().join("a/A.vst3")).unwrap(),
            hash_tree(&t.path().join("b/elsewhere.vst3")).unwrap()
        );
    }

    #[test]
    fn stats_count_files_and_bytes() {
        let t = tempfile::tempdir().unwrap();
        make_bundle(t.path());
        let s = tree_stats(t.path()).unwrap();
        assert_eq!(s.size, 11);
        assert_eq!(s.files, 5); // root, Contents, x86_64-linux, A.so, info.txt
        assert!(s.mtime > 0);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("big"), vec![0u8; 1000]).unwrap();
        let b = t.path().join("b");
        fs::create_dir(&b).unwrap();
        std::os::unix::fs::symlink(&outside, b.join("link")).unwrap();
        let s = tree_stats(&b).unwrap();
        assert_eq!(s.size, 0);
        assert_eq!(s.files, 2);
        hash_tree(&b).unwrap();
    }
}
