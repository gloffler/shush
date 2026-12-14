<div align="center">

```text
      │  ┃  │
   │  ┃  █  ┃  │  ╷
 ──┼──╂──█──╂──┼──┼──·──·──·   s h u s h
   │  ┃  █  ┃  │  ╵
      │  ┃  │
```

**Manage your audio plugins from the terminal — without opening a DAW or executing a single plugin.**

[![Formats](https://img.shields.io/badge/formats-VST3%20%C2%B7%20CLAP%20%C2%B7%20VST2%20%C2%B7%20AU-5c6bc0?style=flat-square)](#features)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS-lightgrey?style=flat-square)](#configuration)
[![Zero Execution](https://img.shields.io/badge/plugins-never%20executed-2ea44f?style=flat-square)](#safety)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange?style=flat-square&logo=rust&logoColor=white)](#development)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](#license)

</div>

<p align="center">
  <img src="assets/screenshot.png" alt="shush TUI showing a plugin list with format, architecture, status, size, and a details pane" width="900">
</p>

## Features

- **Zero execution** — Reads bundle metadata and binary headers only; broken or 32-bit plugins can't crash your DAW or `shush`.
- **All major formats** — Scans **VST3, CLAP, VST2** (incl. `yabridge` bridges on Linux), and **AU** (macOS) across user and system roots.
- **Inspect at a glance** — Vendor, version, size, CPU arch (`arm64`, `x86_64`, `universal`, `x86`), and `broken` bundles.
- **Reversible disable & undo** — Benches plugins into a managed `disabled/` folder and journals every batch for one-key undo.
- **Fast search & CLI** — Fuzzy search + `field:value` filters in the TUI, plus scriptable subcommands (`--json`, `--dry-run`).

## Install

Requires **Rust 1.88+** ([rustup.rs](https://rustup.rs)):

```sh
cargo install --path .
```

Try it on dummy fixture plugins without touching your studio:

```sh
cargo run --example fixtures -- /tmp/shush-demo
SHUSH_CONFIG=/tmp/shush-demo/config.toml cargo run
```

## Keybindings & Search

Run `shush` to open the TUI. Press `/` to fuzzy-search names/vendors or filter with `field:value`:

```text
serum format:vst3        arch:x86_64        status:broken        status:disabled
```

Fields: `name:` · `vendor:` · `format:` · `version:` · `arch:` · `status:` · `path:` · `scope:`

<table>
<tr>
<td valign="top">

**Navigation**

| Key | Action |
| :--- | :--- |
| <kbd>j</kbd> <kbd>k</kbd> / <kbd>↓</kbd> <kbd>↑</kbd> | Down / up |
| <kbd>g</kbd> <kbd>G</kbd> / <kbd>Home</kbd> <kbd>End</kbd> | First / last |
| <kbd>Ctrl-d</kbd> <kbd>Ctrl-u</kbd> / <kbd>PgDn</kbd> <kbd>PgUp</kbd> | Page down / up |
| <kbd>Enter</kbd> / <kbd>i</kbd> | Toggle details |

</td>
<td valign="top">

**Search & View**

| Key | Action |
| :--- | :--- |
| <kbd>/</kbd> | Search (<kbd>Enter</kbd> keep, <kbd>Esc</kbd> clear) |
| <kbd>Esc</kbd> | Clear search → marks → status |
| <kbd>s</kbd> / <kbd>S</kbd> | Cycle sort / reverse |
| <kbd>f</kbd> / <kbd>r</kbd> | Cycle format / rescan |

</td>
<td valign="top">

**Actions**

| Key | Action |
| :--- | :--- |
| <kbd>Space</kbd> / <kbd>a</kbd> | Mark one / all visible |
| <kbd>d</kbd> / <kbd>e</kbd> | Disable / enable |
| <kbd>x</kbd> / <kbd>Del</kbd> | Move to OS trash |
| <kbd>u</kbd> | Undo last batch |
| <kbd>?</kbd> / <kbd>q</kbd> | Help / quit |

</td>
</tr>
</table>

## CLI

```sh
shush                                           # interactive TUI
shush list [-f vst3] [-q QUERY] [-s SORT] [--json]
shush scan [--no-cache]                         # refresh scan cache
shush disable <ID|PREFIX|NAME>...               # move to disabled dir
shush enable  <ID|PREFIX|NAME>...               # restore to original path
shush remove  <ID|PREFIX|NAME>...               # move to OS trash (aliases: delete, rm, trash)
shush undo                                      # reverse last batch
```

- **Global flags:** `--config <PATH>` · `--dry-run` (preview moves) · `--no-color` (also honors `NO_COLOR`)
- **Targets:** full 10-char hex ID, unique 4+ char prefix, or case-insensitive exact name.
- **Exit codes:** `0` success · `1` error · `2` partial completion.

## Safety

- **No permanent delete** — `remove` moves plugins to the OS trash (Freedesktop / Finder / Recycle Bin). Undo restores from trash on Linux/Windows; on macOS, use Finder's **Put Back**.
- **Preview & undo** — Displays exact `from → to` paths before moving; batches are logged to `journal.jsonl` for `u` / `shush undo`.
- **Atomic & verified moves** — Same-FS moves use `rename(2)`; cross-FS moves copy to a hidden sibling, verify with **BLAKE3**, then swap.
- **Symlink-safe guard** — Validates all paths against canonicalized roots and never follows symlinks.
- **No `sudo`** — Never runs `sudo` itself. On macOS, plugins in admin-owned folders are trashed through Finder and disabled/enabled through the system password dialog (one prompt per batch); elsewhere permission errors are reported directly.

## Configuration

Works out of the box with standard OS plugin folders. Config resolution: `--config` → `$SHUSH_CONFIG` → OS config dir. All fields are optional:

```toml
default_roots = true             # scan standard OS plugin folders
ignore = ["~/.vst3/old"]         # never scanned or touched
disabled_dir = "~/plugins-off"   # default: <data_dir>/disabled
sort = "name"                    # name | vendor | format | version | arch | status | size | path
sort_desc = false
theme = "auto"                   # auto | mono

[paths]                          # extra roots per format
vst3 = ["~/Music/VST3"]
clap = []
```

<details>
<summary><strong>Default OS paths &amp; state locations</strong></summary>

| | Linux | macOS |
| :--- | :--- | :--- |
| **Config** | `~/.config/shush/config.toml` | `~/Library/Application Support/shush/config.toml` |
| **Data** *(manifest, journal, disabled)* | `~/.local/share/shush/` | `~/Library/Application Support/shush/` |
| **Cache** *(scan index)* | `~/.cache/shush/index.json` | `~/Library/Caches/shush/index.json` |
| **VST3** | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` |
| **CLAP** | `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap` | `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP` |
| **VST2** | `~/.vst`, `/usr/lib/vst`, `/usr/local/lib/vst` | `~/Library/Audio/Plug-Ins/VST`, `/Library/Audio/Plug-Ins/VST` |
| **AU** | — | `~/Library/Audio/Plug-Ins/Components`, `/Library/Audio/Plug-Ins/Components` |

</details>

## Development

```sh
cargo fmt --all -- --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-features
```

**Planned:** health checks (duplicates, arch mismatches, orphans) · inventory export (`JSON`/`CSV`/`Markdown`) · `check` & `export` CLI · LV2 (`--features lv2`) & Windows support.

## License

MIT — see [Cargo.toml](Cargo.toml).
