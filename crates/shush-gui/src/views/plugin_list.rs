//! The plugin table: a virtualized `uniform_list`, so thousands of rows cost
//! the same as a screenful.

use std::ops::Range;

use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, Pixels, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};
use shush_core::display;
use shush_core::model::Plugin;
use shush_core::session::ScanState;

use super::root::RootView;
use crate::state::AppState;
use crate::theme::Theme;

const MARK_W: f32 = 18.;
const FMT_W: f32 = 52.;
const VERSION_W: f32 = 96.;
const ARCH_W: f32 = 84.;
const STATUS_W: f32 = 76.;
const SIZE_W: f32 = 76.;

fn fixed(w: f32) -> Div {
    div()
        .w(px(w))
        .flex_shrink_0()
        .overflow_hidden()
        .whitespace_nowrap()
}

/// A flexible column; `weight` sets its share of the free width.
fn grow(weight: f32) -> Div {
    let mut d = div()
        .flex_basis(px(0.))
        .min_w(px(0.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis();
    d.style().flex_grow = Some(weight);
    d
}

pub fn header(t: &Theme) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(t.row_h)
        .px_3()
        .gap_2()
        .border_b_1()
        .border_color(t.border)
        .text_size(t.text_sm)
        .text_color(t.faint)
        .child(fixed(MARK_W))
        .child(grow(3.).child("NAME"))
        .child(grow(2.).child("VENDOR"))
        .child(fixed(FMT_W).child("FMT"))
        .child(fixed(VERSION_W).child("VERSION"))
        .child(fixed(ARCH_W).child("ARCH"))
        .child(fixed(STATUS_W).child("STATUS"))
        .child(fixed(SIZE_W).child("SIZE"))
}

fn row(
    t: &Theme,
    ix: usize,
    p: &Plugin,
    selected: bool,
    marked: bool,
    state: &Entity<AppState>,
) -> AnyElement {
    let dim = p.is_disabled();
    let text = if dim { t.muted } else { t.text };
    let state = state.clone();
    div()
        .id(ix)
        .flex()
        .items_center()
        .h(t.row_h)
        .px_3()
        .gap_2()
        .border_l_2()
        .border_color(if selected { t.accent } else { t.bg })
        .when(selected, |d| d.bg(t.selection))
        .when(!selected, |d| d.hover(|s| s.bg(t.selection_dim)))
        .text_color(text)
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            state.update(cx, |s, cx| {
                s.session.move_to(ix);
                cx.notify();
            })
        })
        .child(
            fixed(MARK_W)
                .text_color(t.mark)
                .child(if marked { "●" } else { "" }),
        )
        .child(
            grow(3.)
                .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(p.name.clone()),
        )
        .child(
            grow(2.)
                .text_color(t.muted)
                .child(p.vendor.clone().unwrap_or_else(|| "—".into())),
        )
        .child(
            fixed(FMT_W)
                .text_color(t.format(p.format))
                .child(p.format.label()),
        )
        .child(fixed(VERSION_W).child(p.version.clone().unwrap_or_else(|| "—".into())))
        .child(fixed(ARCH_W).text_color(t.muted).child(p.arch_label()))
        .child(
            fixed(STATUS_W)
                .text_color(t.status(&p.status))
                .child(p.status.label()),
        )
        .child(
            fixed(SIZE_W)
                .text_color(t.muted)
                .child(display::size(p.size)),
        )
        .into_any_element()
}

fn render_rows(
    this: &mut RootView,
    range: Range<usize>,
    _: &mut Window,
    cx: &mut Context<RootView>,
) -> Vec<AnyElement> {
    let t = Theme::get(cx);
    let entity = this.state.clone();
    let s = &this.state.read(cx).session;
    range
        .filter_map(|ix| {
            let p = s.plugins.get(*s.view.get(ix)?)?;
            Some(row(
                &t,
                ix,
                p,
                s.selected == Some(ix),
                s.marked.contains(&p.id),
                &entity,
            ))
        })
        .collect()
}

pub fn render(
    state: &Entity<AppState>,
    scroll: &UniformListScrollHandle,
    t: &Theme,
    cx: &mut Context<RootView>,
) -> impl IntoElement + use<> {
    let s = &state.read(cx).session;
    let len = s.view.len();
    let empty = if !s.plugins.is_empty() {
        "No plugins match the current filter. Esc clears the search."
    } else if let ScanState::Running { .. } = s.scan {
        "Scanning…"
    } else {
        "No plugins found. Check the scan paths in your config."
    };
    let body: AnyElement = if len == 0 {
        div()
            .p_4()
            .text_color(t.muted)
            .child(empty)
            .into_any_element()
    } else {
        uniform_list("plugins", len, cx.processor(render_rows))
            .track_scroll(scroll)
            .flex_1()
            .into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .bg(t.bg)
        .child(header(t))
        .child(body)
}

/// Rows that fit in a window of this height, for page movement.
pub fn page_rows(window_h: Pixels, t: &Theme) -> usize {
    let chrome = t.bar_h * 2. + t.row_h;
    (((window_h - chrome) / t.row_h).floor() as usize).max(1)
}
