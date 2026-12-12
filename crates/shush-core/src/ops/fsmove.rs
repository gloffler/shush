//! Atomic-where-possible moves.
//!
//! Same filesystem: a single `rename`. Across filesystems: copy into a temp
//! sibling of the destination, verify the copy hashes identically, rename the
//! temp into place, then remove the source. Symlinks are copied as links and
//! never followed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::OpError;
use crate::metadata::hash::hash_tree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Renamed,
    Copied,
}

fn io_err(context: String, path: &Path, e: io::Error) -> OpError {
    if e.kind() == io::ErrorKind::PermissionDenied {
        OpError::NeedsElevation {
            path: path.to_path_buf(),
        }
    } else {
        OpError::Io { context, source: e }
    }
}

/// Move `from` to `to`. Fails if `to` exists. `force_copy` skips the rename
/// attempt (used by tests to exercise the cross-filesystem path).
pub fn move_path(from: &Path, to: &Path, force_copy: bool) -> Result<Method, OpError> {
    if fs::symlink_metadata(from).is_err() {
        return Err(OpError::Missing(from.to_path_buf()));
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(OpError::DestinationExists(to.to_path_buf()));
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| io_err(format!("cannot create {}", parent.display()), parent, e))?;
    }
    if !force_copy {
        match fs::rename(from, to) {
            Ok(()) => return Ok(Method::Renamed),
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => {
                return Err(io_err(
                    format!("cannot move {} to {}", from.display(), to.display()),
                    from,
                    e,
                ));
            }
        }
    }
    copy_verify_remove(from, to)?;
    Ok(Method::Copied)
}

fn temp_sibling(to: &Path) -> PathBuf {
    let name = to
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    to.with_file_name(format!(".{name}.shush-tmp"))
}

fn copy_verify_remove(from: &Path, to: &Path) -> Result<(), OpError> {
    let tmp = temp_sibling(to);
    if fs::symlink_metadata(&tmp).is_ok() {
        return Err(OpError::DestinationExists(tmp));
    }
    let cleanup = |tmp: &Path| {
        let _ = remove_any(tmp);
    };
    if let Err(e) = copy_tree(from, &tmp) {
        cleanup(&tmp);
        return Err(io_err(format!("copy to {} failed", tmp.display()), to, e));
    }
    let same = match (hash_tree(from), hash_tree(&tmp)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same {
        cleanup(&tmp);
        return Err(OpError::VerifyFailed(from.to_path_buf()));
    }
    if let Err(e) = fs::rename(&tmp, to) {
        cleanup(&tmp);
        return Err(io_err(format!("cannot finalize {}", to.display()), to, e));
    }
    remove_any(from).map_err(|e| {
        io_err(
            format!(
                "copied to {} but could not remove the original",
                to.display()
            ),
            from,
            e,
        )
    })
}

/// Remove a file, symlink (not its target) or directory tree.
fn remove_any(p: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    if md.is_dir() {
        // std's remove_dir_all does not follow symlinks.
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(from)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        let target = fs::read_link(from)?;
        make_symlink(&target, to)
    } else if ft.is_dir() {
        fs::create_dir(to)?;
        let mut entries: Vec<_> = fs::read_dir(from)?
            .filter_map(|e| e.ok().map(|e| e.file_name()))
            .collect();
        entries.sort();
        for name in entries {
            copy_tree(&from.join(&name), &to.join(&name))?;
        }
        fs::set_permissions(to, md.permissions())
    } else if ft.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Err(io::Error::other(format!(
            "unsupported file type at {}",
            from.display()
        )))
    }
}

#[cfg(unix)]
fn make_symlink(target: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn make_symlink(target: &Path, at: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn rename_and_copy_paths_both_preserve_content() {
        for force_copy in [false, true] {
            let t = tempfile::tempdir().unwrap();
            let b = fixtures::vst3_bundle(t.path(), "A", Some("{}")).unwrap();
            let before = hash_tree(&b).unwrap();
            let dest = t.path().join("x/y/A.vst3");
            let m = move_path(&b, &dest, force_copy).unwrap();
            assert_eq!(
                m,
                if force_copy {
                    Method::Copied
                } else {
                    Method::Renamed
                }
            );
            assert!(!b.exists());
            assert_eq!(hash_tree(&dest).unwrap(), before);
            assert!(!temp_sibling(&dest).exists());
        }
    }

    #[test]
    fn refuses_existing_destination() {
        let t = tempfile::tempdir().unwrap();
        let a = fixtures::clap_file(t.path(), "A", b"a").unwrap();
        let b = fixtures::clap_file(t.path(), "B", b"b").unwrap();
        assert!(matches!(
            move_path(&a, &b, false),
            Err(OpError::DestinationExists(_))
        ));
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(matches!(
            move_path(&t.path().join("nope"), &t.path().join("z"), false),
            Err(OpError::Missing(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn copy_keeps_symlinks_as_links() {
        let t = tempfile::tempdir().unwrap();
        let outside = t.path().join("outside.bin");
        fs::write(&outside, b"secret").unwrap();
        let b = fixtures::vst3_bundle(t.path(), "L", None).unwrap();
        std::os::unix::fs::symlink(&outside, b.join("Contents/link")).unwrap();
        let dest = t.path().join("moved/L.vst3");
        move_path(&b, &dest, true).unwrap();
        let link = dest.join("Contents/link");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_link(&link).unwrap(), outside);
        assert!(outside.exists(), "link target must be untouched");
    }

    #[cfg(unix)]
    #[test]
    fn moving_a_symlinked_plugin_moves_the_link_only() {
        let t = tempfile::tempdir().unwrap();
        let real = fixtures::vst3_bundle(&t.path().join("real"), "R", None).unwrap();
        let link = t.path().join("R.vst3");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for force_copy in [false, true] {
            let dest = t.path().join(format!("d{force_copy}/R.vst3"));
            let from = if force_copy {
                t.path().join("dfalse/R.vst3")
            } else {
                link.clone()
            };
            move_path(&from, &dest, force_copy).unwrap();
            assert!(
                fs::symlink_metadata(&dest)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert!(real.join("Contents").is_dir(), "target must stay in place");
        }
    }
}
