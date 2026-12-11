# shush

A fast, keyboard-driven terminal UI for seeing, organizing and cleaning up the audio
plugins installed on a machine, without opening a DAW.

shush **never loads or executes plugin binaries**. It reads bundle layouts, metadata
files and binary headers only.

## Status

| Phase | Scope | State |
|---|---|---|
| MVP | VST3 + CLAP scanning (Linux + macOS paths), browse/search/detail TUI, disable/enable, journal + undo, basic CLI | ✅ |
| 2 | AU, Info.plist, VST2, macOS polish | planned |
| 3 | Health checks, group views, yabridge detection | planned |
| 4 | Remove to trash | planned |
| 5 | Export (JSON / CSV / Markdown) | planned |
| 6 | Full CLI (`check`, `export`) | planned |
| 7 | LV2 (feature flag), Windows paths | planned |

## Install

```sh
cargo install --path .
# static Linux binary:
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

Requires Rust 1.88+.

## Try it safely

You can build a fake plugin tree and point shush at it, so your real plugin folders are never touched:

```sh
cargo run --example fixtures -- /tmp/shush-demo
export SHUSH_CONFIG=/tmp/shush-demo/config.toml
cargo run            # TUI
cargo run -- list    # CLI
```

## Usage

```
shush                         open the TUI
shush list [-f vst3] [-q QUERY] [-s SORT] [--json]
shush scan [--no-cache]
shush disable <ID|PREFIX|NAME>...
shush enable  <ID|PREFIX|NAME>...
shush undo

global flags: --config PATH  --dry-run  --allow-system  --no-color
```

Exit codes: `0` ok, `1` error, `2` some items were skipped or an operation failed partway.

### Search / query syntax

Free text is fuzzy-matched against name and vendor. `field:value` tokens filter by substring
on one field: `name: vendor: format: version: arch: status: path: scope:`.

```
serum format:vst3
status:disabled
arch:x86 scope:system
```

### Keys

| Key | Action |
|---|---|
| `j` `k` `↓` `↑` | move |
| `g` `G` `Home` `End` | first / last |
| `Ctrl-d` `Ctrl-u` `PgDn` `PgUp` | page |
| `/` | search (Enter keeps the filter, Esc clears it) |
| `s` / `S` | cycle the sort column / reverse the order |
| `f` | cycle the format filter |
| `Enter` / `i` | toggle the detail pane |
| `space` | mark / unmark |
| `a` | mark / unmark all visible |
| `d` / `e` | disable / enable the marked (or selected) plugins |
| `u` | undo the last operation |
| `r` | rescan |
| `!` | unlock / lock system paths |
| `?` | help |
| `q` | quit |

## Safety model

- **Nothing is ever deleted.** Disabling moves a plugin to
  `<data_dir>/disabled/<format>/<id>/`, where DAWs don't look. Enabling moves it back to the
  original path, which is recorded in `manifest.json`.
- **Every change is confirmed and journaled.** The TUI shows the exact moves before doing
  anything, and `--dry-run` prints the same plan. Every completed move is appended to
  `journal.jsonl` (append-only JSON lines), and `u` / `shush undo` reverses the last batch.
- **Moves are atomic where possible.** On the same filesystem a move is a single `rename`.
  Across filesystems shush copies to a temp sibling, verifies the copy with blake3, renames
  it into place, then removes the original. If verification fails, the original is untouched.
- **Shush stays inside its roots.** A path is only moved if its canonical parent is inside a
  scanned root or the disabled dir. Symlinks are never followed: a symlinked plugin is moved
  as a link, and symlinked folders are not descended during scans.
- **System paths need explicit opt-in.** Anything under `/usr`, `/Library`, `/opt`,
  `Program Files`, … requires `--allow-system` (or `!` in the TUI). If a move needs root,
  shush tells you so; it never runs `sudo` itself.
- **Plugin files are untrusted input.** Parsers are bounds-checked and size-capped, and run
  under a panic guard. A malformed plugin shows up as `broken` instead of crashing anything.

## Configuration

`~/.config/shush/config.toml` on Linux, `~/Library/Application Support/shush/config.toml`
on macOS. `$SHUSH_CONFIG` or `--config` override the location. All keys are optional:

```toml
default_roots = true            # scan the standard OS plugin folders
ignore = ["~/.vst3/old"]        # never scanned or touched
disabled_dir = "~/plugins-off"  # default: <data_dir>/disabled
# data_dir / cache_dir override the XDG locations
sort = "name"                   # name|vendor|format|version|arch|status|size|path
sort_desc = false
theme = "auto"                  # auto (16 ANSI colors) | mono

[paths]                         # extra scan roots per format
vst3 = ["~/Music/VST3"]
clap = []
```

Default roots:

- **Linux:** `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3`, the same pattern for `.clap`
  (and `.vst`, `.lv2` in later phases)
- **macOS:** `~/Library/Audio/Plug-Ins/{VST3,CLAP,…}` and `/Library/Audio/Plug-Ins/…`

The scan cache lives at `~/.cache/shush/index.json` (macOS: `~/Library/Caches/shush`). An
entry is reused while the bundle's size, file count and newest mtime are unchanged.

Colors use only the terminal's 16 named ANSI colors plus bold, dim and reverse, so they
follow your terminal's dark or light palette. `--no-color`, `NO_COLOR` or `theme = "mono"`
turn colors off.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The core logic (`scanner`, `metadata`, `ops`, `query`) is a library and is tested without a
terminal. The tests cover fixture bundles, malformed and truncated inputs, disable → enable →
undo round trips over both the rename and the copy+verify paths, and CLI end-to-end runs.
