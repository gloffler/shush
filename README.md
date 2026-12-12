<div align="center">

```text
      │  ┃  │
   │  ┃  █  ┃  │  ╷
 ──┼──╂──█──╂──┼──┼──·──·──·   s h u s h
   │  ┃  █  ┃  │  ╵
      │  ┃  │
```

**Keep your DAW's plugin list clean - without opening a DAW, losing a license, or breaking an old session.**

[![Formats](https://img.shields.io/badge/formats-VST3%20%C2%B7%20CLAP%20%C2%B7%20VST2%20%C2%B7%20AU-5c6bc0?style=flat-square)](#why-shush)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS-lightgrey?style=flat-square)](#configuration)
[![Zero Execution](https://img.shields.io/badge/plugins-never%20executed-2ea44f?style=flat-square)](#safety-promises)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange?style=flat-square&logo=rust&logoColor=white)](#for-developers)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](#license)

[Why shush](#why-shush) · [Install](#install) · [Studio Workflows](#studio-workflows) · [Keybindings](#keybindings) · [Safety](#safety-promises) · [Configuration](#configuration) · [CLI & Scripting](#cli--scripting) · [For Developers](#for-developers) · [Roadmap](#roadmap)

</div>

---

<p align="center">
  <img src="assets/screenshot.png" alt="shush TUI showing a plugin list with format, architecture, status, size, and a details pane" width="900">
</p>

> [!IMPORTANT]
> **shush never loads or runs your plugins.** A broken, 32-bit, or incompatible plugin can freeze or crash a DAW's startup scan. `shush` only reads bundle metadata and file headers, so you can spot and bench misbehaving plugins safely before you ever open a session.

---

## Why shush

Every studio accumulates hundreds of plugins over time - demo versions, redundant VST2/VST3/AU/CLAP copies of the same synth, Intel-only builds on Apple Silicon, and broken bundles that stall your DAW at launch. Cleaning them up by hand in Finder or a file manager is nerve-wracking when a single missing file can break a two-year-old mix.

`shush` gives you a fast, keyboard-driven bench for your entire plugin library:

- **One view across every format and folder** - Browse every **VST3, CLAP, VST2, and Audio Unit (AU)** installed in both user and system locations, including Windows VST2 plugins bridged through `yabridge` on Linux.
- **Mute plugins instead of deleting them** - Disabling a plugin moves it out of your DAW's scan folders into a `shush`-managed `disabled/` folder while remembering its exact original path. Need to recall an old project? Re-enable it in one keystroke - or press `u` to undo your last batch.
- **Spot problems before your DAW hangs** - See vendor, version, install size, CPU architecture (`arm64`, `x86_64`, `universal`, 32-bit `x86`), and `broken` bundles at a glance. Ideal for Apple Silicon transitions, retiring legacy VST2s, or finding disk-space hogs.
- **Trash, never wipe** - Removing a plugin moves it to Finder's Trash or your desktop trash. There is no permanent-delete path anywhere in `shush`.
- **Fast search & batch cleanup** - Fuzzy-search hundreds of plugins instantaneously, filter by format, vendor, architecture, or status, mark a whole batch, preview the exact file moves, and apply in one go.
- **Interactive TUI + scriptable CLI** - Clean up interactively in the terminal or automate inventories and maintenance with `shush list --json`, `disable`, `enable`, `remove`, `undo`, and `--dry-run`.

---

## Install

`shush` currently builds from source and requires **Rust 1.88+** (installable via [rustup.rs](https://rustup.rs)).

```sh
cargo install --path crates/shush
```

### Try it without touching your studio

Spin up a self-contained fake plugin library (header-only dummy files - nothing executable) to explore the interface and test disabling, enabling, and undo before pointing `shush` at your real plugins:

```sh
cargo run --example fixtures -- /tmp/shush-demo
export SHUSH_CONFIG=/tmp/shush-demo/config.toml

cargo run             # open the interactive TUI
cargo run -- list     # print the plugin table in the terminal
```

---

## Studio Workflows

Run `shush` with no arguments to open the interactive TUI. Press `/` to search or filter your library.

Free text fuzzy-matches **plugin name** and **vendor** (with natural version sorting, so `1.10` sorts above `1.9`). Combine it with `field:value` filters to narrow down exact studio maintenance tasks:

```text
serum format:vst3          # find Serum in VST3 only
format:vst2                # audit legacy VST2 plugins you're ready to bench
arch:x86_64                # spot Intel-only plugins on an Apple Silicon Mac
arch:x86 scope:system      # track down leftover 32-bit plugins installed system-wide
status:broken              # isolate incomplete or unreadable bundles before opening a DAW
status:disabled            # pull up benched plugins when recalling an older mix
vendor:acme format:clap    # inspect a vendor's CLAP footprint
```

Available filter fields: `name:` · `vendor:` · `format:` · `version:` · `arch:` · `status:` · `path:` · `scope:`

**Typical studio cleanup flow:**
1. Press `/` and filter (for example, `format:vst2` or `status:broken`).
2. Mark individual plugins with `Space` (or all matching plugins with `a`).
3. Press `d` to **disable** (hide from your DAW) or `x` to **move to trash**.
4. Review the confirmation screen showing every exact `from → to` path and confirm.
5. Changed your mind, or an old session needs them back? Press `u` to **undo** the whole batch, or filter `status:disabled` and press `e` to **re-enable**.

---

## Keybindings

<table>
<tr>
<td valign="top">

**Navigation**

| Key | Action |
| :--- | :--- |
| <kbd>j</kbd> <kbd>k</kbd> / <kbd>↓</kbd> <kbd>↑</kbd> | Move down / up |
| <kbd>g</kbd> <kbd>G</kbd> / <kbd>Home</kbd> <kbd>End</kbd> | Jump to first / last |
| <kbd>Ctrl-d</kbd> <kbd>Ctrl-u</kbd> / <kbd>PgDn</kbd> <kbd>PgUp</kbd> | Page down / up |
| <kbd>Enter</kbd> / <kbd>i</kbd> | Toggle detail pane |

</td>
<td valign="top">

**Search & View**

| Key | Action |
| :--- | :--- |
| <kbd>/</kbd> | Search (<kbd>Enter</kbd> keeps, <kbd>Esc</kbd> clears) |
| <kbd>Esc</kbd> | Clear search → marks → status message |
| <kbd>s</kbd> / <kbd>S</kbd> | Cycle sort column / reverse order |
| <kbd>f</kbd> | Cycle format filter |
| <kbd>r</kbd> | Rescan plugin folders |

</td>
<td valign="top">

**Actions & System**

| Key | Action |
| :--- | :--- |
| <kbd>Space</kbd> | Mark / unmark plugin |
| <kbd>a</kbd> | Mark / unmark all visible |
| <kbd>d</kbd> / <kbd>e</kbd> | Disable / enable marked (or selected) |
| <kbd>x</kbd> / <kbd>Del</kbd> | Move marked (or selected) to trash |
| <kbd>u</kbd> | Undo last operation |
| <kbd>?</kbd> / <kbd>q</kbd> | Help overlay / quit |

</td>
</tr>
</table>

---

## Safety Promises

Your plugin folders hold years of sessions, presets, and paid licenses. `shush` is built around six non-negotiable rules:

1. **Nothing is ever permanently deleted.** Disabling moves a plugin to `<data_dir>/disabled/<format>/<id>/` where DAWs won't scan it and records its original path in `manifest.json`; enabling restores it verbatim. Removing sends plugins to the **system trash** (freedesktop trash on Linux, Finder on macOS, Recycle Bin on Windows). There is no hard-delete code path. Undo restores from trash on Linux and Windows; macOS does not allow apps to restore from the Trash, so `shush` warns you beforehand and you use Finder's **Put Back**.
2. **Preview first, undo anytime.** Every action is planned before touching disk. The TUI shows every exact `from → to` path in a confirmation dialog (and `--dry-run` prints the same plan in the CLI). Completed batches are appended to `journal.jsonl` so `u` or `shush undo` reverses the entire last batch.
3. **No half-copied plugins.** Moves on the same drive use a single atomic `rename(2)`. Across drives or filesystems, `shush` copies to a hidden `.shush-tmp` sibling, verifies full directory-tree equality via **BLAKE3**, renames it into place, and only then removes the original. If verification fails, your original plugin is untouched.
4. **Locked to your plugin folders (symlink-safe).** Every source and destination is verified by `Guard` against canonicalized parent directories so moves can never escape your configured plugin roots or disabled directory. Symlinks are never followed during scans or moves - a symlinked plugin is moved as a link.
5. **No `sudo`, ever.** System plugin folders (`/Library/Audio/Plug-Ins`, `/usr/lib/vst3`, …) are scanned and managed like any other root with no extra unlock step. If a move needs elevated permissions, `shush` tells you instead of running `sudo`; trashing on macOS goes through Finder, which asks for your password once per batch.
6. **Broken plugins can't crash the scanner.** Binary inspection is capped at 8 KiB with bounds-checked parsing, `moduleinfo.json` and `Info.plist` are capped at 1 MiB and checked for nesting depth without recursion, `CFBundleExecutable` must stay inside the bundle, and format parsers run inside `catch_unwind`. Malformed bundles appear as `broken` rather than crashing the tool.

---

## Configuration

`shush` works out of the box with standard OS plugin locations. If you store plugins in custom folders, want certain paths strictly ignored, or prefer a different disabled folder or default sort, create a `config.toml`.

Resolution order: `--config <PATH>` → `$SHUSH_CONFIG` → OS config directory. Every field is optional.

```toml
default_roots = true             # scan standard OS plugin folders
ignore = ["~/.vst3/old"]         # paths never scanned or touched
disabled_dir = "~/plugins-off"   # default: <data_dir>/disabled
# data_dir = "..."               # override journal & manifest directory
# cache_dir = "..."              # override scan cache directory

sort = "name"                    # name | vendor | format | version | arch | status | size | path
sort_desc = false
theme = "auto"                   # auto (16 ANSI colors, dark/light friendly) | mono

[paths]                          # extra scan roots per format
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
| **VST3 roots** | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` |
| **CLAP roots** | `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap` | `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP` |
| **VST2 roots** | `~/.vst`, `/usr/lib/vst`, `/usr/local/lib/vst` | `~/Library/Audio/Plug-Ins/VST`, `/Library/Audio/Plug-Ins/VST` |
| **AU roots** | - | `~/Library/Audio/Plug-Ins/Components`, `/Library/Audio/Plug-Ins/Components` |

</details>

---

## CLI & Scripting

Use the CLI for terminal queries, pre-migration plugin snapshots (`--json`), or batch automation:

```sh
shush                                           # open the interactive TUI
shush list [-f vst3] [-q QUERY] [-s SORT] [--json]
shush scan [--no-cache]                         # rescan roots and refresh cache
shush disable <ID|PREFIX|NAME>...               # move plugins to disabled dir
shush enable  <ID|PREFIX|NAME>...               # restore plugins to original paths
shush remove  <ID|PREFIX|NAME>...               # move to system trash (aliases: delete, rm, trash)
shush undo                                      # reverse the last batch
```

| Global flag | Effect |
| :--- | :--- |
| `--config <PATH>` | Use an alternate config file (overrides `$SHUSH_CONFIG`) |
| `--dry-run` | Print the exact move plan without touching the filesystem |
| `--no-color` | Disable ANSI colors (also respects `NO_COLOR`) |

- **Target matching:** `disable`, `enable`, and `remove` accept a full 10-char hex ID, a unique ID prefix (4+ hex chars), or a case-insensitive exact plugin name.
- **Exit codes:** `0` success · `1` error · `2` partial completion (one or more items skipped or failed partway).

---

## For Developers

### Under the Hood

- **Zero-execution metadata & binary inspection** - Reads bundle layouts, JSON5 `moduleinfo.json` manifests, `Info.plist` files (XML or binary, including AU `AudioComponents`), and up to 8 KiB of ELF, Mach-O (thin/universal), or PE headers to classify platform and CPU architecture (`x86_64`, `arm64`, `universal`, `x86`, `arm`). Linux VST2 `.so` files are checked for the `VSTPluginMain` symbol name without loading them, and a `.so` next to a same-named `.dll` is marked as a `yabridge` bridge.
- **Parallel scanning & smart cache** - Scans across all CPU cores and caches results in `index.json`, invalidating entries only when size, file count, or newest mtime changes (and reusing cache hits across disable/enable moves).
- **Search & rendering** - Fuzzy search is powered by `nucleo-matcher`; the TUI is built on `ratatui` with a 16-color named ANSI palette (plus bold, dim, and reverse video) that adapts to dark and light terminal themes (`auto` / `mono` / `--no-color` / `NO_COLOR`).

### Architecture

shush is a Cargo workspace. All domain logic lives in `shush-core` and is tested without any UI. The frontends only map input onto it:

```text
crates/
├── shush-core/      # library: no CLI or UI dependencies
│   ├── scanner/     # Parallel discovery, format parsers (vst3, clap, vst2, au), path+stats cache
│   ├── metadata/    # ELF/Mach-O/PE header sniffer, JSON5 moduleinfo parser, BLAKE3 tree hashing
│   ├── ops/         # Guarded root checks, atomic/verified moves, manifest, append-only journal, undo
│   ├── session.rs   # Frontend-neutral state: view, selection, marks, background scan, plan → confirm → execute
│   ├── query.rs     # Fuzzy matching (nucleo-matcher), field:value filters, natural version sort
│   └── config/      # TOML config, tilde expansion, OS default roots, system-prefix detection
├── shush/           # the `shush` binary: clap CLI + ratatui TUI
└── shush-gui/       # the `shush-gui` binary: native GPUI desktop app (opt-in, see below)
```

### Building & Testing

Requires **Rust 1.88+** (Edition 2024).

```sh
# Format, lint, and run unit + integration tests
# (covers fixture bundles, malformed/truncated inputs, rename & cross-FS copy+verify round trips, and CLI e2e)
cargo fmt --all -- --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-features

# Optional: build a static Linux binary
rustup target add x86_64-unknown-linux-musl
cargo build --release -p shush --target x86_64-unknown-linux-musl
```

### Desktop GUI (experimental)

`shush-gui` is a native, keyboard-first window built with [GPUI](https://gpui.rs): no webview, no Electron. It uses the same config, cache, journal and disabled folder as the CLI and TUI, and the same keys. It is not a default workspace member, so plain `cargo build` / `cargo test` never compile it. GPUI needs a recent stable Rust (newer than the 1.88 minimum of the CLI):

```sh
rustup update stable
cargo build --release -p shush-gui
./target/release/shush-gui [--config PATH] [--dry-run]

# Try it safely against a fake plugin tree:
cargo run -p shush --example fixtures -- /tmp/shush-demo
cargo run -p shush-gui -- --config /tmp/shush-demo/config.toml
```

On macOS, shaders compile at startup, so a full Xcode install is not required. Linux builds need the Wayland/X11 development packages GPUI depends on (see the GPUI docs). Linux GUI builds are not covered by CI yet.

---

## Roadmap

| Phase | Scope | Status |
| :---: | :--- | :---: |
| **1 (MVP)** | VST3 + CLAP scanning (Linux & macOS), TUI browse/search/detail, disable/enable, journal + undo, core CLI | ✅ Done |
| **2** | AU (`Info.plist`), VST2 (including basic `yabridge` detection), macOS polish | ✅ Done |
| **3** | Health checks (duplicates, arch mismatch, 32-bit, orphans), group views, expanded `yabridge` diagnostics | Planned |
| **4** | Safe removal to system trash (Freedesktop / Finder) | ✅ Done (pulled forward) |
| **5** | Inventory export (JSON / CSV / Markdown) | Planned |
| **6** | Full CLI (`check`, `export`) | Planned |
| **7** | LV2 (`--features lv2`), Windows paths | Planned |

---

## License

Licensed under the [MIT License](Cargo.toml).
