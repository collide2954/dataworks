# Patched dependencies

Copies of upstream crates with small fixes DataWorks needs before they
are released. Each is wired in through `[patch.crates-io]` in the root
`Cargo.toml`, is excluded from the workspace (no DataWorks lints,
formatting or coverage), and keeps its upstream license. Every change is
marked with a `DataWorks patch` comment. Drop a copy as soon as a release
carries the fix.

## iced_tiny_skia 0.14.1

iced's software renderer, used where the GPU renderer cannot start
(virtual machines, remote desktops, machines without a GPU), only
repaints the parts of the window that changed. It drew box shadows
without the clip mask and counted only a quad's own bounds as damage, so
each partial redraw painted a card's shadow again over pixels it had not
cleared: a dialog went darker with every scroll until it was black.

The patch, in `src/engine.rs` and `src/layer.rs`:

- `shadow_extent` is the area a quad paints, its shadow included;
- `draw_quad` culls by that area and clips the shadow to the region
  being repainted;
- a changed quad damages its whole shadow.
