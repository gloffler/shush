//! File operations: moving, journaling, undo. Every operation is planned first
//! and can be executed as a dry run.

pub mod actions;
pub mod fsmove;
pub mod guard;
pub mod journal;
pub mod manifest;
pub mod trash;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("{0} already exists; refusing to overwrite")]
    DestinationExists(PathBuf),
    #[error("{0} does not exist")]
    Missing(PathBuf),
    #[error("{path} is a system path; pass --allow-system (or press ! in the TUI) to touch it")]
    SystemPath { path: PathBuf },
    #[error(
        "{path} is outside the scanned plugin folders and the disabled dir; refusing to touch it"
    )]
    OutsideRoots { path: PathBuf },
    #[error(
        "permission denied on {path}: this needs elevated permissions. shush never runs sudo itself; rerun the command with sudo if you really mean it"
    )]
    NeedsElevation { path: PathBuf },
    #[error("copy of {0} did not verify; the original was left untouched")]
    VerifyFailed(PathBuf),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Write a file atomically: write a sibling temp file, fsync, rename over.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("path has no parent directory")?;
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .context("path has no file name")?
        .to_string_lossy();
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
