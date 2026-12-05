# Roadmap

Each milestone ships with screenshots, benchmarks and green quality gates.

## M1: Foundation (this release)
- [x] Workspace, strict lint/coverage/mutation/visual gates, CI on Windows, macOS and Linux
- [x] Design system: dark-first tokens (WCAG-checked), Inter, JetBrains Mono, Lucide icons
- [x] JetBrains Islands layout: main toolbar (project, branch, run widgets), tool-window stripes, rounded islands
- [x] Tool windows: Project, Database, Packages, Console, Problems, Column Inspector, Notifications (and an empty Terminal placeholder)
- [x] Search Everywhere (Double Shift) over files, every dataset's columns, and actions; JetBrains default keymap
- [x] Idiomatic custom title bars: macOS traffic lights, Windows 11 captions, Linux CSD with GNOME button layout
- [x] Virtualized GPU data grid (f64 scroll math, placeholder rows, scrollbar drag, smooth wheel scrolling)
- [x] Subtle motion: eased tweens (120–260 ms), frames only while animating, none in screenshot mode
- [x] Polars engine: CSV, TSV, Parquet, Arrow IPC, JSON, NDJSON, Excel/ODS; lazy columnar scans
- [x] Column inspector: nulls, distinct values, stats, histogram, top values
- [x] DataWorks Engine Protocol v1: messages + sans-IO framing (property-tested)

## M2: SQL, environments and editor (in this order)
- [x] DuckDB SQL console tabs (the DataWorks editor with SQL highlighting and Rust-side table/column completion); every workspace dataset auto-registered as a view named after its file (`trips.parquet` → `trips`)
- [x] SQL results as tabs in the bottom island (DataGrip-style), same grid and inspector
- [x] Consoles saved as `.sql` files in `.dataworks/consoles/`; open tabs and the active tab restored
- [x] Project kept in step with its folder: tree, search index, open tabs and SQL views refresh when files change on disk
- [x] `.duckdb` files attached read-only as SQL catalogs: `db.table` completion; opening one lists its tables
- [ ] SQLite files attached (needs DuckDB's sqlite extension bundled, not downloaded at run time)
- [x] DataGrip-style WHERE / ORDER BY bar above every grid (DuckDB), header clicks cycle sort
- [x] Resizable island splitters, remembered per project
- [x] Per-project state in `.dataworks/workspace.toml` (auto-gitignored): island sizes and open tool windows
- [ ] Shared project settings in `[tool.dataworks]`
- [x] Welcome screen: recent projects, new pixi project, open
- [x] Welcome: native folder picker (XDG desktop portal or zenity on Linux, system panels on macOS and Windows)
- [x] Welcome: clone from Git (the system `git`, no prompts; the error line shown on failure)
- [x] `dataworks-env`: `pixi.lock` and environment prefixes read with `rattler`; the Packages tool window shows locked versions and what is missing or changed
- [x] Install an environment exactly as locked, in-process (rattler installer, pixi's package cache), with progress
- [x] Solve conda dependencies and write `pixi.lock` in-process (rattler solve + repodata gateway), keeping locked versions
- [ ] PyPI dependencies in the solve (uv)
- [x] Text files open in editor tabs: Python and SQL highlighting, JetBrains-style autosave and Save All, reload on disk change
- [x] Run the current Python file with the default environment (Shift+F10), output streamed to a Run tool window, Stop
- [x] pixi tasks: listed in the Packages tool window and run with their `depends-on` tasks, in the system shell (pixi's `deno_task_shell` syntax is not emulated)
- [x] Editor actions: Find/Replace (Replace All is one undo step), Go to Line:Column, comment, duplicate and move lines, undo/redo, traceback links from Run output
- [x] Custom editor, phase 1: `dataworks-editor` (rope buffer, multi-cursor selections, grouped undo, indentation folding, incremental tree-sitter highlighting of the lines on screen) and its iced widget in `dataworks-ui` (gutter with line numbers and fold markers, current line, blinking carets, mouse and wheel, clipboard, IME, JetBrains editing keys); documents and SQL consoles both use it
- [x] Editor budgets: a 100 MB, 1M-line file opens in ~50 ms and a keystroke takes < 1 ms; big files parse in slices of a few ms per frame, so typing never waits for highlighting
- [ ] Editor: word wrap, Find in the widget's selection, bracket matching, rectangular selection
- [x] First alpha: installers for Windows (per-user NSIS, zip), macOS (dmg, Apple silicon and Intel) and Linux (deb, tar.gz; x64 and ARM64) built by `cargo xtask package`, published nightly and on `v*` tags
- [x] Logo, with every app icon rendered from its SVG (`cargo xtask icons`, checked in CI)
- [x] Help window (F1): getting started, shortcuts, report a problem, about
- [x] Crash reports: saved locally on a panic; the next start offers a prefilled GitHub issue; nothing sent automatically
- [x] Performance budgets enforced in CI for the data paths (first screen of a 10M-row Parquet file, paging, profiling, SQL) and the editor (`.config/budgets.toml`)
- [ ] Budgets for the window: cold start < 300 ms, frame < 8 ms, idle RAM < 150 MB
- [ ] Windows 11 Snap Layouts (quarantined FFI in `dataworks-platform`)
- [x] Settings: JetBrains-style searchable dialog (Ctrl+Alt+S / ⌘,) saved to a hand-editable `settings.toml`
- [x] Themes: Islands Dark/Light plus high-contrast variants; user themes as TOML token files, WCAG-checked on load
- [x] Reduced motion: follow the OS preference, plus a `reduce_motion` setting

## M3: Language agents
- [ ] Python agent (executes code and reports live objects) installed into the pixi env
- [ ] Rust-side language intelligence: completion and diagnostics from tree-sitter analysis + live runtime state
- [ ] Console, variable explorer, rich display (PNG/SVG plots)
- [ ] Terminal tool window (a shell in the project folder with the pixi environment active)
- [ ] Notebooks as `# %%` / `-- %%` cells in plain `.py` / `.sql` files; outputs cached in `.dataworks/`
- [ ] R agent
- [ ] Remote data through DuckDB: S3, GCS, HTTP(S), Postgres; credentials in the OS keychain
- [ ] Plugin system, with every IDE action exposed as a typed, replayable command
- [ ] AI assistant plugin (opt-in, not installed by default): drives the whole IDE through the same commands a person uses, live and visible (cursor, typing, opened tabs, queries run), with a step log and stop button

## M4: Visualization and polish
- [x] Quick bar chart for small grouped results (one click in the Results window)
- [ ] Native GPU charts (scatter/line/bar with LTTB downsampling) from any table
- [ ] Editor phase 2: minimap
- [ ] Distribution: signed and notarized builds, AppImage, Flatpak, Homebrew, winget, in-app update check
- [ ] Screen readers via AccessKit
- [ ] Opt-in, anonymous telemetry (off by default, documented schema)

## Decisions

| Topic | Decision |
|---|---|
| Layout | Explorer + editor (Positron/RStudio), JetBrains Islands styling and tool windows |
| Keymap | JetBrains default keymap (macOS variant on macOS), keyboard-first |
| SQL | DuckDB everywhere: consoles and the grid's WHERE/ORDER BY bar; results in the bottom island |
| Project state | `.dataworks/` folder (like `.idea`), auto-gitignored |
| Releases | 0.x per milestone plus nightly builds; changelog from Conventional Commits |
| Engines | Polars for files, DuckDB for SQL |
| Environments | pixi-native, `rattler` crates embedded |
| Language tooling | No LSP and no Jupyter: the DataWorks Engine Protocol (MessagePack + Arrow IPC) |
| Agents | Thin per-language agents execute code and report live objects; all intelligence in Rust |
| Platforms | Windows 10 1809+, macOS 12+, Linux glibc 2.31+ |
| Telemetry | Opt-in, anonymous |
| AI | Optional plugin, not installed by default; acts through the public command layer so every step is visible in real time |
| Remote data | M3, via DuckDB extensions |
| Settings | Searchable settings dialog over `settings.toml` |
| Themes | Built-ins plus high-contrast; TOML user themes |
| Accessibility | Keyboard-first now, AccessKit in M4; reduced motion follows the OS plus a setting |
| Motion | Short eased transitions (120–260 ms), frames only while animating |
| Notebooks | `# %%` cells in plain `.py` / `.sql` files, not `.ipynb` |
| Code editor | Our own iced widget on a rope (ropey) and tree-sitter, drawing only the rows and columns on screen; documents and consoles share it |
| Editor phase 1 | Line numbers and current line, tree-sitter highlighting, real undo, multi-cursor and folding; fast on 100 MB / 1M-line files, enforced by a budget |
| Python intelligence | Completion and diagnostics wait for the Python agent: tree-sitter analysis plus live runtime state, built once |
| Plots | Agent captures PNG/SVG into a native Plots tool window; no webview |
| First alpha | v0.1.0-alpha.1 with installers once the custom editor lands; nightly builds in between |
| CI | Pushes and PRs test in debug on all three OSes; release builds run nightly |
| Logo | Geometric SVG mark in the accent blue, exported to every OS icon size |
| Keymaps | JetBrains only |
| User docs | In-app Help window (F1): getting started, shortcuts, reporting; plus the README |
| Crashes | Local crash report (no user data) and, on next start, a button that opens a prefilled GitHub issue; nothing sent automatically |
