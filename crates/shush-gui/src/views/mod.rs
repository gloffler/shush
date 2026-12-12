//! Panels of the main window. The root view owns focus, key handling and the
//! state entity; every other panel is a plain render function of
//! [`AppState`](crate::state::AppState), so no panel holds state of its own.

pub mod command_bar;
pub mod confirm;
pub mod detail;
pub mod help;
pub mod plugin_list;
pub mod root;
pub mod sidebar;
pub mod status_bar;

use gpui::{Div, IntoElement, ParentElement, Styled, div};

use crate::theme::Theme;

/// Small uppercase section label.
pub fn section(t: &Theme, label: &'static str) -> Div {
    div()
        .px_3()
        .pt_3()
        .pb_1()
        .text_size(t.text_sm)
        .text_color(t.faint)
        .child(label)
}

/// A key cap followed by what it does, for hint bars.
pub fn hint(t: &Theme, key: &'static str, what: &'static str) -> impl IntoElement {
    div()
        .flex()
        .gap_1()
        .child(div().text_color(t.accent).child(key))
        .child(div().text_color(t.muted).child(what))
}
