//! Bottom bar: the last message on the left, key hints for the current mode
//! on the right.

use gpui::{IntoElement, div, prelude::*, px};

use super::hint;
use crate::state::AppState;
use crate::theme::Theme;

pub fn render(state: &AppState, t: &Theme) -> impl IntoElement + use<> {
    let hints: &[(&str, &str)] = match state.key_mode() {
        "Search" => &[
            ("type", "filter"),
            ("↑↓", "move"),
            ("enter", "keep"),
            ("esc", "clear"),
        ],
        "Confirm" => &[("y", "confirm"), ("n", "cancel"), ("j k", "scroll")],
        "Help" => &[("any key", "close")],
        _ => &[
            ("/", "search"),
            ("space", "mark"),
            ("d", "disable"),
            ("e", "enable"),
            ("x", "trash"),
            ("u", "undo"),
            ("?", "help"),
        ],
    };
    let mut right = div().flex().gap_3().flex_shrink_0();
    for (k, w) in hints {
        right = right.child(hint(t, k, w));
    }
    let msg = match &state.session.message {
        Some((kind, text)) => div()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_color(t.message(*kind))
            .child(text.clone()),
        None => div().flex_1(),
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_4()
        .h(t.bar_h)
        .px_3()
        .bg(t.panel)
        .border_t_1()
        .border_color(t.border)
        .text_size(t.text_sm)
        .child(msg)
        .child(right)
}
