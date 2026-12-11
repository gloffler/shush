<div align="center">

```text
      │  ┃  │
   │  ┃  █  ┃  │  ╷
 ──┼──╂──█──╂──┼──┼──·──·──·   s h u s h
   │  ┃  █  ┃  │  ╵
      │  ┃  │
```

**A fast, keyboard-driven TUI & CLI manager for audio plugins — without opening a DAW.**

[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange?style=flat-square&logo=rust&logoColor=white)](#install)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](#license)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS-lightgrey?style=flat-square)](#configuration)
[![Zero Execution](https://img.shields.io/badge/binaries-never%20executed-2ea44f?style=flat-square)](#safety-model)

[Features](#highlights) · [Quick Start](#try-it-safely) · [Usage](#usage) · [Keybindings](#keybindings) · [Safety Model](#safety-model) · [Configuration](#configuration) · [Roadmap](#roadmap)

</div>

---

```text
 shush │ 8 plugins · 1 marked │ sort: name ↑ │ format: all
┌ Plugins ───────────────────────────────────────────────────────┐┌ Details ─────────────────────────────┐
│   Name            Vendor       Fmt  Version   Arch      Status ││ Wobble                               │
│   Empty           —            VST3 —         ?         broken ││                                      │
│   Garbage         —            CLAP —         ?         broken ││ Vendor    Acme Audio                 │
│   MacOnly         —            VST3 —         universal active ││ Version   1.4.2                      │
│   Nested Synth    Other Co     VST3 2.0.0     x86_64    active ││ Format    VST3                       │
│   NoInfo          —            VST3 —         x86_64    active ││ Status    active                     │
│ ● Old32           —            CLAP —         x86       active ││ Arch      x86_64  (linux)            │
│ ▶ Wobble          Acme Audio   VST3 1.4.2     x86_64    active ││ Scope     user                       │
│   Wobble          —            CLAP —         x86_64    active ││ Size      24.8 KiB                   │
│                                                                ││ Category  Fx, Modulation             │
│                                                                ││ Id        7f3a9c12e4                 │
│                                                                ││ Hash      a94b0e11c3d82f71           │
│                                                                ││ Path      ~/.vst3/Wobble.vst3        │
└────────────────────────────────────────────────────────────────┘└──────────────────────────────────────┘
 j/k move   / search   space mark   d disable   e enable   u undo   s/S sort   f format   ? help   q quit
```

> [!IMPORTANT]
> **shush never loads or executes plugin binaries.** It inspects bundle layouts, `moduleinfo.json` and `Info.plist` metadata, and binary headers (ELF, Mach-O thin/universal, PE) only — so a broken, incompatible, or untrusted plugin can never crash or execute code.

---

## Highlights

- **Zero binary execution** — reads bundle structures, JSON5 `moduleinfo.json` manifests, `Info.plist` files (XML or binary, including AU `AudioComponents`), and up to 8 KiB of binary headers to detect platform and CPU architecture (`x86_64`, `arm64`, `universal`, `x86`, `arm`).
- **VST3, CLAP, VST2 and AU** — VST2 `.so` files are checked for the `VSTPluginMain` symbol name (without loading them), and a `.so` next to a same-named `.dll` is shown as a yabridge bridge.
- **Fast parallel scanning with smart caching** — scans across all CPU cores and caches results in `index.json`, invalidating entries only when size, file count, or newest mtime changes (and reusing cache hits across disable/enable moves).
- **Fuzzy search & structured queries** — powered by `nucleo-matcher` for instant fuzzy matching on name and vendor, combinable with `field:value` filters and natural version sorting (`1.10` > `1.9`).
- **Reversible disable / enable** — moves plugins out of DAW scan paths into a shush-managed directory, tracks original paths in `manifest.json`, records every batch in an append-only `journal.jsonl`, and reverses operations with `u` or `shush undo`.
- **Trash, never delete** — `x` / `shush remove` moves plugins to the system trash (freedesktop / Finder / Recycle Bin); undo restores them where the OS allows.
- **TUI + scriptable CLI** — browse interactively in `ratatui` or automate with `list --json`, `scan`, `disable`, `enable`, `remove`, `undo`, and `--dry-run`.
- **Adaptive 16-color palette** — uses only named ANSI colors plus bold, dim, and reverse video so it follows your terminal's dark or light theme (with `mono`, `--no-color`, and `NO_COLOR` support).

---

## Install

Requires **Rust 1.88+** (Edition 2024).

```sh
# Install from source
cargo install --path .

# Optional: build a static Linux binary
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
```

## Try it safely

Spin up a self-contained fake plugin tree (header-only dummy binaries — nothing executable) so you can test the TUI and CLI without touching your real plugin folders:

```sh
cargo run --example fixtures -- /tmp/shush-demo
export SHUSH_CONFIG=/tmp/shush-demo/config.toml

cargo run             # launch the interactive TUI
cargo run -- list     # list plugins in the terminal
```

---

## Usage

Run `shush` with no subcommand to open the TUI, or use the CLI for scripting and batch workflows:

```sh
shush                                           # open the interactive TUI
shush list [-f vst3] [-q QUERY] [-s SORT] [--json]
shush scan [--no-cache]                         # rescan roots and refresh cache
shush disable <ID|PREFIX|NAME>...               # move plugins to disabled dir
shush enable  <ID|PREFIX|NAME>...               # restore plugins to original paths
shush remove  <ID|PREFIX|NAME>...               # move to the system trash (aliases: delete, rm, trash)
shush undo                                      # reverse the last batch
```

| Global flag | Effect |
| :--- | :--- |
| `--config <PATH>` | Use an alternate config file (overrides `$SHUSH_CONFIG`) |
| `--dry-run` | Print the exact move plan without touching the filesystem |
| `--allow-system` | Permit modifying plugins under system paths (`/usr`, `/Library`, `/opt`, …) |
| `--no-color` | Disable ANSI colors (also respects `NO_COLOR`) |

**Target matching:** `disable`, `enable` and `remove` accept a full 10-char hex ID, a unique ID prefix (4+ hex chars), or a case-insensitive exact plugin name.

**Exit codes:** `0` success · `1` error · `2` partial completion (one or more items skipped or failed partway).

### Search & query syntax

Free text is fuzzy-matched against plugin **name** and **vendor**. Mix in `field:value` tokens for substring filtering on any field:

`name:` · `vendor:` · `format:` · `version:` · `arch:` · `status:` · `path:` · `scope:`

```text
serum format:vst3          # fuzzy match "serum" within VST3 plugins
status:disabled            # show only disabled plugins
arch:x86 scope:system      # 32-bit plugins installed system-wide
vendor:acme format:clap    # Acme plugins in CLAP format
```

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
| <kbd>!</kbd> | Unlock / lock system paths |
| <kbd>?</kbd> / <kbd>q</kbd> | Help overlay / quit |

</td>
</tr>
</table>

---

## Safety Model

Audio plugin libraries represent years of projects and licenses. `shush` is built around six non-negotiable invariants:

1. **Nothing is ever deleted.** Disabling moves a bundle to `<data_dir>/disabled/<format>/<id>/` where DAWs won't scan it, recording its original path in `manifest.json`. Enabling moves it right back. Removing moves it to the **system trash** (freedesktop trash on Linux, Finder on macOS, Recycle Bin on Windows). There is no permanent-delete code path. Undo restores from the trash on Linux and Windows. macOS doesn't let programs restore from the Trash, so `shush` warns before the removal and you use Finder's **Put Back**.
2. **Plan, confirm, and journal.** Every mutation is planned first without touching disk. The TUI shows every exact `from → to` path in a confirmation overlay (and `--dry-run` prints the same plan). Completed moves are appended to `journal.jsonl` so `u` / `shush undo` can reverse the entire last batch.
3. **Atomic & verified moves.** On the same filesystem, moves are a single `rename(2)`. Across filesystems, `shush` copies to a hidden `.shush-tmp` sibling, verifies full directory-tree equality via **BLAKE3**, renames it into place, and only then removes the original. If verification fails, the original is untouched.
4. **Root-jailed & symlink-safe.** Every source and destination is verified by `Guard` against canonicalized parent directories so traversal or symlinked folders cannot escape the configured plugin roots or disabled directory. Symlinks are never followed during scans or moves — a symlinked plugin is moved as a link.
5. **System paths locked by default.** Anything under `/usr`, `/Library`, `/System`, `/opt`, `Program Files`, etc. is refused unless you explicitly pass `--allow-system` or press <kbd>!</kbd> in the TUI. If elevated permissions are required, `shush` tells you — it never invokes `sudo`.
6. **Untrusted input isolation.** Binary sniffing is capped at 8 KiB with bounds-checked parsing, `moduleinfo.json` and `Info.plist` are capped at 1 MiB and checked for nesting depth without recursion before parsing (a deeply nested file could otherwise overflow the stack), `CFBundleExecutable` must name a file inside the bundle, and format parsers run inside `catch_unwind`. Malformed bundles appear as `broken` rather than crashing the tool.

---

## Configuration

Config resolution order: `--config <PATH>` → `$SHUSH_CONFIG` → OS config directory. A missing config file uses all defaults; every field is optional.

```toml
default_roots = true             # scan standard OS plugin folders
ignore = ["~/.vst3/old"]         # paths never scanned or touched
disabled_dir = "~/plugins-off"   # default: <data_dir>/disabled
# data_dir = "..."               # override journal & manifest directory
# cache_dir = "..."              # override scan cache directory

sort = "name"                    # name | vendor | format | version | arch | status | size | path
sort_desc = false
theme = "auto"                   # auto (16 ANSI colors) | mono

[paths]                          # extra scan roots per format
vst3 = ["~/Music/VST3"]
clap = []
```

<details>
<summary><strong>Default OS paths & state locations</strong></summary>

| | Linux | macOS |
| :--- | :--- | :--- |
| **Config** | `~/.config/shush/config.toml` | `~/Library/Application Support/shush/config.toml` |
| **Data** *(manifest, journal, disabled)* | `~/.local/share/shush/` | `~/Library/Application Support/shush/` |
| **Cache** *(scan index)* | `~/.cache/shush/index.json` | `~/Library/Caches/shush/index.json` |
| **VST3 roots** | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` |
| **CLAP roots** | `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap` | `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP` |
| **VST2 roots** | `~/.vst`, `/usr/lib/vst`, `/usr/local/lib/vst` | `~/Library/Audio/Plug-Ins/VST`, `/Library/Audio/Plug-Ins/VST` |
| **AU roots** | — | `~/Library/Audio/Plug-Ins/Components`, `/Library/Audio/Plug-Ins/Components` |

</details>

---

## Architecture & Development

All core logic lives in the `shush` library crate and is tested independently of a terminal:

```text
src/
├── scanner/     # Parallel discovery, format parsers (vst3, clap, vst2, au), path+stats cache
├── metadata/    # ELF/Mach-O/PE header sniffer, JSON5 moduleinfo parser, BLAKE3 tree hashing
├── ops/         # Guarded root checks, atomic/verified moves, manifest, append-only journal, undo
├── query.rs     # Fuzzy matching (nucleo-matcher), field:value filters, natural version sort
├── ui/          # Pure-state ratatui app, responsive layout rendering, 16-color/mono themes
├── cli/         # clap subcommands, target resolution, table & JSON output
└── config/      # TOML config, tilde expansion, OS default roots, system-prefix detection
```

Run formatting, lints, and the full unit + integration test suite (covering fixture bundles, malformed/truncated inputs, rename & cross-FS copy+verify round trips, and CLI end-to-end tests):

```sh
cargo fmt --all -- --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-features
```

---

## Roadmap

| Phase | Scope | Status |
| :---: | :--- | :---: |
| **1 (MVP)** | VST3 + CLAP scanning (Linux & macOS), TUI browse/search/detail, disable/enable, journal + undo, core CLI | ✅ Done |
| **2** | AU (`Info.plist`), VST2, macOS polish | ✅ Done |
| **3** | Health checks (duplicates, arch mismatch, 32-bit, orphans), group views, yabridge detection | Planned |
| **4** | Safe removal to system trash (Freedesktop / Finder) | ✅ Done (pulled forward) |
| **5** | Inventory export (JSON / CSV / Markdown) | Planned |
| **6** | Full CLI (`check`, `export`) | Planned |
| **7** | LV2 (`--features lv2`), Windows paths | Planned |

---

## License

Licensed under the [MIT License](Cargo.toml).
