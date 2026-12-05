<div align="center">

# DataWorks

**A fast, visual data science IDE, written in Rust with [iced](https://iced.rs).**

[![CI](https://github.com/collide2954/dataworks/actions/workflows/ci.yml/badge.svg)](https://github.com/collide2954/dataworks/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

![DataWorks on Linux, dark appearance](docs/screenshots/linux-dark.png)

</div>

> **Status: early development (milestone 2).** The data explorer and DuckDB SQL
> consoles work today; pixi environments and the editor are next. See the
> [roadmap](docs/ROADMAP.md).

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
  and header arrows sort a column.
- **pixi-native environments.** Each project is a [pixi](https://pixi.sh) workspace
  (coming in M2: environments managed in-process via `rattler`).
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

## Formats

CSV · TSV · Parquet · Arrow IPC / Feather · JSON · NDJSON · Excel / ODS. DuckDB and
SQLite databases are coming in M2.

## Try it

```sh
cargo run --release -p dataworks-data --example gen_demo -- target/demo/taxi-insights
cargo run --release -- -w target/demo/taxi-insights target/demo/taxi-insights/data/trips.parquet
```

Options: `--select N` (profile column N), `--light`, `--chrome macos|windows|linux`
(preview another OS's title bar), `--search QUERY` (open Search Everywhere),
`--screenshot out.png`.

Shortcuts follow the JetBrains default keymap: Double Shift (Search Everywhere),
Ctrl+Shift+A / ⇧⌘A (Find Action), Ctrl+Shift+N / ⇧⌘O (Go to File),
Alt+1 / ⌘1 (Project), Alt+4 / ⌘4 (Console), Alt+7 / ⌘7 (Column Inspector),
Ctrl+Shift+F12 / ⇧⌘F12 (Hide All Tool Windows).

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
| `xtask` | Repository automation: policy, coverage gates |

More detail in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## License

[Apache-2.0](LICENSE). Bundled fonts are under their own licenses; see [NOTICE](NOTICE).
