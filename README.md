<div align="center">

<img src="assets/logo/dataworks.svg" width="96" alt="DataWorks logo">

# DataWorks

A data science IDE for SQL and Python, written in Rust with [iced](https://iced.rs).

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

## What it does

### Tables

CSV, TSV, Parquet, Arrow, JSON, NDJSON, Excel and ODS files open as tables.
Parquet and Arrow are read lazily, so only the rows on screen are loaded: the demo's
1,000,000-row Parquet file opens in about 30 ms. Click a column header to see its
nulls, distinct values, summary statistics and a histogram or top values. Type
after WHERE or ORDER BY above any grid to filter or sort it with DuckDB.

### Cleaning

The Clean window (on the right) turns clicks into SQL. Select a column, then
rename it, convert its type, fill its empty values, trim spaces, replace text,
split it, remove rows where it is empty, or remove it. Each action adds a step to
a list where it can be turned off or deleted, and the grid shows the result at
once. The steps run as one DuckDB query: *Open as SQL* puts it in a console, one
readable CTE per step, so the cleaning can be saved, reviewed and run again.

### SQL

A SQL console (Ctrl+Shift+F10, or ⇧⌘F10 on macOS) can query every file in the
project by name: `trips.parquet` is the view `trips`. DuckDB database files in the
project are attached as well (`warehouse.duckdb` becomes `warehouse.<table>`).
Ctrl+Enter runs the statement at the caret, and the result opens in the Results
window. From there it can be exported to CSV or Parquet or copied into a
spreadsheet, and a small grouped result (a text column and a number, up to 50
rows) can be shown as a bar chart. Completion covers tables, columns and aliases.

Reformat Code (Ctrl+Alt+L, ⌥⌘L) lays out a SQL file or console: a clause per
line, one column per line in a longer select list, subqueries and CTEs
indented. Problems lists SQL that runs but likely does not do what it says,
such as `= NULL`, `NOT IN` over a subquery that can return a `NULL`, a join
without a condition, `SELECT *` over a join and a CTE that nothing reads; a
click selects the code. The code itself is underlined, and the corner of the
editor counts the findings, with arrows that step through them (F2,
Shift+F2).

Rest the pointer on a data file in the Project tree and a card shows its size,
rows, columns and types and its first rows; rest it on a tab and the card says
where the file is and what the tab shows, cleaning steps and filter included.
In a grid, a column header's card summarizes the column, and a cell whose
value is cut off shows it whole, with JSON laid out on lines. In SQL, a
table's name shows its file's card and a column's name its type, summary and
histogram, through the statement's aliases. Settings, Appearance, Hover
previews turns the cards off.

### Editor

Python, SQL and other text files open in DataWorks's own editor, which uses a
rope buffer and its own Python and SQL lexers, and lays out only the visible
lines. A 100 MB file opens in about 50 ms. It has multiple carets, folding,
indent guides, find and replace, and the JetBrains editing keys. Files are saved
automatically, as in JetBrains IDEs.

### Running code

Shift+F10 (⌃R on macOS) runs the open Python file with the project's pixi
environment. Output goes to the Run window, and traceback lines link back to the
source. The tasks in `pixi.toml` are listed in the Packages window and run from
there.

A Python file can be split into cells with `# %%` lines, as in PyCharm and
VS Code. Ctrl+Enter (⌘↩ on macOS) runs the cell at the caret in the Python
Console, Shift+Enter runs it and moves to the next one, and Alt+Shift+E runs
the selection. The console keeps its variables between runs and lists them
beside the output. A pandas or polars DataFrame opens as a table with a click,
and matplotlib figures are drawn in the console; right-click one to save it as
a PNG.

![A Python file split into cells, run one at a time in the Python Console](docs/screenshots/python-cells.png)

R files work the same way in the R Console, with the Rscript of the
project's environment (add `r-base` to it): `# %%` cells, the selection,
variables, data frames opened as tables (`View(trips)` works as in RStudio),
and plots drawn inline.

In both languages, completion comes from the running console: Ctrl+Space, a
`.` in Python or a `$` in R lists what the session holds, such as the columns
of a data frame. While the console runs, it also checks the file with the
language's own parser: syntax errors are underlined and listed in Problems.

![Completion in a Python file listing the keys of a value in the session](docs/screenshots/runtime-completion.png)

Ctrl+Q shows Quick Documentation for the name at the caret, from the same
console: an R function's help page with its arguments, a Python function's
signature and docstring, or a data frame's columns.

![Quick Documentation for a Python function, with its parameters](docs/screenshots/quick-documentation.png)

Both consoles speak one protocol, [DWP](docs/protocol.md), and each
language's agent is checked against the same conformance tests. The R Console
runs on Linux and macOS; Windows support is planned.

### Environments

Each project is a [pixi](https://pixi.sh) workspace. The Packages window shows
what `pixi.toml` declares, what `pixi.lock` pins and what is installed. DataWorks
can update the lock file and install the environment itself, using `rattler` and
pixi's package cache.

### Layout and keys

The layout follows the JetBrains Islands design, with tool windows on both sides
and the JetBrains keymap. Search Everywhere (press Shift twice) finds files,
columns and actions. Right-click menus on files, tabs, the editor and grid
headers and cells show the same shortcuts as the keymap. A cell's menu filters
the table by its value. Settings (Ctrl+Alt+S, or ⌘, on macOS) are written to a
`settings.toml` you can edit by hand. Each OS gets its own title bar:

| macOS | Windows | Linux |
|---|---|---|
| ![macOS](docs/screenshots/macos-light.png) | ![Windows](docs/screenshots/windows-dark.png) | ![Linux](docs/screenshots/linux-dark.png) |

![Search Everywhere finds columns across every dataset in the workspace](docs/screenshots/search-everywhere.png)

![The editor's right-click menu, with run, comment and find actions](docs/screenshots/context-menu.png)

![A SQL console joining two workspace files, with results in the bottom island](docs/screenshots/sql-console.png)

![A WHERE clause above the grid filters a million-row Parquet file through DuckDB](docs/screenshots/filter-bar.png)

![A grouped query's result as a bar chart in the Results window](docs/screenshots/results-chart.png)

![Problems lists what the SQL linter found in an open file](docs/screenshots/sql-problems.png)

![A hover card on a data file: size, rows, columns with their types, and the first rows](docs/screenshots/hover-preview.png)

![A cut-off JSON cell shown whole in a hover card](docs/screenshots/hover-cell.png)

![A column named in a SQL console: its type, summary and histogram](docs/screenshots/hover-sql.png)

![The Clean window: actions on the selected column and the steps that make one SQL query](docs/screenshots/clean.png)

![A Python file in the editor: highlighting, line numbers and the current line](docs/screenshots/python-editor.png)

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

CSV, TSV, Parquet, Arrow IPC (Feather), JSON, NDJSON, Excel and ODS open as
tables. DuckDB database files are attached to the SQL consoles; SQLite is not
supported yet.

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
(filter the first table), `--hide A,B` and `--freeze C` (hide columns of the first
table, keep it fixed up to column C), `--run` (run the first file), `--task NAME` (run a pixi
task), `--line N` (select line N of the first file), `--tool NAME` (open a tool
window), `--settings`, `--help-page PAGE`, `--config DIR`, `--size WxH`,
`--screenshot out.png`.
`cargo xtask package` builds the installers for the machine it runs on.

Shortcuts follow the JetBrains default keymap. Help (F1) lists them all; the
common ones are:

| Action | Windows and Linux | macOS |
|---|---|---|
| Search Everywhere | Shift Shift | ⇧⇧ |
| Find Action | Ctrl+Shift+A | ⇧⌘A |
| Go to File | Ctrl+Shift+N | ⇧⌘O |
| Go to Line:Column | Ctrl+G | ⌘L |
| Recent Files | Ctrl+E | ⌘E |
| Switcher | Ctrl+Tab | ⌃⇥ |
| File Structure | Ctrl+F12 | ⌘F12 |
| Back, Forward | Ctrl+Alt+Left, Ctrl+Alt+Right | ⌘[, ⌘] |
| Find in Files | Ctrl+Shift+F | ⇧⌘F |
| Find, Replace | Ctrl+F, Ctrl+R | ⌘F, ⌘R |
| Add Next Occurrence | Alt+J | ⌃G |
| Comment Line | Ctrl+/ | ⌘/ |
| Extend, Shrink Selection | Ctrl+W, Ctrl+Shift+W | ⌥↑, ⌥↓ |
| Run, Stop | Shift+F10, Ctrl+F2 | ⌃R, ⌘F2 |
| Run SQL statement | Ctrl+Enter | ⌘⏎ |
| Project, Console, Inspector (focus, then hide) | Alt+1, Alt+4, Alt+7 | ⌘1, ⌘4, ⌘7 |
| Back to the editor, and hide the tool window | Esc, Shift+Esc | ⎋, ⇧⎋ |
| Hide All Tool Windows | Ctrl+Shift+F12 | ⇧⌘F12 |
| Settings | Ctrl+Alt+S | ⌘, |

## Engineering standards

CI checks the code on every push: pedantic clippy with all warnings denied,
`#![forbid(unsafe_code)]` outside one quarantined FFI crate, at least 90% line
coverage per crate, mutation testing, golden-pixel UI tests, `cargo deny`,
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
