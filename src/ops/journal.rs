//! Append-only JSON-lines journal of every file operation.
//!
//! Lines are never rewritten. Undoing an operation appends a new entry whose
//! `undoes` field holds the seq of the entry it reverses.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::manifest::ManifestEntry;
use crate::model::Format;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Disable,
    Enable,
    /// Move to the trash.
    Remove,
    /// Bring back from the trash (only as an undo of `Remove`).
    Restore,
}

impl Action {
    pub fn inverse(self) -> Action {
        match self {
            Action::Disable => Action::Enable,
            Action::Enable => Action::Disable,
            Action::Remove => Action::Restore,
            Action::Restore => Action::Remove,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Disable => "disable",
            Action::Enable => "enable",
            Action::Remove => "remove",
            Action::Restore => "restore",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Op {
    Move {
        action: Action,
        id: String,
        name: String,
        format: Format,
        from: PathBuf,
        to: PathBuf,
    },
    /// Moved to (`Remove`) or restored from (`Restore`) the trash.
    Trash {
        action: Action,
        id: String,
        name: String,
        format: Format,
        path: PathBuf,
        /// Manifest entry of a disabled plugin, re-created on restore.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        manifest: Option<ManifestEntry>,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seq: u64,
    pub ts: u64,
    pub batch: u64,
    /// Seq of the entry this one reverses, for undo entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<u64>,
    pub op: Op,
}

#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

impl Journal {
    pub fn new(path: impl Into<PathBuf>) -> Journal {
        Journal { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// All readable entries. Malformed lines (e.g. a torn final write) are skipped.
    pub fn read(&self) -> Result<Vec<Entry>> {
        let f = match fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(e).with_context(|| format!("cannot read {}", self.path.display()));
            }
        };
        let mut out = Vec::new();
        for line in BufReader::new(f).lines() {
            let line = line?;
            if let Ok(e) = serde_json::from_str::<Entry>(&line) {
                out.push(e);
            }
        }
        Ok(out)
    }

    pub fn append(&self, entry: &Entry) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // If a previous write was torn (no trailing newline), start a fresh line
        // so the torn fragment cannot corrupt this entry.
        let mut line = if ends_without_newline(&self.path) {
            vec![b'\n']
        } else {
            Vec::new()
        };
        line.extend(serde_json::to_vec(entry)?);
        line.push(b'\n');
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .with_context(|| format!("cannot open journal {}", self.path.display()))?;
        f.write_all(&line)?;
        f.sync_data()?;
        Ok(())
    }

    /// Next free (seq, batch) numbers.
    pub fn next_ids(&self) -> Result<(u64, u64)> {
        let entries = self.read()?;
        let seq = entries.iter().map(|e| e.seq).max().map_or(1, |s| s + 1);
        let batch = entries.iter().map(|e| e.batch).max().map_or(1, |b| b + 1);
        Ok((seq, batch))
    }

    /// The not-yet-undone entries of the most recent batch that still has any,
    /// in reverse order (the order they must be undone in).
    pub fn pending_undo(&self) -> Result<Vec<Entry>> {
        self.pending_undo_where(|_| true)
    }

    /// Like `pending_undo`, ignoring entries for which `undoable` is false
    /// (e.g. trash removals on a platform where shush cannot restore).
    pub fn pending_undo_where(&self, undoable: impl Fn(&Entry) -> bool) -> Result<Vec<Entry>> {
        let entries = self.read()?;
        let undone: HashSet<u64> = entries.iter().filter_map(|e| e.undoes).collect();
        let open: Vec<&Entry> = entries
            .iter()
            .filter(|e| e.undoes.is_none() && !undone.contains(&e.seq) && undoable(e))
            .collect();
        let Some(last_batch) = open.iter().map(|e| e.batch).max() else {
            return Ok(Vec::new());
        };
        let mut batch: Vec<Entry> = open
            .into_iter()
            .filter(|e| e.batch == last_batch)
            .cloned()
            .collect();
        batch.sort_by_key(|e| std::cmp::Reverse(e.seq));
        Ok(batch)
    }
}

fn ends_without_newline(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut last = [0u8; 1];
    f.seek(SeekFrom::End(-1)).is_ok() && f.read_exact(&mut last).is_ok() && last[0] != b'\n'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(seq: u64, batch: u64, undoes: Option<u64>) -> Entry {
        Entry {
            seq,
            ts: 0,
            batch,
            undoes,
            op: Op::Move {
                action: Action::Disable,
                id: format!("id{seq}"),
                name: "n".into(),
                format: Format::Vst3,
                from: "/a".into(),
                to: "/b".into(),
            },
        }
    }

    #[test]
    fn pending_undo_walks_back_through_batches() {
        let t = tempfile::tempdir().unwrap();
        let j = Journal::new(t.path().join("j.jsonl"));
        assert!(j.pending_undo().unwrap().is_empty());
        for e in [mv(1, 1, None), mv(2, 2, None), mv(3, 2, None)] {
            j.append(&e).unwrap();
        }
        let p = j.pending_undo().unwrap();
        assert_eq!(p.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 2]);

        // Partially undone batch: only the remaining entry is pending.
        j.append(&mv(4, 3, Some(3))).unwrap();
        assert_eq!(j.pending_undo().unwrap()[0].seq, 2);
        j.append(&mv(5, 3, Some(2))).unwrap();
        assert_eq!(j.pending_undo().unwrap()[0].seq, 1);
        assert_eq!(j.next_ids().unwrap(), (6, 4));
    }

    #[test]
    fn torn_lines_are_skipped() {
        let t = tempfile::tempdir().unwrap();
        let j = Journal::new(t.path().join("j.jsonl"));
        j.append(&mv(1, 1, None)).unwrap();
        let mut f = OpenOptions::new().append(true).open(j.path()).unwrap();
        f.write_all(b"{\"seq\": 2, \"ts").unwrap();
        assert_eq!(j.read().unwrap().len(), 1);
        j.append(&mv(3, 2, None)).unwrap();
        let seqs: Vec<u64> = j.read().unwrap().iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![1, 3]);
    }
}
