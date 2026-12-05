# Roadmap

Each milestone ships with screenshots, benchmarks and green quality gates.

## M1: Foundation (this release)
- [x] Workspace, strict lint/coverage/mutation/visual gates, CI on Windows, macOS and Linux
- [x] Design system: dark-first tokens (WCAG-checked), Inter, JetBrains Mono, Lucide icons
- [x] JetBrains Islands layout: main toolbar (project, branch, run widgets), tool-window stripes, rounded islands
- [x] Tool windows: Project, Database, Packages, Console, Problems, Terminal, Column Inspector, Notifications
- [x] Search Everywhere (Double Shift) over files, every dataset's columns, and actions; JetBrains default keymap
- [x] Idiomatic custom title bars: macOS traffic lights, Windows 11 captions, Linux CSD with GNOME button layout
- [x] Virtualized GPU data grid (f64 scroll math, placeholder rows, scrollbar drag, smooth wheel scrolling)
- [x] Subtle motion: eased tweens (120–260 ms), frames only while animating, none in screenshot mode
- [x] Polars engine: CSV, TSV, Parquet, Arrow IPC, JSON, NDJSON, Excel/ODS; lazy columnar scans
- [x] Column inspector: completeness, distinct values, stats, histogram, top values
- [x] DataWorks Engine Protocol v1: messages + sans-IO framing (property-tested)

## M2: SQL, environments and editor (in this order)
- [ ] DuckDB SQL console tabs; every workspace file auto-registered as a table; `.duckdb` / `.sqlite` attach
- [ ] SQL results as tabs in the bottom island (DataGrip-style), same grid and inspector
- [ ] DataGrip-style WHERE / ORDER BY bar above every grid (DuckDB), header clicks cycle sort
- [ ] Resizable island splitters, remembered per project
- [ ] Per-project state in `.dataworks/workspace.toml` (auto-gitignored); shared settings in `[tool.dataworks]`
- [ ] Welcome window: recent projects, new pixi project, open, clone
- [ ] `dataworks-env`: pixi workspaces via embedded `rattler` (solve, install, lock) in the Packages tool window
- [ ] Custom rope-based editor widget, phase 1 (tree-sitter highlighting, selection, undo)
- [ ] Performance budgets enforced in CI: cold start < 300 ms, 1 GB Parquet first screen < 1 s, frame < 8 ms, idle RAM < 150 MB
- [ ] Windows 11 Snap Layouts (quarantined FFI in `dataworks-platform`)
- [ ] User settings in `settings.toml`

## M3: Language agents
- [ ] Python agent (executes code and reports live objects) installed into the pixi env
- [ ] Rust-side language intelligence: completion and diagnostics from tree-sitter analysis + live runtime state
- [ ] Console, variable explorer, rich display (PNG/SVG plots)
- [ ] R agent

## M4: Visualization and polish
- [ ] Native GPU charts (scatter/line/bar with LTTB downsampling) from any table
- [ ] Editor phase 2: multi-cursor, folding, minimap
- [ ] Distribution: MSI, DMG, AppImage/.deb, Flatpak, Homebrew, winget (cargo-dist)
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
| Accessibility | Keyboard-first now, AccessKit in M4 |
