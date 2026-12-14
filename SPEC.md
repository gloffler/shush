Build a terminal UI (TUI) plugin manager for audio plugins (VST2, VST3, AU, and CLAP) called **shush**. I want a fast, keyboard-driven tool that lets me see, organize, and clean up every plugin installed on a machine without opening a DAW.

## Goals
- One place to see every installed plugin: format, vendor, version, architecture, install path, and size.
- Safely disable, re-enable, and remove plugins without ever losing data by accident.
- Find problems: duplicates, orphaned files, broken bundles, wrong architecture, outdated versions.
- Work well on Linux (my main machine, Fedora KDE) and macOS. Windows support is a nice-to-have.

## Tech stack
- Rust with ratatui + crossterm for the TUI.
- clap for the CLI, serde + toml for config, anyhow/thiserror for errors.
- No GUI dependencies. Ship a single static binary if possible.
- If you think another stack is clearly better for this, say why before you start. Don't switch silently.

## Plugin discovery
Scan the standard locations for each OS, plus any extra paths set in the config:
- VST3: ~/.vst3, /usr/lib/vst3, /usr/local/lib/vst3 (Linux); ~/Library/Audio/Plug-Ins/VST3, /Library/Audio/Plug-Ins/VST3 (macOS); %CommonProgramFiles%\VST3 (Windows)
- VST2: ~/.vst, /usr/lib/vst, /usr/local/lib/vst (Linux); …/Plug-Ins/VST (macOS); configurable paths (Windows)
- AU (macOS only): ~/Library/Audio/Plug-Ins/Components, /Library/Audio/Plug-Ins/Components
- CLAP: ~/.clap, /usr/lib/clap (Linux); …/Plug-Ins/CLAP (macOS); %CommonProgramFiles%\CLAP (Windows)
- Optional: LV2 (~/.lv2, /usr/lib/lv2) behind a feature flag.
- Detect Windows plugins bridged via yabridge on Linux and show them as bridged.

## Metadata extraction (never load or execute plugin binaries)
- VST3: parse Contents/Resources/moduleinfo.json when present. Otherwise fall back to the bundle structure and Info.plist (macOS).
- AU: parse the bundle's Info.plist (AudioComponents: type, subtype, manufacturer, name, version).
- CLAP and VST2: get what you can from the bundle or file name, Info.plist, and binary headers (ELF, Mach-O, or PE) to detect the architecture (x86_64, arm64, universal, 32-bit).
- Record the file size, modified date, and a content hash used to find duplicates.
- Treat every plugin file as untrusted input. Parsing must never panic, and a malformed plugin becomes a "broken" entry rather than an error.

## Core features
1. **Browse**: a sortable, filterable table (by name, vendor, format, version, architecture, status, path) with fuzzy search (`/`) and a detail pane for the selected plugin.
2. **Group views**: by vendor, by format, by plugin (one plugin shown across all its formats, e.g. Serum VST2 + VST3 + AU + CLAP).
3. **Disable / enable**: move the plugin into a manager-owned "disabled" directory per format so DAWs no longer see it, and move it back on enable. Keep the original path in the manifest.
4. **Remove**: move to the system trash (freedesktop trash on Linux, Finder trash on macOS). Never use a hard delete.
5. **Health checks**: duplicates (same plugin in user and system paths, same hash in two places), broken bundles, architecture mismatch with the host, 32-bit plugins, empty or orphaned folders, and symlinks pointing nowhere.
6. **Multi-select and batch actions**, with a confirmation screen that lists exactly what will happen.
7. **Undo**: every file operation is written to an append-only journal (JSON lines), and `u` / `undo` reverses the last operation.
8. **Export**: an inventory export to JSON / CSV / Markdown (useful for backups and for reinstalling on a new machine).

## Safety rules (non-negotiable)
- Every destructive or moving action supports `--dry-run` and asks for confirmation in the TUI.
- System plugin folders (/usr, /Library) are first-class roots and need no opt-in. If an action needs elevated permissions, never call sudo: on macOS ask through the system authorization dialog (Finder for trash, an authorized move for disable/enable, one prompt per batch); elsewhere say so.
- Never follow symlinks outside the scanned roots when moving or deleting.
- Operations must be atomic where possible (rename within the same filesystem, copy+verify+remove across filesystems).

## UX
- Vim-style plus arrow keys, a visible key-hint bar, and a `?` help overlay.
- Fast startup: cache scan results (e.g. in ~/.cache/<app>/index.json), invalidate them by path + mtime, and rescan in the background with a progress indicator.
- Colors must stay readable on both dark and light terminals, with a `--no-color` option.
- A CLI mode next to the TUI: `list`, `scan`, `check`, `disable <id>`, `enable <id>`, `export --format json`, for scripting.

## Config
TOML at the XDG config path (~/.config/<app>/config.toml, or the macOS equivalent): extra scan paths, ignored paths, disabled-dir location, a default sort, and the theme.

## Project structure and quality
- A clean module split: `scanner/` (per format), `metadata/`, `ops/` (move, trash, journal), `ui/`, `cli/`, `config/`.
- The core logic must be testable without the TUI. Write unit tests with fixture bundles (fake VST3/AU/CLAP directory trees with sample moduleinfo.json / Info.plist) and integration tests for disable → enable → undo round trips in a temp directory.
- Use `cargo clippy -- -D warnings` and `cargo fmt`, and set up a GitHub Actions CI for Linux and macOS.
- Write a README with install instructions, keybindings, and the safety model.

## How to work
1. Don't write code yet. Start by asking any clarifying questions, then propose an architecture and a phased plan (MVP first).
2. MVP = scan VST3 + CLAP on Linux, a browse table with search, a detail pane, and disable/enable with a journal and undo.
3. Then add AU/macOS support, health checks, the trash, export, and the CLI mode, one phase at a time.
4. After each phase, run the tests, show me what works, and wait for my go before starting the next one.
5. Commit after each completed step with clear messages.

Suggest a short, memorable name for the tool as well.
