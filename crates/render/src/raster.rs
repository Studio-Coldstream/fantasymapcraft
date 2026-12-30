//! The CPU reference rasteriser (architecture §5.2, 1): a prepared [`Scene`] drawn with
//! `vello_cpu` into bands, tiles and previews.
//!
//! **Determinism (§4.3, HP-12).** vello_cpu picks a SIMD level at run time, and its levels round
//! differently: `mul_add` is fused on Neon and AVX2 and not on SSE, wasm or the scalar level, and
//! vello_common uses it in coverage. The reference therefore always runs vello_cpu's **scalar
//! level** (`Level::fallback()`, which `fearless_simd`'s `force_support_fallback` makes available
//! on every target), single-threaded, with the u8 pipeline, and draws only straight-edged paths
//! (no curve flattening). Rust never contracts `a·b + c` into a fused operation, and every float
//! operation left is correctly rounded, so the same scene gives the same bytes on every target.
//! The test `golden::the_scene_renders_the_recorded_bytes_on_this_target` holds this: a fixed
//! scene's raster, SVG and PNG hashes, recorded on x86_64, checked on every CI target (Linux
//! x86_64, macOS aarch64, Windows x86_64); wasm32 was checked by hand (no runner in CI).
//!
//! **Bands and tiles.** A raster is drawn in bands of [`BAND_ROWS`] rows from row 0 of the
//! target, each the full width; [`CpuBackend::render`] concatenates them and PNG export streams
//! the same bands, so an export equals the image. A tile is a [`TILE`]-pixel square of a fixed
//! grid, for the canvas. Both draw the target's one prepared scene moved by whole pixels (exact,
//! see [`crate::scene`]). Moving it **down** gives the same pixels; moving it **right** does not
//! quite, because vello_cpu sums coverage along a row from its viewport's left edge: a tile off
//! the first column may differ from the banded image by 1 in a channel for a layer that has an edge
//! there, and translucent layers whose edges lie on each other add that up (3 where the fold of a sheet
//! of paper crosses its worn edge, measured), so what is made of tiles is compared with tiles. The image of
//! record is the banded one; tiles are the same on every target for the same grid.
//!
//! **Pixels** are RGBA8, premultiplied, in sRGB, rows top to bottom; nothing is drawn under the
//! list, so what it leaves uncovered is transparent.

use fantasymapcraft_base::{Message, Parallel, parallel::map};
use fantasymapcraft_derive::{
    Backend, CancelToken, DisplayList, InOrder, MAX_RASTER_SIDE, NoProgress, Output, Pixels, Progress, RenderError, Target, TargetKind,
};
use fantasymapcraft_geom::GridRect;
use fearless_simd::Level;
use vello_cpu::kurbo::BezPath;
use vello_cpu::peniko::Fill;
use vello_cpu::{Pixmap, RenderContext, RenderSettings, Resources};

use crate::scene::{self, Meter, Op, Scene, Shape};

/// Rows per band (§5.7: bands of 16384 × 512 streamed to the encoder).
pub const BAND_ROWS: u32 = 512;
/// The side of a tile, in pixels.
pub const TILE: u32 = 256;
/// The longest side of a preview.
pub const MAX_PREVIEW_SIDE: u32 = 1024;

/// The CPU reference back end: rasters as above, SVG through [`crate::svg`] and PDF through
/// [`crate::pdf`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CpuBackend;

/// A rectangle of a raster target, in pixels: columns `x .. x + width`, rows `y .. y + height`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The parts of a raster to draw, within an allowance ([`Raster::plan`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The parts, top to bottom, grouped by band: one part for a band drawn whole.
    pub bands: Vec<Vec<PixelRect>>,
    /// What each of those parts needs alone, without `extra`.
    pub needs: Vec<Vec<u64>>,
    /// The most any part needs, with the caller's `extra`: what drawing holds at most.
    pub most: u64,
}

/// A raster target's prepared scene, drawn a part at a time.
///
/// **Progress units** of a whole raster: one per vertex prepared, then one per band, so
/// [`Raster::progress_total`] in all. Preparing reports every few thousand steps;
/// [`Raster::draw_band`] reports within the band (the same count, as a sign of life) and once
/// more when the band is done.
pub struct Raster {
    scene: Scene,
    width: u32,
    height: u32,
    prepared: u64,
}

impl Raster {
    /// Prepares `dl` for `target`, which must be a raster target: cancellable, with progress,
    /// every few thousand vertices (however long one ring is).
    pub fn prepare(dl: &DisplayList, target: Target, cancel: &CancelToken, progress: &dyn Progress) -> Result<Raster, RenderError> {
        let TargetKind::Raster { width, height } = target.kind() else {
            return Err(RenderError::Unsupported { what: "vector targets as pixels" });
        };
        let mut meter = Meter::new(cancel, progress);
        let prepared = scene::units(dl, &mut meter)?;
        scene::check_scene_points(prepared)?;
        meter.set_total(prepared.saturating_add(u64::from(height.div_ceil(BAND_ROWS))));
        let scene = scene::prepare(dl, target.area(), width, height, &mut meter)?;
        Ok(Raster { scene, width, height, prepared })
    }

    /// What this raster draws otherwise than its list says, each once, in the order of the list's
    /// definitions: a pattern too fine for it, drawn in its average colour
    /// ([`scene::RenderNotice`]). The host reports them (AGENTS.md rule 15); every band, tile
    /// and part of the raster draws the same scene, so they hold for all of them.
    pub fn notices(&self) -> &[scene::RenderNotice] {
        &self.scene.notices
    }

    /// The progress units of the whole raster: preparing, then every band.
    pub fn progress_total(&self) -> u64 {
        self.prepared.saturating_add(u64::from(self.bands()))
    }

    /// The progress units done once band `i` is drawn.
    pub fn band_done(&self, i: u32) -> u64 {
        self.prepared.saturating_add(u64::from(i)).saturating_add(1)
    }

    /// The progress units done once `parts` of `count` even parts of the raster are drawn.
    pub(crate) fn share_done(&self, parts: usize, count: usize) -> u64 {
        let done = u64::from(self.bands()).saturating_mul(parts as u64) / (count as u64).max(1);
        self.prepared.saturating_add(done)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// How many bands the raster has.
    pub fn bands(&self) -> u32 {
        self.height.div_ceil(BAND_ROWS)
    }

    /// The rectangle of band `i` (the last one may be shorter), or `None` past the last.
    pub fn band_rect(&self, i: u32) -> Option<PixelRect> {
        let y = i.checked_mul(BAND_ROWS).filter(|&y| y < self.height)?;
        Some(PixelRect { x: 0, y, width: self.width, height: BAND_ROWS.min(self.height - y) })
    }

    /// The rectangle of tile `(col, row)` of the [`TILE`] grid (clipped to the raster), or `None`
    /// when it starts outside.
    pub fn tile_rect(&self, col: u32, row: u32) -> Option<PixelRect> {
        let x = col.checked_mul(TILE).filter(|&x| x < self.width)?;
        let y = row.checked_mul(TILE).filter(|&y| y < self.height)?;
        Some(PixelRect { x, y, width: TILE.min(self.width - x), height: TILE.min(self.height - y) })
    }

    /// The bound of what drawing `rect` holds at once, in bytes ([`crate::memory`]), from the
    /// prepared scene, before anything of it is drawn.
    pub fn part_bytes(&self, rect: PixelRect) -> u64 {
        let never = CancelToken::new();
        crate::memory::part_bytes(&self.scene, rect, &mut Meter::new(&never, &NoProgress)).unwrap_or(u64::MAX)
    }

    /// The parts to draw, top to bottom, each with `extra` bytes beside it within `allowance`:
    /// each band whole when it fits, else cut in halves (a multiple of 4 rows) until each part
    /// fits. Refused with what four rows need when even they do not fit. Cancellable, with the
    /// cancel token checked and progress reported (the preparation's count, as a sign of life)
    /// every few thousand operations and points of the scene it walks.
    pub fn plan(&self, allowance: u64, extra: u64, cancel: &CancelToken, progress: &dyn Progress) -> Result<Plan, crate::ExportError> {
        self.plan_parts(BAND_ROWS, (allowance, extra), &InOrder, cancel, progress)
    }

    /// [`Raster::plan`] with no part of more than `tallest` rows (a multiple of 4), its bands worked out on `workers`.
    pub(crate) fn plan_parts(
        &self,
        tallest: u32,
        (allowance, extra): (u64, u64),
        workers: &dyn Parallel,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<Plan, crate::ExportError> {
        let rects: Vec<PixelRect> = (0..self.bands()).map_while(|i| self.band_rect(i)).collect();
        let planned = map(workers, &rects, |&band| self.plan_band(band, tallest, (allowance, extra), cancel, progress));
        // A refusal names what the neediest band needs, so that much is enough.
        let over = planned.iter().filter_map(|b| if let Err(crate::ExportError::OverBudget { needed, .. }) = b { Some(*needed) } else { None });
        if let Some(needed) = over.max()
            && !cancel.is_cancelled()
        {
            return Err(crate::ExportError::OverBudget { needed, allowance });
        }
        let mut plan = Plan { bands: Vec::new(), needs: Vec::new(), most: 0 };
        for band in planned {
            let (parts, needs) = band?;
            plan.most = plan.most.max(needs.iter().copied().max().unwrap_or(0).saturating_add(extra));
            plan.bands.push(parts);
            plan.needs.push(needs);
        }
        Meter::new(cancel, progress).check()?;
        Ok(plan)
    }

    /// The parts of `band`, and what each needs.
    fn plan_band(
        &self,
        band: PixelRect,
        tallest: u32,
        (allowance, extra): (u64, u64),
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<(Vec<PixelRect>, Vec<u64>), crate::ExportError> {
        let mut meter = Meter::new(cancel, progress);
        meter.set_total(self.progress_total());
        meter.advance_quietly(self.prepared);
        let mut rows = band.height.min(tallest);
        loop {
            let (mut parts, mut needs) = (Vec::new(), Vec::new());
            let (mut y, mut needed) = (band.y, 0);
            while y < band.y + band.height {
                let part = PixelRect { x: 0, y, width: self.width, height: rows.min(band.y + band.height - y) };
                let need = crate::memory::part_bytes(&self.scene, part, &mut meter)?;
                needed = needed.max(need.saturating_add(extra));
                parts.push(part);
                needs.push(need);
                y += part.height;
            }
            if needed <= allowance {
                meter.check()?;
                return Ok((parts, needs));
            }
            if rows <= 4 {
                return Err(crate::ExportError::OverBudget { needed, allowance });
            }
            rows = (rows / 2).next_multiple_of(4).max(4);
        }
    }

    /// Draws band `i` (see [`Raster::band_rect`]) with progress: the count so far every few
    /// thousand steps within it, then [`Raster::band_done`]. The cancel token is checked once
    /// more after that report, so a cancel raised from it is honoured, even after the last band.
    pub fn draw_band(&self, i: u32, cancel: &CancelToken, progress: &dyn Progress) -> Result<Pixels, RenderError> {
        let rect = self.band_rect(i).ok_or(RenderError::BadOutput)?;
        let mut meter = Meter::new(cancel, progress);
        meter.set_total(self.progress_total());
        meter.advance_quietly(self.band_done(i).saturating_sub(1));
        let pixels = self.draw_with(rect, &mut meter)?;
        meter.advance(1);
        meter.check()?;
        Ok(pixels)
    }

    /// Draws `rect`, which must lie inside the raster, be at most [`BAND_ROWS`] tall and start on
    /// a multiple of 4 pixels (the rasteriser's tile; bands and the tile grid do), as
    /// premultiplied RGBA8 rows.
    ///
    /// The cancel token is checked every few thousand steps (drawing operations and points
    /// handed over), after rasterising, and before returning, so a cancelled part never returns
    /// pixels. What cannot be split between two checks is one call into vello_cpu: one fill or
    /// clip of at most [`scene::MAX_SHAPE_POINTS`] points (its strips), or the final
    /// rasterisation of at most `width × BAND_ROWS` pixels.
    pub fn draw(&self, rect: PixelRect, cancel: &CancelToken) -> Result<Pixels, RenderError> {
        self.draw_with(rect, &mut Meter::new(cancel, &NoProgress))
    }

    fn draw_with(&self, rect: PixelRect, meter: &mut Meter<'_>) -> Result<Pixels, RenderError> {
        let inside = rect.x.checked_add(rect.width).is_some_and(|r| r <= self.width) && rect.y.checked_add(rect.height).is_some_and(|b| b <= self.height);
        let aligned = rect.x.is_multiple_of(4) && rect.y.is_multiple_of(4);
        if !inside || !aligned || rect.width == 0 || rect.height == 0 || rect.height > BAND_ROWS {
            return Err(RenderError::Failed(Message::new("The part of the image to draw is not a band or tile of it.")));
        }
        // Inside a raster whose sides are at most MAX_RASTER_SIDE (2¹⁴), so both fit in u16.
        let (Ok(w), Ok(h)) = (u16::try_from(rect.width), u16::try_from(rect.height)) else {
            return Err(RenderError::TooLarge { width: rect.width, height: rect.height, max: MAX_RASTER_SIDE });
        };
        meter.check()?;
        let mut ctx = RenderContext::new_with(w, h, RenderSettings { level: Level::fallback(), num_threads: 0 });
        ctx.set_fill_rule(Fill::NonZero);
        let (dx, dy) = (f64::from(rect.x), f64::from(rect.y));
        let view = [dx, dy, dx + f64::from(rect.width), dy + f64::from(rect.height)];
        let ops = &self.scene.ops;
        let mut i = 0;
        while let Some(op) = ops.get(i) {
            // On a cancel, dropping the context with groups still open is fine; only rendering
            // it is not.
            meter.step()?;
            match op {
                Op::Fill { shape, rgba } => {
                    if meets(shape, view) {
                        let [r, g, b, a] = *rgba;
                        ctx.set_paint(vello_cpu::color::AlphaColor::<vello_cpu::color::Srgb>::from_rgba8(r, g, b, a));
                        ctx.fill_path(&path(shape, view, meter)?);
                    }
                }
                Op::Push { clip, opacity, end } => {
                    match clip {
                        // A clip that misses this part hides the whole group here.
                        Some(c) if !meets(c, view) => {
                            i = end.saturating_add(1);
                            continue;
                        }
                        Some(c) => ctx.push_layer(Some(&path(c, view, meter)?), None, Some(*opacity), None, None),
                        None => ctx.push_layer(None, None, Some(*opacity), None, None),
                    }
                }
                Op::Pop => ctx.pop_layer(),
            }
            i += 1;
        }
        let mut pixmap = Pixmap::new(w, h);
        ctx.flush();
        ctx.render(&mut pixmap, &mut Resources::new());
        meter.check()?;
        Pixels::new(rect.width, rect.height, pixmap.data_as_u8_slice().to_vec())
    }
}

/// Whether `shape`'s bounds meet the pixel box `[x0, y0, x1, y1]`.
fn meets(shape: &Shape, view: [f64; 4]) -> bool {
    let b = shape.bounds;
    b[0] < view[2] && b[2] > view[0] && b[1] < view[3] && b[3] > view[1]
}

/// The rings of the shape that reach `view`'s rows ([`Shape::rings_in`]), moved by whole pixels so
/// `view` starts at the origin (exact: see [`crate::scene`]), a step per point.
fn path(shape: &Shape, view: [f64; 4], meter: &mut Meter<'_>) -> Result<BezPath, RenderError> {
    let [dx, dy, _, bottom] = view;
    let mut p = BezPath::new();
    for ring in shape.rings_in(dy, bottom) {
        let mut points = ring.iter();
        if let Some(first) = points.next() {
            p.move_to((first[0] - dx, first[1] - dy));
            for q in points {
                meter.step()?;
                p.line_to((q[0] - dx, q[1] - dy));
            }
            p.close_path();
        }
    }
    Ok(p)
}

impl CpuBackend {
    /// A preview of `area`: its longer side `max_side` pixels (1 to [`MAX_PREVIEW_SIDE`]), the
    /// other in proportion (at least 1), drawn like any raster.
    pub fn preview(&self, dl: &DisplayList, area: GridRect, max_side: u32, cancel: &CancelToken, progress: &dyn Progress) -> Result<Pixels, RenderError> {
        if !(1..=MAX_PREVIEW_SIDE).contains(&max_side) {
            return Err(RenderError::TooLarge { width: max_side, height: max_side, max: MAX_PREVIEW_SIDE });
        }
        let span = |a: i64, b: i64| (i128::from(b) - i128::from(a)).max(1);
        let (w, h) = (span(area.min().x, area.max().x), span(area.min().y, area.max().y));
        let long = w.max(h);
        // short / long ≤ 1, so the side is at most max_side; rounded half up, at least 1.
        let scaled = |s: i128| u32::try_from((s * i128::from(max_side) * 2 + long) / (long * 2)).unwrap_or(max_side).clamp(1, max_side);
        let target = Target::raster(area, scaled(w), scaled(h))?;
        match self.render(dl, target, cancel, progress)? {
            Output::Pixels(p) => Ok(p),
            _ => Err(RenderError::BadOutput),
        }
    }
}

impl Backend for CpuBackend {
    /// Rasters band by band (progress units as [`Raster`]'s; cancel checked while preparing,
    /// within each band and after it); SVG through [`crate::svg`] and PDF through [`crate::pdf`].
    fn render(&self, dl: &DisplayList, target: Target, cancel: &CancelToken, progress: &dyn Progress) -> Result<Output, RenderError> {
        match target.kind() {
            TargetKind::Raster { width, height } => {
                // Both sides are at most MAX_RASTER_SIDE (checked by `Target::raster`), so this
                // is at most 1 GiB; reserved fallibly before any drawing.
                let len =
                    usize::try_from(u64::from(width) * u64::from(height) * 4).map_err(|_| RenderError::TooLarge { width, height, max: MAX_RASTER_SIDE })?;
                let mut rgba: Vec<u8> = Vec::new();
                rgba.try_reserve_exact(len).map_err(|_| RenderError::Failed(Message::new("There is not enough memory for an image this large.")))?;
                let raster = Raster::prepare(dl, target, cancel, progress)?;
                for i in 0..raster.bands() {
                    rgba.extend_from_slice(raster.draw_band(i, cancel, progress)?.rgba());
                }
                if cancel.is_cancelled() {
                    return Err(RenderError::Cancelled);
                }
                Ok(Output::Pixels(Pixels::new(width, height, rgba)?))
            }
            TargetKind::Svg => Ok(Output::Document { media_type: crate::svg::MEDIA_TYPE, bytes: crate::svg::to_bytes(dl, target.area(), cancel, progress)? }),
            TargetKind::Pdf => crate::pdf::PdfBackend.render(dl, target, cancel, progress),
        }
    }
}
