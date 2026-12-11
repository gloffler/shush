//! TUI state and key handling. Rendering lives in `draw.rs`; this module
//! needs no terminal and is unit-tested directly.

use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::TableState;

use super::theme::Theme;
use crate::config::{Config, SortKey};
use crate::model::{Format, Plugin, Status};
use crate::ops::actions::{Engine, Options, Plan, Report};
use crate::ops::journal::Action;
use crate::query::{self, Query};
use crate::scanner::{self, cache::Cache};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgKind {
    Info,
    Ok,
    Warn,
    Error,
}

#[derive(Debug)]
pub struct Pending {
    pub title: String,
    pub plan: Plan,
    pub scroll: u16,
    /// Removal: drawn with an alarming border.
    pub danger: bool,
}

#[derive(Debug)]
pub enum Mode {
    Browse,
    Search,
    Confirm(Pending),
    Help,
}

pub enum ScanMsg {
    Progress { done: usize, total: usize },
    Done(Box<scanner::ScanResult>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanState {
    Idle,
    Running { done: usize, total: usize },
}

pub struct App {
    pub cfg: Config,
    pub engine: Engine,
    pub theme: Theme,
    pub plugins: Vec<Plugin>,
    /// Indices into `plugins`, filtered and sorted.
    pub view: Vec<usize>,
    pub table: TableState,
    pub marked: BTreeSet<String>,
    pub query: String,
    pub mode: Mode,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub format_filter: Option<Format>,
    pub show_detail: bool,
    pub message: Option<(MsgKind, String)>,
    pub scan: ScanState,
    scan_rx: Option<Receiver<ScanMsg>>,
    cache: Cache,
    /// Rows visible in the table, for page up/down.
    pub page: usize,
    pub quit: bool,
}

impl App {
    pub fn new(cfg: Config, opts: Options, theme: Theme) -> App {
        let cache = Cache::load(&cfg.cache_path());
        let mut app = App {
            engine: Engine::new(&cfg, opts),
            theme,
            plugins: cache.plugins(),
            view: Vec::new(),
            table: TableState::default(),
            marked: BTreeSet::new(),
            query: String::new(),
            mode: Mode::Browse,
            sort: cfg.sort,
            sort_desc: cfg.sort_desc,
            format_filter: None,
            show_detail: true,
            message: None,
            scan: ScanState::Idle,
            scan_rx: None,
            cache,
            page: 10,
            quit: false,
            cfg,
        };
        app.refresh_view(None);
        app
    }

    pub fn selected(&self) -> Option<&Plugin> {
        let i = *self.view.get(self.table.selected()?)?;
        self.plugins.get(i)
    }

    fn selected_id(&self) -> Option<String> {
        self.selected().map(|p| p.id.clone())
    }

    /// Recompute the filtered/sorted view, keeping the selection on `keep`
    /// (or on the currently selected plugin) when it is still visible.
    pub fn refresh_view(&mut self, keep: Option<String>) {
        let keep = keep.or_else(|| self.selected_id());
        let old_pos = self.table.selected().unwrap_or(0);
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
        self.table.select(if self.view.is_empty() {
            None
        } else {
            Some(pos)
        });
        // Drop marks for plugins that no longer exist.
        let ids: BTreeSet<&str> = self.plugins.iter().map(|p| p.id.as_str()).collect();
        self.marked.retain(|id| ids.contains(id.as_str()));
    }

    fn msg(&mut self, kind: MsgKind, text: impl Into<String>) {
        self.message = Some((kind, text.into()));
    }

    // ---- scanning -------------------------------------------------------

    pub fn start_scan(&mut self) {
        if self.scan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cfg = self.cfg.clone();
        let cache = self.cache.clone();
        thread::spawn(move || {
            let result = scanner::scan(&cfg, &cache, &|p| {
                let _ = tx.send(ScanMsg::Progress {
                    done: p.done,
                    total: p.total,
                });
            });
            let _ = result.cache.save(&cfg.cache_path());
            let _ = tx.send(ScanMsg::Done(Box::new(result)));
        });
        self.scan_rx = Some(rx);
        self.scan = ScanState::Running { done: 0, total: 0 };
    }

    /// Apply pending scan messages. Returns true when something changed.
    pub fn poll_scan(&mut self) -> bool {
        let Some(rx) = &self.scan_rx else {
            return false;
        };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(ScanMsg::Progress { done, total }) => {
                    self.scan = ScanState::Running { done, total };
                    changed = true;
                }
                Ok(ScanMsg::Done(result)) => {
                    self.finish_scan(*result);
                    return true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.scan_rx = None;
                    self.scan = ScanState::Idle;
                    self.msg(MsgKind::Error, "scan thread stopped unexpectedly");
                    return true;
                }
            }
        }
    }

    fn finish_scan(&mut self, result: scanner::ScanResult) {
        self.scan_rx = None;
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

    /// Run a scan synchronously (used by tests).
    pub fn scan_blocking(&mut self) {
        let result = scanner::scan(&self.cfg, &self.cache, &|_| {});
        self.finish_scan(result);
    }

    // ---- actions --------------------------------------------------------

    /// Marked plugins if any are marked, otherwise the selected one.
    fn targets(&self) -> Vec<&Plugin> {
        if self.marked.is_empty() {
            self.selected().into_iter().collect()
        } else {
            self.plugins
                .iter()
                .filter(|p| self.marked.contains(&p.id))
                .collect()
        }
    }

    fn propose(&mut self, action: Action) {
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
        self.mode = Mode::Confirm(Pending {
            title,
            plan,
            scroll: 0,
            danger: action == Action::Remove,
        });
    }

    fn propose_undo(&mut self) {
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
                self.mode = Mode::Confirm(Pending {
                    title: "Undo the last operation?".into(),
                    plan,
                    scroll: 0,
                    danger: false,
                })
            }
            Err(e) => self.msg(MsgKind::Error, format!("{e:#}")),
        }
    }

    fn confirm(&mut self) {
        let Mode::Confirm(pending) = std::mem::replace(&mut self.mode, Mode::Browse) else {
            return;
        };
        match self.engine.execute(&pending.plan) {
            Ok(report) => self.apply_report(&report),
            Err(e) => self.msg(MsgKind::Error, format!("{e:#}")),
        }
        self.start_scan();
    }

    /// Reflect completed moves immediately; the follow-up rescan confirms them.
    fn apply_report(&mut self, report: &Report) {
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

    // ---- keys -----------------------------------------------------------

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match &mut self.mode {
            Mode::Help => self.mode = Mode::Browse,
            Mode::Confirm(p) => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => self.confirm(),
                KeyCode::Char('n') | KeyCode::Char('q') | KeyCode::Esc => {
                    self.mode = Mode::Browse;
                    self.msg(MsgKind::Info, "cancelled");
                }
                KeyCode::Char('j') | KeyCode::Down => p.scroll = p.scroll.saturating_add(1),
                KeyCode::Char('k') | KeyCode::Up => p.scroll = p.scroll.saturating_sub(1),
                _ => {}
            },
            Mode::Search => self.on_search_key(key),
            Mode::Browse => self.on_browse_key(key, ctrl),
        }
    }

    fn on_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.query.clear();
                self.mode = Mode::Browse;
                self.refresh_view(None);
            }
            KeyCode::Enter => self.mode = Mode::Browse,
            KeyCode::Backspace => {
                self.query.pop();
                self.refresh_view(None);
            }
            KeyCode::Down => self.move_by(1),
            KeyCode::Up => self.move_by(-1),
            KeyCode::Char(c) => {
                self.query.push(c);
                self.refresh_view(None);
                self.table
                    .select(if self.view.is_empty() { None } else { Some(0) });
            }
            _ => {}
        }
    }

    fn on_browse_key(&mut self, key: KeyEvent, ctrl: bool) {
        let page = self.page.max(1) as isize;
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.refresh_view(None);
                } else if !self.marked.is_empty() {
                    self.marked.clear();
                } else {
                    self.message = None;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::Char('d') if ctrl => self.move_by(page / 2),
            KeyCode::Char('u') if ctrl => self.move_by(-page / 2),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.move_to(0),
            KeyCode::Char('G') | KeyCode::End => self.move_to(usize::MAX),
            KeyCode::Char('/') => self.mode = Mode::Search,
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.refresh_view(None);
            }
            KeyCode::Char('S') => {
                self.sort_desc = !self.sort_desc;
                self.refresh_view(None);
            }
            KeyCode::Char('f') => {
                self.format_filter = self.next_format();
                self.refresh_view(None);
            }
            KeyCode::Enter | KeyCode::Char('i') => self.show_detail = !self.show_detail,
            KeyCode::Char(' ') => {
                if let Some(id) = self.selected_id()
                    && !self.marked.remove(&id)
                {
                    self.marked.insert(id);
                }
                self.move_by(1);
            }
            KeyCode::Char('a') => {
                let visible: Vec<String> = self
                    .view
                    .iter()
                    .map(|&i| self.plugins[i].id.clone())
                    .collect();
                if visible.iter().all(|id| self.marked.contains(id)) {
                    for id in &visible {
                        self.marked.remove(id);
                    }
                } else {
                    self.marked.extend(visible);
                }
            }
            KeyCode::Char('d') => self.propose(Action::Disable),
            KeyCode::Char('e') => self.propose(Action::Enable),
            KeyCode::Char('x') | KeyCode::Delete => self.propose(Action::Remove),
            KeyCode::Char('u') => self.propose_undo(),
            KeyCode::Char('r') => {
                self.start_scan();
                self.msg(MsgKind::Info, "rescanning…");
            }
            KeyCode::Char('!') => {
                let on = !self.engine.opts.allow_system;
                self.engine.set_allow_system(on);
                if on {
                    self.msg(
                        MsgKind::Warn,
                        "SYSTEM PATHS UNLOCKED: /usr, /Library … can now be changed (press ! to lock)",
                    );
                } else {
                    self.msg(MsgKind::Ok, "system paths locked");
                }
            }
            KeyCode::Char('?') => self.mode = Mode::Help,
            _ => {}
        }
    }

    /// Cycle: all → each format present → all.
    fn next_format(&self) -> Option<Format> {
        let present: Vec<Format> = Format::ALL
            .into_iter()
            .filter(|f| self.plugins.iter().any(|p| p.format == *f))
            .collect();
        match self.format_filter {
            None => present.first().copied(),
            Some(cur) => present
                .iter()
                .position(|f| *f == cur)
                .and_then(|i| present.get(i + 1).copied()),
        }
    }

    fn move_by(&mut self, delta: isize) {
        if self.view.is_empty() {
            return;
        }
        let cur = self.table.selected().unwrap_or(0) as isize;
        let max = self.view.len() as isize - 1;
        self.table
            .select(Some((cur + delta).clamp(0, max) as usize));
    }

    fn move_to(&mut self, pos: usize) {
        if !self.view.is_empty() {
            self.table.select(Some(pos.min(self.view.len() - 1)));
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

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn app(base: &std::path::Path) -> App {
        fixtures::sample_tree(base).unwrap();
        let mut a = App::new(fixtures::config(base), Options::default(), Theme::mono());
        a.scan_blocking();
        a
    }

    fn type_str(a: &mut App, s: &str) {
        for c in s.chars() {
            a.on_key(key(c));
        }
    }

    #[test]
    fn search_filters_and_esc_clears() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        let all = a.view.len();
        type_str(&mut a, "/nested");
        assert!(matches!(a.mode, Mode::Search));
        assert_eq!(a.view.len(), 1);
        assert_eq!(a.selected().unwrap().name, "Nested Synth");
        a.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.view.len(), all);
    }

    #[test]
    fn disable_confirm_then_undo() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        type_str(&mut a, "/format:vst3 wobble");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.selected().unwrap().format, Format::Vst3);

        a.on_key(key('d'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        // Cancel leaves everything in place.
        a.on_key(key('n'));
        assert!(t.path().join("vst3/Wobble.vst3").exists());

        a.on_key(key('d'));
        a.on_key(key('y'));
        assert!(!t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(a.selected().unwrap().status, Status::Disabled);
        assert!(matches!(a.message, Some((MsgKind::Ok, _))));

        a.on_key(key('u'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        a.on_key(key('y'));
        assert!(t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(a.selected().unwrap().status, Status::Active);
    }

    #[test]
    fn marks_drive_batch_actions() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        type_str(&mut a, "/format:clap");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        a.on_key(key('a'));
        assert_eq!(a.marked.len(), 3);
        a.on_key(key('d'));
        let Mode::Confirm(p) = &a.mode else {
            panic!("expected confirm")
        };
        assert_eq!(p.plan.steps.len(), 3);
        a.on_key(key('y'));
        assert!(a.marked.is_empty());
        assert_eq!(
            a.plugins
                .iter()
                .filter(|p| p.format == Format::Clap && p.status == Status::Disabled)
                .count(),
            3
        );
    }

    #[test]
    fn x_moves_to_trash_after_confirmation() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        a.engine = Engine::new(&a.cfg, Options::default()).with_trash(Box::new(
            crate::ops::trash::DirTrash::new(t.path().join("trash")),
        ));
        type_str(&mut a, "/nested");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let before = a.plugins.len();
        a.on_key(key('x'));
        let Mode::Confirm(p) = &a.mode else {
            panic!("expected confirm")
        };
        assert!(p.danger);
        assert!(p.title.contains("trash"));
        a.on_key(key('y'));
        assert_eq!(a.plugins.len(), before - 1);
        assert!(!t.path().join("vst3/Vendor Folder/Nested.vst3").exists());
        a.on_key(key('u'));
        a.on_key(key('y'));
        assert!(t.path().join("vst3/Vendor Folder/Nested.vst3").exists());
    }

    #[test]
    fn sort_and_format_cycle() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        a.on_key(key('s'));
        assert_eq!(a.sort, SortKey::Vendor);
        a.on_key(key('f'));
        assert_eq!(a.format_filter, Some(Format::Vst3));
        a.on_key(key('f'));
        assert_eq!(a.format_filter, Some(Format::Clap));
        a.on_key(key('f'));
        assert_eq!(a.format_filter, None);
    }
}
