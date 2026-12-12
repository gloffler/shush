//! Palette, spacing and type tokens. Dark, high-contrast, low-noise: hairline
//! borders instead of shadows, one accent colour for focus and selection, and
//! colour only where it carries meaning (status, format, danger).

use gpui::{App, Global, Pixels, Rgba, px, rgb};
use shush_core::model::{Format, Status};
use shush_core::session::MsgKind;

#[derive(Clone, Copy)]
pub struct Theme {
    // Surfaces
    pub bg: Rgba,
    pub panel: Rgba,
    pub raised: Rgba,
    pub border: Rgba,
    pub selection: Rgba,
    pub selection_dim: Rgba,
    // Text
    pub text: Rgba,
    pub muted: Rgba,
    pub faint: Rgba,
    // Meaning
    pub accent: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    pub error: Rgba,
    pub mark: Rgba,
    // Type
    pub font: &'static str,
    pub text_sm: Pixels,
    pub text_md: Pixels,
    pub text_lg: Pixels,
    // Layout
    pub row_h: Pixels,
    pub bar_h: Pixels,
    pub sidebar_w: Pixels,
    pub detail_w: Pixels,
    pub radius: Pixels,
}

impl Global for Theme {}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            bg: rgb(0x0b0c0e),
            panel: rgb(0x101216),
            raised: rgb(0x16191e),
            border: rgb(0x1f232a),
            selection: rgb(0x14323b),
            selection_dim: rgb(0x1a1e24),
            text: rgb(0xe6e8eb),
            muted: rgb(0x8b929c),
            faint: rgb(0x555c66),
            accent: rgb(0x4cc9e0),
            ok: rgb(0x5fd38d),
            warn: rgb(0xf2c14e),
            error: rgb(0xff6b6b),
            mark: rgb(0xd68cff),
            font: if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "DejaVu Sans Mono"
            },
            text_sm: px(11.),
            text_md: px(12.5),
            text_lg: px(14.),
            row_h: px(24.),
            bar_h: px(28.),
            sidebar_w: px(184.),
            detail_w: px(360.),
            radius: px(4.),
        }
    }

    pub fn get(cx: &App) -> Theme {
        *cx.global::<Theme>()
    }

    pub fn status(&self, s: &Status) -> Rgba {
        match s {
            Status::Active => self.ok,
            Status::Disabled => self.faint,
            Status::Broken { .. } => self.error,
        }
    }

    pub fn message(&self, k: MsgKind) -> Rgba {
        match k {
            MsgKind::Info => self.muted,
            MsgKind::Ok => self.ok,
            MsgKind::Warn => self.warn,
            MsgKind::Error => self.error,
        }
    }

    /// Desaturated per-format tag colours.
    pub fn format(&self, f: Format) -> Rgba {
        match f {
            Format::Vst3 => rgb(0x7aa2f7),
            Format::Clap => rgb(0xe0a370),
            Format::Vst2 => rgb(0x9aa5b1),
            Format::Au => rgb(0xb48ead),
            Format::Lv2 => rgb(0x8fbf8f),
        }
    }
}
