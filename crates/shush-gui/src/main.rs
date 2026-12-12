//! shush-gui: a native, keyboard-first desktop frontend for shush.
//!
//!     shush-gui [--config PATH] [--dry-run]
//!
//! Uses the same config, cache, journal and disabled dir as the CLI/TUI, so
//! both can be used side by side.

mod keybindings;
mod state;
mod theme;
mod views;

use std::path::PathBuf;
use std::process::ExitCode;

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use shush_core::config::Config;
use shush_core::ops::actions::Options;

use state::AppState;
use theme::Theme;
use views::root::RootView;

struct Args {
    config: Option<PathBuf>,
    dry_run: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        config: None,
        dry_run: false,
    };
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--dry-run") => args.dry_run = true,
            Some("--config") => {
                args.config = Some(it.next().ok_or("--config needs a path")?.into());
            }
            Some("-h" | "--help") => {
                println!("usage: shush-gui [--config PATH] [--dry-run]");
                std::process::exit(0);
            }
            _ => return Err(format!("unexpected argument {}", a.to_string_lossy())),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("shush-gui: {e}");
            return ExitCode::FAILURE;
        }
    };
    let cfg = match Config::load(args.config.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("shush-gui: {e:#}");
            return ExitCode::FAILURE;
        }
    };
    let opts = Options {
        dry_run: args.dry_run,
        force_copy: std::env::var_os("SHUSH_FORCE_COPY").is_some(),
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.set_global(Theme::dark());
        keybindings::register(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();

        let bounds = Bounds::centered(None, size(px(1320.), px(820.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("shush".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let state = cx.new(|_| AppState::new(cfg, opts));
                state.update(cx, |s, cx| s.start_scan(cx));
                cx.new(|cx| RootView::new(state, window, cx))
            },
        )
        .detach();
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
