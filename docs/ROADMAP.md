# Roadmap

Each milestone ships with screenshots, benchmarks and green quality gates.

## M1: Foundation (this release)
- [x] Workspace, strict lint/coverage/mutation/visual gates, CI on Windows, macOS and Linux
- [x] Design system: dark-first tokens (WCAG-checked), Inter, JetBrains Mono, Lucide icons
- [x] Idiomatic custom title bars: macOS traffic lights, Windows 11 captions, Linux CSD with GNOME button layout
- [x] Virtualized GPU data grid (f64 scroll math, placeholder rows, scrollbar drag)
- [x] Polars engine: CSV, TSV, Parquet, Arrow IPC, JSON, NDJSON, Excel/ODS; lazy columnar scans
- [x] Column inspector: completeness, distinct values, stats, histogram, top values
- [x] DataWorks Engine Protocol v1: messages + sans-IO framing (property-tested)

## M2: Environments, SQL and editor
- [ ] `dataworks-env`: pixi workspaces via embedded `rattler` (solve, install, lock, envs panel)
- [ ] DuckDB: SQL tabs, every workspace file auto-registered as a table, export results; `.duckdb` / `.sqlite` files
- [ ] Custom rope-based editor widget, phase 1 (tree-sitter highlighting, selection, undo)
- [ ] Performance budgets enforced in CI: cold start < 300 ms, 1 GB Parquet first screen < 1 s, frame < 8 ms, idle RAM < 150 MB
- [ ] Windows 11 Snap Layouts (quarantined FFI in `dataworks-platform`)

## M3: Language agents
- [ ] Python agent (executes code and reports live objects) installed into the pixi env
- [ ] Rust-side language intelligence: completion and diagnostics from tree-sitter analysis + live runtime state
- [ ] Console, variable explorer, rich display (PNG/SVG plots)
- [ ] R agent

## M4: Visualization and polish
- [ ] Native GPU charts (scatter/line/bar with LTTB downsampling) from any table
- [ ] Editor phase 2: multi-cursor, folding, minimap
- [ ] Distribution: MSI, DMG, AppImage/.deb, Flatpak, Homebrew, winget (cargo-dist)
