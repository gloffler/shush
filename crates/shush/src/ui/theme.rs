//! Colors. Only the 16 named ANSI colors and text modifiers are used, so the
//! terminal's own palette decides the actual shades and both dark and light
//! themes stay readable. No backgrounds are hard-coded; the selection uses
//! reverse video.

use ratatui::style::{Color, Modifier, Style};

use crate::config::ThemeName;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub title: Style,
    pub header: Style,
    pub selected: Style,
    pub dim: Style,
    pub accent: Style,
    pub key: Style,
    pub ok: Style,
    pub warn: Style,
    pub err: Style,
    pub marked: Style,
    pub border: Style,
}

impl Theme {
    pub fn new(name: ThemeName, no_color: bool) -> Theme {
        if no_color || name == ThemeName::Mono {
            Theme::mono()
        } else {
            Theme::auto()
        }
    }

    pub fn auto() -> Theme {
        let s = Style::new();
        Theme {
            title: s.add_modifier(Modifier::BOLD),
            header: s.fg(Color::Blue).add_modifier(Modifier::BOLD),
            selected: s.add_modifier(Modifier::REVERSED),
            dim: s.add_modifier(Modifier::DIM),
            accent: s.fg(Color::Cyan),
            key: s.fg(Color::Magenta).add_modifier(Modifier::BOLD),
            ok: s.fg(Color::Green),
            warn: s.fg(Color::Yellow),
            err: s.fg(Color::Red).add_modifier(Modifier::BOLD),
            marked: s.fg(Color::Magenta).add_modifier(Modifier::BOLD),
            border: s.add_modifier(Modifier::DIM),
        }
    }

    pub fn mono() -> Theme {
        let s = Style::new();
        Theme {
            title: s.add_modifier(Modifier::BOLD),
            header: s.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            selected: s.add_modifier(Modifier::REVERSED),
            dim: s.add_modifier(Modifier::DIM),
            accent: s,
            key: s.add_modifier(Modifier::BOLD),
            ok: s,
            warn: s.add_modifier(Modifier::ITALIC),
            err: s.add_modifier(Modifier::BOLD),
            marked: s.add_modifier(Modifier::BOLD),
            border: s,
        }
    }
}
