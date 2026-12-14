//! Disable / enable / remove (to trash) / undo, as plan-then-execute.
//!
//! `plan_*` never touches the filesystem; it returns the exact steps (and the
//! items it will skip, with reasons). The TUI confirmation screen and
//! `--dry-run` both show these steps verbatim. `execute` performs them,
//! updating the manifest and journal after each successful step.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::OpError;
use super::elevate;
use super::fsmove::move_path;
use super::guard::Guard;
use super::journal::{Action, Entry, Journal, Op};
use super::manifest::{Manifest, ManifestEntry};
use super::now_secs;
use super::trash::{TrashBackend, default_backend};
use crate::config::Config;
use crate::model::{Format, Plugin, Status};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub dry_run: bool,
    /// Always copy+verify+remove instead of rename (tests the cross-filesystem path).
    pub force_copy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub action: Action,
    pub id: String,
    pub name: String,
    pub format: Format,
    /// The plugin's path. For `Restore`, where it will be restored to.
    pub from: PathBuf,
    /// Destination of a move (`Disable` / `Enable`); `None` for trash steps.
    pub to: Option<PathBuf>,
    /// Manifest entry carried by trash steps of disabled plugins.
    pub manifest: Option<ManifestEntry>,
    /// Journal seq this step reverses (undo steps only).
    pub undoes: Option<u64>,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let undo = if self.undoes.is_some() { "undo: " } else { "" };
        let verb = match (self.action, self.undoes.is_some()) {
            (Action::Disable, false) => "disable",
            (Action::Enable, false) => "enable",
            (Action::Disable, true) => "re-disable",
            (Action::Enable, true) => "restore",
            (Action::Remove, false) => "remove",
            (Action::Remove, true) => "re-remove",
            (Action::Restore, _) => "restore from trash",
        };
        write!(
            f,
            "{undo}{verb} {} ({}) [{}]",
            self.name, self.format, self.id
        )?;
        match (self.action, &self.to) {
            (Action::Restore, _) => write!(f, "\n    trash  →  {}", self.from.display()),
            (_, Some(to)) => write!(
                f,
                "\n    move {}\n      →  {}",
                self.from.display(),
                to.display()
            ),
            (_, None) => write!(f, "\n    move {}\n      →  trash", self.from.display()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// (plugin name, reason) for items that will not be touched.
    pub skipped: Vec<(String, String)>,
    /// Things the user should know before confirming.
    pub notes: Vec<String>,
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
        for n in &self.notes {
            writeln!(f, "note: {n}")?;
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
    trash: Box<dyn TrashBackend>,
    pub opts: Options,
}

fn label(p: &Plugin) -> String {
    format!("{} ({})", p.name, p.format)
}

impl Engine {
    /// Engine using the system trash (or `$SHUSH_TRASH_DIR`).
    pub fn new(cfg: &Config, opts: Options) -> Engine {
        Engine {
            disabled_dir: cfg.disabled_dir(),
            manifest_path: cfg.manifest_path(),
            journal: Journal::new(cfg.journal_path()),
            guard: Guard::new(cfg),
            trash: default_backend(),
            opts,
        }
    }

    pub fn with_trash(mut self, trash: Box<dyn TrashBackend>) -> Engine {
        self.trash = trash;
        self
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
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
        let manifest = Manifest::load(&self.manifest_path);
        for p in plugins {
            let step = match (action, &manifest) {
                (Action::Remove, Err(e)) => Err(format!("{e:#}")),
                (Action::Remove, Ok(m)) => self.plan_remove(p, m),
                (Action::Restore, _) => Err("restore is only available through undo".into()),
                _ => self.plan_move(action, p),
            };
            match step {
                Ok(step) => plan.steps.push(step),
                Err(why) => plan.skipped.push((label(p), why)),
            }
        }
        if action == Action::Remove && !plan.is_empty() {
            plan.notes.push(format!(
                "items go to {}; nothing is deleted",
                self.trash.describe()
            ));
            if let Some(why) = self.trash.restore_unsupported() {
                plan.notes
                    .push(format!("this cannot be undone by shush ({why})"));
            }
        }
        plan
    }

    fn plan_move(&self, action: Action, p: &Plugin) -> Result<Step, String> {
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
            Action::Remove | Action::Restore => unreachable!("handled by plan()"),
        };
        self.check_move(&p.path, &to)?;
        Ok(Step {
            action,
            id: p.id.clone(),
            name: p.name.clone(),
            format: p.format,
            from: p.path.clone(),
            to: Some(to),
            manifest: None,
            undoes: None,
        })
    }

    fn plan_remove(&self, p: &Plugin, manifest: &Manifest) -> Result<Step, String> {
        if fs::symlink_metadata(&p.path).is_err() {
            return Err(format!("{} no longer exists", p.path.display()));
        }
        self.guard.check(&p.path).map_err(|e| e.to_string())?;
        Ok(Step {
            action: Action::Remove,
            id: p.id.clone(),
            name: p.name.clone(),
            format: p.format,
            from: p.path.clone(),
            to: None,
            manifest: p
                .is_disabled()
                .then(|| manifest.get(&p.id).cloned())
                .flatten(),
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
        let can_restore = self.trash.restore_unsupported().is_none();
        let pending = self
            .journal
            .pending_undo_where(|e| can_restore || !matches!(e.op, Op::Trash { .. }))?;
        for e in pending {
            let step = match e.op {
                Op::Move {
                    action,
                    id,
                    name,
                    format,
                    from,
                    to,
                } => Step {
                    action: action.inverse(),
                    id,
                    name,
                    format,
                    from: to,
                    to: Some(from),
                    manifest: None,
                    undoes: Some(e.seq),
                },
                Op::Trash {
                    action,
                    id,
                    name,
                    format,
                    path,
                    manifest,
                } => Step {
                    action: action.inverse(),
                    id,
                    name,
                    format,
                    from: path,
                    to: None,
                    manifest,
                    undoes: Some(e.seq),
                },
            };
            let check = match (&step.action, &step.to) {
                (_, Some(to)) => self.check_move(&step.from, to),
                (Action::Restore, None) => self.check_restore(&step.from),
                (_, None) => self.guard.check(&step.from).map_err(|e| e.to_string()),
            };
            match check {
                Ok(()) => plan.steps.push(step),
                Err(why) => plan
                    .skipped
                    .push((format!("{} ({})", step.name, step.format), why)),
            }
        }
        if let Some(why) = self.trash.restore_unsupported() {
            plan.notes
                .push(format!("removals are not undone here ({why})"));
        }
        Ok(plan)
    }

    fn check_restore(&self, to: &Path) -> Result<(), String> {
        if fs::symlink_metadata(to).is_ok() {
            return Err(format!("{} already exists", to.display()));
        }
        self.guard.check(to).map_err(|e| e.to_string())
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
        let steps = &plan.steps;
        // Moves refused for lack of permission, retried together with admin
        // rights (one password prompt) before any trash run and at the end.
        let mut elevated: Vec<&Step> = Vec::new();
        let mut i = 0;
        while i < steps.len() {
            if steps[i].action == Action::Remove {
                if !self.elevated_run(&mut elevated, &mut manifest, &mut seq, batch, &mut report) {
                    return Ok(report);
                }
                // Trash consecutive removals in one call: on macOS each call is
                // a Finder request, and each may ask for an admin password.
                let run = steps[i..]
                    .iter()
                    .take_while(|s| s.action == Action::Remove)
                    .count();
                let ok = self.remove_run(
                    &steps[i..i + run],
                    &mut manifest,
                    &mut seq,
                    batch,
                    &mut report,
                );
                if !ok {
                    break;
                }
                i += run;
                continue;
            }
            let step = &steps[i];
            i += 1;
            match self.run_step(step, &mut manifest, seq, batch) {
                Ok(()) => {
                    seq += 1;
                    report.done.push(step.clone());
                }
                Err(e) if self.can_elevate(step, &e) => elevated.push(step),
                Err(e) => {
                    report.failed = Some((step.clone(), format!("{e:#}")));
                    break;
                }
            }
        }
        let failed = report.failed.take();
        self.elevated_run(&mut elevated, &mut manifest, &mut seq, batch, &mut report);
        report.failed = report.failed.take().or(failed);
        Ok(report)
    }

    /// Whether a failed move can be retried with admin rights: it was refused
    /// for lack of permission and left nothing behind at the destination.
    fn can_elevate(&self, step: &Step, e: &anyhow::Error) -> bool {
        elevate::available()
            && matches!(step.action, Action::Disable | Action::Enable)
            && matches!(
                e.downcast_ref::<OpError>(),
                Some(OpError::NeedsElevation { .. })
            )
            && step
                .to
                .as_ref()
                .is_some_and(|to| fs::symlink_metadata(to).is_err())
            && fs::symlink_metadata(&step.from).is_ok()
    }

    /// Move the queued steps with one authorized request, then journal each
    /// one that moved. Returns false if any step failed.
    fn elevated_run(
        &self,
        queued: &mut Vec<&Step>,
        manifest: &mut Manifest,
        seq: &mut u64,
        batch: u64,
        report: &mut Report,
    ) -> bool {
        if queued.is_empty() {
            return true;
        }
        let steps = std::mem::take(queued);
        let moves: Vec<(&Path, &Path)> = steps
            .iter()
            .filter_map(|s| Some((s.from.as_path(), s.to.as_deref()?)))
            .collect();
        let err = elevate::move_all(&moves).err();
        // A failed batch may still have moved some items: journal what moved.
        for step in steps {
            let Some(to) = &step.to else { continue };
            let moved =
                fs::symlink_metadata(&step.from).is_err() && fs::symlink_metadata(to).is_ok();
            if !moved {
                if report.failed.is_none() {
                    let why = err
                        .as_ref()
                        .map(|e| format!("{e:#}"))
                        .unwrap_or_else(|| "still present after the authorized move".into());
                    report.failed = Some((step.clone(), why));
                }
                continue;
            }
            let op = self.finish_move(step, to, manifest);
            if let Err(e) = self.record(step, op, manifest, *seq, batch) {
                report.failed = Some((step.clone(), format!("{e:#}")));
                return false;
            }
            *seq += 1;
            report.done.push(step.clone());
        }
        report.failed.is_none()
    }

    /// Trash a run of `Remove` steps with a single backend call, then journal
    /// each one that is gone. Returns false if any step failed.
    fn remove_run(
        &self,
        steps: &[Step],
        manifest: &mut Manifest,
        seq: &mut u64,
        batch: u64,
        report: &mut Report,
    ) -> bool {
        // Guard-check up front; only the steps before the first refusal are trashed.
        let mut refused = None;
        let mut ready = steps.len();
        for (n, step) in steps.iter().enumerate() {
            if let Err(e) = self.guard.check(&step.from) {
                refused = Some((step.clone(), format!("{e:#}")));
                ready = n;
                break;
            }
        }
        let steps = &steps[..ready];
        let paths: Vec<&Path> = steps.iter().map(|s| s.from.as_path()).collect();
        let trash_err = if paths.is_empty() {
            None
        } else {
            self.trash.trash_all(&paths).err()
        };
        // A failed batch may still have moved some items: journal what is gone.
        let mut failed = None;
        for step in steps {
            if fs::symlink_metadata(&step.from).is_ok() {
                if failed.is_none() {
                    let why = trash_err
                        .as_ref()
                        .map(|e| format!("{e:#}"))
                        .unwrap_or_else(|| "still present after moving to the trash".into());
                    failed = Some((step.clone(), why));
                }
                continue;
            }
            if step.manifest.is_some() {
                manifest.remove(&step.id);
            }
            self.drop_empty_id_dir(&step.from);
            if let Err(e) = self.record(step, self.trash_op(step), manifest, *seq, batch) {
                report.failed = Some((step.clone(), format!("{e:#}")));
                return false;
            }
            *seq += 1;
            report.done.push(step.clone());
        }
        report.failed = failed.or(refused);
        report.failed.is_none()
    }

    /// Remove `<disabled>/<format>/<id>/` once it is empty.
    fn drop_empty_id_dir(&self, path: &Path) {
        if let Some(id_dir) = path.parent()
            && id_dir.starts_with(&self.disabled_dir)
        {
            let _ = fs::remove_dir(id_dir);
        }
    }

    fn run_step(&self, step: &Step, manifest: &mut Manifest, seq: u64, batch: u64) -> Result<()> {
        self.guard.check(&step.from)?;
        let op = match (step.action, &step.to) {
            (Action::Disable | Action::Enable, Some(to)) => {
                self.guard.check(to)?;
                move_path(&step.from, to, self.opts.force_copy)?;
                self.finish_move(step, to, manifest)
            }
            (Action::Remove, None) => {
                self.trash.trash(&step.from)?;
                if step.manifest.is_some() {
                    manifest.remove(&step.id);
                }
                self.drop_empty_id_dir(&step.from);
                self.trash_op(step)
            }
            (Action::Restore, None) => {
                self.trash.restore(&step.from)?;
                if let Some(m) = &step.manifest {
                    manifest.insert(m.clone());
                }
                self.trash_op(step)
            }
            _ => anyhow::bail!("malformed step: {step}"),
        };
        self.record(step, op, manifest, seq, batch)
    }

    /// Update the manifest after a completed move and describe it for the journal.
    fn finish_move(&self, step: &Step, to: &Path, manifest: &mut Manifest) -> Op {
        if step.action == Action::Disable {
            manifest.insert(ManifestEntry {
                id: step.id.clone(),
                format: step.format,
                original_path: step.from.clone(),
                disabled_path: to.to_path_buf(),
                disabled_at: now_secs(),
            });
        } else {
            manifest.remove(&step.id);
            self.drop_empty_id_dir(&step.from);
        }
        Op::Move {
            action: step.action,
            id: step.id.clone(),
            name: step.name.clone(),
            format: step.format,
            from: step.from.clone(),
            to: to.to_path_buf(),
        }
    }

    /// Persist the manifest and journal a completed step.
    fn record(&self, step: &Step, op: Op, manifest: &Manifest, seq: u64, batch: u64) -> Result<()> {
        manifest.save(&self.manifest_path)?;
        self.journal.append(&Entry {
            seq,
            ts: now_secs(),
            batch,
            undoes: step.undoes,
            op,
        })
    }

    fn trash_op(&self, step: &Step) -> Op {
        Op::Trash {
            action: step.action,
            id: step.id.clone(),
            name: step.name.clone(),
            format: step.format,
            path: step.from.clone(),
            manifest: step.manifest.clone(),
        }
    }
}
