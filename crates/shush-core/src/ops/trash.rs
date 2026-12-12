//! Moving plugins to the trash, and restoring them for undo.
//!
//! - `SystemTrash`: freedesktop trash on Linux (restorable), Finder on macOS
//!   (restorable by hand with Finder's "Put Back"; shush cannot do it itself),
//!   the Recycle Bin on Windows (restorable).
//! - `DirTrash`: a plain directory, selected with `$SHUSH_TRASH_DIR`. Used by
//!   tests so they never touch the real trash.
//!
//! Nothing here ever deletes data permanently.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::fsmove::move_path;

pub trait TrashBackend: Send + Sync {
    /// Move `path` (a file, folder or symlink; never followed) to the trash.
    fn trash(&self, path: &Path) -> Result<()>;
    /// Move several paths to the trash. Backends that can should do this in one
    /// request (on macOS, one Finder call means one password prompt).
    fn trash_all(&self, paths: &[&Path]) -> Result<()> {
        paths.iter().try_for_each(|p| self.trash(p))
    }
    /// Restore the most recently trashed item whose original path is `original`.
    fn restore(&self, original: &Path) -> Result<()>;
    /// Why restoring is impossible on this platform, if it is.
    fn restore_unsupported(&self) -> Option<&'static str>;
    fn describe(&self) -> String;
}

/// The trash backend to use: `$SHUSH_TRASH_DIR` if set, else the system trash.
pub fn default_backend() -> Box<dyn TrashBackend> {
    // Unit tests must never reach the real trash.
    if cfg!(test) {
        let dir = std::env::temp_dir().join(format!("shush-test-trash-{}", std::process::id()));
        return Box::new(DirTrash::new(dir));
    }
    match std::env::var_os("SHUSH_TRASH_DIR") {
        Some(d) => Box::new(DirTrash::new(PathBuf::from(d))),
        None => Box::new(SystemTrash),
    }
}

pub struct SystemTrash;

impl TrashBackend for SystemTrash {
    fn trash(&self, path: &Path) -> Result<()> {
        // `trash` canonicalizes only the parent, so a symlink is trashed as a link.
        trash::delete(path).with_context(|| format!("cannot move {} to the trash", path.display()))
    }

    fn trash_all(&self, paths: &[&Path]) -> Result<()> {
        match paths {
            [] => Ok(()),
            [one] => self.trash(one),
            _ => trash::delete_all(paths)
                .with_context(|| format!("cannot move {} items to the trash", paths.len())),
        }
    }

    #[cfg(any(
        windows,
        all(
            unix,
            not(target_os = "macos"),
            not(target_os = "ios"),
            not(target_os = "android")
        )
    ))]
    fn restore(&self, original: &Path) -> Result<()> {
        use trash::os_limited;
        if fs::symlink_metadata(original).is_ok() {
            bail!(
                "{} already exists; not restoring over it",
                original.display()
            );
        }
        let items = os_limited::list().context("cannot list the trash")?;
        let item = items
            .into_iter()
            .filter(|i| i.original_path() == original)
            .max_by_key(|i| i.time_deleted)
            .with_context(|| format!("{} is no longer in the trash", original.display()))?;
        os_limited::restore_all([item])
            .with_context(|| format!("cannot restore {} from the trash", original.display()))
    }

    #[cfg(target_os = "macos")]
    fn restore(&self, original: &Path) -> Result<()> {
        bail!(
            "macOS does not let shush restore {} from the Trash; use Finder's \"Put Back\"",
            original.display()
        )
    }

    fn restore_unsupported(&self) -> Option<&'static str> {
        if cfg!(target_os = "macos") {
            Some("macOS: shush cannot restore from the Trash; use Finder's \"Put Back\" instead")
        } else {
            None
        }
    }

    fn describe(&self) -> String {
        if cfg!(target_os = "macos") {
            "the macOS Trash".into()
        } else if cfg!(windows) {
            "the Recycle Bin".into()
        } else {
            "the desktop trash (~/.local/share/Trash)".into()
        }
    }
}

/// A trash in a plain directory: `files/<n>-<name>` plus `info/<n>.json`.
pub struct DirTrash {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct DirTrashInfo {
    original: PathBuf,
    stored: PathBuf,
    seq: u64,
}

impl DirTrash {
    pub fn new(dir: PathBuf) -> DirTrash {
        DirTrash { dir }
    }

    fn infos(&self) -> Vec<(PathBuf, DirTrashInfo)> {
        let Ok(rd) = fs::read_dir(self.dir.join("info")) else {
            return Vec::new();
        };
        rd.filter_map(|e| e.ok().map(|e| e.path()))
            .filter_map(|p| {
                let info = serde_json::from_slice(&fs::read(&p).ok()?).ok()?;
                Some((p, info))
            })
            .collect()
    }
}

impl TrashBackend for DirTrash {
    fn trash(&self, path: &Path) -> Result<()> {
        let seq = self.infos().iter().map(|(_, i)| i.seq).max().unwrap_or(0) + 1;
        let name = path.file_name().context("path has no file name")?;
        let stored = self
            .dir
            .join("files")
            .join(format!("{seq}-{}", name.to_string_lossy()));
        move_path(path, &stored, false)?;
        let info = DirTrashInfo {
            original: path.to_path_buf(),
            stored,
            seq,
        };
        super::write_atomic(
            &self.dir.join("info").join(format!("{seq}.json")),
            &serde_json::to_vec(&info)?,
        )
    }

    fn restore(&self, original: &Path) -> Result<()> {
        let (info_path, info) = self
            .infos()
            .into_iter()
            .filter(|(_, i)| i.original == original)
            .max_by_key(|(_, i)| i.seq)
            .with_context(|| format!("{} is no longer in the trash", original.display()))?;
        move_path(&info.stored, original, false)?;
        fs::remove_file(info_path)?;
        Ok(())
    }

    fn restore_unsupported(&self) -> Option<&'static str> {
        None
    }

    fn describe(&self) -> String {
        format!("the trash directory {}", self.dir.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn dir_trash_roundtrip_restores_newest() {
        let t = tempfile::tempdir().unwrap();
        let tr = DirTrash::new(t.path().join("trash"));
        let f = fixtures::clap_file(&t.path().join("p"), "A", b"one").unwrap();
        tr.trash(&f).unwrap();
        assert!(!f.exists());
        fixtures::clap_file(&t.path().join("p"), "A", b"two").unwrap();
        tr.trash(&f).unwrap();
        tr.restore(&f).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"two");
        // Refuses to restore over an existing file.
        assert!(tr.restore(&f).is_err());
        fs::remove_file(&f).unwrap();
        tr.restore(&f).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"one");
        assert!(tr.restore(&f).is_err(), "trash is now empty");
    }
}
