# Architecture

```
        ┌──────────────────────────────── dataworks (app) ─────────────────────────────────┐
        │   App state ── update(Message) ── view() ── Tasks (spawn_blocking, streams)       │
        └──────┬──────────────┬──────────────┬──────────────┬───────────────┬──────────────┬┘
               │              │              │              │               │              │
        dataworks-ui   dataworks-data  dataworks-sql  dataworks-env  dataworks-protocol  dataworks-platform
     tokens, fonts,    Polars engine   DuckDB, views, pixi.lock,     DWP messages     OS chrome conventions,
     icons, title bar, paging,         attached DBs,  prefixes,      sans-IO framing  native dialogs
     grid, charts      profiles        SQL lexer      solve, install                  (only crate allowed FFI)
```

## Principles

1. **The UI thread never blocks.** File opens, page fetches and profiles run on the
   blocking pool and come back as messages. The grid draws placeholder rows until
   data arrives.
2. **Read only what is on screen.** Parquet and Arrow are scanned lazily with slice
   and projection push-down; the app keeps a 512-row page around the viewport.
3. **Pure logic, thin widgets.** Grid geometry (`grid/layout.rs`), protocol framing
   and format detection are plain functions with exhaustive tests; widgets only
   translate events and draw.
4. **Our own protocol.** IDE ↔ language agents speak DWP ([spec](protocol.md)):
   MessagePack control frames, Arrow IPC data frames. Agents stay thin (execute and
   report live objects); completion and diagnostics are computed in Rust.
5. **One grid for everything.** SQL results are written to Parquet under
   `.dataworks/results/` and opened as lazy datasets, so a billion-row query
   result pages and profiles exactly like a file. Every workspace dataset is a
   DuckDB view named after its file.
6. **pixi-native.** A DataWorks project is a pixi workspace. `dataworks-env`
   reads `pixi.lock` and each environment's prefix with `rattler`, shows how they
   differ, solves the manifest's conda dependencies into `pixi.lock` (keeping
   locked versions where it can), and installs an environment exactly as
   locked, in-process, into `.pixi/envs/<name>` with the package cache pixi
   itself uses. PyPI dependencies are still resolved by pixi.

## Window chrome

| OS | Decorations | Title bar |
|---|---|---|
| macOS | native, transparent, full-size content view | 78 px inset for the real traffic lights |
| Windows | none (undecorated shadow, rounded corners) | 46×36 caption buttons, red close; Snap Layouts in M2 |
| Linux | none (client-side) | round buttons honoring GNOME `button-layout` / `DATAWORKS_BUTTON_LAYOUT` |

Undecorated windows get invisible 5 px resize handles on every edge and corner.
