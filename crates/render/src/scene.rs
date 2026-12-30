//! A display list prepared for one raster target: every path mapped from quanta to the target's
//! pixels, strokes expanded to fills, clipped to a guard box around the target and snapped to
//! 1/[`SNAP`] pixel. Bands, tiles and previews of the target all draw this one scene, translated
//! by whole pixels, so they agree with each other.
//!
//! **Arithmetic.** Only `+`, `−`, `×`, `÷`, `sqrt` and rounding, in `f64`: each is correctly
//! rounded by IEEE 754 on every target, so the prepared scene is the same everywhere (§4.3).
//! No transcendental function, and no fused multiply-add, is used (kurbo's stroker uses `hypot`
//! and `atan2` from the platform's maths library, so strokes are expanded here instead).
//!
//! **Mapping.** The target's area `[min, max]` (quanta, inclusive corners) maps onto
//! `[0, width] × [0, height]` pixels: `px = (q − min.x) · width / (max.x − min.x)`, likewise for
//! `y` (down on both). A non-square mapping scales strokes unevenly, as SVG does.
//!
//! **Clipping.** Each ring is clipped to the target grown by [`GUARD`] pixels (Sutherland–Hodgman
//! against the four sides). That keeps the winding number of every point inside the box, so the
//! non-zero region drawn there is unchanged, and keeps every coordinate small enough to be exact
//! in `f32` once snapped: a far-away vertex of a huge coastline costs nothing and loses nothing.
//!
//! **Snapping.** Coordinates are rounded to 1/[`SNAP`] pixel (ties to even). With `|v| < 2¹⁵`
//! that is at most 23 significant bits, exact in `f32`, so moving the scene by a whole number of
//! pixels (a band or tile origin) is exact and the rasteriser sees the same shapes in every band.
//!
//! **Symbol instances.** Each part is mapped from the symbol's box through the instance's
//! transform, then to pixels, and drawn like a path of its own in its role's paint: a fill as a
//! fill, a line stroked in the symbol's box (bevel joins, butt ends, `paints.line_width` wide) so
//! the stroke turns, scales and flips with the instance as SVG's does. A part whose role has no
//! paint is not drawn. A placeholder draws its own pieces in their own colours. An instance whose
//! box (grown by half its line width) lies wholly beyond one side of the guard box is skipped.
//!
//! **Glyphs** (R5-TE2). A label's glyph run is its outlines on the grid, filled in its colour by
//! the non-zero rule with the same mapping, clipping, snapping and anti-aliasing as every other
//! fill; its halo is an ordinary filled path the builder puts beneath it.
//!
//! **Patterns.** A shape painted with a pattern is a group clipped to the shape: its ground (if
//! any) fills the shape, then each mark is copied into every tile the shape's bounds reach (in
//! the pattern's space: the map's for a path, the symbol's box for a part) and filled. When the
//! copies would have more than [`MAX_SHAPE_POINTS`] points in all (every mark, every ring, every
//! tile), counted before any copy is made, the pattern is not copied:
//!
//! - if its tile is finer than the raster can show (both of its sides, mapped to pixels, shorter
//!   than [`FINEST_TILE_PX`]: a repeat that short is past what the pixel grid resolves; one of
//!   exactly that length is a visible texture), the shape is filled with the pattern's
//!   [`average_colour`] instead, and the raster reports it ([`RenderNotice::PatternAveraged`],
//!   naming the pattern);
//! - otherwise the pattern is refused, by name: its tiles show, so a flat colour would be wrong.
//!
//! A pattern within the bound is drawn in full at any scale, so lists that fit draw as before. SVG
//! always writes the pattern itself (a viewer shows its marks at any zoom); that is the one
//! difference between the two, and the notice says so.
//!
//! **Expanded size.** Before anything is prepared, the points of the list once every instance is
//! expanded (each path, each clip and each instance's symbol at every use: [`units`]) are bounded
//! by [`MAX_SCENE_POINTS`], so many uses of a detailed symbol are refused by name, not run.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_derive::pack::{Geometry, ItemId};
use fantasymapcraft_derive::{CancelToken, DisplayList, Item, Paint, PathStyle, Pattern, PatternRef, Progress, RenderError, SymbolDef, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

/// Pixels of margin around the target that clipped geometry keeps.
pub const GUARD: f64 = 4.0;
/// Coordinates are multiples of 1/`SNAP` pixel.
pub const SNAP: f64 = 256.0;
/// Cancellation is checked, and progress reported, every this many steps of work.
const CHECK_EVERY: u64 = 4096;

/// A point in target pixels.
pub(crate) type Pt = [f64; 2];

/// A region: closed rings, filled by the non-zero rule, with their bounds.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub rings: Vec<Vec<Pt>>,
    /// `[min_x, min_y, max_x, max_y]` over every ring.
    pub bounds: [f64; 4],
    /// The top and bottom of each [`RUN`] rings in turn: a long line's pieces follow it, so a
    /// part of the raster finds those that reach its rows without walking them all.
    runs: Vec<[f64; 2]>,
}

/// The rings of one of [`Shape`]'s runs.
const RUN: usize = 64;

/// The top and bottom of `rings`.
fn rows_of<'r>(rings: impl Iterator<Item = &'r Vec<Pt>>) -> [f64; 2] {
    rings.flatten().fold([f64::INFINITY, f64::NEG_INFINITY], |r, p| [r[0].min(p[1]), r[1].max(p[1])])
}

impl Shape {
    /// The rings that can change a pixel of rows `top` to `bottom`: all but those wholly above or
    /// below them, which `vello_cpu` drops edge by edge (`vello_common/src/tile.rs`,
    /// `make_tiles_analytic_aa_impl`), so leaving them out draws the same bytes. One tile (4
    /// rows) is kept below, since a part's last tile row may reach past it. A ring to the left or
    /// right is kept: its edges wind the rows it crosses.
    pub fn rings_in(&self, top: f64, bottom: f64) -> impl Iterator<Item = &Vec<Pt>> {
        let reaches = move |r: [f64; 2]| r[1] > top && r[0] < bottom + 4.0;
        self.runs
            .iter()
            .zip(self.rings.chunks(RUN))
            .filter(move |(run, _)| reaches(**run))
            .flat_map(|(_, rings)| rings)
            .filter(move |ring| reaches(rows_of(std::iter::once(*ring))))
    }
}

/// One drawing operation of a prepared scene.
#[derive(Clone, Debug)]
pub(crate) enum Op {
    /// Fill `shape` with a straight-alpha sRGB colour.
    Fill {
        shape: Shape,
        rgba: [u8; 4],
    },
    /// Start a group: everything up to the matching [`Op::Pop`] (at index `end`) is drawn with
    /// `opacity` and inside `clip`.
    Push {
        clip: Option<Shape>,
        opacity: f32,
        end: usize,
    },
    Pop,
}

/// The scene of one target, and what it draws otherwise than its list says.
#[derive(Clone, Debug)]
pub(crate) struct Scene {
    pub ops: Vec<Op>,
    pub notices: Vec<RenderNotice>,
}

/// The length, in pixels, that both of a pattern's tile sides must be shorter than for the raster
/// to show it as its [`average_colour`] when its copies would pass [`MAX_SHAPE_POINTS`]: a repeat
/// shorter than two pixels is past what the pixel grid resolves (its Nyquist limit), so what
/// shows of it is its average anyway; a repeat of exactly two pixels can still draw as a crisp
/// texture, so it is not averaged.
pub const FINEST_TILE_PX: f64 = 2.0;

/// Something a raster draws otherwise than its list says, for the host to report (AGENTS.md
/// rule 15): [`crate::Raster::notices`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderNotice {
    /// The pattern `pattern` (named `id`, when it has one) is finer than the raster can show over
    /// the area it fills, so `shapes` shapes painted with it are filled with its
    /// [`average_colour`] instead of its marks. SVG writes the pattern itself.
    PatternAveraged { pattern: PatternRef, id: Option<ItemId>, shapes: u64 },
}

/// How a message names a pattern: by its id, else by its place among the list's patterns.
fn pattern_name(pattern: PatternRef, id: Option<&ItemId>) -> Arg {
    Arg::Literal(id.map_or_else(|| format!("#{}", pattern.index().saturating_add(1)), |id| id.as_str().to_owned()))
}

impl Explain for RenderNotice {
    fn message(&self) -> Message {
        match self {
            RenderNotice::PatternAveraged { pattern, id, shapes } => Message::plural(
                "The pattern {pattern} is too fine to show at this size, so the area it fills is drawn in its average colour (an SVG export keeps the pattern).",
                "The pattern {pattern} is too fine to show at this size, so the {n} areas it fills are drawn in its average colour (an SVG export keeps the pattern).",
                *shapes,
            )
            .with("pattern", pattern_name(*pattern, id.as_ref())),
        }
    }
}

/// The colour `pattern`'s tile averages to, as straight-alpha sRGB: each mark over the ground (if
/// any) blended as the rasteriser blends (premultiplied, source-over), weighted by the share of
/// the tile the mark covers, and the ground over the rest. Areas are exact (integer, from the
/// marks' outlines); marks are taken not to overlap one another, which is exact for a stipple or
/// hatch and, where they do overlap, gives the later (upper) marks their whole area first so the
/// shares never pass the tile. Only `+`, `−`, `×`, `÷` and rounding in `f64`, so the same on every
/// target.
pub fn average_colour(pattern: &Pattern) -> [u8; 4] {
    let premultiplied = |rgba: [u8; 4]| {
        let a = f64::from(rgba[3]) / 255.0;
        [f64::from(rgba[0]) / 255.0 * a, f64::from(rgba[1]) / 255.0 * a, f64::from(rgba[2]) / 255.0 * a, a]
    };
    let ground = pattern.ground().map_or([0.0; 4], |g| premultiplied(g.0));
    // The tile's area, twice, in quanta²: at most 2 · MAX_SIZE², exact in f64.
    let tile = 2.0 * (i128::from(pattern.tile().x) * i128::from(pattern.tile().y)) as f64;
    let mut free = 1.0f64;
    let mut sum = [0.0f64; 4];
    for (mark, colour) in pattern.marks().iter().rev() {
        let share = (mark.twice_area().max(0) as f64 / tile).min(free);
        free -= share;
        let m = premultiplied(colour.0);
        let cover = 1.0 - m[3];
        for (s, (m, g)) in sum.iter_mut().zip(m.into_iter().zip(ground)) {
            *s += share * (m + cover * g);
        }
    }
    for (s, g) in sum.iter_mut().zip(ground) {
        *s += free * g;
    }
    let alpha = sum[3];
    if alpha <= 0.0 {
        return [0, 0, 0, 0];
    }
    let byte = |v: f64| (v * 255.0).round_ties_even().clamp(0.0, 255.0) as u8;
    [byte(sum[0] / alpha), byte(sum[1] / alpha), byte(sum[2] / alpha), byte(alpha)]
}

/// The target's mapping from quanta to pixels.
#[derive(Clone, Copy, Debug)]
struct Mapping {
    min_x: i128,
    min_y: i128,
    sx: f64,
    sy: f64,
    /// The guard box: `[−GUARD, −GUARD, width + GUARD, height + GUARD]`.
    guard: [f64; 4],
}

impl Mapping {
    fn new(area: GridRect, width: u32, height: u32) -> Mapping {
        let (min, max) = (area.min(), area.max());
        // A target's area is non-empty on both axes (`Target::checked`), so the spans are
        // positive; i128 holds the difference of any two i64.
        let span_x = (i128::from(max.x) - i128::from(min.x)).max(1) as f64;
        let span_y = (i128::from(max.y) - i128::from(min.y)).max(1) as f64;
        let (w, h) = (f64::from(width), f64::from(height));
        Mapping { min_x: i128::from(min.x), min_y: i128::from(min.y), sx: w / span_x, sy: h / span_y, guard: [-GUARD, -GUARD, w + GUARD, h + GUARD] }
    }

    /// A point given in quanta (as `f64`, relative to the area's minimum) in pixels.
    fn px(&self, rel: Pt) -> Pt {
        [rel[0] * self.sx, rel[1] * self.sy]
    }

    /// A grid point relative to the area's minimum, as `f64` (exact below 2⁵³ quanta).
    fn rel(&self, x: i64, y: i64) -> Pt {
        [quanta(i128::from(x) - self.min_x), quanta(i128::from(y) - self.min_y)]
    }

    /// Whether a ring within `bounds`, moved by `by` quanta, lies wholly past one side of the guard
    /// box, so that clipping would leave nothing of it. The mapping keeps order, so the bounds'
    /// corners tell.
    fn misses(&self, bounds: GridRect, by: [i128; 2]) -> bool {
        let corner = |p: GridPoint| self.px([quanta(i128::from(p.x) + by[0] - self.min_x), quanta(i128::from(p.y) + by[1] - self.min_y)]);
        let (lo, hi) = (corner(bounds.min()), corner(bounds.max()));
        let [x0, y0, x1, y1] = self.guard;
        hi[0] < x0 || lo[0] > x1 || hi[1] < y0 || lo[1] > y1
    }

    /// A point given in quanta relative to the origin (as `f64`, from an instance's transform),
    /// relative to the area's minimum.
    fn rel_f(&self, p: Pt) -> Pt {
        [p[0] - self.min_x as f64, p[1] - self.min_y as f64]
    }

    /// A pixel position back in map quanta, as `f64`.
    fn quanta(&self, px: Pt) -> Pt {
        [px[0] / self.sx + self.min_x as f64, px[1] / self.sy + self.min_y as f64]
    }
}

/// `v` as `f64`: by way of `i64` when it fits, which gives the same value (both round once, to the
/// nearest) and is one instruction where `i128`'s conversion is a library call (#800: it was a tenth
/// of a tile of aged paper).
fn quanta(v: i128) -> f64 {
    match i64::try_from(v) {
        Ok(v) => v as f64,
        Err(_) => far_quanta(v),
    }
}

/// [`quanta`] past `i64`. Kept out of line: inlined, the compiler made both conversions for every
/// point and kept one, so the library call was paid where it was not needed.
#[cold]
#[inline(never)]
fn far_quanta(v: i128) -> f64 {
    v as f64
}

/// The space a shape's pattern is tiled in: the map's, or an instance's symbol box.
#[derive(Clone, Copy, Debug)]
enum Space {
    Map,
    Symbol(Xform),
}

impl Space {
    /// A point of this space, in quanta, in pixels.
    fn px(self, map: &Mapping, x: i128, y: i128) -> Pt {
        match self {
            Space::Map => map.px([quanta(x - map.min_x), quanta(y - map.min_y)]),
            Space::Symbol(xform) => map.px(map.rel_f(xform.apply(x as f64, y as f64))),
        }
    }

    /// A pixel position in this space, or `None` when the transform cannot be inverted.
    fn back(self, map: &Mapping, px: Pt) -> Option<Pt> {
        let q = map.quanta(px);
        match self {
            Space::Map => Some(q),
            Space::Symbol(xform) => {
                let [a, b, c, d, e, f] = xform.get();
                let det = a * d - b * c;
                if det == 0.0 || !det.is_finite() {
                    return None;
                }
                let (x, y) = (q[0] - e, q[1] - f);
                Some([(d * x - c * y) / det, (a * y - b * x) / det])
            }
        }
    }
}

/// The most points one prepared shape may have: everything vello_cpu receives in one call that
/// cannot be cancelled (one fill, or one group's clip). A shape past this is refused, so the
/// cancel latency stays within §5.7's 500 ms. Measured in a release build on x86_64, one band
/// 16384 px wide: a stroke of about 2²² points drew in 0.24 s, the fill of the largest stored
/// region (`brush-model`'s `MAX_OUTLINE_VERTICES`, 2²⁰) in 0.12 s, but that region's stroke
/// (about 11 × 2²⁰ points) in 0.82 s. So strokes of regions past about 400 000 vertices are
/// refused until stroke expansion is handed over in pieces (no builder emits strokes yet).
pub const MAX_SHAPE_POINTS: u64 = 1 << 22;

/// The most points a list may have once its instances are expanded (each path, each clip and each
/// instance's symbol at every use), checked before any is prepared: 2²⁷, 32 of the largest shapes.
pub const MAX_SCENE_POINTS: u64 = 1 << 27;

/// [`RenderError::Failed`] naming [`MAX_SCENE_POINTS`] when `points` (from [`units`]) pass it.
pub(crate) fn check_scene_points(points: u64) -> Result<(), RenderError> {
    if points <= MAX_SCENE_POINTS {
        return Ok(());
    }
    Err(RenderError::Failed(
        Message::new("The picture has more than {max} points once its symbols are placed: too many to draw at once.")
            .with("max", Arg::Int(MAX_SCENE_POINTS as i64)),
    ))
}

/// The meter of a piece of work: `done` of `total` progress units, and a count of steps (an
/// item or ring walked, a vertex mapped, expanded, clipped, bounded or snapped, a point handed
/// to the rasteriser) at which, every [`CHECK_EVERY`], the cancel token is checked and, once a
/// total is known, progress reported. So no scan we own runs unchecked, however long one ring is.
pub(crate) struct Meter<'a> {
    cancel: &'a CancelToken,
    progress: &'a dyn Progress,
    total: u64,
    done: u64,
    steps: u64,
}

impl<'a> Meter<'a> {
    /// A meter without a total yet (counting reports nothing; it only checks the token).
    pub(crate) fn new(cancel: &'a CancelToken, progress: &'a dyn Progress) -> Self {
        Meter { cancel, progress, total: 0, done: 0, steps: 0 }
    }

    pub(crate) fn set_total(&mut self, total: u64) {
        self.total = total;
    }

    /// `n` progress units done, reported with the next report.
    pub(crate) fn advance_quietly(&mut self, n: u64) {
        self.done = self.done.saturating_add(n);
    }

    /// `n` progress units done, reported at once.
    pub(crate) fn advance(&mut self, n: u64) {
        self.done = self.done.saturating_add(n);
        self.report();
    }

    pub(crate) fn report(&self) {
        if self.total > 0 {
            self.progress.report(self.done.min(self.total), self.total);
        }
    }

    /// [`RenderError::Cancelled`] if the token is set.
    pub(crate) fn check(&self) -> Result<(), RenderError> {
        if self.cancel.is_cancelled() { Err(RenderError::Cancelled) } else { Ok(()) }
    }

    /// One progress unit done (and one step).
    pub(crate) fn unit(&mut self) -> Result<(), RenderError> {
        self.done = self.done.saturating_add(1);
        self.step()
    }

    /// One step of work.
    pub(crate) fn step(&mut self) -> Result<(), RenderError> {
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(CHECK_EVERY) {
            self.check()?;
            self.report();
        }
        Ok(())
    }
}

/// The progress units of preparing `dl`: one per vertex of every path, of a group's clip at
/// each use and of an instance's symbol at each use (that is how [`prepare`] meets them),
/// saturating. Steps the meter per item and ring.
pub(crate) fn units(dl: &DisplayList, meter: &mut Meter<'_>) -> Result<u64, RenderError> {
    let mut total: u64 = 0;
    let add = |total: &mut u64, region: &MultiPolygon, meter: &mut Meter<'_>| -> Result<(), RenderError> {
        for ring in region.rings() {
            meter.step()?;
            *total = total.saturating_add(u64::try_from(ring.points().len()).unwrap_or(u64::MAX));
        }
        Ok(())
    };
    let mut stack: Vec<std::slice::Iter<'_, Item>> = vec![dl.items().iter()];
    while let Some(level) = stack.last_mut() {
        let Some(item) = level.next() else {
            stack.pop();
            continue;
        };
        meter.step()?;
        match item {
            Item::Path { geom, .. } => add(&mut total, geom, meter)?,
            Item::Group { clip, items, .. } => {
                if let Some(region) = clip.and_then(|c| dl.defs().clip(c)) {
                    add(&mut total, region, meter)?;
                }
                stack.push(items.iter());
            }
            Item::Instance { symbol, .. } => total = total.saturating_add(dl.defs().symbol(*symbol).map_or(0, SymbolDef::points)),
            Item::Glyphs { run } => add(&mut total, run.ink(), meter)?,
        }
    }
    Ok(total)
}

/// Prepares `dl` for a raster of `width × height` pixels over `area`, counting [`units`] on
/// `meter`. Refuses a shape past [`MAX_SHAPE_POINTS`], and a pattern whose copies would pass it
/// where its tiles show; one finer than shown is drawn in its average colour and noted.
pub(crate) fn prepare(dl: &DisplayList, area: GridRect, width: u32, height: u32, meter: &mut Meter<'_>) -> Result<Scene, RenderError> {
    let map = Mapping::new(area, width, height);
    let mut out = Drawn { ops: Vec::new(), averaged: BTreeMap::new() };
    // Each level being walked, and the index of its `Push` (none for the list itself).
    let mut stack: Vec<(std::slice::Iter<'_, Item>, Option<usize>)> = vec![(dl.items().iter(), None)];
    meter.check()?;
    while let Some((level, _)) = stack.last_mut() {
        let Some(item) = level.next() else {
            if let Some((_, Some(push))) = stack.pop() {
                let end = out.ops.len();
                if let Some(Op::Push { end: e, .. }) = out.ops.get_mut(push) {
                    *e = end;
                }
                out.ops.push(Op::Pop);
            }
            continue;
        };
        meter.step()?;
        match item {
            Item::Path { geom, style, paint } => {
                let shape = match style {
                    PathStyle::Fill => fill_shape(geom, &map, meter)?,
                    PathStyle::Stroke { width } => stroke_shape(geom, width.0, &map, meter)?,
                    PathStyle::Hairline => hairline_shape(geom, &map, meter)?,
                };
                if let Some(shape) = shape {
                    paint_shape(&mut out, shape, *paint, Space::Map, dl, &map, meter)?;
                }
            }
            Item::Instance { symbol, xform, paints } => {
                // `DisplayList::new` checked the reference.
                let def = dl.defs().symbol(*symbol).ok_or(RenderError::BadOutput)?;
                let half = paints.line_width().0 as f64 / 2.0;
                if !box_meets_guard(def.size(), half, *xform, &map) {
                    continue;
                }
                let to_px = |p: Pt| map.px(map.rel_f(xform.apply(p[0], p[1])));
                let grid = |p: &GridPoint| [p.x as f64, p.y as f64];
                match def {
                    SymbolDef::Art(art) => {
                        for part in art.parts() {
                            let Some(paint) = paints.paint(part.role) else { continue };
                            let mut rings = Vec::new();
                            match &part.geometry {
                                Geometry::Fill(region) => {
                                    for ring in region.rings() {
                                        let px = map_points(ring.points().iter().map(grid), &to_px, meter)?;
                                        push_clipped(&mut rings, px, map.guard, meter)?;
                                    }
                                }
                                Geometry::Line(line) => {
                                    let points: Vec<Pt> = line.points().iter().map(grid).collect();
                                    stroke_line(&points, line.closed(), half, &to_px, map.guard, &mut rings, meter)?;
                                }
                            }
                            if let Some(shape) = shape(rings, meter)? {
                                paint_shape(&mut out, shape, paint, Space::Symbol(*xform), dl, &map, meter)?;
                            }
                        }
                    }
                    SymbolDef::Placeholder(placeholder) => {
                        for piece in placeholder.pieces() {
                            let mut rings = Vec::new();
                            for ring in &piece.rings {
                                let px = map_points(ring.iter().map(grid), &to_px, meter)?;
                                push_clipped(&mut rings, px, map.guard, meter)?;
                            }
                            if let Some(shape) = shape(rings, meter)? {
                                out.ops.push(Op::Fill { shape, rgba: piece.colour.0 });
                            }
                        }
                    }
                }
            }
            Item::Glyphs { run } => {
                // A label's glyph outlines, filled by the non-zero rule like any region.
                if let Some(shape) = fill_shape(run.ink(), &map, meter)? {
                    out.ops.push(Op::Fill { shape, rgba: run.colour().0 });
                }
            }
            Item::Group { opacity, clip, items, .. } => {
                let clip = match clip {
                    // `DisplayList::new` checked every clip reference.
                    Some(r) => {
                        let region = dl.defs().clip(*r).ok_or(RenderError::BadOutput)?;
                        match fill_shape(region, &map, meter)? {
                            Some(shape) => Some(shape),
                            // The clip lies wholly outside the target: nothing in the group shows.
                            None => continue,
                        }
                    }
                    None => None,
                };
                if opacity.get() <= 0.0 {
                    continue;
                }
                if clip.is_none() && opacity.get() >= 1.0 {
                    // An opaque, unclipped group draws exactly as its items do (source-over).
                    stack.push((items.iter(), None));
                    continue;
                }
                // Narrowing to f32 is how vello_cpu takes opacity; it is correctly rounded.
                let opacity = opacity.get() as f32;
                stack.push((items.iter(), Some(out.ops.len())));
                out.ops.push(Op::Push { clip, opacity, end: 0 });
            }
        }
    }
    let Drawn { ops, averaged } = out;
    let notices = averaged
        .into_iter()
        .map(|(r, (_, shapes))| RenderNotice::PatternAveraged { pattern: r, id: dl.defs().pattern(r).and_then(|p| p.id().cloned()), shapes })
        .collect();
    Ok(Scene { ops, notices })
}

/// The operations of a scene being prepared, and each pattern drawn as its average colour: the
/// colour, and how many shapes it filled.
struct Drawn {
    ops: Vec<Op>,
    averaged: BTreeMap<PatternRef, ([u8; 4], u64)>,
}

/// A filled region in pixels, or `None` when nothing of it is within the guard box.
fn fill_shape(region: &MultiPolygon, map: &Mapping, meter: &mut Meter<'_>) -> Result<Option<Shape>, RenderError> {
    let mut rings = Vec::new();
    for ring in region.rings() {
        // Most rings of a worn sheet are nowhere near a tile: their points are not mapped (#800).
        if map.misses(ring.bounds(), [0, 0]) {
            meter.advance_quietly(ring.points().len() as u64);
            meter.check()?;
            continue;
        }
        let mut px: Vec<Pt> = Vec::with_capacity(ring.points().len());
        for p in ring.points() {
            meter.unit()?;
            px.push(map.px(map.rel(p.x, p.y)));
        }
        push_clipped(&mut rings, px, map.guard, meter)?;
    }
    shape(rings, meter)
}

/// The line of `width` quanta along every ring of `region`, as filled pieces: one quadrilateral
/// per edge and two bevel triangles per vertex, each wound the same way so the non-zero rule
/// unites them (bevel joins; the rings are closed, so there are no caps).
fn stroke_shape(region: &MultiPolygon, width: i64, map: &Mapping, meter: &mut Meter<'_>) -> Result<Option<Shape>, RenderError> {
    let half = width as f64 / 2.0;
    let mut rings = Vec::new();
    let to_px = |p: Pt| map.px(p);
    for ring in region.rings() {
        let mut rel: Vec<Pt> = Vec::with_capacity(ring.points().len());
        for p in ring.points() {
            meter.step()?;
            rel.push(map.rel(p.x, p.y));
        }
        stroke_line(&rel, true, half, &to_px, map.guard, &mut rings, meter)?;
    }
    shape(rings, meter)
}

/// The parts of a pixel a hairline's ends are taken to.
const HAIRLINE_STEP: f64 = 64.0;

/// The hairlines of `region`'s rings ([`PathStyle::Hairline`]): each ring's one line
/// ([`fantasymapcraft_derive::hairline`]), a pixel wide, worked out in pixels, covering the pixel row below a
/// line across or the pixel column right of a line down, from end to end. Its ends are taken to the nearest
/// [`HAIRLINE_STEP`] of a pixel, half a step up (`floor(v + 1/2)`): the same rule wherever the area starts, and
/// tiles are whole pixels apart, so every tile draws a line as the whole map does. A ring wholly past the
/// guard box is skipped before its points are mapped.
fn hairline_shape(region: &MultiPolygon, map: &Mapping, meter: &mut Meter<'_>) -> Result<Option<Shape>, RenderError> {
    let mut rings = Vec::new();
    let same = |p: Pt| p;
    let snap = |v: f64| (v * HAIRLINE_STEP + 0.5).floor() / HAIRLINE_STEP;
    for ring in region.rings() {
        meter.step()?;
        if map.misses(ring.bounds(), [0, 0]) {
            continue;
        }
        let [a, b] = fantasymapcraft_derive::hairline(ring.bounds()).map(|p| map.px(map.rel(p.x, p.y)).map(snap));
        // Half a pixel off the line, across it only, so a line covers the pixels after it and its ends stay put.
        let across = if b[1] - a[1] > b[0] - a[0] { [0.5, 0.0] } else { [0.0, 0.5] };
        let line = [add(a, across), add(b, across)];
        stroke_line(&line, false, 0.5, &same, map.guard, &mut rings, meter)?;
    }
    shape(rings, meter)
}

/// The line through `points` (closed back to its first when `closed`), `half` to each side in
/// their space, as filled pieces mapped to pixels by `to_px`: one quadrilateral per edge and two
/// bevel triangles at each joint, each wound the same way so the non-zero rule unites them. An
/// open line has butt ends.
fn stroke_line(
    points: &[Pt],
    closed: bool,
    half: f64,
    to_px: &dyn Fn(Pt) -> Pt,
    guard: [f64; 4],
    rings: &mut Vec<Vec<Pt>>,
    meter: &mut Meter<'_>,
) -> Result<(), RenderError> {
    let n = points.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    // The offset of each edge i -> i+1, `half` to its left.
    let mut offsets: Vec<Pt> = Vec::with_capacity(edges);
    for i in 0..edges {
        meter.step()?;
        let (a, b) = (at(points, i), at(points, i + 1));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        offsets.push(if len > 0.0 && len.is_finite() { [-dy / len * half, dx / len * half] } else { [0.0, 0.0] });
    }
    for i in 0..edges {
        meter.unit()?;
        let (a, b, o) = (at(points, i), at(points, i + 1), at(&offsets, i));
        let quad = [add(a, o), add(b, o), sub(b, o), sub(a, o)];
        push_piece(rings, &quad, to_px, guard, meter)?;
        if closed || i + 1 < edges {
            // The join at b, between this edge's offset and the next one's, on both sides.
            let next = at(&offsets, i + 1);
            push_piece(rings, &[b, add(b, o), add(b, next)], to_px, guard, meter)?;
            push_piece(rings, &[b, sub(b, o), sub(b, next)], to_px, guard, meter)?;
        }
    }
    Ok(())
}

/// Maps a piece to pixels, winds it positively, clips it and keeps it.
fn push_piece(rings: &mut Vec<Vec<Pt>>, piece: &[Pt], to_px: &dyn Fn(Pt) -> Pt, guard: [f64; 4], meter: &mut Meter<'_>) -> Result<(), RenderError> {
    let mut px: Vec<Pt> = piece.iter().map(|&p| to_px(p)).collect();
    if twice_area(&px) < 0.0 {
        px.reverse();
    }
    push_clipped(rings, px, guard, meter)
}

/// `points` mapped to pixels, a progress unit each.
fn map_points(points: impl Iterator<Item = Pt>, to_px: &dyn Fn(Pt) -> Pt, meter: &mut Meter<'_>) -> Result<Vec<Pt>, RenderError> {
    let mut px = Vec::with_capacity(points.size_hint().0);
    for p in points {
        meter.unit()?;
        px.push(to_px(p));
    }
    Ok(px)
}

/// Whether the box `[0, size]`, grown by `grow` on every side and moved by `xform`, can reach the
/// guard box: `false` when its corners all lie beyond one side of it.
fn box_meets_guard(size: GridPoint, grow: f64, xform: Xform, map: &Mapping) -> bool {
    let (x0, y0, x1, y1) = (-grow, -grow, size.x as f64 + grow, size.y as f64 + grow);
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| map.px(map.rel_f(xform.apply(p[0], p[1]))));
    let g = map.guard;
    !(corners.iter().all(|p| p[0] < g[0]) || corners.iter().all(|p| p[0] > g[2]) || corners.iter().all(|p| p[1] < g[1]) || corners.iter().all(|p| p[1] > g[3]))
}

/// Whether both sides of a `tile` of `space`, mapped to pixels, are shorter than
/// [`FINEST_TILE_PX`]: finer than the raster can show. `false` for a mapping that gives no finite length.
fn finer_than_shown(tile: GridPoint, space: Space, map: &Mapping) -> bool {
    let (tw, th) = (tile.x as f64, tile.y as f64);
    // The tile's two sides in pixels: the linear part of the space's map to pixels.
    let (u, v) = match space {
        Space::Map => ([tw * map.sx, 0.0], [0.0, th * map.sy]),
        Space::Symbol(xform) => {
            let [a, b, c, d, _, _] = xform.get();
            ([a * tw * map.sx, b * tw * map.sy], [c * th * map.sx, d * th * map.sy])
        }
    };
    let short = |p: [f64; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt() < FINEST_TILE_PX;
    short(u) && short(v)
}

/// Draws `shape` in `paint`: one fill for a colour; for a pattern, a group clipped to the shape
/// with its ground and every mark's copies over the tiles the shape's bounds reach in `space`, or
/// (too many copies, a tile finer than shown) one fill in its average colour, noted.
fn paint_shape(out: &mut Drawn, shape: Shape, paint: Paint, space: Space, dl: &DisplayList, map: &Mapping, meter: &mut Meter<'_>) -> Result<(), RenderError> {
    let ops = &mut out.ops;
    let r = match paint {
        Paint::Solid(colour) => {
            ops.push(Op::Fill { shape, rgba: colour.0 });
            return Ok(());
        }
        Paint::Pattern(r) => r,
    };
    // `DisplayList::new` checked the reference.
    let pattern = dl.defs().pattern(r).ok_or(RenderError::BadOutput)?;
    let b = shape.bounds;
    let corners = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for c in corners {
        // A transform that cannot be inverted flattens the instance to nothing.
        let Some(p) = space.back(map, c) else { return Ok(()) };
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let (tw, th) = (pattern.tile().x as f64, pattern.tile().y as f64);
    let (i0, i1, j0, j1) = ((lo[0] / tw).floor(), (hi[0] / tw).floor(), (lo[1] / th).floor(), (hi[1] / th).floor());
    let tiles = (i1 - i0 + 1.0) * (j1 - j0 + 1.0);
    // Every mark, every ring, is copied into every tile: bound the whole before any copy. A NaN
    // (from a degenerate mapping) is never copied either: averaged if its tile is fine, else
    // refused.
    let fits = (tiles * pattern.points() as f64).partial_cmp(&(MAX_SHAPE_POINTS as f64)).is_some_and(|o| o.is_le());
    if !fits || [i0, i1, j0, j1].iter().any(|v| v.abs() > 9.0e15) {
        if finer_than_shown(pattern.tile(), space, map) {
            let entry = out.averaged.entry(r).or_insert_with(|| (average_colour(pattern), 0));
            entry.1 = entry.1.saturating_add(1);
            if entry.0[3] > 0 {
                ops.push(Op::Fill { shape, rgba: entry.0 });
            }
            return Ok(());
        }
        return Err(RenderError::Failed(
            Message::new(
                "The pattern {pattern} needs more than {max} points where it is drawn: its tiles show at this size but are too small for the area it fills.",
            )
            .with("pattern", pattern_name(r, pattern.id()))
            .with("max", Arg::Int(MAX_SHAPE_POINTS as i64)),
        ));
    }
    let (i0, i1, j0, j1) = (i0 as i128, i1 as i128, j0 as i128, j1 as i128);
    let (tw, th) = (i128::from(pattern.tile().x), i128::from(pattern.tile().y));
    let push = ops.len();
    ops.push(Op::Push { clip: Some(shape.clone()), opacity: 1.0, end: 0 });
    if let Some(ground) = pattern.ground() {
        ops.push(Op::Fill { shape, rgba: ground.0 });
    }
    for (mark, colour) in pattern.marks() {
        let mut rings = Vec::new();
        // Each ring with its bounds, found once for all its copies.
        let bounded: Vec<_> = mark.rings().map(|ring| (ring, ring.bounds())).collect();
        for j in j0..=j1 {
            for i in i0..=i1 {
                for &(ring, bounds) in &bounded {
                    // A tile reaches far past a small target, and so do most of its copies' rings:
                    // their points are not mapped (#800).
                    if matches!(space, Space::Map) && map.misses(bounds, [i * tw, j * th]) {
                        meter.step()?;
                        continue;
                    }
                    let mut px = Vec::with_capacity(ring.points().len());
                    for p in ring.points() {
                        meter.step()?;
                        px.push(space.px(map, i128::from(p.x) + i * tw, i128::from(p.y) + j * th));
                    }
                    push_clipped(&mut rings, px, map.guard, meter)?;
                }
            }
        }
        if let Some(copies) = self::shape(rings, meter)? {
            ops.push(Op::Fill { shape: copies, rgba: colour.0 });
        }
    }
    let end = ops.len();
    if let Some(Op::Push { end: e, .. }) = ops.get_mut(push) {
        *e = end;
    }
    ops.push(Op::Pop);
    Ok(())
}

fn push_clipped(rings: &mut Vec<Vec<Pt>>, ring: Vec<Pt>, guard: [f64; 4], meter: &mut Meter<'_>) -> Result<(), RenderError> {
    let clipped = clip(ring, guard, meter)?;
    if clipped.len() >= 3 {
        rings.push(clipped);
    }
    Ok(())
}

/// The shape of `rings` with its bounds; `None` when there are none, refused past
/// [`MAX_SHAPE_POINTS`].
fn shape(rings: Vec<Vec<Pt>>, meter: &mut Meter<'_>) -> Result<Option<Shape>, RenderError> {
    let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut points: u64 = 0;
    for p in rings.iter().flatten() {
        meter.step()?;
        points = points.saturating_add(1);
        bounds = [bounds[0].min(p[0]), bounds[1].min(p[1]), bounds[2].max(p[0]), bounds[3].max(p[1])];
    }
    if points > MAX_SHAPE_POINTS {
        return Err(RenderError::Failed(
            Message::new("A shape has more than {max} points where it is drawn: too many to draw in one piece.").with("max", Arg::Int(MAX_SHAPE_POINTS as i64)),
        ));
    }
    Ok(if rings.is_empty() {
        None
    } else {
        let runs = rings.chunks(RUN).map(|run| rows_of(run.iter())).collect();
        Some(Shape { rings, bounds, runs })
    })
}

fn at(points: &[Pt], i: usize) -> Pt {
    points.get(i % points.len().max(1)).copied().unwrap_or([0.0, 0.0])
}

fn add(a: Pt, b: Pt) -> Pt {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Pt, b: Pt) -> Pt {
    [a[0] - b[0], a[1] - b[1]]
}

/// Twice the signed area of a piece (at most four points).
fn twice_area(points: &[Pt]) -> f64 {
    (0..points.len())
        .map(|i| {
            let (p, q) = (at(points, i), at(points, i + 1));
            p[0] * q[1] - q[0] * p[1]
        })
        .sum()
}

/// Which side of the guard box a clipping pass keeps.
#[derive(Clone, Copy)]
enum Side {
    MinX(f64),
    MaxX(f64),
    MinY(f64),
    MaxY(f64),
}

impl Side {
    fn inside(self, p: Pt) -> bool {
        match self {
            Side::MinX(c) => p[0] >= c,
            Side::MaxX(c) => p[0] <= c,
            Side::MinY(c) => p[1] >= c,
            Side::MaxY(c) => p[1] <= c,
        }
    }

    /// Where the edge `a → b`, which crosses this side, meets it.
    fn meet(self, a: Pt, b: Pt) -> Pt {
        match self {
            Side::MinX(c) | Side::MaxX(c) => [c, a[1] + (c - a[0]) / (b[0] - a[0]) * (b[1] - a[1])],
            Side::MinY(c) | Side::MaxY(c) => [a[0] + (c - a[1]) / (b[1] - a[1]) * (b[0] - a[0]), c],
        }
    }
}

/// Sutherland–Hodgman: the ring clipped to the box `[min_x, min_y, max_x, max_y]`, snapped.
/// Non-finite input (only from extreme mappings) is dropped rather than drawn.
fn clip(ring: Vec<Pt>, b: [f64; 4], meter: &mut Meter<'_>) -> Result<Vec<Pt>, RenderError> {
    for p in &ring {
        meter.step()?;
        if !p[0].is_finite() || !p[1].is_finite() {
            return Ok(Vec::new());
        }
    }
    let mut out = ring;
    // A pass whose side holds every point only moves the ring's start on by one; most rings cross no
    // side, or lie wholly past one, so those passes are not walked (#800). `turn`: starts owed.
    let mut turn = 0;
    for side in [Side::MinX(b[0]), Side::MaxX(b[2]), Side::MinY(b[1]), Side::MaxY(b[3])] {
        meter.check()?;
        let held = out.iter().filter(|p| side.inside(**p)).count();
        if held == 0 {
            return Ok(Vec::new());
        }
        if held == out.len() {
            turn += 1;
            continue;
        }
        let n = out.len();
        out.rotate_left(turn % n);
        turn = 0;
        let input = std::mem::replace(&mut out, Vec::with_capacity(n + 2));
        for (&cur, &next) in input.iter().zip(input.iter().cycle().skip(1)) {
            meter.step()?;
            match (side.inside(cur), side.inside(next)) {
                (true, true) => out.push(next),
                (true, false) => out.push(side.meet(cur, next)),
                (false, true) => {
                    out.push(side.meet(cur, next));
                    out.push(next);
                }
                (false, false) => {}
            }
        }
    }
    let n = out.len().max(1);
    out.rotate_left(turn % n);
    for p in &mut out {
        meter.step()?;
        *p = [snap(p[0]), snap(p[1])];
    }
    Ok(out)
}

fn snap(v: f64) -> f64 {
    (v * SNAP).round_ties_even() / SNAP
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_derive::{CancelToken, NoProgress};

    use super::{Meter, Pt, Side, at, clip, snap};

    /// Every pass walked point by point, as clipping is defined.
    fn walked(ring: &[Pt], b: [f64; 4]) -> Vec<Pt> {
        let mut out = ring.to_vec();
        for side in [Side::MinX(b[0]), Side::MaxX(b[2]), Side::MinY(b[1]), Side::MaxY(b[3])] {
            let input = std::mem::take(&mut out);
            for i in 0..input.len() {
                let (cur, next) = (at(&input, i), at(&input, i + 1));
                if side.inside(cur) != side.inside(next) {
                    out.push(side.meet(cur, next));
                }
                if side.inside(next) {
                    out.push(next);
                }
            }
        }
        out.iter().map(|p| [snap(p[0]), snap(p[1])]).collect()
    }

    /// The passes `clip` leaves out change nothing, the point a ring starts at included: the
    /// rasteriser's sums, and so the recorded bytes, follow the order of the edges.
    #[test]
    fn clipping_gives_what_every_pass_walked_gives() {
        let b = [-4.0, -4.0, 68.0, 36.0];
        let (cancel, mut kinds) = (CancelToken::new(), [0; 3]);
        for k in 0..400u32 {
            // A five-pointed star somewhere about the box: inside it, across its sides or past them.
            let (cx, cy, r) = (f64::from(k % 20) * 8.3 - 45.0, f64::from(k / 20) * 5.1 - 35.0, 3.0 + f64::from(k % 7) * 6.0);
            let ring: Vec<Pt> = [(0.0, 1.0), (0.6, -0.8), (-0.95, 0.3), (0.95, 0.3), (-0.6, -0.8)].iter().map(|&(x, y)| [cx + x * r, cy + y * r]).collect();
            let got = clip(ring.clone(), b, &mut Meter::new(&cancel, &NoProgress)).unwrap();
            assert_eq!(got, walked(&ring, b), "star {k}");
            let kind = if got.is_empty() { 0 } else { 1 + usize::from(ring.iter().all(|p| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3])) };
            kinds[kind] += 1;
        }
        assert!(kinds.iter().all(|n| *n > 0), "stars past the box, across it and inside it: {kinds:?}");
    }
}
