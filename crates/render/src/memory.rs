//! What drawing a part of a raster may hold at once: an upper bound, in bytes, worked out from the
//! prepared scene **before** the part is drawn (architecture §3.3, §5.7), so an export can be
//! admitted, and its bands cut small enough, before any of it is allocated. Parts drawn at once (`png_export`) each hold
//! their own.
//!
//! **The contract.** The bound is of the **requested live heap**: the sum of the sizes of the
//! blocks alive at once, as requested from the allocator (what a counting global allocator sees),
//! not the allocator's own overhead or fragmentation. A growable buffer that reallocates holds its
//! old block and its new one at once while it moves: a `Vec` growing by doubling to hold `n`
//! elements has at most `2n` of capacity, and at the moment of its last growth its old block (at
//! most `n`) and its new one (at most `2n`) are both alive, so every growable buffer is counted at
//! **three times** its most elements ([`GROW`]); a buffer allocated once at its size counts once.
//!
//! The terms follow what `vello_cpu` 0.4.0 and `vello_common` 0.4.0 store for a part `w × h` pixels
//! (`R` tile rows of 4 pixels) drawn through one fresh `RenderContext` (`raster.rs`), and what this
//! crate holds beside it. Sizes are `size_of` on 64-bit targets (measured on the types where they
//! are public, else summed from the fields cited, rounded up to their alignment).
//!
//! **Per fill** (a filled path, or a group's clip, which is rasterised the same way), of its rings
//! that reach the part's rows, the only ones handed over (`scene::Shape::rings_in`):
//!
//! - **Tiles.** Each line is walked over the 4 × 4-pixel tile grid (`vello_common/src/tile.rs`,
//!   `make_tiles_analytic_aa_impl`, lines 556–760): culled when wholly right of the part or covering
//!   no tile row, winding only (no tile) when wholly left of it, else per tile row spanned (clamped
//!   to the part) the columns from `floor(left)` to `min(floor(right), columns − 1)`
//!   (`push_row_extents`, lines 726–751). The columns telescope along the line, so a line pushes at
//!   most `ceil(|Δx| / 4) + 1 + rows`, Δx clipped to the part ([`line_tiles`]). `Tile` is 8 bytes.
//!   The tile buffer is cleared, not freed, between fills (`tile.rs` line 473): the largest fill's.
//! - **Lines.** The flattened path, `Line` 16 bytes each: the largest fill's (`strip_generator.rs`).
//! - **Strips and coverage.** A strip per run of tiles, one at the left edge per row reached by
//!   winding from the left, and a sentinel (`strip.rs`, `render_impl`, lines 331–480): at most
//!   `2 (tiles + R) + 2` strips (`Strip` 8 bytes) and 16 coverage bytes per tile and per left-edge
//!   strip. Kept in `GenerationMode::Append` across **every** fill of the part until it is
//!   rasterised (`dispatch/single_threaded.rs`, line 58): summed over fills.
//! - **Commands.** Per strip a paint command and a gap command, each with its depth command, and
//!   one more per row (`coarse/bucketer.rs`, lines 81–112): `RenderCmd` 16 bytes (`coarse/cmd.rs`,
//!   the size test at line 139), `DepthFill` 8 (`BucketRange`, two `u16`, and a `u32`).
//! - **Records.** `RecordedFill` (`record.rs`: `u8`, `Range<usize>`, `Paint` 24, `BlendMode` 2,
//!   `Option<Mask>` 8: 56), a `Node` (16) and `PaintFillAttrs` (`coarse/cmd.rs` line 115: `Paint`,
//!   `BlendMode`, `Option<Mask>`, `u32`, `u8`, `(u16, u16)`: 48): [`PER_FILL`].
//! - **Path handed over** (this crate, `raster.rs` `path`): a `kurbo::PathEl` (56 bytes) per point
//!   and one closing each ring; a fill's and its group's clip are alive at once.
//!
//! **Per group** (`Op::Push`), whatever it holds, even nothing:
//!
//! - its `RecordedLayer` (`vello_common/src/record.rs` line 73: 216 bytes) in the recorder's
//!   `layers`, and its `Node` (16) in its parent's nodes (`push_layer_node`, line 384);
//! - its `LayerFillAttrs` (`coarse/cmd.rs` line 126: `BlendMode`, `f32`, `Option<Mask>`, `u32`,
//!   `u8`: 32) in the bucketer's `layer_fill_attrs` (`bucketer.rs` lines 430–440);
//! - per tile row its contents draw into, a `PushBuf`, a `PopBuf` and a `LayerFill` command
//!   (`RenderCmd`, 16 each): a group's buffer is pushed in a row only when a draw reaches that row
//!   (`bucketer.rs` `ensure_row_layers`, lines 268–278, called per row drawn), and composited only
//!   in its occupied rows (`pop_layer`, lines 455–470). So each fill adds at most its rows times
//!   the groups open around it: counted per fill as `R × depth`.
//!
//! **Per level of groups open at once** (the deepest nesting `D`):
//!
//! - the recorder's `OpenLayer` (`record.rs` line 221: `u32`, `RectU16`, `Option<u32>`: 24) and the
//!   bucketer's `ActiveLayer` (`bucketer.rs` line 745: `Option<Mask>`, `BlendMode`, `f32`,
//!   `Option<LayerClip>` (32), `TileAlignedSpan`, `Vec<usize>`: 80) and clip box (`RectU16`, 8);
//! - the layer's occupied rows (`Vec<usize>`, at most `R`, kept in a pool, `bucketer.rs` line 277),
//!   and each row's `RowLayerState` (`bucketer.rs` line 52: `usize`, `Option<TileAlignedSpan>`: 16);
//! - a blending buffer of one tile row (`fine/mod.rs` lines 543–550 and 643–655: `w × 16`
//!   components, one byte each in the `u8` pipeline we use), on the stack or in its pool.
//!
//! **Fixed, per part** (from the constructors, allocated once at their size):
//!
//! - the pixmap (`Pixmap::new`, `w × h × 4`) and the copy handed back (`to_vec`, the same);
//! - the bucketer's rows (`bucketer.rs` line 204: `R` × `RowState`, three `Vec`s, a `usize` and a
//!   `DepthState` (`Option<TileAlignedSpan>` and `u32`): 96) and its row flags (line 210: `R`);
//! - the tile rows' windings (`tile.rs` lines 72–74: `[f32; 4]`, `i16` and a bit per row: 19 × R);
//! - the depth buffer (`coarse/depth.rs` line 173: `u32` per 128 columns);
//! - the fine rasteriser's first blending buffer (`fine/mod.rs` line 550: `w × 16`) and its paint
//!   and gradient scratch (lines 943–949: at most `w × 16` components and `w × 4` `f32`);
//! - small fixed parts (the context's own structures, empty `Vec` headers, the first entries of
//!   the paint and clip stacks): [`SMALL`].
//!
//! The engine's and this crate's `tests/memory` draw real parts and exports under a hard
//! allocation limit of this bound (a comb of tall edges, a dense fill, many small objects, nested
//! translucent groups, a hundred thousand empty ones): regression evidence that it holds, not its
//! proof, which is the accounting above.

use fantasymapcraft_derive::RenderError;

use crate::raster::PixelRect;
use crate::scene::{Meter, Op, Scene, Shape};

/// Every growable buffer counts at three times its most elements (see the contract above).
pub const GROW: u64 = 3;

const TILE: u64 = 8;
const LINE: u64 = 16;
const STRIP: u64 = 8;
const ALPHA_PER_TILE: u64 = 16;
const RENDER_CMD: u64 = 16;
const DEPTH_CMD: u64 = 8;
/// A fill's `RecordedFill`, `Node` and `PaintFillAttrs`.
pub const PER_FILL: u64 = 56 + 16 + 48;
const PATH_EL: u64 = 56;
/// A group's `RecordedLayer`, its `Node` and its `LayerFillAttrs`.
pub const PER_GROUP: u64 = 216 + 16 + 32;
/// Commands a group adds per tile row.
const GROUP_ROW_CMDS: u64 = 3;
/// A level of open groups: `OpenLayer`, `ActiveLayer`, clip box.
const PER_LEVEL: u64 = 24 + 80 + 8;
/// Per level and row: an occupied-row entry and a `RowLayerState`.
const PER_LEVEL_ROW: u64 = 8 + 16;
/// Components of a tile row's blending buffer per pixel column (`TILE_HEIGHT_COMPONENTS`).
const BLEND_PER_COLUMN: u64 = 16;
const ROW_STATE: u64 = 96;
const ROW_FLAGS: u64 = 1;
const WINDINGS_PER_ROW: u64 = 19;
/// The context's own structures and small first allocations, per part.
pub const SMALL: u64 = 64 << 10;

/// The most tiles the walk pushes for the line `p0`–`p1` (pixels, relative to a part `w × h`).
pub(crate) fn line_tiles(p0: [f64; 2], p1: [f64; 2], w: f64, h: f64) -> u64 {
    let (xl, xr) = (p0[0].min(p1[0]), p0[0].max(p1[0]));
    let (yt, yb) = (p0[1].min(p1[1]), p0[1].max(p1[1]));
    let rows_total = (h / 4.0).ceil();
    let top = (yt / 4.0).floor().clamp(0.0, rows_total);
    let bottom = (yb / 4.0).ceil().clamp(0.0, rows_total);
    if bottom <= top || xl > w || xr < 0.0 {
        return 0;
    }
    let cols = ((xr.min(w) / 4.0).ceil() - (xl.max(0.0) / 4.0).floor()).max(0.0);
    // Finite and at most (2¹⁴ / 4) + (2¹⁴ / 4) + 1 by the clamps above.
    (cols + (bottom - top) + 1.0) as u64
}

/// The tiles, lines and path elements of `shape` drawn into the part `[x, y, x + w, y + h]`, of
/// the rings drawing hands over ([`Shape::rings_in`]); a meter step per point, so a long ring is
/// cancellable.
fn shape_counts(shape: &Shape, x: f64, y: f64, w: f64, h: f64, meter: &mut Meter<'_>) -> Result<(u64, u64, u64), RenderError> {
    let (mut tiles, mut lines, mut elements) = (0u64, 0u64, 0u64);
    for ring in shape.rings_in(y, y + h) {
        let n = ring.len() as u64;
        lines = lines.saturating_add(n);
        elements = elements.saturating_add(n).saturating_add(1);
        for (i, p) in ring.iter().enumerate() {
            meter.step()?;
            let q = ring.get(i + 1).or(ring.first()).unwrap_or(p);
            tiles = tiles.saturating_add(line_tiles([p[0] - x, p[1] - y], [q[0] - x, q[1] - y], w, h));
        }
    }
    Ok((tiles, lines, elements))
}

fn meets(shape: &Shape, view: [f64; 4]) -> bool {
    let b = shape.bounds;
    b[0] < view[2] && b[2] > view[0] && b[1] < view[3] && b[3] > view[1]
}

/// The bound, in bytes, of what drawing `rect` of `scene` holds at once (see the [module](self)).
/// Cancellable through `meter`, which it steps per operation and point.
pub(crate) fn part_bytes(scene: &Scene, rect: PixelRect, meter: &mut Meter<'_>) -> Result<u64, RenderError> {
    let (x, y, w, h) = (f64::from(rect.x), f64::from(rect.y), f64::from(rect.width), f64::from(rect.height));
    let view = [x, y, x + w, y + h];
    let rows = u64::from(rect.height.div_ceil(4));
    let (width, height) = (u64::from(rect.width), u64::from(rect.height));
    let (mut fills, mut max_tiles, mut max_lines, mut max_elements) = (0u64, 0u64, 0u64, 0u64);
    let (mut strips, mut alphas, mut cmds) = (0u64, 0u64, 0u64);
    let (mut depth, mut max_depth, mut groups, mut layer_rows) = (0u64, 0u64, 0u64, 0u64);
    let mut add = |shape: &Shape, meter: &mut Meter<'_>| -> Result<(), RenderError> {
        let (t, l, e) = shape_counts(shape, x, y, w, h, meter)?;
        fills += 1;
        max_tiles = max_tiles.max(t);
        max_lines = max_lines.max(l);
        max_elements = max_elements.max(e);
        let s = t.saturating_add(rows).saturating_mul(2).saturating_add(2);
        strips = strips.saturating_add(s);
        alphas = alphas.saturating_add(t.saturating_add(rows).saturating_mul(ALPHA_PER_TILE));
        cmds = cmds.saturating_add(s.saturating_mul(2).saturating_add(rows));
        Ok(())
    };
    // The same walk as drawing: a group whose clip misses the part is skipped whole.
    let mut i = 0;
    while let Some(op) = scene.ops.get(i) {
        meter.step()?;
        match op {
            Op::Fill { shape, .. } => {
                if meets(shape, view) {
                    add(shape, meter)?;
                    layer_rows = layer_rows.saturating_add(rows.saturating_mul(depth));
                }
            }
            Op::Push { clip, end, .. } => {
                match clip {
                    Some(c) if !meets(c, view) => {
                        i = end.saturating_add(1);
                        continue;
                    }
                    Some(c) => add(c, meter)?,
                    None => {}
                }
                depth += 1;
                groups += 1;
                max_depth = max_depth.max(depth);
            }
            Op::Pop => depth = depth.saturating_sub(1),
        }
        i += 1;
    }
    let grow = |n: u64| n.saturating_mul(GROW);
    let levels = max_depth;
    let terms = [
        // Per fill.
        grow(max_tiles.saturating_mul(TILE)),
        grow(max_lines.saturating_mul(LINE)),
        grow(strips.saturating_mul(STRIP)),
        grow(alphas),
        grow(cmds.saturating_mul(RENDER_CMD + DEPTH_CMD)),
        grow(fills.saturating_mul(PER_FILL)),
        // A fill's path and its group's clip, at once.
        2 * grow(max_elements.saturating_mul(PATH_EL)),
        // Per group.
        grow(groups.saturating_mul(PER_GROUP)),
        grow(layer_rows.saturating_mul(GROUP_ROW_CMDS * RENDER_CMD)),
        // Per level open at once: its structures, its rows, its blending buffer (pooled or not).
        grow(levels.saturating_mul(PER_LEVEL)),
        grow(levels.saturating_mul(rows).saturating_mul(PER_LEVEL_ROW)),
        levels.saturating_mul(2).saturating_mul(width).saturating_mul(BLEND_PER_COLUMN),
        // Fixed per part.
        2 * width.saturating_mul(height).saturating_mul(4),
        rows.saturating_mul(ROW_STATE + ROW_FLAGS + WINDINGS_PER_ROW),
        width.div_ceil(128).saturating_mul(4),
        width.saturating_mul(BLEND_PER_COLUMN),
        grow(width.saturating_mul(BLEND_PER_COLUMN + 16)),
        SMALL,
    ];
    Ok(terms.into_iter().fold(0u64, u64::saturating_add))
}
