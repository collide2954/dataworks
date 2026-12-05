<div align="center">

<img src="assets/logo/dataworks.svg" width="96" alt="DataWorks logo">

# DataWorks

**A fast, visual data science IDE, written in Rust with [iced](https://iced.rs).**

[![CI](https://github.com/collide2954/dataworks/actions/workflows/ci.yml/badge.svg)](https://github.com/collide2954/dataworks/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

![DataWorks on Linux, dark appearance](docs/screenshots/linux-dark.png)

</div>

> **Status: alpha (milestone 2).** The data explorer, DuckDB SQL consoles, the
> code editor, and locking and installing pixi environments work today. Expect
> rough edges, and please [report them](https://github.com/collide2954/dataworks/issues/new);
> Help › Report a Problem (F1) fills in your version and OS. See the
> [roadmap](docs/ROADMAP.md).

## Install

Download a build for your system from
[Releases](https://github.com/collide2954/dataworks/releases): the latest alpha,
or **nightly**, rebuilt every night from `main`.

| System | Files |
|---|---|
| Windows 10/11 (x64) | `…-windows-x86_64-setup.exe` (installs for you only, no administrator rights), or the portable `.zip` |
| macOS 11+ | `…-macos-aarch64.dmg` (Apple silicon) or `…-macos-x86_64.dmg` (Intel) |
| Linux (x64, ARM64) | `.deb` for Debian and Ubuntu, or the `.tar.gz` for any distribution with glibc 2.35+ |

The builds are not signed yet, so each OS asks once:

* **Windows**: SmartScreen says it protected your PC; choose *More info*, then *Run anyway*.
* **macOS**: drag DataWorks to Applications, then right-click it and choose *Open*
  (or run `xattr -dr com.apple.quarantine /Applications/DataWorks.app`).
* **Linux**: `sudo apt install ./dataworks-…-linux-x86_64.deb`, or unpack the
  `.tar.gz` and run `bin/dataworks` (copy `share/` to `~/.local/share` for the
  menu entry and icon).

Every file is listed with its SHA-256 in `SHA256SUMS`.

## Why DataWorks

- **Instant on big data.** Parquet and Arrow files are scanned lazily: a 1M-row,
  11-column Parquet file opens in ~30 ms because only the rows on screen are read.
  The grid is GPU-drawn and virtualized, and its scroll math is pixel-exact past 50M rows.
- **Feels like a JetBrains IDE.** Islands layout, tool windows on both stripes,
  the JetBrains keymap, and **Search Everywhere** (press Shift twice) across files,
  every dataset's columns, and actions. Motion is short and subtle: popups fade
  in, wheel scrolling glides, and profile charts grow into place.
- **See your data immediately.** Click a column to profile it: nulls,
  distinct values, mean/median/std, a histogram, or the most frequent values.
- **SQL over every file.** Open a console (Ctrl+Shift+F10, ⇧⌘F10 on macOS) and
  query any dataset by its file name: `trips.parquet` is the view `trips`. DuckDB
  runs in-process, and results open as tabs in the bottom island with the same grid
  and inspector, however many rows they hold. Completion knows your tables,
  columns and aliases. Every grid has a WHERE / ORDER BY bar, as in DataGrip,
  and header arrows sort a column. A small grouped result (a text column and a
  number, up to 50 rows) can switch to a bar chart with one click, and any
  result exports to CSV or Parquet or copies as cells for a spreadsheet. DuckDB database files in the project are
  attached too (`warehouse.duckdb` → `warehouse.<table>`), and everything
  refreshes when files change on disk.
- **Yours to tune.** Settings (Ctrl+Alt+S, ⌘, on macOS) preview changes live and
  save to a hand-editable `settings.toml`. Dark, Light and two high-contrast themes
  are built in; add your own as small TOML files (below). Motion follows the OS's
  reduce-motion preference unless you choose otherwise.
- **A code editor built for big files.** DataWorks draws its own editor: a rope
  buffer and tree-sitter, laying out only what is on screen. A 100 MB,
  million-line file opens in ~50 ms and typing in it takes under a millisecond.
  Multiple carets (Alt+Shift+click, Alt+J to add the next occurrence), folding
  (Ctrl+- / Ctrl+=, or the gutter's chevrons), grouped undo, line numbers and
  JetBrains editing keys, the same in files and SQL consoles.
- **Files edit in place.** Python, SQL and other text files open in editor tabs
  with highlighting, and save themselves the JetBrains way: no Save prompt.
  Changes are written within seconds, when the tab closes, or at once with
  Ctrl+S (⌘S). A file changed on disk reloads unless you have unwritten edits.
- **Run with the project's environment.** Shift+F10 (⌃R on macOS) runs the open
  Python file with the pixi environment's interpreter, in the project folder.
  Output streams into the Run tool window, with errors in red. Ctrl+F2 (⌘F2) stops it.
  SQL files run in DuckDB instead, with results in the Results window; Ctrl+Enter
  (⌘Enter) runs just the statement under the cursor, or the selection, as in DataGrip.
  pixi tasks from `pixi.toml` are listed in the Packages window, each with a ▶ that
  runs it (after its `depends-on` tasks) in the same Run window.
- **pixi-native environments.** Each project is a [pixi](https://pixi.sh) workspace.
  The Packages tool window shows what `pixi.lock` pins and what is installed. It
  solves `pixi.toml` into `pixi.lock` and installs the environment exactly as
  locked, in-process with `rattler`, sharing pixi's package cache.
- **Its own engine protocol.** No LSP and no Jupyter. Language agents speak the
  [DataWorks Engine Protocol](docs/protocol.md) (MessagePack control, Arrow IPC data),
  and language intelligence is computed in Rust.
- **At home on every OS.** Custom title bars that follow each platform's conventions:

| macOS | Windows | Linux |
|---|---|---|
| ![macOS](docs/screenshots/macos-light.png) | ![Windows](docs/screenshots/windows-dark.png) | ![Linux](docs/screenshots/linux-dark.png) |

![Search Everywhere finds columns across every dataset in the workspace](docs/screenshots/search-everywhere.png)

![A SQL console joining two workspace files, with results in the bottom island](docs/screenshots/sql-console.png)

![A WHERE clause above the grid filters a million-row Parquet file through DuckDB](docs/screenshots/filter-bar.png)

![A grouped query's result as a bar chart in the Results window](docs/screenshots/results-chart.png)

![A Python file in the editor: tree-sitter highlighting, line numbers and the current line](docs/screenshots/python-editor.png)

![Folding and multiple carets in the editor widget](docs/screenshots/editor-folds-carets.png)

![Find and Replace in a Python file](docs/screenshots/find-replace.png)

![A failed run: traceback lines link back to the source](docs/screenshots/run-traceback.png)

![The Packages tool window: declared dependencies, pixi tasks, and the locked environment](docs/screenshots/packages-tasks.png)

![Settings in the High Contrast Dark theme](docs/screenshots/settings.png)

![The Welcome screen with recent projects](docs/screenshots/welcome.png)

![Help (F1): getting started, shortcuts, reporting a problem and About](docs/screenshots/help.png)

## Themes

A theme is a TOML file in `themes/` inside the DataWorks config folder
(`~/.config/dataworks` on Linux, `~/Library/Application Support/DataWorks` on
macOS, `%APPDATA%\DataWorks` on Windows). It starts from a built-in theme and
overrides any of its color tokens; DataWorks warns in the console when text
falls below WCAG AA contrast.

```toml
name = "Midnight"
base = "dark"   # dark | light | high-contrast-dark | high-contrast-light

[colors]
accent = "#C678DD"
bg_base = "#16161E"
```

Tokens: `bg_canvas`, `bg_base`, `bg_panel`, `bg_raised`, `bg_hover`, `bg_stripe`,
`border`, `text`, `text_dim`, `text_faint`, `accent`, `accent_soft`, `success`,
`warning`, `danger`.

## Formats

CSV · TSV · Parquet · Arrow IPC / Feather · JSON · NDJSON · Excel / ODS. DuckDB and
SQLite databases are coming in M2.

## Build from source

With [Rust](https://rustup.rs) (the version in `rust-toolchain.toml` installs
itself) and a C++ compiler for DuckDB:

```sh
cargo run --release -p dataworks-data --example gen_demo -- target/demo/taxi-insights
cargo run --release -- -w target/demo/taxi-insights target/demo/taxi-insights/data/trips.parquet
```

`dataworks <folder>` opens a project; with no arguments, the Welcome screen lists
recent projects, creates a new pixi project, or clones a Git repository (with the
system's `git`).

Options: `--select N` (profile column N), `--theme ID` / `--light`,
`--chrome macos|windows|linux` (preview another OS's title bar), `--search QUERY`
(open Search Everywhere), `--sql QUERY` (run it in a console), `--where CONDITION`
(filter the first table), `--run` (run the first file), `--task NAME` (run a pixi
task), `--line N` (select line N of the first file), `--tool NAME` (open a tool
window), `--settings`, `--help-page PAGE`, `--config DIR`, `--screenshot out.png`.
`cargo xtask package` builds the installers for the machine it runs on.

Shortcuts follow the JetBrains default keymap: Double Shift (Search Everywhere),
Ctrl+Shift+A / ⇧⌘A (Find Action), Ctrl+Shift+N / ⇧⌘O (Go to File),
Ctrl+F / ⌘F (Find), F3 / ⌘G (Find Next), Ctrl+R / ⌘R (Replace),
Ctrl+G / ⌘L (Go to Line:Column), Ctrl+/ / ⌘/ (Comment Line), Ctrl+D / ⌘D (Duplicate Line),
Alt+Shift+↑/↓ / ⌥⇧↑/↓ (Move Line), Ctrl+Y / ⌘⌫ (Delete Line), Ctrl+Z / ⌘Z (Undo), Ctrl+Shift+Z / ⇧⌘Z (Redo),
Alt+J / ⌃G (Add Next Occurrence), Ctrl+Alt+Shift+J / ⌃⌘G (Select All Occurrences),
Alt+Shift+click / ⌥⇧click (Add Caret), Ctrl+- / ⌘- and Ctrl+= / ⌘= (Fold, Unfold; with Shift, all),
Shift+F10 / ⌃R (Run), Ctrl+F2 / ⌘F2 (Stop), Ctrl+S / ⌘S (Save All),
Alt+1 / ⌘1 (Project), Alt+4 / ⌘4 (Console), Alt+7 / ⌘7 (Column Inspector),
Ctrl+Shift+F12 / ⇧⌘F12 (Hide All Tool Windows), F1 (Help).

## Engineering standards

DataWorks enforces its quality bar in CI rather than by convention: pedantic clippy
with everything denied, `#![forbid(unsafe_code)]` outside one quarantined FFI crate,
≥90% per-crate line coverage, mutation testing, golden-pixel UI tests, `cargo deny`,
and SPDX headers. See [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/STANDARDS.md](docs/STANDARDS.md).

## Architecture

| Crate | Role |
|---|---|
| `dataworks` | The application: state, update and views (Elm architecture) |
| `dataworks-ui` | Design system: tokens, fonts, icons, title bars, data grid, charts |
| `dataworks-data` | Data engine: format detection, lazy scans, paging, profiling (Polars) |
| `dataworks-protocol` | DataWorks Engine Protocol: messages and sans-IO framing |
| `dataworks-platform` | OS conventions and the only crate allowed native FFI |
| `dataworks-bench` | Performance budgets: times the data paths against `.config/budgets.toml` |
| `xtask` | Repository automation: policy, coverage and performance gates, icons, packaging |

More detail in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## License

[Apache-2.0](LICENSE). Bundled fonts are under their own licenses; see [NOTICE](NOTICE).
The logo (`assets/logo/dataworks.svg`) is part of the project and under the same license.
