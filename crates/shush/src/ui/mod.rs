//! Terminal UI: ratatui + crossterm.

pub mod app;
pub mod draw;
pub mod theme;

use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event};

use crate::config::Config;
use crate::ops::actions::Options;
use app::{App, ScanState};
use theme::Theme;

pub fn run(cfg: Config, opts: Options, no_color: bool) -> Result<()> {
    let theme = Theme::new(cfg.theme, no_color);
    let mut app = App::new(cfg, opts, theme);
    app.start_scan();
    // ratatui::run sets up the terminal, installs a panic hook that restores
    // it, and restores it again on return.
    ratatui::run(|terminal| -> Result<()> {
        let mut dirty = true;
        while !app.quit {
            if app.poll_scan() {
                dirty = true;
            }
            if dirty {
                terminal.draw(|f| draw::draw(f, &mut app))?;
                dirty = false;
            }
            let timeout = match app.session.scan {
                ScanState::Running { .. } => Duration::from_millis(50),
                ScanState::Idle => Duration::from_millis(250),
            };
            if event::poll(timeout)? {
                match event::read()? {
                    Event::Key(k) => app.on_key(k),
                    Event::Resize(..) => {}
                    _ => continue,
                }
                dirty = true;
            }
        }
        Ok(())
    })
}
