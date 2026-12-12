//! Frontend-neutral session state: the plugin list, the filtered and sorted
//! view, selection, marks, background scans, and the propose → confirm →
//! execute → undo cycle.
//!
//! The TUI and the GUI both drive a [`Session`]. They only map input to these
//! methods and render the fields, so every frontend behaves the same way.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use crate::config::{Config, SortKey};
use crate::model::{Format, Plugin, Status};
use crate::ops::actions::{Engine, Options, Plan, Report};
use crate::ops::journal::Action;
use crate::query::{self, Query};
use crate::scanner::{self, ScanResult, cache::Cache};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgKind {
    Info,
    Ok,
    Warn,
    Error,
}

/// A planned operation waiting for the user's confirmation.
#[derive(Debug)]
pub struct Pending {
    pub title: String,
    pub plan: Plan,
    /// Removal: frontends should make this look alarming.
    pub danger: bool,
}

pub enum ScanMsg {
    Progress { done: usize, total: usize },
    Done(Box<ScanResult>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanState {
    Idle,
    Running { done: usize, total: usize },
}

impl ScanState {
    pub fn is_running(self) -> bool {
        matches!(self, ScanState::Running { .. })
    }
}

/// Scan on a background thread, save the cache, and report through `sink`.
/// The last message is always `Done`, unless the thread panics; then `sink` is
/// dropped without it.
pub fn spawn_scan(
    cfg: Config,
    cache: Cache,
    sink: impl Fn(ScanMsg) + Send + Sync + 'static,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let result = scanner::scan(&cfg, &cache, &|p| {
            sink(ScanMsg::Progress {
                done: p.done,
                total: p.total,
            })
        });
        let _ = result.cache.save(&cfg.cache_path());
        sink(ScanMsg::Done(Box::new(result)));
    })
}

pub struct Session {
    pub cfg: Config,
    /// Shared so frontends can execute a plan off their UI thread.
    pub engine: Arc<Engine>,
    pub plugins: Vec<Plugin>,
    /// Indices into `plugins`, filtered and sorted.
    pub view: Vec<usize>,
    /// Position in `view`.
    pub selected: Option<usize>,
    pub marked: BTreeSet<String>,
    pub query: String,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub format_filter: Option<Format>,
    pub message: Option<(MsgKind, String)>,
    pub scan: ScanState,
    pub pending: Option<Pending>,
    cache: Cache,
    /// A scan was requested while one was running; run another when it ends,
    /// so results never predate a file operation.
    rescan_queued: bool,
    /// Channel used by [`Session::start_scan`] / [`Session::poll_scan`].
    scan_rx: Option<Receiver<ScanMsg>>,
}

impl Session {
    /// Load the cache, so the list shows right away; call a scan next.
    pub fn new(cfg: Config, opts: Options) -> Session {
        let cache = Cache::load(&cfg.cache_path());
        let mut s = Session {
            engine: Arc::new(Engine::new(&cfg, opts)),
            plugins: cache.plugins(),
            view: Vec::new(),
            selected: None,
            marked: BTreeSet::new(),
            query: String::new(),
            sort: cfg.sort,
            sort_desc: cfg.sort_desc,
            format_filter: None,
            message: None,
            scan: ScanState::Idle,
            pending: None,
            cache,
            rescan_queued: false,
            scan_rx: None,
            cfg,
        };
        s.refresh_view(None);
        s
    }

    pub fn selected(&self) -> Option<&Plugin> {
        let i = *self.view.get(self.selected?)?;
        self.plugins.get(i)
    }

    pub fn selected_id(&self) -> Option<String> {
        self.selected().map(|p| p.id.clone())
    }

    /// The plugins currently in the view, in order.
    pub fn visible(&self) -> impl Iterator<Item = &Plugin> {
        self.view.iter().map(|&i| &self.plugins[i])
    }

    /// Recompute the filtered/sorted view, keeping the selection on `keep`
    /// (or on the currently selected plugin) when it is still visible.
    pub fn refresh_view(&mut self, keep: Option<String>) {
        let keep = keep.or_else(|| self.selected_id());
        let old_pos = self.selected.unwrap_or(0);
        self.view = query::select(
            &self.plugins,
            &Query::parse(&self.query),
            self.format_filter,
            self.sort,
            self.sort_desc,
        );
        let pos = keep
            .and_then(|id| self.view.iter().position(|&i| self.plugins[i].id == id))
            .unwrap_or(old_pos.min(self.view.len().saturating_sub(1)));
        self.selected = if self.view.is_empty() {
            None
        } else {
            Some(pos)
        };
        // Drop marks for plugins that no longer exist.
        let ids: BTreeSet<&str> = self.plugins.iter().map(|p| p.id.as_str()).collect();
        self.marked.retain(|id| ids.contains(id.as_str()));
    }

    pub fn msg(&mut self, kind: MsgKind, text: impl Into<String>) {
        self.message = Some((kind, text.into()));
    }

    // ---- navigation and filters -------------------------------------------

    pub fn move_by(&mut self, delta: isize) {
        if self.view.is_empty() {
            return;
        }
        let cur = self.selected.unwrap_or(0) as isize;
        let max = self.view.len() as isize - 1;
        self.selected = Some((cur + delta).clamp(0, max) as usize);
    }

    /// Select view position `pos`, clamped (`usize::MAX` selects the last row).
    pub fn move_to(&mut self, pos: usize) {
        if !self.view.is_empty() {
            self.selected = Some(pos.min(self.view.len() - 1));
        }
    }

    /// Replace the search query and jump to the first match.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.refresh_view(None);
        self.selected = if self.view.is_empty() { None } else { Some(0) };
    }

    /// Clear the query, keeping the selected plugin selected.
    pub fn clear_query(&mut self) {
        self.query.clear();
        self.refresh_view(None);
    }

    pub fn cycle_sort(&mut self) {
        self.sort = self.sort.next();
        self.refresh_view(None);
    }

    pub fn reverse_sort(&mut self) {
        self.sort_desc = !self.sort_desc;
        self.refresh_view(None);
    }

    pub fn set_format_filter(&mut self, f: Option<Format>) {
        self.format_filter = f;
        self.refresh_view(None);
    }

    /// Cycle: all → each format present → all.
    pub fn cycle_format(&mut self) {
        let present = self.formats_present();
        let next = match self.format_filter {
            None => present.first().copied(),
            Some(cur) => present
                .iter()
                .position(|f| *f == cur)
                .and_then(|i| present.get(i + 1).copied()),
        };
        self.set_format_filter(next);
    }

    pub fn formats_present(&self) -> Vec<Format> {
        Format::ALL
            .into_iter()
            .filter(|f| self.plugins.iter().any(|p| p.format == *f))
            .collect()
    }

    pub fn toggle_mark(&mut self) {
        if let Some(id) = self.selected_id()
            && !self.marked.remove(&id)
        {
            self.marked.insert(id);
        }
    }

    /// Mark every visible plugin, or unmark them all if they all are marked.
    pub fn toggle_mark_visible(&mut self) {
        let visible: Vec<String> = self.visible().map(|p| p.id.clone()).collect();
        if visible.iter().all(|id| self.marked.contains(id)) {
            for id in &visible {
                self.marked.remove(id);
            }
        } else {
            self.marked.extend(visible);
        }
    }

    // ---- scanning -----------------------------------------------------------

    /// Mark a scan as started and hand back what a scan thread needs, or
    /// `None` if one is already running (another one is queued then).
    pub fn begin_scan(&mut self) -> Option<(Config, Cache)> {
        if self.scan.is_running() {
            self.rescan_queued = true;
            return None;
        }
        self.scan = ScanState::Running { done: 0, total: 0 };
        Some((self.cfg.clone(), self.cache.clone()))
    }

    /// Apply a message from a scan started with [`Session::begin_scan`].
    /// Returns true when a queued rescan should start now.
    pub fn on_scan_msg(&mut self, msg: ScanMsg) -> bool {
        match msg {
            ScanMsg::Progress { done, total } => {
                self.scan = ScanState::Running { done, total };
                false
            }
            ScanMsg::Done(result) => {
                self.finish_scan(*result);
                std::mem::take(&mut self.rescan_queued)
            }
        }
    }

    /// The scan thread went away without reporting `Done`.
    pub fn on_scan_lost(&mut self) {
        self.scan = ScanState::Idle;
        self.rescan_queued = false;
        self.msg(MsgKind::Error, "scan thread stopped unexpectedly");
    }

    /// Start a background scan whose results arrive through [`Session::poll_scan`].
    pub fn start_scan(&mut self) {
        let Some((cfg, cache)) = self.begin_scan() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        spawn_scan(cfg, cache, move |m| {
            let _ = tx.send(m);
        });
        self.scan_rx = Some(rx);
    }

    /// Apply pending messages from [`Session::start_scan`]. Returns true when
    /// something changed.
    pub fn poll_scan(&mut self) -> bool {
        let mut changed = false;
        loop {
            let Some(rx) = &self.scan_rx else {
                return changed;
            };
            match rx.try_recv() {
                Ok(msg @ ScanMsg::Done(_)) => {
                    self.scan_rx = None;
                    if self.on_scan_msg(msg) {
                        self.start_scan();
                    }
                    return true;
                }
                Ok(msg) => {
                    changed = true;
                    self.on_scan_msg(msg);
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.scan_rx = None;
                    self.on_scan_lost();
                    return true;
                }
            }
        }
    }

    /// Run a scan synchronously (used by tests).
    pub fn scan_blocking(&mut self) {
        let result = scanner::scan(&self.cfg, &self.cache, &|_| {});
        self.finish_scan(result);
    }

    fn finish_scan(&mut self, result: ScanResult) {
        self.scan = ScanState::Idle;
        self.plugins = result.plugins;
        self.cache = result.cache;
        self.refresh_view(None);
        match result.warnings.first() {
            Some(w) if result.warnings.len() > 1 => self.msg(
                MsgKind::Warn,
                format!("{w} (+{} more warnings)", result.warnings.len() - 1),
            ),
            Some(w) => self.msg(MsgKind::Warn, w.clone()),
            None if self.message.is_none() => self.msg(
                MsgKind::Info,
                format!("scanned {} plugins", self.plugins.len()),
            ),
            None => {}
        }
    }

    // ---- actions ------------------------------------------------------------

    /// Marked plugins if any are marked, otherwise the selected one.
    pub fn targets(&self) -> Vec<&Plugin> {
        if self.marked.is_empty() {
            self.selected().into_iter().collect()
        } else {
            self.plugins
                .iter()
                .filter(|p| self.marked.contains(&p.id))
                .collect()
        }
    }

    /// Plan `action` on the targets; on success it waits in `pending`.
    pub fn propose(&mut self, action: Action) {
        let targets = self.targets();
        if targets.is_empty() {
            return self.msg(MsgKind::Info, "nothing selected");
        }
        let plan = self.engine.plan(action, &targets);
        if plan.is_empty() {
            let why = plan
                .skipped
                .first()
                .map(|(n, w)| format!("{n}: {w}"))
                .unwrap_or_default();
            return self.msg(
                MsgKind::Warn,
                format!("nothing to {}: {why}", action.as_str()),
            );
        }
        let n = plan.steps.len();
        let plural = if n == 1 { "" } else { "s" };
        let title = match action {
            Action::Remove => format!("Move {n} plugin{plural} to the trash?"),
            _ => format!("{} {n} plugin{plural}?", capitalize(action.as_str())),
        };
        self.pending = Some(Pending {
            title,
            plan,
            danger: action == Action::Remove,
        });
    }

    /// Plan undoing the last operation; on success it waits in `pending`.
    pub fn propose_undo(&mut self) {
        match self.engine.plan_undo() {
            Ok(plan) if plan.is_empty() && plan.skipped.is_empty() => {
                self.msg(MsgKind::Info, "nothing to undo")
            }
            Ok(plan) if plan.is_empty() => self.msg(
                MsgKind::Warn,
                format!(
                    "cannot undo: {}",
                    plan.skipped
                        .first()
                        .map(|(n, w)| format!("{n}: {w}"))
                        .unwrap_or_default()
                ),
            ),
            Ok(plan) => {
                self.pending = Some(Pending {
                    title: "Undo the last operation?".into(),
                    plan,
                    danger: false,
                })
            }
            Err(e) => self.msg(MsgKind::Error, format!("{e:#}")),
        }
    }

    pub fn cancel(&mut self) {
        if self.pending.take().is_some() {
            self.msg(MsgKind::Info, "cancelled");
        }
    }

    /// Take the confirmed plan out of `pending`. Run it with
    /// `engine.execute(&plan)` (on any thread), then pass the outcome to
    /// [`Session::finish_execute`].
    pub fn take_confirmed(&mut self) -> Option<Plan> {
        self.pending.take().map(|p| p.plan)
    }

    /// Reflect an executed plan. Rescan afterwards to confirm it on disk.
    pub fn finish_execute(&mut self, outcome: anyhow::Result<Report>) {
        match outcome {
            Ok(report) => self.apply_report(&report),
            Err(e) => self.msg(MsgKind::Error, format!("{e:#}")),
        }
    }

    /// Confirm and execute on the calling thread, then rescan via
    /// [`Session::start_scan`].
    pub fn confirm_blocking(&mut self) {
        let Some(plan) = self.take_confirmed() else {
            return;
        };
        let outcome = self.engine.execute(&plan);
        self.finish_execute(outcome);
        self.start_scan();
    }

    /// Reflect completed moves immediately; the follow-up rescan confirms them.
    pub fn apply_report(&mut self, report: &Report) {
        for step in &report.done {
            let at = |p: &Plugin| p.id == step.id && p.path == step.from;
            match (step.action, &step.to) {
                (Action::Remove, _) => self.plugins.retain(|p| !at(p)),
                (action, Some(to)) => {
                    if let Some(p) = self.plugins.iter_mut().find(|p| at(p)) {
                        p.path = to.clone();
                        p.status = if action == Action::Disable {
                            Status::Disabled
                        } else {
                            Status::Active
                        };
                    }
                }
                // Restored items reappear with the follow-up rescan.
                _ => {}
            }
            self.marked.remove(&step.id);
        }
        self.refresh_view(None);
        let n = report.done.len();
        match &report.failed {
            Some((step, err)) => self.msg(
                MsgKind::Error,
                format!(
                    "{n} done; failed on {}: {err} (press u to undo the completed part)",
                    step.name
                ),
            ),
            None if report.dry_run => self.msg(MsgKind::Info, "dry run: nothing was changed"),
            None => self.msg(
                MsgKind::Ok,
                format!(
                    "done: {n} operation{} (u to undo)",
                    if n == 1 { "" } else { "s" }
                ),
            ),
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::ops::trash::DirTrash;

    fn session(base: &std::path::Path) -> Session {
        fixtures::sample_tree(base).unwrap();
        let mut s = Session::new(fixtures::config(base), Options::default());
        s.engine = Arc::new(
            Engine::new(&s.cfg, Options::default())
                .with_trash(Box::new(DirTrash::new(base.join("trash")))),
        );
        s.scan_blocking();
        s
    }

    /// Execute the pending plan the way a GUI does: take, execute, finish.
    fn confirm_split(s: &mut Session) {
        let plan = s.take_confirmed().expect("pending plan");
        let engine = s.engine.clone();
        let outcome = thread::spawn(move || engine.execute(&plan)).join().unwrap();
        s.finish_execute(outcome);
        s.scan_blocking();
    }

    #[test]
    fn query_selects_first_match_and_clear_keeps_selection() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path());
        let all = s.view.len();
        s.set_query("nested");
        assert_eq!(s.view.len(), 1);
        assert_eq!(s.selected().unwrap().name, "Nested Synth");
        s.clear_query();
        assert_eq!(s.view.len(), all);
        assert_eq!(s.selected().unwrap().name, "Nested Synth");
    }

    #[test]
    fn disable_off_thread_then_undo() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path());
        s.set_query("format:vst3 wobble");
        s.propose(Action::Disable);
        assert!(s.pending.is_some());
        s.cancel();
        assert!(s.pending.is_none());
        assert!(t.path().join("vst3/Wobble.vst3").exists());

        s.propose(Action::Disable);
        confirm_split(&mut s);
        assert!(!t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(s.selected().unwrap().status, Status::Disabled);
        assert!(matches!(s.message, Some((MsgKind::Ok, _))));

        s.propose_undo();
        confirm_split(&mut s);
        assert!(t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(s.selected().unwrap().status, Status::Active);
    }

    #[test]
    fn remove_is_flagged_dangerous() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path());
        s.set_query("nested");
        s.propose(Action::Remove);
        let p = s.pending.as_ref().unwrap();
        assert!(p.danger);
        assert!(p.title.contains("trash"));
    }

    #[test]
    fn scan_requested_during_scan_is_queued() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path());
        let (cfg, cache) = s.begin_scan().unwrap();
        assert!(s.begin_scan().is_none());
        let result = scanner::scan(&cfg, &cache, &|_| {});
        assert!(s.on_scan_msg(ScanMsg::Done(Box::new(result))));
        assert_eq!(s.scan, ScanState::Idle);
        // Only one follow-up.
        let (cfg, cache) = s.begin_scan().unwrap();
        let result = scanner::scan(&cfg, &cache, &|_| {});
        assert!(!s.on_scan_msg(ScanMsg::Done(Box::new(result))));
    }

    #[test]
    fn mark_visible_toggles() {
        let t = tempfile::tempdir().unwrap();
        let mut s = session(t.path());
        s.set_format_filter(Some(Format::Clap));
        s.toggle_mark_visible();
        assert_eq!(s.marked.len(), 3);
        assert_eq!(s.targets().len(), 3);
        s.toggle_mark_visible();
        assert!(s.marked.is_empty());
    }
}
