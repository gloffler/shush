//! Safety guard: every path that is moved must live inside a scanned root or
//! the disabled dir (checked on the canonical parent, so symlinked parents
//! cannot escape), and system paths need an explicit opt-in.

use std::fs;
use std::path::{Component, Path, PathBuf};

use super::OpError;
use crate::config::{Config, scope_of};
use crate::model::Scope;

#[derive(Debug, Clone)]
pub struct Guard {
    allowed: Vec<PathBuf>,
    pub allow_system: bool,
}

/// Canonicalize the longest existing ancestor and re-append the rest.
fn canonical_ish(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if let Ok(c) = fs::canonicalize(existing) {
            let mut out = c;
            for r in rest.iter().rev() {
                out.push(r);
            }
            return Some(out);
        }
        rest.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

impl Guard {
    pub fn new(cfg: &Config, allow_system: bool) -> Guard {
        let mut allowed: Vec<PathBuf> = cfg
            .roots()
            .iter()
            .filter_map(|r| canonical_ish(&r.path))
            .collect();
        if let Some(d) = canonical_ish(&cfg.disabled_dir()) {
            allowed.push(d);
        }
        Guard {
            allowed,
            allow_system,
        }
    }

    /// Check that `path` may be moved from or to.
    pub fn check(&self, path: &Path) -> Result<(), OpError> {
        let outside = || OpError::OutsideRoots {
            path: path.to_path_buf(),
        };
        if path.components().any(|c| matches!(c, Component::ParentDir)) || !path.is_absolute() {
            return Err(outside());
        }
        let name = path.file_name().ok_or_else(outside)?;
        // Resolve the parent only: the entry itself may be a symlink, which is
        // moved as a link and never followed.
        let parent = canonical_ish(path.parent().ok_or_else(outside)?).ok_or_else(outside)?;
        let full = parent.join(name);
        let inside = self
            .allowed
            .iter()
            .any(|root| full.starts_with(root) && full != *root);
        if !inside {
            return Err(outside());
        }
        if !self.allow_system
            && (scope_of(path) == Scope::System || scope_of(&full) == Scope::System)
        {
            return Err(OpError::SystemPath {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn allows_inside_and_refuses_outside() {
        let t = tempfile::tempdir().unwrap();
        let cfg = fixtures::config(t.path());
        let g = Guard::new(&cfg, false);
        assert!(g.check(&t.path().join("vst3/A.vst3")).is_ok());
        assert!(g.check(&t.path().join("vst3/sub/deeper/A.vst3")).is_ok());
        assert!(g.check(&cfg.disabled_dir().join("vst3/id/A.vst3")).is_ok());
        assert!(g.check(&t.path().join("elsewhere/A.vst3")).is_err());
        assert!(g.check(&t.path().join("vst3")).is_err(), "the root itself");
        assert!(g.check(&t.path().join("vst3/../elsewhere")).is_err());
        assert!(g.check(Path::new("relative/A.vst3")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_parent_cannot_escape() {
        let t = tempfile::tempdir().unwrap();
        let cfg = fixtures::config(t.path());
        fs::create_dir_all(t.path().join("vst3")).unwrap();
        fs::create_dir_all(t.path().join("outside")).unwrap();
        std::os::unix::fs::symlink(t.path().join("outside"), t.path().join("vst3/escape")).unwrap();
        let g = Guard::new(&cfg, false);
        assert!(matches!(
            g.check(&t.path().join("vst3/escape/A.vst3")),
            Err(OpError::OutsideRoots { .. })
        ));
    }

    #[test]
    fn system_paths_need_opt_in() {
        let mut cfg = Config {
            default_roots: false,
            ..Config::default()
        };
        cfg.paths.vst3 = vec![PathBuf::from("/usr/lib/vst3")];
        let p = Path::new("/usr/lib/vst3/A.vst3");
        if fs::canonicalize("/usr/lib").is_err() {
            return; // e.g. Windows CI
        }
        assert!(matches!(
            Guard::new(&cfg, false).check(p),
            Err(OpError::SystemPath { .. })
        ));
        assert!(Guard::new(&cfg, true).check(p).is_ok());
    }
}
