//! Reactive UI state: a gpui entity around the core [`Session`].
//!
//! All blocking work leaves the UI thread. Scans run on a core-owned thread
//! and stream messages back through a channel. Plans execute on gpui's
//! background executor. Each result lands in an `update` that calls
//! `cx.notify()`, so views re-render only when state changed.

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::Context;
use shush_core::config::Config;
use shush_core::ops::actions::Options;
use shush_core::ops::journal::Action;
use shush_core::session::{MsgKind, ScanMsg, Session, spawn_scan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Browse,
    Search,
    Help,
}

pub struct AppState {
    pub session: Session,
    pub mode: Mode,
    pub show_detail: bool,
    /// Scroll offset of the confirm dialog, in lines.
    pub confirm_scroll: usize,
    /// A plan is executing in the background.
    pub busy: bool,
}

impl AppState {
    pub fn new(cfg: Config, opts: Options) -> AppState {
        AppState {
            session: Session::new(cfg, opts),
            mode: Mode::Browse,
            show_detail: true,
            confirm_scroll: 0,
            busy: false,
        }
    }

    /// The key context identifier for the current mode.
    pub fn key_mode(&self) -> &'static str {
        if self.session.pending.is_some() {
            return "Confirm";
        }
        match self.mode {
            Mode::Browse => "Browse",
            Mode::Search => "Search",
            Mode::Help => "Help",
        }
    }

    // ---- scanning ---------------------------------------------------------

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        let Some((cfg, cache)) = self.session.begin_scan() else {
            return; // queued behind the running scan
        };
        let (tx, mut rx) = mpsc::unbounded();
        spawn_scan(cfg, cache, move |msg| {
            let _ = tx.unbounded_send(msg);
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let done = matches!(msg, ScanMsg::Done(_));
                let again = this.update(cx, |s, cx| {
                    let again = s.session.on_scan_msg(msg);
                    cx.notify();
                    again
                })?;
                if done {
                    if again {
                        this.update(cx, |s, cx| s.start_scan(cx))?;
                    }
                    return anyhow::Ok(());
                }
            }
            // The scan thread dropped its sender without reporting Done.
            this.update(cx, |s, cx| {
                s.session.on_scan_lost();
                cx.notify();
            })
        })
        .detach();
    }

    // ---- actions ----------------------------------------------------------

    /// Plan `action` (or undo, for `None`). The plan waits for confirmation.
    pub fn propose(&mut self, action: Option<Action>, cx: &mut Context<Self>) {
        if self.busy {
            self.session
                .msg(MsgKind::Warn, "still working on the last operation");
        } else {
            match action {
                Some(a) => self.session.propose(a),
                None => self.session.propose_undo(),
            }
            self.confirm_scroll = 0;
        }
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.session.cancel();
        cx.notify();
    }

    /// Execute the pending plan on the background executor, then reflect the
    /// report and rescan to confirm it on disk.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = self.session.take_confirmed() else {
            return;
        };
        self.busy = true;
        let n = plan.steps.len();
        self.session.msg(
            MsgKind::Info,
            format!("working on {n} operation{}…", if n == 1 { "" } else { "s" }),
        );
        cx.notify();
        let engine = self.session.engine.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { engine.execute(&plan) })
                .await;
            this.update(cx, |s, cx| {
                s.busy = false;
                s.session.finish_execute(outcome);
                s.start_scan(cx);
                cx.notify();
            })
        })
        .detach();
    }

    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        self.session.msg(MsgKind::Info, "rescanning…");
        self.start_scan(cx);
        cx.notify();
    }
}
