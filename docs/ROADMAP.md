# Roadmap

Each milestone ships with screenshots, benchmarks and green quality gates.

## M1: Foundation (this release)
- [x] Workspace, strict lint/coverage/mutation/visual gates, CI on Windows, macOS and Linux
- [x] Design system: dark-first tokens (WCAG-checked), Inter, JetBrains Mono, Lucide icons
- [x] JetBrains Islands layout: main toolbar (project, branch, run widgets), tool-window stripes, rounded islands
- [x] Tool windows: Project, Database, Packages, Console, Problems, Column Inspector, Notifications (and an empty Terminal placeholder), each with an Options menu (⋮)
- [x] Search Everywhere (Double Shift) over files, every dataset's columns, and actions; JetBrains default keymap; the letters each result matched are marked, as in JetBrains IDEs
- [x] Idiomatic custom title bars: macOS traffic lights, Windows 11 captions, Linux CSD with GNOME button layout
- [x] Virtualized GPU data grid (f64 scroll math, placeholder rows, scrollbar drag, smooth wheel scrolling)
- [x] A current cell in every grid, as in DataGrip: click or right-click puts it on a cell, arrows, Home and End move it with the view following, Ctrl+C copies its value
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
- [x] Custom editor, phase 1: `dataworks-editor` (rope buffer, multi-cursor selections, grouped undo, indentation folding, highlighting of the lines on screen (tree-sitter in phase 1, our own lexers since M3)) and its iced widget in `dataworks-ui` (gutter with line numbers and fold markers, current line, blinking carets, mouse and wheel, clipboard, IME, JetBrains editing keys); documents and SQL consoles both use it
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

## M3: Clean, explore and share
Built in this order: cleaning first, then the lexers, then the rest.

- [x] Point-and-click cleaning: column actions (rename, convert, fill empty values, trim, replace, split, remove empty rows, remove a column, remove duplicate rows) recorded as steps you can turn off and delete, saved per file in `.dataworks/`; the steps compile to one readable DuckDB query (a CTE per step) that opens as a SQL console
- [ ] Cleaning, next: reorder steps, a column's actions from its header's context menu, save the query as a pixi task
- [x] Our own incremental lexers for Python and SQL replace tree-sitter for highlighting and folding, within the same editor budgets
- [x] Our own SQL formatter and linter in Rust: Reformat Code (Ctrl+Alt+L) and checks for `= NULL`, `NOT IN` over a subquery, joins without a condition, `SELECT *` over a join and unused CTEs, with findings in Problems, grouped under their file with each line
- [x] SQL checks in the editor: wavy underlines, and the inspection widget in the corner (a check, or the count with arrows; F2 / Shift+F2)
- [x] JetBrains New UI details: file-type icons, the project root row, the status bar's order, indent guides
- [ ] SQL checks, next: quick fixes, Reformat Code for Python (ruff in the project's environment)
- [x] Hover previews, on by default with a setting to turn them off: data files in the Project tree (size, rows, columns and types, first rows) and editor tabs (path, saved state, cleaning steps, filter and sort)
- [x] Hover previews in the grid: column headers (nulls, distinct values, range or most frequent values) and cut-off cells (the whole value, JSON laid out on lines)
- [x] Hover previews in SQL: a table's name shows its file's card, a column's name its type, summary and histogram, through the statement's aliases
- [ ] Data overview page per table: a card per column, a map of missing values, correlations
- [ ] Sample mode for huge files: open a random or stratified sample at once, switch to the full data on demand; the status bar says it is a sample

### Understand the data
- [ ] Join assistant: pick two tables; likely join keys found by how much their values overlap, the share of rows that would match, and the JOIN written out
- [ ] Column lineage: a result column's hover card says where it came from (`fare_per_km = fare_usd / distance_km` from `trips.parquet`), traced through the SQL
- [ ] Semantic types: emails, URLs, money, country codes and dates stored as text are marked in the header, with the cleaning step that fits offered
- [ ] Outlier tint: cells far outside a column's usual range (beyond 3 × the interquartile range) faintly tinted; a toggle in the filter bar
- [ ] Time series: gaps and repeated timestamps found, resampling by day, week or month, a calendar heatmap in the Column Inspector
- [ ] Data dictionary: notes on tables and columns in a project TOML file, shown in hover cards and the Column Inspector, exported as Markdown
- [ ] Search inside data: find a value across every dataset in the project, matches listed by file and column

### Data quality
- [ ] Quality rules in `[tool.dataworks]` (not null, unique, ranges, regular expressions), failures in Problems, runnable as a pixi task in CI
- [ ] Query plan view: DuckDB's `EXPLAIN ANALYZE` as a tree with the time and rows of each step

### SQL and code
- [ ] Query history (duration, rows) searchable from Search Everywhere, and saved snippets
- [ ] Query parameters: `{{start_date}}` asks for a value when run; recent values remembered per console
- [ ] Copy the grid's filter, sort and cleaning steps as SQL, Polars or pandas code
- [ ] Scratch files outside the project, and side-by-side editors

### Grid and import
- [ ] CSV import wizard with a live preview (separator, encoding, header row, types)
- [x] Freeze, hide and reorder columns: from the header's context menu, by dragging headers, and with `--hide` and `--freeze`; kept by name when cleaning steps change the columns
- [ ] Saved views: a grid's filter, sort, hidden columns and column order saved by name per file in `.dataworks/`, switched from a dropdown
- [ ] Data bars, color scales and rules (red when negative) in cells
- [ ] Column formats: currency, percent, thousands, bytes, date formats; display only, remembered per file
- [ ] Edit cells and write them back to CSV, Parquet or DuckDB, with undo
- [ ] Paste a table copied from a spreadsheet or web page as a new table; drop files onto the window to add them
- [ ] Spreadsheets: choose the sheet and header row (today the first sheet opens), and query sheets in SQL
- [ ] Nested data: expand struct and list cells; a record view for one row
- [ ] Pivot table builder (rows, columns, values) computed with DuckDB's `PIVOT`, with its SQL

### Share and automate
- [ ] Export a query, its result, charts and notes as one self-contained HTML file, and as PDF
- [ ] Copy cells or rows as a Markdown table, SQL `INSERT`s, CSV or JSON
- [ ] Rerun a pixi task or SQL console when its input files change
- [ ] Project templates (analysis, ETL pipeline, SQL only): `pixi.toml`, folders, example tasks and quality rules
- [ ] Git: change marks in the gutter, a diff viewer, a commit dialog
- [ ] Pipeline graph: which files, SQL and scripts read and write which datasets, drawn as a graph; a changed file reruns what depends on it, in order, and skips steps whose inputs are unchanged
- [ ] Snapshot files: a query, its result and its chart in one small file (SQL and Parquet inside) that opens as it was and can be rerun
- [ ] TODO window for TODO and FIXME comments in SQL and Python; line bookmarks (F11)
- [ ] Presentation mode: larger text, tool windows hidden, the shortcut just pressed shown on screen
- [ ] Tabs and tool windows dragged out into windows of their own
- [ ] Copy or save a chart as PNG or SVG

## IDE polish

- [x] Right-click menus on the Project tree, tabs, the editor and grid headers and cells, with the keymap's shortcuts; New File, Rename and Delete from the tree
- [x] Middle-click closes a tab
- [x] Menus, dialogs and popups that settle in (scale and fade), tool windows that slide open, a caret that fades
- [x] Hover highlights that fade in and out on tree rows, tabs, the toolbar, stripes and tool window buttons
- [x] The editor glides to where a wheel scroll puts it
- [x] New notifications show as a balloon that slides in, stays a few seconds and slides away
- [x] Folds and tree nodes open at once, as in JetBrains IDEs: motion is kept for things that arrive, not for structure
- [x] Recent Files (Ctrl+E), Back and Forward (Ctrl+Alt+Left/Right and the mouse side buttons), Find in Files (Ctrl+Shift+F) with a preview, File Structure (Ctrl+F12) for Python, SQL and Markdown
- [x] Tabs: drag to reorder, preview tabs (italic until edited or double-clicked), pinned tabs, double-click to maximize the editor
- [x] Split the editor right or down (Split and Move, Move to Opposite Group, Unsplit All), or by dragging a tab to an edge; the split is remembered with the project
- [ ] Split Right and Split Down that show the same file in both groups, with one buffer and a caret and scroll position per group
- [x] Ctrl+wheel zoom (and Alt+Shift+. or ,) with a font size hint; a tooltip with name and shortcut on every toolbar and stripe button
- [x] Brackets and quotes typed in pairs, typed over, wrapped around a selection and deleted together; Enter between brackets; Extend and Shrink Selection (Ctrl+W, Ctrl+Shift+W); the matching bracket lit
- [x] Keyboard focus in tool windows: Alt+number focuses a window before it hides it, Esc goes back to the editor, Shift+Esc hides the window
- [x] The Project tree from the keyboard: arrows, Left and Right to collapse and expand, Enter to open, and speed search by typing; Delete, Shift+F6 (Rename) and Ctrl+Shift+C (Copy Path) act on the selected row, and its menu shows those keys
- [x] Switcher (Ctrl+Tab): tool windows and open tabs, the most recent first, switching when Ctrl goes up
- [x] Desktop cursors: the arrow over buttons, tabs and tree rows, the hand only over links
- [x] A click on a folder selects it; a double click or its chevron opens it
- [x] Drag a file or folder onto a folder in the Project tree to move it (the folder lights up; DataWorks asks first; open tabs follow)
- [x] Wheel notches glide in every list and dialog, as the editor does; touchpads and Ctrl+wheel go straight through
- [x] Background work in the status bar: what runs, with a bar that fills or sweeps; Run turns into Rerun and Stop while a file runs
- [x] Every grid says how long its rows took to get: opening the file, the query or the filter
- [x] Quick loads and queries open without flashing "Loading…": the words wait 300 ms
- [x] Dialog buttons in the platform's order: OK, Cancel, Apply on Windows and Linux; OK last on macOS
- [x] Dialogs stay clean while they scroll in the software renderer (patched iced_tiny_skia, see vendor/README.md)
- [x] Toolbar widgets open menus: the project widget lists recent projects, the interpreter widget (also in the status bar) the environment and its actions
- [x] The Database tool window lists attached DuckDB files as sources of their own; tables sort by name, a double click opens one, and a right-click offers Open, New Query Console and Copy Name
- [ ] A branch popup on the Git widget: local branches, checkout, new branch

## M4: Language agents

- [x] Python agent (runs code and reports live objects) started with the pixi environment's Python
- [ ] Rust-side language intelligence: completion and diagnostics from our own parsers + live runtime state
- [x] Python Console and variables, with DataFrames opened as tables
- [x] matplotlib plots shown inline in the Python Console, saved as PNG from a right-click
- [ ] SVG plots, and a Plots tool window that keeps every plot of the session
- [ ] Terminal tool window (a shell in the project folder with the pixi environment active)
- [x] `# %%` cells in `.py` files, run one at a time in the Python Console
- [ ] `-- %%` cells in `.sql` files; cell outputs cached in `.dataworks/`
- [x] R agent in base R over DWP: R Console with variables, data frames as tables, inline plots, SIGINT interrupts; `# %%` cells and highlighting in `.R` files
- [x] Completion from the running console in Python and R files (DWP `complete`): names, attributes, data frame columns, keys and R arguments
- [x] Syntax errors in Python and R files from the console's parser (DWP `diagnose`), underlined and in Problems
- [x] R's `View()` opens the data frame as a table tab (DWP `show_frame`)
- [x] Quick Documentation (Ctrl+Q) from the running console (DWP `inspect`): R help pages, Python docstrings, data frame columns
- [x] Agent conformance suite (`crates/dataworks/tests/agents.rs`) run against every agent in CI
- [x] R agent on Windows (DWP over a local TCP connection; Ctrl+C on the agent's console interrupts a run)
- [x] R output streamed while a statement runs
- [x] The console's width goes to the agents (DWP `set_width`): R's `width` option, `COLUMNS` and the table libraries' print widths in Python
- [ ] Remote data through DuckDB: S3, GCS, HTTP(S), Postgres; credentials in the OS keychain
- [ ] Plugin system, with every IDE action exposed as a typed, replayable command
- [ ] AI assistant plugin (opt-in, not installed by default, with your own API key): Ask your data turns a question into SQL shown and editable before it runs; it drives the whole IDE through the same commands a person uses, live and visible (cursor, typing, opened tabs, queries run), with a step log and stop button; nothing is sent unless you ask

## M5: Visualization and polish
- [x] Quick bar chart for small grouped results (one click in the Results window)
- [ ] Native GPU charts (scatter/line/bar with LTTB downsampling) from any table
- [ ] Chart builder: drag columns onto X, Y, color and facet; the chart is saved next to its query
- [ ] Editor phase 2: minimap
- [ ] Distribution: signed and notarized builds, AppImage, Flatpak, Homebrew, winget
- [ ] In-app updates: a new release found, what changed shown, installed on restart; signed builds only, and can be turned off
- [ ] Guided tour on a bundled sample project at first start, skippable
- [ ] Translations: every UI string ready for translation, languages added as contributed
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
| Cleaning | Point-and-click steps compile to one DuckDB query you can read, save and rerun; no hidden state |
| Hover previews | On by default, with a setting to turn them off |
| AI | Optional plugin, not installed by default, with the user's own key; generated SQL is shown before it runs; acts through the public command layer so every step is visible in real time |
| Remote data | M4, via DuckDB extensions |
| Settings | Searchable settings dialog over `settings.toml` |
| Themes | Built-ins plus high-contrast; TOML user themes |
| Accessibility | Keyboard-first now, AccessKit in M5; reduced motion follows the OS plus a setting |
| Motion | Short eased transitions (120–260 ms), frames only while animating |
| Notebooks | `# %%` cells in plain `.py` / `.sql` files, not `.ipynb` |
| Code editor | Our own iced widget on a rope (ropey), drawing only the rows and columns on screen; documents and consoles share it |
| Parsing | Our own incremental lexers and parsers for Python and SQL, no tree-sitter (phase 1 used tree-sitter grammars; M3 replaces them) |
| Editor phase 1 | Line numbers and current line, tree-sitter highlighting, real undo, multi-cursor and folding; fast on 100 MB / 1M-line files, enforced by a budget |
| Python intelligence | Completion and diagnostics wait for the Python agent: our own parsers plus live runtime state, built once |
| Plots | Agent captures PNG/SVG into a native Plots tool window; no webview |
| First alpha | v0.1.0-alpha.1 with installers once the custom editor lands; nightly builds in between |
| CI | Pushes and PRs test in debug on all three OSes; release builds run nightly |
| Logo | Geometric SVG mark in the accent blue, exported to every OS icon size |
| Keymaps | JetBrains only |
| User docs | In-app Help window (F1): getting started, shortcuts, reporting; plus the README |
| Crashes | Local crash report (no user data) and, on next start, a button that opens a prefilled GitHub issue; nothing sent automatically |
