//! Scan cache (`<cache_dir>/index.json`), invalidated per path by tree stats.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::metadata::hash::TreeStats;
use crate::model::Plugin;

/// Bump when parsing changes so stale metadata is re-extracted.
pub const CACHE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CacheEntry {
    pub stats: TreeStats,
    pub plugin: Plugin,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Cache {
    pub version: u32,
    pub entries: Vec<CacheEntry>,
    #[serde(skip)]
    index: HashMap<PathBuf, usize>,
}

impl Cache {
    pub fn new(entries: Vec<CacheEntry>) -> Cache {
        let mut c = Cache {
            version: CACHE_VERSION,
            entries,
            index: HashMap::new(),
        };
        c.reindex();
        c
    }

    fn reindex(&mut self) {
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.plugin.path.clone(), i))
            .collect();
    }

    /// Load the cache; any problem (missing, corrupt, old version) yields an empty cache.
    pub fn load(path: &Path) -> Cache {
        let Ok(bytes) = fs::read(path) else {
            return Cache::new(Vec::new());
        };
        match serde_json::from_slice::<Cache>(&bytes) {
            Ok(c) if c.version == CACHE_VERSION => Cache::new(c.entries),
            _ => Cache::new(Vec::new()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::ops::write_atomic(path, &serde_json::to_vec(self)?)
    }

    /// Cached plugin for `path`, if its tree stats are unchanged.
    pub fn lookup(&self, path: &Path, stats: &TreeStats) -> Option<&Plugin> {
        let e = &self.entries[*self.index.get(path)?];
        (e.stats == *stats).then_some(&e.plugin)
    }

    pub fn plugins(&self) -> Vec<Plugin> {
        self.entries.iter().map(|e| e.plugin.clone()).collect()
    }
}
