//! Command-line interface. With no subcommand, the TUI starts.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

use crate::config::{Config, SortKey};
use crate::model::{Format, Plugin, Status};
use crate::ops::actions::{Engine, Options, Plan, Report};
use crate::ops::journal::Action;
use crate::query::{self, Query};
use crate::scanner::{self, cache::Cache};

#[derive(Parser, Debug)]
#[command(
    name = "shush",
    version,
    about = "A keyboard-driven manager for audio plugins (VST3, CLAP, VST2, AU)",
    long_about = "A keyboard-driven manager for audio plugins (VST3, CLAP, VST2, AU).\n\n\
        Run without a subcommand to open the TUI. Plugin binaries are never loaded or executed."
)]
pub struct Cli {
    /// Config file (default: $SHUSH_CONFIG, then the XDG config path)
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Disable colors (also honored: NO_COLOR env var)
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Allow changes under system paths such as /usr and /Library
    #[arg(long, global = true)]
    pub allow_system: bool,
    /// Show what would happen without changing anything
    #[arg(long, global = true)]
    pub dry_run: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// List plugins
    List {
        /// Only this format (vst3, clap, vst2, au, lv2)
        #[arg(long, short)]
        format: Option<String>,
        /// Filter query, same syntax as the TUI search (e.g. "vendor:acme status:disabled")
        #[arg(long, short)]
        query: Option<String>,
        /// Sort column
        #[arg(long, short, value_enum, default_value_t = SortArg::Name)]
        sort: SortArg,
        /// Output JSON
        #[arg(long)]
        json: bool,
    },
    /// Rescan all plugin folders and refresh the cache
    Scan {
        /// Ignore the cache and re-read every plugin
        #[arg(long)]
        no_cache: bool,
    },
    /// Disable plugins (move them into shush's disabled dir)
    Disable {
        /// Plugin ids, id prefixes, or exact names
        #[arg(required = true)]
        targets: Vec<String>,
    },
    /// Re-enable disabled plugins (move them back)
    Enable {
        /// Plugin ids, id prefixes, or exact names
        #[arg(required = true)]
        targets: Vec<String>,
    },
    /// Move plugins to the system trash (never a permanent delete)
    #[command(visible_aliases = ["delete", "rm", "trash"])]
    Remove {
        /// Plugin ids, id prefixes, or exact names
        #[arg(required = true)]
        targets: Vec<String>,
    },
    /// Reverse the last operation
    Undo,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum SortArg {
    Name,
    Vendor,
    Format,
    Version,
    Arch,
    Status,
    Size,
    Path,
}

impl From<SortArg> for SortKey {
    fn from(s: SortArg) -> SortKey {
        match s {
            SortArg::Name => SortKey::Name,
            SortArg::Vendor => SortKey::Vendor,
            SortArg::Format => SortKey::Format,
            SortArg::Version => SortKey::Version,
            SortArg::Arch => SortKey::Arch,
            SortArg::Status => SortKey::Status,
            SortArg::Size => SortKey::Size,
            SortArg::Path => SortKey::Path,
        }
    }
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("shush: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let cfg = Config::load(cli.config.as_deref())?;
    let opts = Options {
        dry_run: cli.dry_run,
        allow_system: cli.allow_system,
        force_copy: std::env::var_os("SHUSH_FORCE_COPY").is_some(),
    };
    let no_color = cli.no_color || std::env::var_os("NO_COLOR").is_some();
    let Some(cmd) = cli.command else {
        crate::ui::run(cfg, opts, no_color)?;
        return Ok(ExitCode::SUCCESS);
    };
    let mut out = io::stdout().lock();
    match cmd {
        Command::List {
            format,
            query,
            sort,
            json,
        } => {
            let format = parse_format(format.as_deref())?;
            let plugins = scan(&cfg, true, &mut Vec::new())?;
            let q = Query::parse(query.as_deref().unwrap_or(""));
            let idx = query::select(&plugins, &q, format, sort.into(), false);
            let selected: Vec<&Plugin> = idx.iter().map(|&i| &plugins[i]).collect();
            if json {
                serde_json::to_writer_pretty(&mut out, &selected)?;
                writeln!(out)?;
            } else {
                print_table(&mut out, &selected)?;
            }
        }
        Command::Scan { no_cache } => {
            let mut warnings = Vec::new();
            let plugins = scan(&cfg, !no_cache, &mut warnings)?;
            let mut by_format: BTreeMap<Format, usize> = BTreeMap::new();
            for p in &plugins {
                *by_format.entry(p.format).or_default() += 1;
            }
            let counts: Vec<String> = by_format.iter().map(|(f, n)| format!("{n} {f}")).collect();
            let broken = plugins.iter().filter(|p| p.status.is_broken()).count();
            let disabled = plugins.iter().filter(|p| p.is_disabled()).count();
            writeln!(
                out,
                "{} plugins ({}), {disabled} disabled, {broken} broken",
                plugins.len(),
                if counts.is_empty() {
                    "none".into()
                } else {
                    counts.join(", ")
                }
            )?;
            for w in warnings {
                writeln!(out, "warning: {w}")?;
            }
        }
        Command::Disable { targets } => {
            return act(&cfg, opts, Action::Disable, &targets, &mut out);
        }
        Command::Enable { targets } => {
            return act(&cfg, opts, Action::Enable, &targets, &mut out);
        }
        Command::Remove { targets } => {
            return act(&cfg, opts, Action::Remove, &targets, &mut out);
        }
        Command::Undo => {
            let engine = Engine::new(&cfg, opts);
            let plan = engine.plan_undo()?;
            if plan.is_empty() && plan.skipped.is_empty() {
                writeln!(out, "nothing to undo")?;
                return Ok(ExitCode::SUCCESS);
            }
            return finish(&engine, &plan, &mut out);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn parse_format(s: Option<&str>) -> Result<Option<Format>> {
    s.map(|s| Format::parse(s).with_context(|| format!("unknown format '{s}'")))
        .transpose()
}

fn scan(cfg: &Config, use_cache: bool, warnings: &mut Vec<String>) -> Result<Vec<Plugin>> {
    let cache = if use_cache {
        Cache::load(&cfg.cache_path())
    } else {
        Cache::default()
    };
    let result = scanner::scan(cfg, &cache, &|_| {});
    // A cache write failure is not fatal for a read-only command.
    if let Err(e) = result.cache.save(&cfg.cache_path()) {
        warnings.push(format!("could not write cache: {e:#}"));
    }
    warnings.extend(result.warnings);
    Ok(result.plugins)
}

fn print_table(out: &mut impl Write, ps: &[&Plugin]) -> io::Result<()> {
    let rows: Vec<[String; 8]> = ps
        .iter()
        .map(|p| {
            [
                p.id.clone(),
                p.name.clone(),
                p.vendor.clone().unwrap_or_else(|| "-".into()),
                p.format.label().into(),
                p.version.clone().unwrap_or_else(|| "-".into()),
                p.arch_label(),
                p.status.label().into(),
                p.path.display().to_string(),
            ]
        })
        .collect();
    let header = [
        "ID", "NAME", "VENDOR", "FORMAT", "VERSION", "ARCH", "STATUS", "PATH",
    ];
    let mut w = header.map(|h| h.chars().count());
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            w[i] = w[i].max(c.chars().count());
        }
    }
    let line = |cells: &[&str]| {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            if i + 1 == cells.len() {
                s.push_str(c);
            } else {
                s.push_str(&format!("{c:<width$}  ", width = w[i]));
            }
        }
        s
    };
    writeln!(out, "{}", line(&header))?;
    for r in &rows {
        let cells: Vec<&str> = r.iter().map(String::as_str).collect();
        writeln!(out, "{}", line(&cells))?;
    }
    Ok(())
}

/// Resolve a user-supplied target to exactly one plugin.
///
/// Accepts a full id, a unique id prefix (4+ chars) or an exact name
/// (case-insensitive). When a name matches several plugins, the ones the
/// action applies to are preferred; remaining ambiguity is an error.
pub fn resolve<'a>(plugins: &'a [Plugin], target: &str, action: Action) -> Result<&'a Plugin> {
    if let Some(p) = plugins.iter().find(|p| p.id == target) {
        return Ok(p);
    }
    if target.len() >= 4 && target.chars().all(|c| c.is_ascii_hexdigit()) {
        let hits: Vec<&Plugin> = plugins
            .iter()
            .filter(|p| p.id.starts_with(target))
            .collect();
        if hits.len() == 1 {
            return Ok(hits[0]);
        }
    }
    let by_name: Vec<&Plugin> = plugins
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(target))
        .collect();
    let applicable: Vec<&Plugin> = by_name
        .iter()
        .copied()
        .filter(|p| match action {
            Action::Disable => p.status != Status::Disabled,
            Action::Enable => p.status == Status::Disabled,
            Action::Remove => true,
            Action::Restore => false,
        })
        .collect();
    match (by_name.len(), applicable.len()) {
        (0, _) => bail!("no plugin matches '{target}' (use `shush list` to see ids)"),
        (1, _) => Ok(by_name[0]),
        (_, 1) => Ok(applicable[0]),
        _ => {
            let list: Vec<String> = by_name
                .iter()
                .map(|p| format!("  {}  {} {} ({})", p.id, p.name, p.format, p.status.label()))
                .collect();
            bail!(
                "'{target}' matches {} plugins; use an id:\n{}",
                by_name.len(),
                list.join("\n")
            )
        }
    }
}

fn act(
    cfg: &Config,
    opts: Options,
    action: Action,
    targets: &[String],
    out: &mut impl Write,
) -> Result<ExitCode> {
    let plugins = scan(cfg, true, &mut Vec::new())?;
    let mut chosen: Vec<&Plugin> = Vec::new();
    for t in targets {
        let p = resolve(&plugins, t, action)?;
        if !chosen.iter().any(|c| c.id == p.id) {
            chosen.push(p);
        }
    }
    let engine = Engine::new(cfg, opts);
    let plan = engine.plan(action, &chosen);
    finish(&engine, &plan, out)
}

fn finish(engine: &Engine, plan: &Plan, out: &mut impl Write) -> Result<ExitCode> {
    if engine.opts.dry_run {
        writeln!(out, "dry run: nothing will be changed")?;
    }
    write!(out, "{plan}")?;
    if plan.is_empty() {
        writeln!(out, "nothing to do")?;
        return Ok(if plan.skipped.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        });
    }
    let report: Report = engine.execute(plan)?;
    if report.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    writeln!(
        out,
        "done: {} operation(s), journaled in {}",
        report.done.len(),
        engine.journal().path().display()
    )?;
    if let Some((step, err)) = report.failed {
        writeln!(out, "FAILED on {}: {err}", step.name)?;
        writeln!(out, "completed steps can be reversed with `shush undo`")?;
        return Ok(ExitCode::from(2));
    }
    Ok(if plan.skipped.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn resolves_ids_prefixes_and_names() {
        let t = tempfile::tempdir().unwrap();
        fixtures::sample_tree(t.path()).unwrap();
        let r = scanner::scan(&fixtures::config(t.path()), &Cache::default(), &|_| {});
        let ps = r.plugins;
        let nested = ps.iter().find(|p| p.name == "Nested Synth").unwrap();
        assert_eq!(
            resolve(&ps, &nested.id, Action::Disable).unwrap().id,
            nested.id
        );
        assert_eq!(
            resolve(&ps, &nested.id[..6], Action::Disable).unwrap().id,
            nested.id
        );
        assert_eq!(
            resolve(&ps, "nested synth", Action::Disable).unwrap().id,
            nested.id
        );
        // "Wobble" exists as VST3 and CLAP: ambiguous.
        let err = resolve(&ps, "Wobble", Action::Disable)
            .unwrap_err()
            .to_string();
        assert!(err.contains("matches 2 plugins"), "{err}");
        assert!(resolve(&ps, "nope", Action::Disable).is_err());
    }
}
