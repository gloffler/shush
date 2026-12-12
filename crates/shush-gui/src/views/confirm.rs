//! Confirmation dialog: lists exactly which files move where before anything
//! happens. Removal gets a red frame.

use gpui::{IntoElement, div, prelude::*, px, rgba};

use super::hint;
use crate::state::AppState;
use crate::theme::Theme;

/// Full-window overlay with a dimmed backdrop.
pub fn backdrop(content: impl IntoElement) -> impl IntoElement {
    div()
        .id("backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x000000b0))
        .occlude()
        .child(content)
}

pub fn render(state: &AppState, t: &Theme) -> Option<impl IntoElement + use<>> {
    let p = state.session.pending.as_ref()?;
    let frame = if p.danger { t.error } else { t.warn };

    let mut lines: Vec<gpui::AnyElement> = Vec::new();
    for step in &p.plan.steps {
        for (i, l) in step.to_string().lines().enumerate() {
            lines.push(if i == 0 {
                div()
                    .pt_2()
                    .text_color(t.text)
                    .child(l.to_string())
                    .into_any_element()
            } else {
                div()
                    .text_color(t.muted)
                    .child(l.to_string())
                    .into_any_element()
            });
        }
    }
    for note in &p.plan.notes {
        lines.push(
            div()
                .pt_2()
                .text_color(t.warn)
                .child(format!("note: {note}"))
                .into_any_element(),
        );
    }
    for (name, why) in &p.plan.skipped {
        lines.push(
            div()
                .pt_2()
                .text_color(t.faint)
                .child(format!("skip {name}: {why}"))
                .into_any_element(),
        );
    }
    let scroll = state.confirm_scroll.min(lines.len().saturating_sub(1));
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .px_4()
        .children(lines.into_iter().skip(scroll));

    Some(backdrop(
        div()
            .flex()
            .flex_col()
            .w(px(760.))
            .max_h(gpui::relative(0.8))
            .bg(t.raised)
            .border_1()
            .border_color(frame)
            .rounded(t.radius)
            .child(
                div()
                    .px_4()
                    .pt_3()
                    .text_size(t.text_lg)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(frame)
                    .child(p.title.clone()),
            )
            .child(
                div()
                    .px_4()
                    .pt_1()
                    .text_color(t.muted)
                    .child("These exact file operations will be performed:"),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .justify_end()
                    .px_4()
                    .py_3()
                    .mt_2()
                    .border_t_1()
                    .border_color(t.border)
                    .child(hint(t, "j k", "scroll"))
                    .child(hint(t, "n esc", "cancel"))
                    .child(hint(t, "y enter", "confirm")),
            ),
    ))
}
