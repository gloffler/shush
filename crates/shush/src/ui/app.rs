//! TUI state and key handling. Rendering lives in `draw.rs`. All
//! terminal-free state lives in [`Session`]; this module maps keys onto it and
//! needs no terminal, so it is unit-tested directly.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::TableState;

use super::theme::Theme;
use crate::config::Config;
use crate::ops::actions::Options;
use crate::ops::journal::Action;
pub use crate::session::{MsgKind, ScanState, Session};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Browse,
    Search,
    /// `session.pending` holds the plan; this is the scroll offset.
    Confirm(u16),
    Help,
}

pub struct App {
    pub session: Session,
    pub theme: Theme,
    pub table: TableState,
    pub mode: Mode,
    pub show_detail: bool,
    /// Rows visible in the table, for page up/down.
    pub page: usize,
    pub quit: bool,
}

impl App {
    pub fn new(cfg: Config, opts: Options, theme: Theme) -> App {
        let mut app = App {
            session: Session::new(cfg, opts),
            theme,
            table: TableState::default(),
            mode: Mode::Browse,
            show_detail: true,
            page: 10,
            quit: false,
        };
        app.sync_table();
        app
    }

    /// Mirror the session's selection into the ratatui table state.
    pub fn sync_table(&mut self) {
        self.table.select(self.session.selected);
    }

    pub fn start_scan(&mut self) {
        self.session.start_scan();
    }

    pub fn poll_scan(&mut self) -> bool {
        let changed = self.session.poll_scan();
        if changed {
            self.sync_table();
        }
        changed
    }

    /// Run a scan synchronously (used by tests).
    pub fn scan_blocking(&mut self) {
        self.session.scan_blocking();
        self.sync_table();
    }

    fn propose(&mut self, action: Option<Action>) {
        match action {
            Some(a) => self.session.propose(a),
            None => self.session.propose_undo(),
        }
        if self.session.pending.is_some() {
            self.mode = Mode::Confirm(0);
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
            Mode::Confirm(scroll) => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    self.mode = Mode::Browse;
                    self.session.confirm_blocking();
                }
                KeyCode::Char('n') | KeyCode::Char('q') | KeyCode::Esc => {
                    self.mode = Mode::Browse;
                    self.session.cancel();
                }
                KeyCode::Char('j') | KeyCode::Down => *scroll = scroll.saturating_add(1),
                KeyCode::Char('k') | KeyCode::Up => *scroll = scroll.saturating_sub(1),
                _ => {}
            },
            Mode::Search => self.on_search_key(key),
            Mode::Browse => self.on_browse_key(key, ctrl),
        }
        self.sync_table();
    }

    fn on_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Browse;
                self.session.clear_query();
            }
            KeyCode::Enter => self.mode = Mode::Browse,
            KeyCode::Backspace => {
                let s = &mut self.session;
                s.query.pop();
                s.refresh_view(None);
            }
            KeyCode::Down => self.session.move_by(1),
            KeyCode::Up => self.session.move_by(-1),
            KeyCode::Char(c) => {
                let q = format!("{}{c}", self.session.query);
                self.session.set_query(q);
            }
            _ => {}
        }
    }

    fn on_browse_key(&mut self, key: KeyEvent, ctrl: bool) {
        let page = self.page.max(1) as isize;
        let s = &mut self.session;
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc => {
                if !s.query.is_empty() {
                    s.clear_query();
                } else if !s.marked.is_empty() {
                    s.marked.clear();
                } else {
                    s.message = None;
                }
            }
            KeyCode::Char('j') | KeyCode::Down => s.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => s.move_by(-1),
            KeyCode::Char('d') if ctrl => s.move_by(page / 2),
            KeyCode::Char('u') if ctrl => s.move_by(-page / 2),
            KeyCode::PageDown => s.move_by(page),
            KeyCode::PageUp => s.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => s.move_to(0),
            KeyCode::Char('G') | KeyCode::End => s.move_to(usize::MAX),
            KeyCode::Char('/') => self.mode = Mode::Search,
            KeyCode::Char('s') => s.cycle_sort(),
            KeyCode::Char('S') => s.reverse_sort(),
            KeyCode::Char('f') => s.cycle_format(),
            KeyCode::Enter | KeyCode::Char('i') => self.show_detail = !self.show_detail,
            KeyCode::Char(' ') => s.toggle_mark(),
            KeyCode::Char('a') => s.toggle_mark_visible(),
            KeyCode::Char('d') => self.propose(Some(Action::Disable)),
            KeyCode::Char('e') => self.propose(Some(Action::Enable)),
            KeyCode::Char('x') | KeyCode::Delete => self.propose(Some(Action::Remove)),
            KeyCode::Char('u') => self.propose(None),
            KeyCode::Char('r') => {
                s.start_scan();
                s.msg(MsgKind::Info, "rescanning…");
            }
            KeyCode::Char('?') => self.mode = Mode::Help,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SortKey;
    use crate::fixtures;
    use crate::model::{Format, Status};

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
        let all = a.session.view.len();
        type_str(&mut a, "/nested");
        assert!(matches!(a.mode, Mode::Search));
        assert_eq!(a.session.view.len(), 1);
        assert_eq!(a.session.selected().unwrap().name, "Nested Synth");
        a.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.session.view.len(), all);
    }

    #[test]
    fn disable_confirm_then_undo() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        type_str(&mut a, "/format:vst3 wobble");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.session.selected().unwrap().format, Format::Vst3);

        a.on_key(key('d'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        // Cancel leaves everything in place.
        a.on_key(key('n'));
        assert!(t.path().join("vst3/Wobble.vst3").exists());

        a.on_key(key('d'));
        a.on_key(key('y'));
        assert!(!t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(a.session.selected().unwrap().status, Status::Disabled);
        assert!(matches!(a.session.message, Some((MsgKind::Ok, _))));

        a.on_key(key('u'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        a.on_key(key('y'));
        assert!(t.path().join("vst3/Wobble.vst3").exists());
        assert_eq!(a.session.selected().unwrap().status, Status::Active);
    }

    #[test]
    fn marks_drive_batch_actions() {
        let t = tempfile::tempdir().unwrap();
        let mut a = app(t.path());
        type_str(&mut a, "/format:clap");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        a.on_key(key('a'));
        assert_eq!(a.session.marked.len(), 3);
        a.on_key(key('d'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        let p = a.session.pending.as_ref().expect("expected confirm");
        assert_eq!(p.plan.steps.len(), 3);
        a.on_key(key('y'));
        assert!(a.session.marked.is_empty());
        assert_eq!(
            a.session
                .plugins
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
        a.session.engine = std::sync::Arc::new(
            crate::ops::actions::Engine::new(&a.session.cfg, Options::default()).with_trash(
                Box::new(crate::ops::trash::DirTrash::new(t.path().join("trash"))),
            ),
        );
        type_str(&mut a, "/nested");
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let before = a.session.plugins.len();
        a.on_key(key('x'));
        assert!(matches!(a.mode, Mode::Confirm(_)));
        let p = a.session.pending.as_ref().expect("expected confirm");
        assert!(p.danger);
        assert!(p.title.contains("trash"));
        a.on_key(key('y'));
        assert_eq!(a.session.plugins.len(), before - 1);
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
        assert_eq!(a.session.sort, SortKey::Vendor);
        a.on_key(key('f'));
        assert_eq!(a.session.format_filter, Some(Format::Vst3));
        a.on_key(key('f'));
        assert_eq!(a.session.format_filter, Some(Format::Clap));
        a.on_key(key('f'));
        assert_eq!(a.session.format_filter, None);
    }
}
