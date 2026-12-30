//! The mechanical part of B.3a (consequences) and of B.3 item 4 (temporal) that D76 B keeps for
//! P1, on P1-G3's compositor.
//!
//! **B.3a, the land's consequences** ([`Layer`]): its water line and, when the case's look has a
//! coast table (R5 CO1b B2), its coast treatment (ripples, shallows, hatching). A land case's
//! every frame shows the worker's result (`brush::region::tail`): its detailed outline is the
//! speculative outline a consequence set is derived from, whichever ink tiles are wet (CONCEPT
//! §2.8). On each new result the layer takes the next set in the case's [`LayerStyle`]
//! (`region::ConsequenceSet::next_styled`), draws it as the canvas does, one [`TILE`]-pixel tile
//! at a time by `render` ([`draw_set`]: `derive::coast_items` under the line stroked as
//! `draw::line_pixels` strokes it), publishes it whole and cross-fades it in on `gpu`'s compositor
//! (`ConsequenceRun`, `Fade`, `T_form`), holding a set that would pass `MAX_SETS` until the fade
//! ends, as the feel rig does. Three checks:
//!
//! 1. **Seam** ([`seam`]): every frame composited, read back, against the same sets drawn whole
//!    (untiled) and mixed at the frame's weights, on the pixels either side of every tile border.
//!    Within [`SEAM_TOLERANCE`] the line and the treatment have the same position and style on
//!    both sides (translucent shallows are not darkened twice where tiles meet). The consequence
//!    run is composited alone: the sets are derived from the result, never from the ink tiles, so
//!    which of those are wet does not reach it.
//! 2. **No spontaneous change** ([`spontaneous`]): between two sets, a tile whose pixels changed
//!    must lie within the style's change reach ([`LayerStyle::change_reach_over`]: the line's
//!    `WaterLine::reach`, or the treatment's `CoastTreatment::change_reach_over` the two sets'
//!    longest slanted edge, the larger, and a pixel) of an edge of the land that changed, found
//!    from the two detailed outlines themselves, not from the set's own change area. With no
//!    outline change no tile may change.
//! 3. **Final equality** ([`difference`]): after the commit's set has faded in, the frame shown
//!    against the painted builder's consequences of the committed document drawn whole
//!    (`draw::water_picture`, in the case's look), within [`FINAL_TOLERANCE`].
//!
//! A case whose look asks for a coast treatment and whose layer drew none fails B.3a
//! ([`ConsequenceStats::passes`]): its checks would have judged the line alone.
//!
//! **B.3 item 4** ([`temporal`]): an ink tile changes state (wet or dry) at most once per
//! [`T_MIN_MS`] unless new input reached its halo. Read here as: two changes of one tile less than
//! `T_min` apart are allowed only when new input reached the tile in a frame after the first change,
//! up to and including the second; the input that caused the first change does not excuse the
//! second, so a tile wet for a frame and dry again with nothing new reaching it is a flip. New
//! input is what arrived in that frame, found apart from the tile's readiness: only segments the
//! frame did not have before ([`new_segments`]). Marks: the ink-swap model's dries and re-wettings
//! (`run`); new input is the frame's newly final segments, its provisional segments that were not
//! the last frame's, and its tip zone when the tip moved (`brush::ready` asked of those alone).
//! Land: the tiles the zone near the pen keeps wet; new input is the stable segments added since
//! the last frame and the tail's segments that were not the last frame's, each grown by its radius
//! and the join's margin ([`LandTiles`]). Changes are counted between **presentations**: a host
//! flushes and finishes a stroke in one pen-up step, so the flush's frame is a handoff snapshot,
//! not a state shown ([`Presentations`]). And both drying models keep the rule ([`Holds`]): a tile
//! that changed state is held wet for `T_min` before it may dry (a re-wetting is never held); after
//! seal the held tiles dry in frames of their own as their holds pass.
//!
//! **Not here** (D76 B, before release with P1-R2 and P1-R3): B.3a's lag and forming review, and
//! item 4's 60 fps capture and blind review.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Quanta, Seed};
use fantasymapcraft_brush::ChainVertex;
use fantasymapcraft_derive::{CoastPaints, Item, Paint, PathStyle, Pixels, coast_items, coast_treatment};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_gpu::{ConsequenceRun, Fade, Frame, SetTile, T_FORM_MS, TILE, TileKey};
use fantasymapcraft_pack::{Colour, Look, StyleKey};
use fantasymapcraft_region::{CoastTreatment, ConsequenceSet, Detailed, Lod, Revision, SetBudget, SetChanges, SetStyle, WaterLine};

use super::draw::{ViewRect, Wet, items_pixels, line_pixels};
use super::measure::Rect;

/// B.3 item 4's `T_min` (CONCEPT's proposal).
pub const T_MIN_MS: f64 = 100.0;
/// The most a channel may differ either side of a tile border from the line drawn whole: the
/// antialiasing tolerance of B.3a's seam test (a tile drawn alone and the GPU's mixing, 1 each).
pub const SEAM_TOLERANCE: u8 = 2;
/// The most a channel of the settled line may differ from the dry derivation (as the seam).
pub const FINAL_TOLERANCE: u8 = 2;
/// The frames after the last input while the last set fades in: 60 a second.
pub const SETTLE_FRAME_MS: f64 = 1000.0 / 60.0;

/// A tile of the canvas: its column and row on the map's grid of tiles at the view's zoom
/// ([`TILE`] pixels, anchored as [`super::measure::Tiles`]).
pub type Cell = (i64, i64);

/// How far two pictures differ: the worst channel, and the pixels with a channel past the
/// tolerance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub worst: u8,
    pub pixels: usize,
}

impl Difference {
    fn add(&mut self, other: Difference) {
        self.worst = self.worst.max(other.worst);
        self.pixels += other.pixels;
    }
}

fn worst_channel(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

/// `a` against `b` (RGBA8 of one size), every pixel.
pub fn difference(a: &[u8], b: &[u8], tolerance: u8) -> Difference {
    let mut d = Difference::default();
    for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let w = worst_channel(p, q);
        d.worst = d.worst.max(w);
        d.pixels += usize::from(w > tolerance);
    }
    d
}

/// The columns (or rows) of a frame `len` pixels across whose first pixel lies at `anchor` on the
/// map's pixel grid that are the first or the last of their tile.
fn border_lines(len: u32, anchor: i64) -> Vec<u32> {
    let t = i64::from(TILE);
    (0..len).filter(|&v| matches!((i64::from(v) + anchor).rem_euclid(t), 0) || (i64::from(v) + anchor).rem_euclid(t) == t - 1).collect()
}

/// B.3a's seam test on one frame: `drawn` (RGBA8, `width × height`, its first pixel at `anchor` on
/// the map's pixel grid) against `reference` (the same sets drawn whole) on the pixels either side
/// of every tile border.
pub fn seam(drawn: &[u8], reference: &[u8], width: u32, height: u32, anchor: [i64; 2], tolerance: u8) -> Difference {
    seam_with(drawn, width, height, anchor, tolerance, |i| {
        let mut p = [0; 4];
        if let Some(r) = reference.get(i * 4..i * 4 + 4) {
            p.copy_from_slice(r);
        }
        p
    })
}

/// [`seam`] with the reference's pixel `i` given by `reference` (only the border pixels are asked).
fn seam_with(drawn: &[u8], width: u32, height: u32, anchor: [i64; 2], tolerance: u8, reference: impl Fn(usize) -> [u8; 4]) -> Difference {
    let (xs, ys) = (border_lines(width, anchor[0]), border_lines(height, anchor[1]));
    let mut seen = BTreeSet::new();
    let mut d = Difference::default();
    let pixels = ys.iter().flat_map(|&y| (0..width).map(move |x| (x, y))).chain(xs.iter().flat_map(|&x| (0..height).map(move |y| (x, y))));
    for (x, y) in pixels {
        let i = (y as usize) * (width as usize) + x as usize;
        if !seen.insert(i) {
            continue;
        }
        let Some(p) = drawn.get(i * 4..i * 4 + 4) else { continue };
        let w = worst_channel(p, &reference(i));
        d.worst = d.worst.max(w);
        d.pixels += usize::from(w > tolerance);
    }
    d
}

/// The cells whose pixels differ between two sets' tiles (a cell missing from one is clear there).
pub fn changed_cells(before: &BTreeMap<Cell, Pixels>, after: &BTreeMap<Cell, Pixels>) -> Vec<Cell> {
    let cells: BTreeSet<Cell> = before.keys().chain(after.keys()).copied().collect();
    let clear = |p: Option<&Pixels>| p.is_none_or(|p| p.rgba().iter().all(|v| *v == 0));
    cells
        .into_iter()
        .filter(|c| match (before.get(c), after.get(c)) {
            (Some(a), Some(b)) => a.rgba() != b.rgba(),
            (a, b) => !(clear(a) && clear(b)),
        })
        .collect()
}

fn edges(land: &MultiPolygon) -> BTreeSet<((i64, i64), (i64, i64))> {
    land.rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| {
            let (a, b) = ((a.x, a.y), (b.x, b.y));
            if a <= b { (a, b) } else { (b, a) }
        })
        .collect()
}

fn grow(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

/// Whether the segment `p → q` meets the closed rectangle `r` (exact, in integers).
pub fn segment_meets(p: (i64, i64), q: (i64, i64), r: &GridRect) -> bool {
    let (lo, hi) = (r.min(), r.max());
    let inside = |v: (i64, i64)| lo.x <= v.0 && v.0 <= hi.x && lo.y <= v.1 && v.1 <= hi.y;
    if inside(p) || inside(q) {
        return true;
    }
    let orient = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| {
        let v = (i128::from(b.0) - i128::from(a.0)) * (i128::from(c.1) - i128::from(a.1))
            - (i128::from(b.1) - i128::from(a.1)) * (i128::from(c.0) - i128::from(a.0));
        v.signum()
    };
    // Outside at both ends: it meets the rectangle only by crossing (or touching) one of its sides.
    let corners = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)];
    let within = |a: (i64, i64), b: (i64, i64), c: (i64, i64)| a.0.min(b.0) <= c.0 && c.0 <= a.0.max(b.0) && a.1.min(b.1) <= c.1 && c.1 <= a.1.max(b.1);
    (0..4).any(|k| {
        let (c, d) = (corners[k], corners[(k + 1) % 4]);
        let (o1, o2, o3, o4) = (orient(p, q, c), orient(p, q, d), orient(c, d, p), orient(c, d, q));
        (o1 * o2 < 0 && o3 * o4 < 0)
            || (o1 == 0 && within(p, q, c))
            || (o2 == 0 && within(p, q, d))
            || (o3 == 0 && within(c, d, p))
            || (o4 == 0 && within(c, d, q))
    })
}

/// B.3a.2 between two sets: of `changed` (cells whose pixels changed, see [`changed_cells`]), those
/// that lie farther than `reach` quanta from every edge of the land that changed from `before` to
/// `after` (an edge of one that is not an edge of the other): no such edge, as a segment, meets the
/// cell's map rectangle (`area`) grown by `reach`. With the same land, every changed cell.
pub fn spontaneous(before: &MultiPolygon, after: &MultiPolygon, changed: &[Cell], area: impl Fn(Cell) -> GridRect, reach: i64) -> Vec<Cell> {
    let (a, b) = (edges(before), edges(after));
    let moved: Vec<((i64, i64), (i64, i64))> = a.symmetric_difference(&b).copied().collect();
    changed
        .iter()
        .copied()
        .filter(|c| {
            let near = grow(area(*c), reach);
            !moved.iter().any(|(p, q)| segment_meets(*p, *q, &near))
        })
        .collect()
}

/// The segments of `now` that `before` does not have: what a frame's input added or moved (a
/// provisional tail or chain recomputed alike is not new input).
pub fn new_segments<T: PartialEq + Clone>(before: &[T], now: &[T]) -> Vec<T> {
    now.iter().filter(|s| !before.contains(s)).cloned().collect()
}

/// One frame of a case's ink tiles: when it was shown, the tiles that changed state in it (wet to
/// dry or back), and the tiles new input reached.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileFrame {
    pub t_ms: f64,
    pub changed: BTreeSet<Cell>,
    pub reached: BTreeSet<Cell>,
}

/// Two changes of one tile less than `T_min` apart with no new input reaching it between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    pub cell: Cell,
    pub first_ms: f64,
    pub second_ms: f64,
}

/// Whether `now_ms` is less than `t_min_ms` after `first_ms`: before the deadline `first_ms +
/// t_min_ms`, compared as that sum (subtracting can round a change exactly at its deadline to just
/// under `t_min_ms`). The one comparison of B.3 item 4's check ([`temporal`]) and the hold
/// ([`Holds::held`]), so a tile dried at its release is never a flip.
pub fn within_t_min(first_ms: f64, now_ms: f64, t_min_ms: f64) -> bool {
    now_ms < first_ms + t_min_ms
}

/// B.3 item 4 over `frames` (in order): every pair of consecutive changes of one tile less than
/// `t_min_ms` apart ([`within_t_min`]) with no frame after the first, up to and including the second, in which new
/// input reached the tile (the first change's own input does not excuse the second).
pub fn temporal(frames: &[TileFrame], t_min_ms: f64) -> Vec<Flip> {
    let mut last: BTreeMap<Cell, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (j, f) in frames.iter().enumerate() {
        for &cell in &f.changed {
            if let Some(&i) = last.get(&cell)
                && let Some(first) = frames.get(i)
                && within_t_min(first.t_ms, f.t_ms, t_min_ms)
                && !frames.get(i + 1..=j).unwrap_or(&[]).iter().any(|k| k.reached.contains(&cell))
            {
                out.push(Flip { cell, first_ms: first.t_ms, second_ms: f.t_ms });
            }
            last.insert(cell, j);
        }
    }
    out
}

/// B.3 item 4's swap policy, for marks and land alike: when each tile last changed state, so that a
/// tile that changed less than [`T_MIN_MS`] ago is held wet (it may not dry yet).
#[derive(Clone, Debug, Default)]
pub struct Holds {
    changed_at: BTreeMap<Cell, f64>,
}

impl Holds {
    /// `cells` changed state at `t_ms`.
    pub fn changed<'a>(&mut self, cells: impl IntoIterator<Item = &'a Cell>, t_ms: f64) {
        for c in cells {
            self.changed_at.insert(*c, t_ms);
        }
    }

    /// When `cell`'s hold ends, if it changed state.
    pub fn release(&self, cell: Cell) -> Option<f64> {
        self.changed_at.get(&cell).map(|c| c + T_MIN_MS)
    }

    /// Whether `cell` changed state less than [`T_MIN_MS`] before `now_ms` ([`within_t_min`]: at
    /// its release time it is no longer held, so a frame drawn then dries it).
    pub fn held(&self, cell: Cell, now_ms: f64) -> bool {
        self.changed_at.get(&cell).is_some_and(|c| within_t_min(*c, now_ms, T_MIN_MS))
    }
}

/// B.3 item 4 for ink tiles that swap between wet and dry (marks): what each presentation showed.
/// The frames a host computes between two presentations (the flush and the seal of one pen-up)
/// are not shown, so a tile wet and dry again between them is no change; the input that reached
/// tiles in them counts for the next presentation. A tile that changed state is held wet until
/// `T_min` after the change ([`Presentations::held`]): the swap policy that keeps B.3 item 4.
#[derive(Clone, Debug, Default)]
pub struct Presentations {
    pub frames: Vec<TileFrame>,
    dry: BTreeSet<Cell>,
    touched: BTreeSet<Cell>,
    reached: BTreeSet<Cell>,
    holds: Holds,
}

impl Presentations {
    /// New input reached `cells` in a frame computed since the last presentation.
    pub fn reach(&mut self, cells: impl IntoIterator<Item = Cell>) {
        self.reached.extend(cells);
    }

    /// A presentation at `t_ms` of the `dry` tiles among those with ink (`touched`): its changes
    /// are the tiles whose state differs from the last presentation's (a tile first shown dry was
    /// not shown wet before, so it is no change).
    pub fn present(&mut self, t_ms: f64, dry: BTreeSet<Cell>, touched: BTreeSet<Cell>) {
        let changed: BTreeSet<Cell> = dry.symmetric_difference(&self.dry).filter(|c| self.touched.contains(*c)).copied().collect();
        self.holds.changed(&changed, t_ms);
        self.frames.push(TileFrame { t_ms, changed, reached: std::mem::take(&mut self.reached) });
        self.dry = dry;
        self.touched = touched;
    }

    /// Whether `cell` changed state less than [`T_MIN_MS`] before `now_ms`: it may not dry yet.
    pub fn held(&self, cell: Cell, now_ms: f64) -> bool {
        self.holds.held(cell, now_ms)
    }

    /// When `cell`'s hold ends, if it changed state.
    pub fn release(&self, cell: Cell) -> Option<f64> {
        self.holds.release(cell)
    }
}

/// B.3 item 4 for land: the tiles the zone near the pen keeps wet, with the marks' hold ([`Holds`]:
/// a tile the zone leaves less than `T_min` after its last change stays wet), presentation by
/// presentation, and the tiles each presentation's new chain reaches.
#[derive(Clone, Debug, Default)]
pub struct LandTiles {
    pub frames: Vec<TileFrame>,
    wet: BTreeSet<Cell>,
    holds: Holds,
    /// Stable vertices before this frame, and the last frame's tail as segments.
    stable: usize,
    tail: Vec<(ChainVertex, ChainVertex)>,
}

/// The cells of the canvas grid (anchored at `anchor`) a pixel rectangle meets.
pub fn cells_of(r: Rect, anchor: [i64; 2]) -> BTreeSet<Cell> {
    let t = i64::from(TILE);
    let mut out = BTreeSet::new();
    if r.x0 >= r.x1 || r.y0 >= r.y1 {
        return out;
    }
    let span = |a: u32, b: u32, o: i64| (i64::from(a) + o).div_euclid(t)..=(i64::from(b) - 1 + o).div_euclid(t);
    for y in span(r.y0, r.y1, anchor[1]) {
        for x in span(r.x0, r.x1, anchor[0]) {
            out.insert((x, y));
        }
    }
    out
}

/// A chain's segments: consecutive vertex pairs, or one vertex as a tap.
fn pairs(v: &[ChainVertex]) -> Vec<(ChainVertex, ChainVertex)> {
    match v {
        [one] => vec![(*one, *one)],
        more => more.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).collect(),
    }
}

impl LandTiles {
    /// A presentation at `t_ms` whose zone keeps the tiles `zone` wet, its chain `stable` and
    /// `tail`. The tiles shown wet are those and the tiles wet until now that are still held. New
    /// input is the stable segments added since the last presentation (from the last stable vertex
    /// before them; nothing when the stable chain did not grow, a lone first vertex only when it
    /// is new) and the tail's segments the last presentation did not have, each grown by its
    /// radius and `margin` (quanta).
    pub fn record(&mut self, t_ms: f64, zone: BTreeSet<Cell>, stable: &[ChainVertex], tail: &[ChainVertex], view: &ViewRect, margin: f64) {
        let anchor = [view.origin[0].div_euclid(view.qpp), view.origin[1].div_euclid(view.qpp)];
        let mut wet = zone;
        wet.extend(self.wet.iter().copied().filter(|c| self.holds.held(*c, t_ms)));
        let changed: BTreeSet<Cell> = wet.symmetric_difference(&self.wet).copied().collect();
        self.holds.changed(&changed, t_ms);
        let tail_now = pairs(tail);
        let mut new = if stable.len() > self.stable { pairs(stable.get(self.stable.saturating_sub(1)..).unwrap_or(&[])) } else { Vec::new() };
        new.extend(new_segments(&self.tail, &tail_now));
        let mut reached = BTreeSet::new();
        for (a, b) in &new {
            let r = (a.radius.max(b.radius) + margin).ceil().max(0.0) as i64;
            // The cells of the segment's grown bounds that the segment itself comes within reach of.
            for cell in cells_of(view.pixels_of(grow(GridRect::new(a.pos, b.pos), r)), anchor) {
                let t = i64::from(TILE);
                let px = |c: i64, o: i64| ((c * t - o).clamp(0, i64::from(u32::MAX))) as u32;
                let area =
                    view.area_of(Rect { x0: px(cell.0, anchor[0]), y0: px(cell.1, anchor[1]), x1: px(cell.0 + 1, anchor[0]), y1: px(cell.1 + 1, anchor[1]) });
                if segment_meets((a.pos.x, a.pos.y), (b.pos.x, b.pos.y), &grow(area, r)) {
                    reached.insert(cell);
                }
            }
        }
        self.tail = tail_now;
        self.stable = stable.len();
        self.wet = wet;
        self.frames.push(TileFrame { t_ms, changed, reached });
    }

    /// After seal (no zone): when the next tile still held wet may dry, if any.
    pub fn next_release(&self) -> Option<f64> {
        self.wet.iter().filter_map(|c| self.holds.release(*c)).reduce(f64::min)
    }
}

/// What [`temporal`] found in a case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemporalStats {
    pub frames: usize,
    /// Tile state changes.
    pub changes: usize,
    pub flips: Vec<Flip>,
}

impl TemporalStats {
    pub fn of(frames: &[TileFrame]) -> TemporalStats {
        TemporalStats { frames: frames.len(), changes: frames.iter().map(|f| f.changed.len()).sum(), flips: temporal(frames, T_MIN_MS) }
    }
}

/// What a land case's consequence layer showed and what B.3a found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConsequenceStats {
    /// Frames composited and read back.
    pub frames: usize,
    /// Sets derived after the first (each a new line), and those published (a set that waited for a
    /// fade can be replaced by a newer one before it is).
    pub sets: usize,
    pub published: usize,
    /// Tiles that changed between consecutive sets.
    pub changed_tiles: usize,
    /// The seam over every frame, and the frame (counted from 0) of its worst.
    pub seam: Difference,
    pub seam_frame: Option<usize>,
    /// Tiles that changed with no outline change within the line's reach, in words.
    pub spontaneous: Vec<String>,
    /// The settled line against the dry derivation.
    pub settled: Option<Difference>,
    /// Why the checks could not be made, if they could not.
    pub error: Option<String>,
    /// Whether the case's look asks for a coast treatment, and the sets drawn with one that
    /// draws something (the base's included).
    pub coast_asked: bool,
    pub coast_drawn: usize,
}

impl ConsequenceStats {
    /// Every check made and met; a case asking for a coast treatment drew one.
    pub fn passes(&self) -> bool {
        self.error.is_none()
            && self.seam.pixels == 0
            && self.spontaneous.is_empty()
            && self.settled.is_some_and(|d| d.pixels == 0)
            && (!self.coast_asked || self.coast_drawn > 0)
    }
}

/// The water line's shape and ink in `look`: its land style's line, the water's ink.
pub fn water_style(look: &Look) -> Result<(WaterLine, Quanta, [u8; 4]), String> {
    let style = |k: &str| {
        let key = StyleKey::new(k).map_err(|e| e.to_string())?;
        look.styles.get(&key).ok_or_else(|| format!("the look has no style {k}"))
    };
    let w = style("world.land")?.water_line.ok_or("world.land has no water line")?;
    let ink = style("world.water")?.ink.map(|c| c.0).ok_or("world.water has no ink")?;
    let line = WaterLine::new(Mu(w.distance), Mu(w.width)).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
    Ok((line, Quanta((w.width * 1024.0).round().max(1.0) as i64), ink))
}

fn style_of<'a>(look: &'a Look, k: &str) -> Result<&'a fantasymapcraft_pack::Style, String> {
    let key = StyleKey::new(k).map_err(|e| e.to_string())?;
    look.styles.get(&key).ok_or_else(|| format!("the look has no style {k}"))
}

/// What a consequence layer draws: the water line's shape, its drawn width (quanta) and ink
/// (straight sRGB), and the coast treatment at its level of detail in its paints, when the look
/// has a coast table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerStyle {
    pub line: WaterLine,
    pub width: Quanta,
    pub ink: [u8; 4],
    pub coast: Option<(CoastTreatment, Lod, CoastPaints)>,
}

impl LayerStyle {
    /// The water line alone ([`water_style`]'s).
    pub fn line((line, width, ink): (WaterLine, Quanta, [u8; 4])) -> LayerStyle {
        LayerStyle { line, width, ink, coast: None }
    }

    /// The style the layer's sets are derived in.
    pub fn set_style(&self) -> SetStyle {
        SetStyle { line: self.line, coast: self.coast.map(|(t, lod, _)| (t, lod)) }
    }

    /// How far an edit of the coast can change what the layer draws, in whole quanta, where the
    /// sets before and after it have slanted edges up to `long_edge` long (their treatments'
    /// `Treated::long_edge`, the larger): the line's reach, or the treatment's
    /// `CoastTreatment::change_reach_over`, the larger.
    pub fn change_reach_over(&self, long_edge: i64) -> i64 {
        let line = self.line.reach();
        self.coast.map_or(line, |(t, _, _)| line.max(t.change_reach_over(long_edge)))
    }

    /// [`LayerStyle::change_reach_over`] with no slanted edge longer than the treatment's own
    /// bound (`CoastTreatment::change_reach`).
    pub fn change_reach(&self) -> i64 {
        self.change_reach_over(0)
    }
}

/// The consequences of `look` at the level of detail `lod`: its land style's water line in the
/// water's ink ([`water_style`]) and, when the land style has a coast table, its treatment seeded
/// by `seed` (the map's, as `derive` seeds it: `derive::coast_treatment`), its lines in the
/// water's ink and its shallows in the table's colour, as `derive` paints them.
pub fn layer_style(look: &Look, seed: Seed, lod: Lod) -> Result<LayerStyle, String> {
    let style = LayerStyle::line(water_style(look)?);
    let Some(table) = style_of(look, "world.land")?.coast else { return Ok(style) };
    let treatment = coast_treatment(&table, seed).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
    let ink = Colour(style.ink);
    let paints = CoastPaints { ink, shallows: table.shallows.map_or(ink, |s| s.colour) };
    Ok(LayerStyle { coast: Some((treatment, lod, paints)), ..style })
}

/// `set` drawn in `style` over the map rectangle `area` at `w × h` pixels, as the canvas's tiles
/// draw a consequence set (premultiplied, no paper): its treatment's areas, when it has one
/// (`derive::coast_items`, under the line as the painted builder lays them), then its line
/// stroked `style.width` wide in `style.ink` (as [`line_pixels`]).
pub fn draw_set(set: &ConsequenceSet, style: &LayerStyle, area: GridRect, w: u32, h: u32) -> Result<Pixels, String> {
    let mut items = match (&set.coast, &style.coast) {
        (Some(coast), Some((_, _, paints))) => coast_items(&coast.treated, paints),
        _ => Vec::new(),
    };
    if !set.line.is_empty() {
        items.push(Item::Path { geom: Arc::clone(&set.line), style: PathStyle::Stroke { width: style.width }, paint: Paint::Solid(Colour(style.ink)) });
    }
    items_pixels(items, area, w, h)
}

/// Whether `set` holds a coast treatment that draws something.
fn treated(set: &ConsequenceSet) -> bool {
    set.coast.as_ref().is_some_and(|c| c.treated.areas().any(|a| !a.is_empty()))
}

/// The view's first cell and the pixel of that cell's corner.
fn grid(view: &ViewRect) -> ([i64; 2], [i64; 2]) {
    let t = i64::from(TILE);
    let anchor = [view.origin[0].div_euclid(view.qpp), view.origin[1].div_euclid(view.qpp)];
    let first = [anchor[0].div_euclid(t), anchor[1].div_euclid(t)];
    (first, [first[0] * t - anchor[0], first[1] * t - anchor[1]])
}

/// A cell's map rectangle at `view`'s zoom.
pub fn cell_area(view: &ViewRect, cell: Cell) -> GridRect {
    let s = i64::from(TILE) * view.qpp;
    GridRect::new(GridPoint::new(cell.0 * s, cell.1 * s), GridPoint::new((cell.0 + 1) * s, (cell.1 + 1) * s))
}

/// `line` drawn as the canvas draws a consequence set: each cell of `view` the line reaches, alone.
pub fn set_cells(line: &Arc<MultiPolygon>, width: Quanta, ink: [u8; 4], view: &ViewRect) -> Result<BTreeMap<Cell, Pixels>, String> {
    let Some(bounds) = line.bounds() else { return Ok(BTreeMap::new()) };
    // A stroke reaches half its width past its rings.
    cells_over(grow(bounds, (width.0 + 1) / 2), view, |area| line_pixels(line, width, ink, area, TILE, TILE))
}

/// `set` drawn in `style` as the canvas draws a consequence set: each cell of `view` its line or
/// its treatment reaches, alone ([`draw_set`]).
pub fn set_tiles(set: &ConsequenceSet, style: &LayerStyle, view: &ViewRect) -> Result<BTreeMap<Cell, Pixels>, String> {
    let Some(bounds) = set.bounds() else { return Ok(BTreeMap::new()) };
    cells_over(bounds, view, |area| draw_set(set, style, area, TILE, TILE))
}

/// Each cell of `view` within a pixel (antialiasing) of `bounds`, drawn by `draw` over its area.
fn cells_over(bounds: GridRect, view: &ViewRect, draw: impl Fn(GridRect) -> Result<Pixels, String>) -> Result<BTreeMap<Cell, Pixels>, String> {
    let mut out = BTreeMap::new();
    let reach = grow(bounds, view.qpp);
    let (first, _) = grid(view);
    let cols = i64::from(view.width.div_ceil(TILE)) + 1;
    let rows = i64::from(view.height.div_ceil(TILE)) + 1;
    for row in first[1]..first[1] + rows {
        for col in first[0]..first[0] + cols {
            let area = cell_area(view, (col, row));
            if !area.intersects(&reach) || !area.intersects(&view.area()) {
                continue;
            }
            out.insert((col, row), draw(area)?);
        }
    }
    Ok(out)
}

/// One set the layer holds: its tiles in the atlas, its pixels and the line drawn whole.
struct Held {
    surface: u32,
    cells: BTreeMap<Cell, Pixels>,
    whole: Pixels,
}

/// A land case's consequence layer (see the [module](self) docs): the sets, their tiles in `gpu`'s
/// atlas, the fade, and what the checks found.
pub struct Layer {
    view: ViewRect,
    style: LayerStyle,
    limits: Limits,
    object: ObjectId,
    /// The newest set derived, the outline it came from, and its land.
    set: Option<(ConsequenceSet, Detailed, MultiPolygon)>,
    /// The tiles of the newest set derived.
    cells: BTreeMap<Cell, Pixels>,
    /// The sets shown, oldest first; while a fade runs the last is the incoming one.
    held: Vec<Held>,
    /// A set waiting for the fade to end (`MAX_SETS`).
    staged: Option<Held>,
    fade: Fade,
    pub stats: ConsequenceStats,
}

impl Layer {
    /// The layer of `object` in `view`, its sets in `style`, showing the set of `base` (the land
    /// before the stroke) whole.
    pub fn new(wet: &mut Wet, view: ViewRect, style: LayerStyle, object: ObjectId, base: &Detailed) -> Result<Layer, String> {
        let mut layer = Layer {
            view,
            style,
            limits: Limits::default(),
            object,
            set: None,
            cells: BTreeMap::new(),
            held: Vec::new(),
            staged: None,
            fade: Fade::new(T_FORM_MS).map_err(|e| e.to_string())?,
            stats: ConsequenceStats::default(),
        };
        let set = ConsequenceSet::derive_styled(object, 0, base, &style.set_style(), &layer.limits, &SetBudget::default())
            .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
        let held = layer.draw(wet, &set)?;
        layer.held.push(held);
        layer.set = Some((set, base.clone(), base.region_in(None)));
        Ok(layer)
    }

    /// `set` drawn: its cells (kept as the newest set's), uploaded under a surface of its own, and
    /// whole.
    fn draw(&mut self, wet: &mut Wet, set: &ConsequenceSet) -> Result<Held, String> {
        let cells = set_tiles(set, &self.style, &self.view)?;
        let whole = draw_set(set, &self.style, self.view.area(), self.view.width, self.view.height)?;
        self.stats.coast_drawn += usize::from(treated(set));
        let surface = wet.surface();
        for (&(col, row), p) in &cells {
            let key = TileKey { surface, col: col as i32, row: row as i32 };
            if let Err(e) = wet.upload(key, p) {
                for &(c, r) in cells.keys() {
                    wet.remove(TileKey { surface, col: c as i32, row: r as i32 });
                }
                return Err(format!("the consequence set's tiles do not fit the atlas: {e}"));
            }
        }
        self.cells = cells.clone();
        Ok(Held { surface, cells, whole })
    }

    fn free(wet: &mut Wet, held: Held) {
        for &(c, r) in held.cells.keys() {
            wet.remove(TileKey { surface: held.surface, col: c as i32, row: r as i32 });
        }
    }

    /// A new revision of the outline at `now_ms`: `detailed`, whose stored outline's edges changed
    /// within `dirty` since the last. The next set is derived; when its line changed, its tiles are
    /// checked against the last set's (B.3a.2) and it is published, or held until the fade ends.
    pub fn revise(&mut self, wet: &mut Wet, now_ms: f64, revision: u64, detailed: &Detailed, dirty: Option<GridRect>) -> Result<(), String> {
        let Some((last, previous, land)) = self.set.take() else { return Err("the layer has no set".into()) };
        let dirty = dirty.unwrap_or_else(|| self.view.area());
        let step = Revision { revision, previous: &previous, detailed, dirty };
        let (next, change) = last
            .next_styled(&step, &[dirty], &self.style.set_style(), &self.limits, &SetBudget::default())
            .map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
        if change == SetChanges::None {
            self.set = Some((next, detailed.clone(), detailed.region_in(None)));
            return Ok(());
        }
        let before = std::mem::take(&mut self.cells);
        let held = self.draw(wet, &next)?;
        let after_land = detailed.region_in(None);
        let changed = changed_cells(&before, &self.cells);
        self.stats.changed_tiles += changed.len();
        let view = self.view;
        let long_edge = [&last, &next].iter().filter_map(|s| s.coast.as_ref()).map(|c| c.treated.long_edge).fold(0, i64::max);
        let reach = self.style.change_reach_over(long_edge) + view.qpp;
        for cell in spontaneous(&land, &after_land, &changed, |c| cell_area(&view, c), reach) {
            self.stats
                .spontaneous
                .push(format!("revision {revision} at {now_ms:.0} ms: tile {cell:?} changed with no edge of the land changed within its reach"));
        }
        self.stats.sets += 1;
        self.set = Some((next, detailed.clone(), after_land));
        if let Some(old) = self.staged.replace(held) {
            Self::free(wet, old);
        }
        self.publish(wet, now_ms)
    }

    /// Ends a finished fade (its outgoing sets freed) and publishes a staged set if it may be.
    fn publish(&mut self, wet: &mut Wet, now_ms: f64) -> Result<(), String> {
        if !self.fade.fading(now_ms) && self.held.len() > 1 {
            self.fade.finish();
            let keep = self.held.pop();
            for h in self.held.drain(..) {
                Self::free(wet, h);
            }
            self.held.extend(keep);
        }
        if self.staged.is_some() && self.fade.can_publish(now_ms) {
            self.fade.publish(now_ms, !self.held.is_empty()).map_err(|e| e.to_string())?;
            self.held.extend(self.staged.take());
            self.stats.published += 1;
        }
        Ok(())
    }

    /// One frame at `now_ms`: the consequence run composited and read back, its seam measured
    /// against the held sets drawn whole and mixed at its weights. The frame's pixels.
    pub fn frame(&mut self, wet: &mut Wet, now_ms: f64) -> Result<Vec<u8>, String> {
        self.publish(wet, now_ms)?;
        let weights: Vec<f32> = if self.fade.fading(now_ms) || self.held.len() > 1 {
            let (mut out, incoming) = self.fade.weights(now_ms);
            out.push(incoming);
            out
        } else {
            vec![1.0; self.held.len()]
        };
        if weights.len() != self.held.len() {
            return Err(format!("the fade has {} weights for {} sets", weights.len(), self.held.len()));
        }
        let (first, origin) = grid(&self.view);
        let sets: Vec<(Vec<SetTile>, f32)> = self
            .held
            .iter()
            .zip(&weights)
            .map(|(h, w)| {
                let tiles = h
                    .cells
                    .keys()
                    .map(|&(c, r)| SetTile {
                        col: (c - first[0]) as i32,
                        row: (r - first[1]) as i32,
                        key: TileKey { surface: h.surface, col: c as i32, row: r as i32 },
                    })
                    .collect();
                (tiles, *w)
            })
            .collect();
        let run = ConsequenceRun::mixed([origin[0] as i32, origin[1] as i32], sets, false).map_err(|e| e.to_string())?;
        let frame = Frame::new(self.view.width, self.view.height, Some([0; 4]), None, vec![run.into()]).map_err(|e| e.to_string())?;
        let drawn = wet.composite(&frame)?;
        let held = &self.held;
        let mixed = |i: usize| -> [u8; 4] {
            let mut p = [0.0f32; 4];
            for (h, w) in held.iter().zip(&weights) {
                if let Some(q) = h.whole.rgba().get(i * 4..i * 4 + 4) {
                    for (a, b) in p.iter_mut().zip(q) {
                        *a += w * f32::from(*b);
                    }
                }
            }
            p.map(|v| v.round().clamp(0.0, 255.0) as u8)
        };
        let anchor = [self.view.origin[0].div_euclid(self.view.qpp), self.view.origin[1].div_euclid(self.view.qpp)];
        let d = seam_with(&drawn, self.view.width, self.view.height, anchor, SEAM_TOLERANCE, mixed);
        if d.worst > self.stats.seam.worst {
            self.stats.seam_frame = Some(self.stats.frames);
        }
        self.stats.seam.add(d);
        self.stats.frames += 1;
        Ok(drawn)
    }

    /// Frames from `now_ms` on, one per [`SETTLE_FRAME_MS`], until the last set is shown whole:
    /// the last frame.
    pub fn settle(&mut self, wet: &mut Wet, mut now_ms: f64) -> Result<Vec<u8>, String> {
        let mut drawn = self.frame(wet, now_ms)?;
        // A fade ends within T_form; a staged set waits one more.
        for _ in 0..(3.0 * T_FORM_MS / SETTLE_FRAME_MS).ceil() as usize + 2 {
            if !self.fade.fading(now_ms) && self.staged.is_none() && self.held.len() <= 1 {
                break;
            }
            now_ms += SETTLE_FRAME_MS;
            drawn = self.frame(wet, now_ms)?;
        }
        if self.fade.fading(now_ms) || self.staged.is_some() || self.held.len() > 1 {
            return Err("the last consequence set did not settle".into());
        }
        Ok(drawn)
    }

    /// The object the sets are of.
    pub fn object(&self) -> ObjectId {
        self.object
    }

    /// Frees every set's tiles.
    pub fn release(mut self, wet: &mut Wet) {
        for h in self.held.drain(..).chain(self.staged.take()) {
            Self::free(wet, h);
        }
    }
}
