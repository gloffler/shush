//! `?` overlay, generated from the key table in `keybindings.rs`.

use gpui::{IntoElement, div, prelude::*, px};

use super::confirm::backdrop;
use crate::keybindings::HELP;
use crate::theme::Theme;

pub fn render(t: &Theme) -> impl IntoElement + use<> {
    let mut rows = div().flex().flex_col().gap_1().px_4().py_3();
    for e in HELP {
        rows = rows.child(
            div()
                .flex()
                .gap_4()
                .child(div().w(px(140.)).text_color(t.accent).child(e.keys))
                .child(div().text_color(t.text).child(e.what)),
        );
    }
    backdrop(
        div()
            .flex()
            .flex_col()
            .w(px(520.))
            .bg(t.raised)
            .border_1()
            .border_color(t.accent)
            .rounded(t.radius)
            .child(
                div()
                    .px_4()
                    .pt_3()
                    .text_size(t.text_lg)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Keys"),
            )
            .child(rows)
            .child(
                div()
                    .px_4()
                    .pb_3()
                    .text_color(t.faint)
                    .child("Plugin binaries are never loaded or executed. Every move is journaled; u undoes it."),
            ),
    )
}
