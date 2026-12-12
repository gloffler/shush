//! Top bar: wordmark, the `/` search line, and view facts (counts, sort,
//! filter, dry run).

use gpui::{IntoElement, div, prelude::*, px};

use crate::state::{AppState, Mode};
use crate::theme::Theme;

pub fn render(state: &AppState, t: &Theme) -> impl IntoElement + use<> {
    let s = &state.session;
    let searching = state.mode == Mode::Search;

    let search = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w(px(0.))
        .h(px(20.))
        .px_2()
        .gap_1()
        .rounded(t.radius)
        .border_1()
        .border_color(if searching { t.accent } else { t.border })
        .bg(t.bg)
        .child(div().text_color(t.accent).child("/"))
        .child(if s.query.is_empty() && !searching {
            div()
                .text_color(t.faint)
                .child("search   name: vendor: format: status: arch: path:")
        } else {
            div().text_color(t.text).child(s.query.clone())
        })
        .when(searching, |d| {
            d.child(div().w(px(7.)).h(px(14.)).bg(t.accent))
        });

    let mut facts = div()
        .flex()
        .items_center()
        .gap_3()
        .flex_shrink_0()
        .text_color(t.muted)
        .child(format!("{} plugins", s.plugins.len()));
    if s.view.len() != s.plugins.len() {
        facts = facts.child(format!("{} shown", s.view.len()));
    }
    if !s.marked.is_empty() {
        facts = facts.child(
            div()
                .text_color(t.mark)
                .child(format!("{} marked", s.marked.len())),
        );
    }
    facts = facts.child(format!(
        "sort {} {}",
        s.sort.as_str(),
        if s.sort_desc { "↓" } else { "↑" }
    ));
    if s.engine.opts.dry_run {
        facts = facts.child(div().text_color(t.warn).child("DRY RUN"));
    }

    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .h(t.bar_h + px(8.))
        .px_3()
        .bg(t.panel)
        .border_b_1()
        .border_color(t.border)
        .child(
            div()
                .w(t.sidebar_w - px(24.))
                .flex_shrink_0()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.text)
                .child("shush"),
        )
        .child(search)
        .child(facts)
}
