//! Root view: layout, focus, key context and action handlers. Every handler
//! is a thin call into [`AppState`] / the core session.

use gpui::{
    Context, Entity, FocusHandle, IntoElement, KeyDownEvent, Render, ScrollStrategy, Subscription,
    UniformListScrollHandle, Window, div, prelude::*,
};
use shush_core::ops::journal::Action;

use super::{command_bar, confirm, detail, help, plugin_list, sidebar, status_bar};
use crate::keybindings::*;
use crate::state::{AppState, Mode};
use crate::theme::Theme;

pub struct RootView {
    pub state: Entity<AppState>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _observe: Subscription,
}

impl RootView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let _observe = cx.observe(&state, |_, _, cx| cx.notify());
        RootView {
            state,
            focus,
            scroll: UniformListScrollHandle::new(),
            _observe,
        }
    }

    /// Update state, then keep the selected row in view.
    fn with_state(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AppState, &mut Context<AppState>),
    ) {
        self.state.update(cx, |s, cx| {
            f(s, cx);
            cx.notify();
        });
        if let Some(ix) = self.state.read(cx).session.selected {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    fn confirming(&self, cx: &Context<Self>) -> bool {
        self.state.read(cx).session.pending.is_some()
    }

    fn page(&self, window: &Window, cx: &Context<Self>) -> isize {
        plugin_list::page_rows(window.viewport_size().height, &Theme::get(cx)) as isize
    }

    fn move_by(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.confirming(cx) {
            self.with_state(cx, |s, _| {
                s.confirm_scroll = s.confirm_scroll.saturating_add_signed(delta)
            });
        } else {
            self.with_state(cx, |s, _| s.session.move_by(delta));
        }
    }

    // ---- key handling -----------------------------------------------------

    /// Keys no binding claimed: typing in search, any key closing help.
    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mode = self.state.read(cx).key_mode();
        match mode {
            "Help" => {
                self.with_state(cx, |s, _| s.mode = Mode::Browse);
                cx.stop_propagation();
            }
            "Search" => {
                let m = ev.keystroke.modifiers;
                if m.control || m.platform {
                    return;
                }
                if let Some(ch) = ev.keystroke.key_char.as_deref()
                    && !ch.chars().any(char::is_control)
                {
                    let q = format!("{}{ch}", self.state.read(cx).session.query);
                    self.with_state(cx, |s, _| s.session.set_query(q));
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn register_actions(
        &self,
        el: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        el.on_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &HalfPageDown, w, cx| {
                let n = this.page(w, cx) / 2;
                this.move_by(n, cx)
            }))
            .on_action(cx.listener(|this, _: &HalfPageUp, w, cx| {
                let n = this.page(w, cx) / 2;
                this.move_by(-n, cx)
            }))
            .on_action(cx.listener(|this, _: &PageDown, w, cx| {
                let n = this.page(w, cx);
                this.move_by(n, cx)
            }))
            .on_action(cx.listener(|this, _: &PageUp, w, cx| {
                let n = this.page(w, cx);
                this.move_by(-n, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Top, _, cx| {
                    this.with_state(cx, |s, _| s.session.move_to(0))
                }),
            )
            .on_action(cx.listener(|this, _: &Bottom, _, cx| {
                this.with_state(cx, |s, _| s.session.move_to(usize::MAX))
            }))
            .on_action(cx.listener(|this, _: &ToggleMark, _, cx| {
                this.with_state(cx, |s, _| s.session.toggle_mark())
            }))
            .on_action(cx.listener(|this, _: &MarkAll, _, cx| {
                this.with_state(cx, |s, _| s.session.toggle_mark_visible())
            }))
            .on_action(cx.listener(|this, _: &Disable, _, cx| {
                this.with_state(cx, |s, cx| s.propose(Some(Action::Disable), cx))
            }))
            .on_action(cx.listener(|this, _: &Enable, _, cx| {
                this.with_state(cx, |s, cx| s.propose(Some(Action::Enable), cx))
            }))
            .on_action(cx.listener(|this, _: &Remove, _, cx| {
                this.with_state(cx, |s, cx| s.propose(Some(Action::Remove), cx))
            }))
            .on_action(
                cx.listener(|this, _: &Undo, _, cx| {
                    this.with_state(cx, |s, cx| s.propose(None, cx))
                }),
            )
            .on_action(
                cx.listener(|this, _: &Rescan, _, cx| this.with_state(cx, |s, cx| s.rescan(cx))),
            )
            .on_action(cx.listener(|this, _: &CycleSort, _, cx| {
                this.with_state(cx, |s, _| s.session.cycle_sort())
            }))
            .on_action(cx.listener(|this, _: &ReverseSort, _, cx| {
                this.with_state(cx, |s, _| s.session.reverse_sort())
            }))
            .on_action(cx.listener(|this, _: &CycleFormat, _, cx| {
                this.with_state(cx, |s, _| s.session.cycle_format())
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, _, cx| {
                this.with_state(cx, |s, _| s.mode = Mode::Search)
            }))
            .on_action(cx.listener(|this, _: &ToggleDetail, _, cx| {
                this.with_state(cx, |s, _| s.show_detail = !s.show_detail)
            }))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| {
                this.with_state(cx, |s, _| s.mode = Mode::Help)
            }))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                this.with_state(cx, |s, _| {
                    let mut q = s.session.query.clone();
                    q.pop();
                    s.session.set_query(q);
                })
            }))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                this.with_state(cx, |s, cx| {
                    if s.session.pending.is_some() {
                        s.confirm(cx);
                    } else {
                        // Enter in search keeps the query.
                        s.mode = Mode::Browse;
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &Cancel, _, cx| {
                this.with_state(cx, |s, cx| {
                    if s.session.pending.is_some() {
                        s.cancel(cx);
                    } else if s.mode == Mode::Search {
                        s.mode = Mode::Browse;
                        s.session.clear_query();
                    } else if !s.session.query.is_empty() {
                        s.session.clear_query();
                    } else if !s.session.marked.is_empty() {
                        s.session.marked.clear();
                    } else {
                        s.session.message = None;
                    }
                })
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
    }
}

impl Render for RootView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let entity = self.state.clone();
        let state = self.state.read(cx);
        let key_context = match state.key_mode() {
            "Search" => "Shush Search",
            "Confirm" => "Shush Confirm",
            "Help" => "Shush Help",
            _ => "Shush Browse",
        };
        let show_detail = state.show_detail;
        let help = state.mode == Mode::Help;

        let side = sidebar::render(state, &entity, &t);
        let top = command_bar::render(state, &t);
        let bottom = status_bar::render(state, &t);
        let info = show_detail.then(|| detail::render(state, &t));
        let dialog = confirm::render(state, &t);
        let list = plugin_list::render(&entity, &self.scroll, &t, cx);

        let root = div()
            .id("shush")
            .key_context(key_context)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down));
        self.register_actions(root, cx)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .font_family(t.font)
            .text_size(t.text_md)
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(side)
                    .child(list)
                    .children(info),
            )
            .child(bottom)
            .children(dialog)
            .when(help, |d| d.child(help::render(&t)))
    }
}
