//! Disable / enable / undo, as plan-then-execute.
//!
//! `plan_*` never touches the filesystem; it returns the exact steps (and the
//! items it will skip, with reasons). The TUI confirmation screen and
//! `--dry-run` both show these steps verbatim. `execute` performs them,
//! updating the manifest and journal after each successful move.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::fsmove::move_path;
use super::guard::Guard;
use super::journal::{Action, Entry, Journal, Op};
use super::manifest::{Manifest, ManifestEntry};
use super::now_secs;
use crate::config::Config;
use crate::model::{Format, Plugin, Status};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub dry_run: bool,
    pub allow_system: bool,
    /// Always copy+verify+remove instead of rename (tests the cross-filesystem path).
    pub force_copy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub action: Action,
    pub id: String,
    pub name: String,
    pub format: Format,
    pub from: PathBuf,
    pub to: PathBuf,
    /// Journal seq this step reverses (undo steps only).
    pub undoes: Option<u64>,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verb = match (self.action, self.undoes.is_some()) {
            (Action::Disable, false) => "disable",
            (Action::Enable, false) => "enable",
            (Action::Disable, true) => "undo: re-disable",
            (Action::Enable, true) => "undo: restore",
        };
        write!(
            f,
            "{verb} {} ({}) [{}]\n    move {}\n      →  {}",
            self.name,
            self.format,
            self.id,
            self.from.display(),
            self.to.display()
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// (plugin name, reason) for items that will not be touched.
    pub skipped: Vec<(String, String)>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for s in &self.steps {
            writeln!(f, "{s}")?;
        }
        for (name, why) in &self.skipped {
            writeln!(f, "skip {name}: {why}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub done: Vec<Step>,
    pub failed: Option<(Step, String)>,
    pub dry_run: bool,
}

pub struct Engine {
    disabled_dir: PathBuf,
    manifest_path: PathBuf,
    journal: Journal,
    guard: Guard,
    pub opts: Options,
}

impl Engine {
    pub fn new(cfg: &Config, opts: Options) -> Engine {
        Engine {
            disabled_dir: cfg.disabled_dir(),
            manifest_path: cfg.manifest_path(),
            journal: Journal::new(cfg.journal_path()),
            guard: Guard::new(cfg, opts.allow_system),
            opts,
        }
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    pub fn set_allow_system(&mut self, yes: bool) {
        self.opts.allow_system = yes;
        self.guard.allow_system = yes;
    }

    /// Destination of a plugin when disabled.
    pub fn disabled_path(&self, p: &Plugin) -> PathBuf {
        let name = p.path.file_name().unwrap_or(p.path.as_os_str());
        self.disabled_dir
            .join(p.format.as_str())
            .join(&p.id)
            .join(name)
    }

    pub fn plan(&self, action: Action, plugins: &[&Plugin]) -> Plan {
        let mut plan = Plan::default();
        for p in plugins {
            match self.plan_one(action, p) {
                Ok(step) => plan.steps.push(step),
                Err(why) => plan
                    .skipped
                    .push((format!("{} ({})", p.name, p.format), why)),
            }
        }
        plan
    }

    fn plan_one(&self, action: Action, p: &Plugin) -> Result<Step, String> {
        let to = match action {
            Action::Disable => {
                if p.status == Status::Disabled {
                    return Err("already disabled".into());
                }
                self.disabled_path(p)
            }
            Action::Enable => {
                if p.status != Status::Disabled {
                    return Err("not disabled".into());
                }
                if p.original_path == p.path {
                    return Err("original location unknown (not in manifest)".into());
                }
                p.original_path.clone()
            }
        };
        self.check_move(&p.path, &to)?;
        Ok(Step {
            action,
            id: p.id.clone(),
            name: p.name.clone(),
            format: p.format,
            from: p.path.clone(),
            to,
            undoes: None,
        })
    }

    fn check_move(&self, from: &Path, to: &Path) -> Result<(), String> {
        if fs::symlink_metadata(from).is_err() {
            return Err(format!("{} no longer exists", from.display()));
        }
        if fs::symlink_metadata(to).is_ok() {
            return Err(format!("{} already exists", to.display()));
        }
        self.guard.check(from).map_err(|e| e.to_string())?;
        self.guard.check(to).map_err(|e| e.to_string())
    }

    /// Plan reversing the most recent not-yet-undone batch.
    pub fn plan_undo(&self) -> Result<Plan> {
        let mut plan = Plan::default();
        for e in self.journal.pending_undo()? {
            let Op::Move {
                action,
                id,
                name,
                format,
                from,
                to,
            } = e.op;
            let step = Step {
                action: action.inverse(),
                id,
                name,
                format,
                from: to,
                to: from,
                undoes: Some(e.seq),
            };
            match self.check_move(&step.from, &step.to) {
                Ok(()) => plan.steps.push(step),
                Err(why) => plan
                    .skipped
                    .push((format!("{} ({})", step.name, step.format), why)),
            }
        }
        Ok(plan)
    }

    /// Execute a plan. Stops at the first failure; completed steps stay
    /// journaled, so they can be undone.
    pub fn execute(&self, plan: &Plan) -> Result<Report> {
        let mut report = Report {
            dry_run: self.opts.dry_run,
            ..Report::default()
        };
        if self.opts.dry_run || plan.steps.is_empty() {
            return Ok(report);
        }
        let mut manifest = Manifest::load(&self.manifest_path)?;
        let (mut seq, batch) = self.journal.next_ids()?;
        for step in &plan.steps {
            if let Err(e) = self.run_step(step, &mut manifest, seq, batch) {
                report.failed = Some((step.clone(), format!("{e:#}")));
                break;
            }
            seq += 1;
            report.done.push(step.clone());
        }
        Ok(report)
    }

    fn run_step(&self, step: &Step, manifest: &mut Manifest, seq: u64, batch: u64) -> Result<()> {
        self.guard.check(&step.from)?;
        self.guard.check(&step.to)?;
        move_path(&step.from, &step.to, self.opts.force_copy)?;
        match step.action {
            Action::Disable => manifest.insert(ManifestEntry {
                id: step.id.clone(),
                format: step.format,
                original_path: step.from.clone(),
                disabled_path: step.to.clone(),
                disabled_at: now_secs(),
            }),
            Action::Enable => {
                manifest.remove(&step.id);
                // Drop the now-empty `<disabled>/<format>/<id>/` folder.
                if let Some(id_dir) = step.from.parent()
                    && id_dir.starts_with(&self.disabled_dir)
                {
                    let _ = fs::remove_dir(id_dir);
                }
            }
        }
        manifest.save(&self.manifest_path)?;
        self.journal.append(&Entry {
            seq,
            ts: now_secs(),
            batch,
            undoes: step.undoes,
            op: Op::Move {
                action: step.action,
                id: step.id.clone(),
                name: step.name.clone(),
                format: step.format,
                from: step.from.clone(),
                to: step.to.clone(),
            },
        })?;
        Ok(())
    }
}
