//! Left rail: format filters with live counts, status shortcuts and scan
//! progress. Everything here is also reachable from the keyboard (`f`, `/`).

use gpui::{Entity, IntoElement, SharedString, div, prelude::*, px, relative};
use shush_core::model::Format;
use shush_core::session::ScanState;

use super::section;
use crate::state::AppState;
use crate::theme::Theme;

fn item(
    t: &Theme,
    id: SharedString,
    label: SharedString,
    count: usize,
    dot: Option<gpui::Rgba>,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .mx_2()
        .px_2()
        .h(px(24.))
        .rounded(t.radius)
        .cursor_pointer()
        .when(active, |d| d.bg(t.selection).text_color(t.text))
        .when(!active, |d| {
            let hover = t.selection_dim;
            d.text_color(t.muted).hover(move |s| s.bg(hover))
        })
        .child(div().size(px(6.)).rounded_full().bg(dot.unwrap_or(t.faint)))
        .child(div().flex_1().child(label))
        .child(
            div()
                .text_size(t.text_sm)
                .text_color(t.faint)
                .child(count.to_string()),
        )
}

pub fn render(state: &AppState, entity: &Entity<AppState>, t: &Theme) -> impl IntoElement + use<> {
    let s = &state.session;
    let mut formats = div().flex().flex_col().gap_px().child(section(t, "FORMAT"));

    let all = entity.clone();
    formats = formats.child(
        item(
            t,
            "fmt-all".into(),
            "All".into(),
            s.plugins.len(),
            Some(t.accent),
            s.format_filter.is_none(),
        )
        .on_click(move |_, _, cx| {
            all.update(cx, |st, cx| {
                st.session.set_format_filter(None);
                cx.notify();
            })
        }),
    );
    for f in Format::ALL {
        let n = s.plugins.iter().filter(|p| p.format == f).count();
        if n == 0 {
            continue;
        }
        let e = entity.clone();
        formats = formats.child(
            item(
                t,
                SharedString::from(format!("fmt-{}", f.as_str())),
                f.label().into(),
                n,
                Some(t.format(f)),
                s.format_filter == Some(f),
            )
            .on_click(move |_, _, cx| {
                e.update(cx, |st, cx| {
                    st.session.set_format_filter(Some(f));
                    cx.notify();
                })
            }),
        );
    }

    let mut status = div().flex().flex_col().gap_px().child(section(t, "STATUS"));
    for (label, colour) in [("active", t.ok), ("disabled", t.faint), ("broken", t.error)] {
        let n = s
            .plugins
            .iter()
            .filter(|p| p.status.label() == label)
            .count();
        let query = format!("status:{label}");
        let active = s.query.trim() == query;
        let e = entity.clone();
        status = status.child(
            item(
                t,
                SharedString::from(format!("status-{label}")),
                label.into(),
                n,
                Some(colour),
                active,
            )
            .on_click(move |_, _, cx| {
                let query = query.clone();
                e.update(cx, |st, cx| {
                    if active {
                        st.session.clear_query();
                    } else {
                        st.session.set_query(query);
                    }
                    cx.notify();
                })
            }),
        );
    }

    let scan = match s.scan {
        ScanState::Running { done, total } => {
            let frac = if total == 0 {
                0.
            } else {
                done as f32 / total as f32
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .child(
                    div()
                        .text_size(t.text_sm)
                        .text_color(t.accent)
                        .child(format!("scanning {done}/{total}")),
                )
                .child(
                    div()
                        .h(px(2.))
                        .w_full()
                        .bg(t.border)
                        .child(div().h_full().w(relative(frac)).bg(t.accent)),
                )
        }
        ScanState::Idle => div(),
    };

    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(t.sidebar_w)
        .h_full()
        .bg(t.panel)
        .border_r_1()
        .border_color(t.border)
        .child(formats)
        .child(status)
        .child(div().flex_1())
        .child(scan)
}
