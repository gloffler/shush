//! Manifest of disabled plugins: where each one came from.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::Format;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    pub id: String,
    pub format: Format,
    pub original_path: PathBuf,
    pub disabled_path: PathBuf,
    pub disabled_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub entries: BTreeMap<String, ManifestEntry>,
}

impl Manifest {
    /// Load the manifest. A missing file is an empty manifest; a corrupt one is
    /// an error, because silently dropping it would lose original paths.
    pub fn load(path: &Path) -> Result<Manifest> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("corrupt manifest {}", path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Manifest::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read manifest {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_vec_pretty(self)?;
        super::write_atomic(path, &json)
            .with_context(|| format!("cannot write manifest {}", path.display()))
    }

    pub fn get(&self, id: &str) -> Option<&ManifestEntry> {
        self.entries.get(id)
    }

    pub fn insert(&mut self, e: ManifestEntry) {
        self.entries.insert(e.id.clone(), e);
    }

    pub fn remove(&mut self, id: &str) -> Option<ManifestEntry> {
        self.entries.remove(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_missing() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("sub/manifest.json");
        assert_eq!(Manifest::load(&p).unwrap(), Manifest::default());
        let mut m = Manifest::default();
        m.insert(ManifestEntry {
            id: "abc".into(),
            format: Format::Vst3,
            original_path: "/o/A.vst3".into(),
            disabled_path: "/d/vst3/abc/A.vst3".into(),
            disabled_at: 1,
        });
        m.save(&p).unwrap();
        assert_eq!(Manifest::load(&p).unwrap(), m);
    }

    #[test]
    fn corrupt_is_error() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("manifest.json");
        fs::write(&p, b"{not json").unwrap();
        assert!(Manifest::load(&p).is_err());
    }
}
