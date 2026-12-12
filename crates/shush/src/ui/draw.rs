//! Rendering. Pure function of `App` state.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, Wrap};

use super::app::{App, Mode, MsgKind, ScanState};
use crate::display;
use crate::model::{Plugin, Status};

pub fn draw(f: &mut Frame, app: &mut App) {
    let searching = matches!(app.mode, Mode::Search) || !app.session.query.is_empty();
    let [top, main, search, msg, hints] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(u16::from(searching)),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(f.area());

    draw_top(f, app, top);

    if app.show_detail {
        let wide = main.width >= 110;
        let dir = if wide {
            Direction::Horizontal
        } else {
            Direction::Vertical
        };
        let [table, detail] = Layout::default()
            .direction(dir)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .areas(main);
        draw_table(f, app, table);
        draw_detail(f, app, detail);
    } else {
        draw_table(f, app, main);
    }

    if searching {
        let cursor = if matches!(app.mode, Mode::Search) {
            "█"
        } else {
            ""
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("/", app.theme.key),
                Span::raw(app.session.query.clone()),
                Span::raw(cursor),
                Span::styled(
                    "   fields: name: vendor: format: version: arch: status: path: scope:",
                    app.theme.dim,
                ),
            ])),
            search,
        );
    }

    if let Some((kind, text)) = &app.session.message {
        let style = match kind {
            MsgKind::Info => app.theme.dim,
            MsgKind::Ok => app.theme.ok,
            MsgKind::Warn => app.theme.warn,
            MsgKind::Error => app.theme.err,
        };
        f.render_widget(Paragraph::new(Span::styled(text.clone(), style)), msg);
    }

    draw_hints(f, app, hints);

    match &app.mode {
        Mode::Help => draw_help(f, app),
        Mode::Confirm(_) => draw_confirm(f, app),
        _ => {}
    }
}

fn draw_top(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let mut spans = vec![
        Span::styled(" shush ", t.title),
        Span::styled("│ ", t.dim),
        Span::raw(format!("{} plugins", app.session.plugins.len())),
    ];
    if app.session.view.len() != app.session.plugins.len() {
        spans.push(Span::raw(format!(" · {} shown", app.session.view.len())));
    }
    if !app.session.marked.is_empty() {
        spans.push(Span::styled(
            format!(" · {} marked", app.session.marked.len()),
            t.marked,
        ));
    }
    spans.push(Span::styled(" │ sort: ", t.dim));
    spans.push(Span::raw(format!(
        "{} {}",
        app.session.sort.as_str(),
        if app.session.sort_desc { "↓" } else { "↑" }
    )));
    spans.push(Span::styled(" │ format: ", t.dim));
    spans.push(Span::raw(
        app.session
            .format_filter
            .map_or("all", |f| f.label())
            .to_string(),
    ));
    if app.session.engine.opts.dry_run {
        spans.push(Span::styled(" │ DRY RUN", t.warn));
    }
    if let ScanState::Running { done, total } = app.session.scan {
        spans.push(Span::styled(
            format!(" │ ⟳ scanning {done}/{total}"),
            t.accent,
        ));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn status_cell(p: &Plugin, app: &App) -> Cell<'static> {
    let t = &app.theme;
    let (label, style) = match &p.status {
        Status::Active => ("active", t.ok),
        Status::Disabled => ("disabled", t.dim),
        Status::Broken { .. } => ("broken", t.err),
    };
    Cell::from(Span::styled(label, style))
}

fn draw_table(f: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme;
    let header = Row::new(
        [
            "", "Name", "Vendor", "Fmt", "Version", "Arch", "Status", "Size",
        ]
        .into_iter()
        .map(|h| Cell::from(h).style(t.header)),
    );
    let rows: Vec<Row> = app
        .session
        .view
        .iter()
        .map(|&i| {
            let p = &app.session.plugins[i];
            let marked = app.session.marked.contains(&p.id);
            let dim = if p.is_disabled() { t.dim } else { Style::new() };
            Row::new(vec![
                Cell::from(Span::styled(if marked { "●" } else { " " }, t.marked)),
                Cell::from(p.name.clone()),
                Cell::from(p.vendor.clone().unwrap_or_else(|| "—".into())),
                Cell::from(p.format.label()),
                Cell::from(p.version.clone().unwrap_or_else(|| "—".into())),
                Cell::from(p.arch_label()),
                status_cell(p, app),
                Cell::from(display::size(p.size)),
            ])
            .style(dim)
        })
        .collect();
    let widths = [
        Constraint::Length(1),
        Constraint::Fill(3),
        Constraint::Fill(2),
        Constraint::Length(4),
        Constraint::Length(10),
        Constraint::Length(9),
        Constraint::Length(8),
        Constraint::Length(9),
    ];
    let block = Block::bordered()
        .border_style(t.border)
        .title(Span::styled(" Plugins ", t.title));
    app.page = area.height.saturating_sub(3) as usize;
    let empty = app.session.view.is_empty();
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .column_spacing(1)
        .row_highlight_style(t.selected);
    f.render_stateful_widget(table, area, &mut app.table);
    if empty {
        let msg = if app.session.plugins.is_empty() {
            match app.session.scan {
                ScanState::Running { .. } => "scanning…",
                ScanState::Idle => "no plugins found (check the scan paths in your config)",
            }
        } else {
            "no plugins match the current filter (Esc clears the search)"
        };
        let inner = Rect {
            y: area.y + 2,
            height: 1,
            x: area.x + 2,
            width: area.width.saturating_sub(4),
        };
        f.render_widget(Paragraph::new(Span::styled(msg, t.dim)), inner);
    }
}

fn kv(key: &str, val: impl Into<String>, app: &App) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<10}"), app.theme.dim),
        Span::raw(val.into()),
    ])
}

fn draw_detail(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let block = Block::bordered()
        .border_style(t.border)
        .title(Span::styled(" Details ", t.title));
    let Some(p) = app.session.selected() else {
        f.render_widget(block, area);
        return;
    };
    let mut lines = vec![
        Line::from(Span::styled(p.name.clone(), t.title)),
        Line::raw(""),
        kv(
            "Vendor",
            p.vendor.clone().unwrap_or_else(|| "—".into()),
            app,
        ),
        kv(
            "Version",
            p.version.clone().unwrap_or_else(|| "—".into()),
            app,
        ),
        kv("Format", p.format.label(), app),
    ];
    let status = match &p.status {
        Status::Broken { reason } => Line::from(vec![
            Span::styled(format!("{:<10}", "Status"), t.dim),
            Span::styled(format!("broken: {reason}"), t.err),
        ]),
        s => kv("Status", s.label(), app),
    };
    lines.push(status);
    let platforms: Vec<String> = p.platforms.iter().map(|x| x.to_string()).collect();
    lines.push(kv(
        "Arch",
        format!(
            "{}{}",
            p.archs
                .iter()
                .map(|a| a.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            if platforms.is_empty() {
                String::new()
            } else {
                format!("  ({})", platforms.join(", "))
            }
        ),
        app,
    ));
    lines.push(kv("Scope", p.scope.to_string(), app));
    lines.push(kv("Size", display::size(p.size), app));
    lines.push(kv("Modified", display::date(p.mtime), app));
    if !p.categories.is_empty() {
        lines.push(kv("Category", p.categories.join(", "), app));
    }
    lines.push(kv("Id", p.id.clone(), app));
    if let Some(uid) = &p.uid {
        lines.push(kv("UID", uid.clone(), app));
    }
    if let Some(h) = &p.hash {
        lines.push(kv("Hash", h.get(..16).unwrap_or(h).to_string(), app));
    }
    lines.push(Line::raw(""));
    lines.push(kv("Path", p.path.display().to_string(), app));
    if p.original_path != p.path {
        lines.push(kv("Original", p.original_path.display().to_string(), app));
    }
    if !p.notes.is_empty() {
        lines.push(Line::raw(""));
        for n in &p.notes {
            lines.push(Line::from(Span::styled(format!("• {n}"), t.warn)));
        }
    }
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_hints(f: &mut Frame, app: &App, area: Rect) {
    let pairs: &[(&str, &str)] = match app.mode {
        Mode::Search => &[
            ("type", "filter"),
            ("↑↓", "move"),
            ("Enter", "keep"),
            ("Esc", "clear"),
        ],
        Mode::Confirm(_) => &[("y", "confirm"), ("n/Esc", "cancel"), ("j/k", "scroll")],
        Mode::Help => &[("any key", "close")],
        Mode::Browse => &[
            ("j/k", "move"),
            ("/", "search"),
            ("space", "mark"),
            ("d", "disable"),
            ("e", "enable"),
            ("x", "trash"),
            ("u", "undo"),
            ("s/S", "sort"),
            ("f", "format"),
            ("Enter", "details"),
            ("r", "rescan"),
            ("?", "help"),
            ("q", "quit"),
        ],
    };
    let mut spans = Vec::new();
    for (k, v) in pairs {
        spans.push(Span::styled(format!(" {k}"), app.theme.key));
        spans.push(Span::styled(format!(" {v} "), app.theme.dim));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn centered(area: Rect, w_pct: u16, h_pct: u16) -> Rect {
    let [_, mid, _] = Layout::vertical([
        Constraint::Percentage((100 - h_pct) / 2),
        Constraint::Percentage(h_pct),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [_, c, _] = Layout::horizontal([
        Constraint::Percentage((100 - w_pct) / 2),
        Constraint::Percentage(w_pct),
        Constraint::Fill(1),
    ])
    .areas(mid);
    c
}

pub const HELP: &[(&str, &str)] = &[
    ("j / k / ↓ / ↑", "move down / up"),
    ("g / G / Home / End", "first / last"),
    ("Ctrl-d / Ctrl-u / PgDn / PgUp", "page down / up"),
    ("/", "search: fuzzy name/vendor + field:value filters"),
    ("Esc", "clear search, then marks"),
    ("s / S", "cycle sort column / reverse order"),
    ("f", "cycle format filter"),
    ("Enter / i", "toggle detail pane"),
    ("space", "mark / unmark plugin"),
    ("a", "mark / unmark all visible"),
    ("d", "disable marked (or selected) plugins"),
    ("e", "enable marked (or selected) plugins"),
    (
        "x / Delete",
        "move marked (or selected) plugins to the trash",
    ),
    ("u", "undo the last operation"),
    ("r", "rescan plugin folders"),
    ("?", "this help"),
    ("q / Ctrl-c", "quit"),
];

fn draw_help(f: &mut Frame, app: &App) {
    let area = centered(f.area(), 70, 80);
    let t = &app.theme;
    let mut lines: Vec<Line> = HELP
        .iter()
        .map(|(k, v)| {
            Line::from(vec![
                Span::styled(format!("  {k:<32}"), t.key),
                Span::raw(*v),
            ])
        })
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "  Every change asks for confirmation and is journaled; u reverses it.",
        t.dim,
    )));
    lines.push(Line::from(Span::styled(
        "  Nothing is ever deleted: d moves plugins to shush's data dir, x to the system trash.",
        t.dim,
    )));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_style(t.accent)
                .title(Span::styled(" Keys ", t.title)),
        ),
        area,
    );
}

fn draw_confirm(f: &mut Frame, app: &App) {
    let (Mode::Confirm(scroll), Some(p)) = (app.mode, &app.session.pending) else {
        return;
    };
    let area = centered(f.area(), 86, 80);
    let t = &app.theme;
    let mut lines = vec![
        Line::from(Span::styled(
            "These exact file operations will be performed:",
            t.dim,
        )),
        Line::raw(""),
    ];
    for step in &p.plan.steps {
        for (i, l) in step.to_string().lines().enumerate() {
            lines.push(if i == 0 {
                Line::from(Span::styled(l.to_string(), t.title))
            } else {
                Line::raw(l.to_string())
            });
        }
    }
    for note in &p.plan.notes {
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(format!("Note: {note}"), t.warn)));
    }
    if !p.plan.skipped.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            format!("{} item(s) will be skipped:", p.plan.skipped.len()),
            t.warn,
        )));
        for (name, why) in &p.plan.skipped {
            lines.push(Line::from(Span::styled(format!("  {name}: {why}"), t.warn)));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(" y ", t.key),
        Span::raw("confirm   "),
        Span::styled(" n / Esc ", t.key),
        Span::raw("cancel"),
    ]));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines)
            .block(
                Block::bordered()
                    .border_style(if p.danger { t.err } else { t.warn })
                    .title(Span::styled(format!(" {} ", p.title), t.title)),
            )
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::ops::actions::Options;
    use crate::ui::theme::Theme;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn screen(term: &Terminal<TestBackend>) -> String {
        let buf = term.backend().buffer();
        let mut s = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                s.push_str(buf[(x, y)].symbol());
            }
            s.push('\n');
        }
        s
    }

    #[test]
    fn renders_all_modes_at_many_sizes() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let mut app = App::new(
            fixtures::config(t.path()),
            Options::default(),
            Theme::auto(),
        );
        app.scan_blocking();
        for (w, h) in [(160, 40), (80, 24), (40, 10), (10, 4), (1, 1)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw(f, &mut app)).unwrap();
            if w == 160 {
                let s = screen(&term);
                assert!(s.contains("Wobble"), "{s}");
                assert!(s.contains("Acme Audio"));
                assert!(s.contains("Details"));
            }
            for k in ['?', 'x', 'd', 'n', '/'] {
                app.on_key(KeyEvent::new(KeyCode::Char(k), KeyModifiers::NONE));
                term.draw(|f| draw(f, &mut app)).unwrap();
            }
            app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        }
    }
}
