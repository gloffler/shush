//! Right pane: everything known about the selected plugin.

use gpui::{Div, IntoElement, SharedString, div, prelude::*, px};
use shush_core::display;
use shush_core::model::Status;

use super::section;
use crate::state::AppState;
use crate::theme::Theme;

fn kv(t: &Theme, key: &'static str, val: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .gap_2()
        .px_3()
        .py(px(2.))
        .child(
            div()
                .w(px(76.))
                .flex_shrink_0()
                .text_color(t.faint)
                .child(key),
        )
        .child(div().flex_1().min_w(px(0.)).child(val.into()))
}

pub fn render(state: &AppState, t: &Theme) -> impl IntoElement + use<> {
    let pane = div()
        .id("detail")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(t.detail_w)
        .h_full()
        .overflow_y_scroll()
        .bg(t.panel)
        .border_l_1()
        .border_color(t.border);
    let Some(p) = state.session.selected() else {
        return pane.child(div().p_3().text_color(t.faint).child("Nothing selected"));
    };
    let none = || "—".to_string();
    let mut pane = pane
        .child(
            div()
                .px_3()
                .pt_3()
                .text_size(t.text_lg)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(p.name.clone()),
        )
        .child(
            div()
                .px_3()
                .pb_2()
                .flex()
                .gap_2()
                .text_size(t.text_sm)
                .child(div().text_color(t.format(p.format)).child(p.format.label()))
                .child(
                    div()
                        .text_color(t.status(&p.status))
                        .child(p.status.label()),
                )
                .child(div().text_color(t.muted).child(p.scope.to_string()))
                .when(p.bridged, |d| {
                    d.child(div().text_color(t.warn).child("bridged"))
                }),
        )
        .child(section(t, "PLUGIN"))
        .child(kv(t, "vendor", p.vendor.clone().unwrap_or_else(none)))
        .child(kv(t, "version", p.version.clone().unwrap_or_else(none)))
        .child(kv(t, "arch", p.arch_label()))
        .child(kv(
            t,
            "platform",
            p.platforms
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(", "),
        ))
        .when(!p.categories.is_empty(), |d| {
            d.child(kv(t, "category", p.categories.join(", ")))
        })
        .child(kv(t, "uid", p.uid.clone().unwrap_or_else(none)))
        .child(kv(t, "id", p.id.clone()))
        .child(section(t, "FILES"))
        .child(kv(t, "path", p.path.display().to_string()))
        .when(p.original_path != p.path, |d| {
            d.child(kv(t, "original", p.original_path.display().to_string()))
        })
        .child(kv(t, "size", display::size(p.size)))
        .child(kv(t, "modified", display::date(p.mtime)))
        .child(kv(
            t,
            "hash",
            p.hash
                .as_deref()
                .map(|h| h[..h.len().min(16)].to_string())
                .unwrap_or_else(none),
        ));
    if let Status::Broken { reason } = &p.status {
        pane = pane
            .child(section(t, "PROBLEM"))
            .child(div().px_3().text_color(t.error).child(reason.clone()));
    }
    if !p.notes.is_empty() {
        pane = pane.child(section(t, "NOTES"));
        for n in &p.notes {
            pane = pane.child(div().px_3().py(px(2.)).text_color(t.muted).child(n.clone()));
        }
    }
    pane.child(div().h_3())
}
