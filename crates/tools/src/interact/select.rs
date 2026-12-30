//! Selecting on the map (R5 V2b1): the hit index, point hits with a tolerance, and keyboard
//! anchors. One code path for the canvas, agents (`object.at`) and tests.
//!
//! **Hits are what is drawn** (C3). A [`HitIndex`] holds the display list `derive` builds for an
//! area, with **fixed drawing inputs** ([`Inputs`]): the session's look (the host look of
//! the map's kind, said so, when the session has none), loaded packs, the session's fonts,
//! painted regions flat (their stored outline, no brushes) and full detail. Each object's group in the list is what it hits with, its
//! consequences (a coast's water line) left out: a filled path by its area (non-zero, the boundary
//! included), a stroked path by its line's half width, a placed symbol by its drawn box (the
//! symbol's box through the instance's transform), glyphs by their ink and by the strip from each letter to the next, so a name is
//! one thing; a path or glyphs in fully transparent paint draw nothing, so hit nothing. A clip is tested at the point itself: past a
//! clip's edge (the paper's trim, a realm's land) nothing it clips is hit, however close. Only
//! visible layers are drawn, so only they are hit; painted marks are not drawn without brushes, so
//! they are skipped and counted ([`Picked::skipped_marks`]), never a failure.
//!
//! **Tolerance.** A pick takes a tolerance of 0 to [`MAX_TOLERANCE_MU`] map units (4 points at the
//! farthest zoom): an object is hit when what it draws comes within it of the point, the point
//! still inside every clip. The canvas passes its 4 points converted at the view's scale; agents
//! pass map units; 0 is the plain containment test.
//!
//! **The index** ([`HitIndex::build`]) is built for an area: the display list over that area grown
//! by [`MAX_TOLERANCE_MU`] (so a pick near the area's edge sees what lies just past it, ruling 9),
//! a grid of cells over it listing the items whose bounds meet each cell, and for each region of
//! many edges (a coast, a realm's land, the paper's trim) its edges in horizontal strips, so a
//! point test reads the edges near the point's row only. It serves one key: the session's
//! `ViewId` (which every edit, undo, redo, lock or visibility change replaces), the area, and a
//! digest of the look and the loaded packs ([`Inputs::digest`], [`HitIndex::serves`]); the
//! tolerance and the layer filter are the query's. Everything it holds is counted by
//! [`HitIndex::bytes`], for the session's caches.
//!
//! **Order** ([`HitIndex::pick`]): every object hit, topmost first by the layers (core layer,
//! user layer, stacking in its layer), locked ones included and flagged: `object.at`'s contract. A
//! placed symbol of which nothing is drawn at the point, only the box round it, comes after all that
//! is drawn there, but before the ground: among crowded symbols the one pointed at is taken. Each hit says whether it
//! hides what is under it there ([`Hit::hides`]): by that a canvas that prefers one layer's objects does not take one
//! of which nothing is seen ([`Picked::first_unlocked_in`]).
//!
//! **Anchors** ([`anchor`]) come from payloads, never from the index or a drawing, so every kind
//! has one, drawn or not (C7): a painted region its outline's bounds' centre, marks their first
//! knot, a symbol or compass its transform's anchor, a line its middle step, a label its point or
//! first curve point, a realm or fill its shape's bounds' centre, a junction or scale bar its
//! point, a frame its inset corner. Extents that walk a payload are cached per (object,
//! generation) in [`Extents`].
//!
//! **Containment** ([`HitIndex::within`], R5 V2b2, C4): a [`Shape`] selects the objects whose
//! whole drawing lies inside it, the boundary included. The index finds the candidates: an object
//! wholly inside lies inside the shape's bounds, so it is drawn there, and every item it draws
//! (within its own clips) has its bounds there. Each candidate is then checked against **its
//! complete geometry**: its items as the list draws them (a filled path's area, a stroked path's
//! band, a symbol's box, glyph ink), each within the clips of its own group; the clips around it
//! (the paper's trim) do not shrink it. A list of an area may hold only part of a line or a realm
//! (`derive` gathers land near the area only, and a realm's area is its intent on that land), so
//! those are checked against **one more list**, built over their whole reach: each one's stored
//! extent (from [`Extents`]) grown by what it draws past it, a river by its preset's meander
//! amplitude, its mouth width and its bank (ruling 8), a route by its widest band, a realm by its
//! border. That build runs on what is left of the query's meter, which holds [`allowance`] apart
//! from any index build's, whoever asks: refused, those candidates are left out and named
//! ([`Within::unchecked`]); cancelled, the whole query stops.
//!
//! **The check** is exact on the grid. An item lies inside when no edge of it crosses or touches the
//! shape's edges, one point of each of its rings lies inside, and no ring of the shape lies inside
//! it; where edges touch, one boolean decides. A stroke's band lies inside when no edge of the shape
//! comes nearer its line than half its width and its line lies inside. A clipped item lies inside
//! when its mark does, when one of its clips does, or when its mark shares no area with what of a
//! clip lies outside the shape (that clip less the shape, one boolean per clip and query). A check
//! the boolean budget refuses leaves its candidate out, named. Locked objects inside are left out
//! and named too ([`Within::locked`], Q5).
//!
//! **The selection** ([`Selection`], C2, C6) is editor state, not in history or the file: a click
//! replaces it with the topmost unlocked hit (Shift toggles that one), a shape replaces it with
//! what it holds (Shift adds), Escape clears it, and pruning keeps what is still there.
//!
//! **Status** (moved from the card). R5 V2b2: `object.within`, shapes, the selection and the overlay types;
//! a shape holding a line or realm builds it whole (measured in its PR).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError, RwLock};

use fantasymapcraft_base::{Explain, Limits, Message, Mu, ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_brush_model::EntryContent;
use fantasymapcraft_derive::build::{BORDER_MU, river_bank_mu};
use fantasymapcraft_derive::{
    Budget, DeriveError, DisplayList, Fonts, InOrder, Item, LeaveOut, Lod, NoProgress, Paint, Partition, PathStyle, RolePaints, SymbolDef, View, ViewId, Work,
    Xform, build_display_list_leaving_out,
};
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::{CoreKind, CoreLayer, Decoration, Generation, Label, LayerId, LayerNode, LineShape, Map, Object, PaintedKind, Payload};
use fantasymapcraft_engine::{Session, ToolError, Tx};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Ring, boolean};
use fantasymapcraft_pack::{Geometry, Look, Pack, SymbolPart};
use serde_json::{Value, json};

use super::shape::Shape;
use super::{mark, overlay};
use crate::scatter::sources::hull;

/// The widest tolerance a pick takes, in map units: 4 points at the farthest zoom (C3).
pub const MAX_TOLERANCE_MU: f64 = 1024.0;
/// The allowance of one index build and, separately, of one containment query ([`HitIndex::within`],
/// its whole builds included): each runs on a meter of its own holding this, whoever asks, so the
/// canvas and `object.within` answer alike (ruling 3 of V2b2's review).
pub fn allowance() -> Budget {
    #[cfg(test)]
    if let Some(steps) = tests::ALLOWANCE.get() {
        return Budget::new(steps).unwrap_or_default();
    }
    Budget::default()
}

/// [`MAX_TOLERANCE_MU`] in quanta: how far past its area an index is built (ruling 9).
const MAX_TOLERANCE: i64 = 1024 * QUANTA_PER_MU;
/// Cells along the longer side of an index's grid.
const CELLS: i64 = 64;
/// Regions with at least this many edges get strips.
const STRIP_FROM: usize = 256;
/// Edges per strip, about.
const STRIP_EDGES: usize = 32;
/// The most strips a region gets.
const MAX_STRIPS: usize = 4096;
/// A region whose edges would be listed more than this many times over in its strips (long edges
/// crossing many strips) keeps none: its edges are walked whole.
const MAX_STRIP_REPEAT: u64 = 16;
/// Edges per strip, about, of a query's shape: finer, as every candidate's edges are tested
/// against it.
const FINE_EDGES: usize = 4;

/// The drawing inputs every hit query fixes (C3), named in its outcome ([`Inputs::to_json`]).
pub struct Inputs<'a> {
    pub map: &'a Map,
    pub view: ViewId,
    look: Cow<'a, Look>,
    stand_in: bool,
    pub packs: &'a [Arc<Pack>],
    pub fonts: &'a Fonts,
}

impl<'a> Inputs<'a> {
    /// The inputs for `map` at `view` in `look` with `packs`; with no look, or one for another kind
    /// of map, the host look of the map's kind stands in (said by [`Inputs::to_json`]).
    pub fn new(map: &'a Map, view: ViewId, look: Option<&'a Look>, packs: &'a [Arc<Pack>]) -> Result<Inputs<'a>, ToolError> {
        let mode = crate::symbol::mode_of(map.kind());
        let (look, stand_in) = match look.filter(|l| l.mode == mode) {
            Some(l) => (Cow::Borrowed(l), false),
            None => (Cow::Owned(crate::packs::host_look(map.kind())?), true),
        };
        Ok(Inputs { map, view, look, stand_in, packs, fonts: Fonts::none() })
    }

    /// The session's newest view (pending edits included), look and packs.
    pub fn of_session(session: &'a Session) -> Result<Inputs<'a>, ToolError> {
        let (map, view) = session.view();
        Inputs::new(map.ok_or(ToolError::NoMap)?, view, session.look(), session.packs()).map(|mut inputs| {
            inputs.fonts = session.fonts().unwrap_or_else(|_| Fonts::none());
            inputs
        })
    }

    /// What a command reads: its map, view, look and packs.
    pub fn of_tx(tx: &'a Tx<'_>) -> Result<Inputs<'a>, ToolError> {
        Inputs::new(tx.map()?, tx.view(), tx.look().ok(), tx.packs()).map(|mut inputs| {
            inputs.fonts = tx.fonts().unwrap_or_else(|_| Fonts::none());
            inputs
        })
    }

    pub fn look(&self) -> &Look {
        &self.look
    }

    /// The digest of the fonts, look and loaded packs, in order: what an index keys on besides the
    /// view and the area, fixed in size so its memory is all counted. `None` when the look cannot be
    /// encoded (never for a checked look), and then no index serves these inputs.
    pub fn digest(&self) -> Option<[u8; 32]> {
        let look = serde_json::to_vec(self.look.as_ref()).ok()?;
        let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"fantasymapcraft tools hit index inputs v1");
        h.update(&u64::try_from(look.len()).ok()?.to_le_bytes());
        h.update(&look);
        h.update(&self.fonts.digest());
        h.update(&u64::try_from(self.packs.len()).ok()?.to_le_bytes());
        for pack in self.packs {
            h.update(&pack.as_loaded());
        }
        Some(h.finalize())
    }

    /// The inputs as a query's outcome names them.
    pub fn to_json(&self) -> Value {
        let packs: Vec<String> = self.packs.iter().map(|p| format!("{} {}", p.key().id.as_str(), p.key().version)).collect();
        json!({
            "look": self.look.id.as_str(),
            "look_stand_in": self.stand_in,
            "packs": packs,
            "fonts": if self.fonts.is_empty() { "none: labels are not drawn, so not hit" } else { "session faces" },
            "painted": "flat: stored outlines, no brushes; marks not drawn",
            "lod": "full",
        })
    }
}

/// `r` grown by `by` quanta on every side.
fn grown(r: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

/// One edge's contribution to the winding number of `p` (non-zero rule over directed edges;
/// canonical rings orient holes oppositely), or `None` when `p` lies on it.
pub(crate) fn winding_step(a: GridPoint, b: GridPoint, p: GridPoint) -> Option<i64> {
    let cross =
        (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y)) - (i128::from(b.y) - i128::from(a.y)) * (i128::from(p.x) - i128::from(a.x));
    if cross == 0 && GridRect::new(a, b).contains(p) {
        return None;
    }
    Some(if a.y <= p.y && b.y > p.y && cross > 0 {
        1
    } else if a.y > p.y && b.y <= p.y && cross < 0 {
        -1
    } else {
        0
    })
}

/// The squared distance from `p` to the segment `a`–`b` (all in the same units).
fn dist2(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    let (ax, ay) = (a[0] - p[0], a[1] - p[1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (-(ax * dx + ay * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (ax + t * dx, ay + t * dy);
    cx * cx + cy * cy
}

/// Whether the segment `a`–`b` comes within `r` of `p` (all in the same units).
fn near_f(a: [f64; 2], b: [f64; 2], p: [f64; 2], r: f64) -> bool {
    dist2(a, b, p) <= r * r
}

/// Whether the edge `a`–`b` comes within `r` quanta of `p`.
fn near(a: GridPoint, b: GridPoint, p: GridPoint, r: i64) -> bool {
    let (lo_x, hi_x) = (a.x.min(b.x).saturating_sub(r), a.x.max(b.x).saturating_add(r));
    let (lo_y, hi_y) = (a.y.min(b.y).saturating_sub(r), a.y.max(b.y).saturating_add(r));
    if !(lo_x..=hi_x).contains(&p.x) || !(lo_y..=hi_y).contains(&p.y) {
        return false;
    }
    // Relative to `p`, so the differences are exact in `f64`.
    let rel = |q: GridPoint| [q.x.saturating_sub(p.x) as f64, q.y.saturating_sub(p.y) as f64];
    near_f(rel(a), rel(b), [0.0, 0.0], r as f64)
}

/// What `n` things of type `T` take, `times` over: a growing list's slack and what it was copied from, a tree's half full nodes.
fn room_for<T>(n: usize, times: u64) -> Option<u64> {
    u64::try_from(n).ok()?.checked_mul(times.checked_mul(u64::try_from(size_of::<T>()).ok()?)?)
}

/// A region's edges in horizontal strips over `y0..=y1`, by reference: each strip lists every edge
/// whose span of `y` meets it.
struct Strips {
    y0: i64,
    y1: i64,
    side: i64,
    starts: Vec<u32>,
    edges: Vec<(u32, u32)>,
}

impl Strips {
    fn strip(&self, y: i64) -> usize {
        usize::try_from((y - self.y0) / self.side).unwrap_or(0)
    }
}

/// A region the index tests against: a filled or stroked path, glyph ink, a clip, or a query's
/// shape.
struct Region {
    geom: Arc<MultiPolygon>,
    bounds: Option<GridRect>,
    /// Each ring by (polygon, 0 for its outer ring or 1 + its hole's index); with strips only.
    rings: Vec<(u32, u32)>,
    strips: Option<Strips>,
}

impl Region {
    /// `geom` as an index over `y0..=y1` holds it: strips when it has many edges.
    fn new(geom: Arc<MultiPolygon>, y0: i64, y1: i64, work: &mut Work<'_>) -> Result<Region, DeriveError> {
        Region::striped(geom, (y0, y1), STRIP_FROM, STRIP_EDGES, work)
    }

    /// `geom` with strips of about `per` edges over its own bounds, however few its edges: a
    /// query's shape, or what of a clip lies outside it, which every candidate is tested against.
    fn own(geom: Arc<MultiPolygon>, per: usize, work: &mut Work<'_>) -> Result<Region, DeriveError> {
        let span = geom.bounds().map_or((0, 0), |b| (b.min().y, b.max().y));
        Region::striped(geom, span, 1, per, work)
    }

    fn striped(geom: Arc<MultiPolygon>, (y0, y1): (i64, i64), from: usize, per: usize, work: &mut Work<'_>) -> Result<Region, DeriveError> {
        let bounds = geom.rings().map(Ring::bounds).reduce(GridRect::union);
        let edges: usize = geom.rings().map(|r| r.points().len()).sum();
        work.spend(u64::try_from(edges).unwrap_or(u64::MAX))?;
        let mut region = Region { geom, bounds, rings: Vec::new(), strips: None };
        if edges >= from {
            region.strips = region.strips(edges, y0, y1, per, work)?;
        }
        Ok(region)
    }

    /// About how many edges a query of one row reads: a strip's, or all of them.
    fn per_query(&self) -> u64 {
        let edges = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        match &self.strips {
            Some(s) => edges(s.edges.len() / s.starts.len().max(1)).saturating_add(1),
            None => edges(self.geom.rings().map(|r| r.points().len()).sum()),
        }
    }

    fn ring(&self, (p, w): (u32, u32)) -> Option<&Ring> {
        let polygon = self.geom.polygons().get(usize::try_from(p).ok()?)?;
        match w {
            0 => Some(polygon.outer()),
            w => polygon.holes().get(usize::try_from(w - 1).ok()?),
        }
    }

    fn edge(&self, (ring, i): (u32, u32)) -> Option<(GridPoint, GridPoint)> {
        let points = self.ring(*self.rings.get(usize::try_from(ring).ok()?)?)?.points();
        let i = usize::try_from(i).ok()?;
        Some((*points.get(i)?, *points.get((i + 1) % points.len())?))
    }

    /// The strips of this region's `edges` edges over `y0..=y1`, about `per` edges each; `None`
    /// when they would repeat its edges too often or pass the index's counts.
    fn strips(&mut self, edges: usize, y0: i64, y1: i64, per: usize, work: &mut Work<'_>) -> Result<Option<Strips>, DeriveError> {
        let count = (edges / per.max(1)).clamp(1, MAX_STRIPS);
        let side = ((y1 - y0) / i64::try_from(count).unwrap_or(1)).saturating_add(1).max(1);
        let strips = Strips { y0, y1, side, starts: Vec::new(), edges: Vec::new() };
        work.hold(room_for::<(u32, u32)>(self.geom.rings().count(), 2))?;
        let slots: Vec<(u32, u32)> = self
            .geom
            .polygons()
            .iter()
            .enumerate()
            .flat_map(|(p, poly)| (0..=poly.holes().len()).map(move |w| (p, w)))
            .filter_map(|(p, w)| Some((u32::try_from(p).ok()?, u32::try_from(w).ok()?)))
            .collect();
        // The strips each edge meets, `None` when it misses them all.
        let span = |a: GridPoint, b: GridPoint| {
            let (lo, hi) = (a.y.min(b.y).max(y0), a.y.max(b.y).min(y1));
            (lo <= hi).then(|| (strips.strip(lo), strips.strip(hi)))
        };
        let n = strips.strip(y1) + 1;
        let mut starts = vec![0u64; n + 1];
        for &slot in &slots {
            let Some(ring) = self.ring(slot) else { continue };
            for (a, b) in ring.edges() {
                if let Some((s0, s1)) = span(a, b) {
                    for s in s0..=s1 {
                        if let Some(c) = starts.get_mut(s + 1) {
                            *c += 1;
                        }
                    }
                }
            }
        }
        for s in 1..starts.len() {
            starts[s] += starts[s - 1];
        }
        let total = starts.last().copied().unwrap_or(0);
        if total > MAX_STRIP_REPEAT.saturating_mul(u64::try_from(edges).unwrap_or(u64::MAX))
            || u32::try_from(total).is_err()
            || u32::try_from(slots.len()).is_err()
        {
            return Ok(None);
        }
        work.spend(total)?;
        work.hold(room_for::<(u32, u32)>(usize::try_from(total).unwrap_or(usize::MAX), 1))?;
        work.hold(room_for::<u64>(n, 3))?;
        let mut at: Vec<u64> = starts.clone();
        let mut listed = vec![(0u32, 0u32); usize::try_from(total).unwrap_or(0)];
        for (r, &slot) in slots.iter().enumerate() {
            let Some(ring) = self.ring(slot) else { continue };
            for (i, (a, b)) in ring.edges().enumerate() {
                let Some((s0, s1)) = span(a, b) else { continue };
                for s in s0..=s1 {
                    let Some(next) = at.get_mut(s) else { continue };
                    if let Some(e) = usize::try_from(*next).ok().and_then(|k| listed.get_mut(k)) {
                        *e = (u32::try_from(r).unwrap_or(u32::MAX), u32::try_from(i).unwrap_or(u32::MAX));
                    }
                    *next += 1;
                }
            }
        }
        self.rings = slots;
        let starts = starts.into_iter().map(|s| u32::try_from(s).unwrap_or(u32::MAX)).collect();
        Ok(Some(Strips { starts, edges: listed, ..strips }))
    }

    /// Calls `f` on every edge whose span of `y` may meet `lo..=hi` (each edge once or more), until
    /// it returns true; whether one did.
    fn edges_near(&self, lo: i64, hi: i64, mut f: impl FnMut(GridPoint, GridPoint) -> bool) -> bool {
        // Strips spanning every edge answer any rows: those past them meet no edge.
        let whole = |s: &Strips| self.bounds.is_some_and(|b| b.min().y >= s.y0 && b.max().y <= s.y1);
        let (lo, hi) = match &self.strips {
            Some(s) if whole(s) && (hi < s.y0 || lo > s.y1) => return false,
            Some(s) if whole(s) => (lo.max(s.y0), hi.min(s.y1)),
            _ => (lo, hi),
        };
        match &self.strips {
            Some(s) if lo >= s.y0 && hi <= s.y1 => {
                for strip in s.strip(lo)..=s.strip(hi) {
                    let (Some(&from), Some(&to)) = (s.starts.get(strip), s.starts.get(strip + 1)) else { continue };
                    let range = usize::try_from(from).unwrap_or(0)..usize::try_from(to).unwrap_or(0);
                    for &e in s.edges.get(range).unwrap_or_default() {
                        if let Some((a, b)) = self.edge(e)
                            && f(a, b)
                        {
                            return true;
                        }
                    }
                }
                false
            }
            _ => self.geom.rings().flat_map(Ring::edges).any(|(a, b)| f(a, b)),
        }
    }

    /// The winding number of the region's edges round `p`; `None` when `p` lies on one.
    fn winding(&self, p: GridPoint) -> Option<i64> {
        if !self.bounds.is_some_and(|b| b.contains(p)) {
            return Some(0);
        }
        let mut winding = 0i64;
        let on = self.edges_near(p.y, p.y, |a, b| match winding_step(a, b, p) {
            None => true,
            Some(w) => {
                winding += w;
                false
            }
        });
        if on { None } else { Some(winding) }
    }

    /// Whether `p` lies in the region (non-zero rule), its boundary included.
    fn contains(&self, p: GridPoint) -> bool {
        self.winding(p) != Some(0)
    }

    /// Whether an edge comes within `r` quanta of `p` (never for `r` 0: [`Region::contains`] takes
    /// the boundary).
    fn near(&self, p: GridPoint, r: i64) -> bool {
        r > 0 && self.edges_near(p.y.saturating_sub(r), p.y.saturating_add(r), |a, b| near(a, b, p, r))
    }
}

/// What a containment check reads of a mark or a region: its edges, a point of each ring, and the
/// winding round a point.
trait Rings {
    /// Calls `f` on every edge until it returns true; whether one did.
    fn any_edge(&self, f: impl FnMut(GridPoint, GridPoint) -> bool) -> bool;
    /// Calls `f` on one point of each ring until it returns true; whether one did.
    fn any_first(&self, f: impl FnMut(GridPoint) -> bool) -> bool;
    /// The winding number round `p`; `None` on an edge.
    fn winding(&self, p: GridPoint) -> Option<i64>;
    fn edge_count(&self) -> u64;
    /// It as polygons, for a boolean.
    fn polygons(&self, limits: &Limits) -> Result<Cow<'_, MultiPolygon>, GeomError>;
}

impl Rings for Region {
    fn any_edge(&self, mut f: impl FnMut(GridPoint, GridPoint) -> bool) -> bool {
        self.geom.rings().flat_map(Ring::edges).any(|(a, b)| f(a, b))
    }

    fn any_first(&self, mut f: impl FnMut(GridPoint) -> bool) -> bool {
        self.geom.rings().filter_map(|r| r.points().first()).any(|&p| f(p))
    }

    fn winding(&self, p: GridPoint) -> Option<i64> {
        Region::winding(self, p)
    }

    fn edge_count(&self) -> u64 {
        u64::try_from(self.geom.rings().map(|r| r.points().len()).sum::<usize>()).unwrap_or(u64::MAX)
    }

    fn polygons(&self, _: &Limits) -> Result<Cow<'_, MultiPolygon>, GeomError> {
        Ok(Cow::Borrowed(&self.geom))
    }
}

/// A symbol's drawn box, its corners rounded to the grid.
struct Quad([GridPoint; 4]);

impl Quad {
    fn of(q: &[[f64; 2]; 4]) -> Quad {
        Quad(q.map(|[x, y]| GridPoint::new(x.round() as i64, y.round() as i64)))
    }
}

impl Rings for Quad {
    fn any_edge(&self, mut f: impl FnMut(GridPoint, GridPoint) -> bool) -> bool {
        (0..4).any(|i| f(self.0[i], self.0[(i + 1) % 4]))
    }

    fn any_first(&self, mut f: impl FnMut(GridPoint) -> bool) -> bool {
        f(self.0[0])
    }

    fn winding(&self, p: GridPoint) -> Option<i64> {
        (0..4).try_fold(0, |w, i| Some(w + winding_step(self.0[i], self.0[(i + 1) % 4], p)?))
    }

    fn edge_count(&self) -> u64 {
        4
    }

    fn polygons(&self, limits: &Limits) -> Result<Cow<'_, MultiPolygon>, GeomError> {
        MultiPolygon::from_loops(&[self.0], limits, &BooleanBudget::default()).map(Cow::Owned)
    }
}

/// How two sets of edges meet: not at all, touching only, or crossing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    Clear,
    Touch,
    Cross,
}

/// The side of `a`–`b` that `c` lies on: −1, 0 (on its line) or 1, exactly.
fn orient(a: GridPoint, b: GridPoint, c: GridPoint) -> i8 {
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    let cross = d(b.x, a.x) * d(c.y, a.y) - d(b.y, a.y) * d(c.x, a.x);
    cross.signum() as i8
}

/// How the segments `a`–`b` and `c`–`d` meet.
fn classify(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> Contact {
    let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return Contact::Cross;
    }
    let on = |s: GridPoint, t: GridPoint, p: GridPoint| GridRect::new(s, t).contains(p);
    if (o1 == 0 && on(a, b, c)) || (o2 == 0 && on(a, b, d)) || (o3 == 0 && on(c, d, a)) || (o4 == 0 && on(c, d, b)) { Contact::Touch } else { Contact::Clear }
}

/// How the edges of `g` meet those of `s`.
fn contact(g: &impl Rings, s: &Region) -> Contact {
    let mut touch = false;
    let crossed = g.any_edge(|a, b| {
        let r = GridRect::new(a, b);
        s.edges_near(r.min().y, r.max().y, |c, d| {
            r.intersects(&GridRect::new(c, d))
                && match classify(a, b, c, d) {
                    Contact::Cross => true,
                    Contact::Touch => {
                        touch = true;
                        false
                    }
                    Contact::Clear => false,
                }
        })
    });
    if crossed {
        Contact::Cross
    } else if touch {
        Contact::Touch
    } else {
        Contact::Clear
    }
}

/// Whether an edge of `s` comes nearer an edge of `g` than `h` quanta (at least 1).
fn closer(g: &impl Rings, s: &Region, h: i64) -> bool {
    g.any_edge(|a, b| {
        let r = grown(GridRect::new(a, b), h);
        s.edges_near(r.min().y, r.max().y, |c, d| {
            if !r.intersects(&GridRect::new(c, d)) {
                return false;
            }
            if classify(a, b, c, d) != Contact::Clear {
                return true;
            }
            let rel = |q: GridPoint| [q.x.saturating_sub(a.x) as f64, q.y.saturating_sub(a.y) as f64];
            let (pa, pb, pc, pd) = (rel(a), rel(b), rel(c), rel(d));
            let h2 = (h as f64) * (h as f64);
            [dist2(pa, pb, pc), dist2(pa, pb, pd), dist2(pc, pd, pa), dist2(pc, pd, pb)].into_iter().any(|d| d < h2)
        })
    })
}

/// Why a check stopped: the query was cancelled, or this candidate could not be checked.
enum Stop {
    Cancelled,
    Unchecked(Message),
}

impl From<DeriveError> for Stop {
    fn from(e: DeriveError) -> Stop {
        match e {
            DeriveError::Cancelled => Stop::Cancelled,
            e => Stop::Unchecked(e.message()),
        }
    }
}

impl From<GeomError> for Stop {
    fn from(e: GeomError) -> Stop {
        Stop::Unchecked(e.message())
    }
}

/// Charges testing every edge of `g` against `s`'s edges near it.
fn charge(work: &mut Work<'_>, g: &impl Rings, s: &Region) -> Result<(), Stop> {
    Ok(work.spend(g.edge_count().saturating_mul(s.per_query()))?)
}

/// One boolean of `a` and `b`, charged by their vertices; whether its result is empty.
fn empty(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp, limits: &Limits, work: &mut Work<'_>) -> Result<bool, Stop> {
    let vertices = |m: &MultiPolygon| m.rings().map(|r| r.points().len()).sum::<usize>();
    work.spend(u64::try_from(vertices(a).saturating_add(vertices(b))).unwrap_or(u64::MAX))?;
    Ok(boolean(a, b, op, limits, &BooleanBudget::default())?.is_empty())
}

/// Whether `g` lies wholly in `s`, boundaries included (both non-zero).
fn covers(s: &Region, g: &impl Rings, limits: &Limits, work: &mut Work<'_>) -> Result<bool, Stop> {
    charge(work, g, s)?;
    match contact(g, s) {
        Contact::Cross => Ok(false),
        // No edge meets: each ring of `g` lies wholly in or out of `s`, and each ring of `s` wholly
        // in or out of `g`.
        Contact::Clear => Ok(!g.any_first(|p| !s.contains(p)) && !s.any_first(|p| g.winding(p).is_some_and(|w| w != 0))),
        Contact::Touch => empty(&*g.polygons(limits)?, &s.geom, BoolOp::Difference, limits, work),
    }
}

/// Whether `g` and `e` share no area (edges may touch).
fn apart(g: &impl Rings, e: &Region, limits: &Limits, work: &mut Work<'_>) -> Result<bool, Stop> {
    charge(work, g, e)?;
    let inside = |w: Option<i64>| w.is_some_and(|w| w != 0);
    match contact(g, e) {
        Contact::Cross => Ok(false),
        Contact::Clear => Ok(!g.any_first(|p| inside(e.winding(p))) && !e.any_first(|p| inside(g.winding(p)))),
        Contact::Touch => empty(&*g.polygons(limits)?, &e.geom, BoolOp::Intersection, limits, work),
    }
}

/// Whether the band `half` quanta either side of `g`'s edges lies wholly in `s`: no edge of `s`
/// nearer them than that, and each ring's line inside.
fn covers_band(s: &Region, g: &Region, half: i64, work: &mut Work<'_>) -> Result<bool, Stop> {
    charge(work, g, s)?;
    Ok(!closer(g, s, half.max(1)) && !g.any_first(|p| !s.contains(p)))
}

/// Whether the band `half` quanta either side of `g`'s edges shares no area with `e`.
fn apart_band(g: &Region, half: i64, e: &Region, work: &mut Work<'_>) -> Result<bool, Stop> {
    charge(work, g, e)?;
    Ok(!closer(g, e, half.max(1)) && !g.any_first(|p| e.winding(p).is_some_and(|w| w != 0)))
}

/// How an item of an object is hit.
#[derive(Clone)]
enum Mark {
    /// Its area: a filled path or glyph ink.
    Fill(u32),
    /// Its line, `half` quanta either side.
    Stroke { shape: u32, half: i64 },
    /// A symbol's drawn box: its corners on the map, in quanta.
    Quad([[f64; 2]; 4]),
}

/// One item of an object's group.
#[derive(Clone)]
struct Entry {
    object: ObjectId,
    /// What it can reach, its stroke's half width included.
    bounds: GridRect,
    /// The clips around it ([`HitIndex::chains`]).
    chain: u32,
    /// The clips of its object's own groups (a river's land, a realm's area), not those around
    /// the object (the paper's trim): what its drawing is, for containment.
    own: u32,
    mark: Mark,
    /// Drawn in a Battle map's Openings layer: an opening of its object's plan.
    opening: bool,
    /// Letters: of an object with any, they alone say whether it is seen past a clip.
    letters: bool,
    /// How a symbol's box is filled.
    art: Option<Art>,
    /// How opaque it is drawn, 0 to 1: its paint in the groups round it; of a symbol those alone, its parts having paints of their
    /// own ([`Art::cover`]).
    opacity: f64,
    /// The strip a name's letters stand in ([`strip`]).
    strip: Option<Arc<Strip>>,
}

/// A symbol as it is drawn: which, through what transform, in what paints.
#[derive(Clone)]
struct Art {
    def: SymbolDef,
    xform: Xform,
    /// `None`: every part is painted, and nothing says with what: the symbol is all ground, melting into what it stands on.
    paints: Option<Arc<RolePaints>>,
}

/// How opaque a paint is, at the least, for what is under it to be hidden: a realm's wash and a biome's tint are not.
const HIDES: f64 = 0.5;
/// The most separate parts of letters a strip is made round; a run of more is hit by its ink alone.
const MAX_STRIP_PARTS: usize = 256;
/// The widest gap a strip goes over, in sizes of the larger letter beside it: in a wider one other things stand by themselves.
const STRIP_GAP: f64 = 2.0;

/// The strip a run of letters stands in: convex shapes in quanta, one from each letter to the next. Together they are the name as
/// it is read, gaps between letters and words included, straight or along a curve.
struct Strip(Vec<Vec<GridPoint>>);

impl Strip {
    fn contains(&self, p: GridPoint) -> bool {
        self.0.iter().any(|hull| {
            let next = hull.iter().cycle().skip(1);
            hull.len() > 2 && hull.iter().zip(next).all(|(a, b)| orient(*a, *b, p) >= 0)
        })
    }

    fn bytes(&self) -> Option<u64> {
        let own = room_for::<Vec<GridPoint>>(self.0.capacity(), 1)?.checked_add(room_for::<Strip>(1, 1)?)?;
        self.0.iter().try_fold(own, |sum, h| sum.checked_add(room_for::<GridPoint>(h.capacity(), 1)?))
    }
}

/// The strip of the letters `ink`: each part of it joined to the nearest already joined, so a letter to the one beside it, and an
/// accent to its letter. `None` for a run of more parts than a name has.
fn strip(ink: &MultiPolygon, work: &mut Work<'_>) -> Result<Option<Arc<Strip>>, DeriveError> {
    let boxes: Vec<GridRect> = ink.polygons().iter().take(MAX_STRIP_PARTS + 1).map(|p| p.outer().bounds()).collect();
    if boxes.is_empty() || boxes.len() > MAX_STRIP_PARTS {
        return Ok(None);
    }
    work.spend(u64::try_from(boxes.len() * boxes.len()).unwrap_or(u64::MAX))?;
    work.hold(room_for::<[GridPoint; 12]>(boxes.len(), 2))?;
    let corners = |r: &GridRect| [r.min(), GridPoint::new(r.max().x, r.min().y), r.max(), GridPoint::new(r.min().x, r.max().y)];
    let size = |r: &GridRect| (r.max().x - r.min().x).max(r.max().y - r.min().y) as f64;
    let apart = |a: &GridRect, b: &GridRect| {
        let gap = |lo: i64, hi: i64| lo.saturating_sub(hi).max(0) as f64;
        let x = gap(a.min().x, b.max().x).max(gap(b.min().x, a.max().x));
        let y = gap(a.min().y, b.max().y).max(gap(b.min().y, a.max().y));
        (x * x + y * y).sqrt()
    };
    // The nearest joined part of each part not joined yet, and how far off it is.
    let mut left: Vec<(usize, usize, f64)> = (1..boxes.len()).map(|i| (i, 0, f64::INFINITY)).collect();
    let mut hulls: Vec<Vec<GridPoint>> = boxes.iter().map(|b| hull(corners(b).to_vec())).collect();
    let mut last = 0;
    while !left.is_empty() {
        for (i, to, far) in &mut left {
            if let (Some(a), Some(b)) = (boxes.get(*i), boxes.get(last)) {
                let d = apart(a, b);
                if d < *far {
                    (*to, *far) = (last, d);
                }
            }
        }
        let Some(at) = left.iter().enumerate().min_by(|(_, a), (_, b)| a.2.total_cmp(&b.2)).map(|(at, _)| at) else { break };
        let (i, to, far) = left.swap_remove(at);
        if let (Some(a), Some(b)) = (boxes.get(i), boxes.get(to))
            && far <= STRIP_GAP * size(a).max(size(b))
        {
            hulls.push(hull(corners(a).into_iter().chain(corners(b)).collect()));
        }
        last = i;
    }
    Ok(Some(Arc::new(Strip(hulls))))
}

/// The paints an item of a symbol says it is drawn in. One whose foot melts into the ground begins with the whole in no paint at all,
/// which says where it is; the items after it have its paints ([`gather`]).
fn said_by(def: &SymbolDef, paints: &Arc<RolePaints>) -> Option<Arc<RolePaints>> {
    let SymbolDef::Art(symbol) = def else { return Some(Arc::clone(paints)) };
    symbol.parts().iter().any(|p| paints.paint(p.role).is_some()).then(|| Arc::clone(paints))
}

impl Art {
    /// Whether what it draws comes within `t` quanta of `at`: in a filled part, or on a line. A stand-in for a missing symbol
    /// is drawn all over its box.
    fn drawn_at(&self, at: GridPoint, t: f64) -> bool {
        self.parts_at(at, t).is_none_or(|mut parts| parts.next().is_some())
    }

    /// How opaque it is within `t` quanta of `at`, 0 to 1, of all its parts there together. A pattern's marks leave gaps, so it hides
    /// nothing by itself.
    fn cover(&self, at: GridPoint, t: f64) -> f64 {
        let alpha = |part: &SymbolPart| match self.paints.as_ref().map(|p| p.paint(part.role)) {
            None => 1.0,
            Some(Some(Paint::Solid(c))) => f64::from(c.0[3]) / 255.0,
            Some(_) => 0.0,
        };
        self.parts_at(at, t).map_or(1.0, |parts| 1.0 - parts.map(|part| 1.0 - alpha(part)).product::<f64>())
    }

    /// The parts it draws within `t` quanta of `at`; `None` for a stand-in, which is one thing all over its box.
    fn parts_at(&self, at: GridPoint, t: f64) -> Option<impl Iterator<Item = &SymbolPart>> {
        let SymbolDef::Art(symbol) = &self.def else { return None };
        let [a, b, c, d, e, f] = self.xform.get();
        let det = a * d - b * c;
        // The point, and the reach, in the symbol's own box.
        let (x, y) = (at.x as f64 - e, at.y as f64 - f);
        let p = [(d * x - c * y) / det, (a * y - b * x) / det];
        let t = t / det.abs().sqrt();
        let to = |p: &GridPoint| [p.x as f64, p.y as f64];
        let there = move |part: &&SymbolPart| match &part.geometry {
            Geometry::Fill(region) => {
                let mut inside = false;
                for ring in region.rings() {
                    for (a, b) in ring.edges() {
                        let (a, b) = (to(&a), to(&b));
                        if t > 0.0 && near_f(a, b, p, t) {
                            return true;
                        }
                        // Holes lie inside their polygon, and polygons beside each other.
                        inside ^= (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    }
                }
                inside
            }
            Geometry::Line(line) => {
                let reach = t + self.paints.as_ref().map_or(0.0, |p| p.line_width().0 as f64 / 2.0);
                let back = line.closed().then(|| line.points().last().zip(line.points().first())).flatten();
                line.points().windows(2).any(|w| near_f(to(&w[0]), to(&w[1]), p, reach)) || back.is_some_and(|(a, b)| near_f(to(a), to(b), p, reach))
            }
        };
        Some(symbol.parts().iter().filter(move |part| det != 0.0 && self.paints(part)).filter(there))
    }

    /// The corners, on the map, of the box round what it draws: a prop fills a small part of the symbol's own box. Each symbol's is
    /// worked out once, into `boxes`.
    fn corners(&self, boxes: &mut BTreeMap<usize, GridRect>) -> [GridPoint; 4] {
        let r = match &self.def {
            SymbolDef::Art(symbol) => *boxes.entry(Arc::as_ptr(symbol).addr()).or_insert_with(|| crate::symbol_list::drawn_box(symbol)),
            SymbolDef::Placeholder(_) => GridRect::new(GridPoint::new(0, 0), self.def.size()),
        };
        let (lo, hi) = (r.min(), r.max());
        [lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)].map(|p| {
            let [x, y] = self.xform.apply(p.x as f64, p.y as f64);
            GridPoint::new(x.round() as i64, y.round() as i64)
        })
    }

    /// Whether `part` is drawn: painted, and not wholly transparent.
    fn paints(&self, part: &SymbolPart) -> bool {
        self.paints.as_ref().is_none_or(|p| p.paint(part.role).is_some_and(|paint| !invisible(&paint)))
    }

    /// The outline round all that it draws filled, on the map; none where it draws nothing so, or it cannot be made.
    fn outline(&self) -> Option<MultiPolygon> {
        let SymbolDef::Art(symbol) = &self.def else { return None };
        let on_map = |p: &GridPoint| {
            let [x, y] = self.xform.apply(p.x as f64, p.y as f64);
            GridPoint::new(x.round() as i64, y.round() as i64)
        };
        let fills = symbol.parts().iter().filter(|part| self.paints(part)).filter_map(|part| match &part.geometry {
            Geometry::Fill(region) => Some(region),
            Geometry::Line(_) => None,
        });
        // Each part whole: its holes show another part, or are small beside it.
        let loops: Vec<Vec<GridPoint>> = fills.flat_map(|r| r.polygons()).map(|p| p.outer().points().iter().map(on_map).collect()).collect();
        MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).ok().filter(|r| !r.is_empty())
    }
}

/// The bounds of what `e` can draw within its own clips; `None` when they leave nothing.
fn drawn_bounds(e: &Entry, regions: &[Region], chains: &[Vec<u32>]) -> Option<GridRect> {
    let own = chains.get(usize::try_from(e.own).ok()?)?;
    own.iter().try_fold(e.bounds, |b, &c| {
        let clip = regions.get(usize::try_from(c).ok()?)?.bounds?;
        let (lo, hi) = (b.min(), b.max());
        let lo = GridPoint::new(lo.x.max(clip.min().x), lo.y.max(clip.min().y));
        let hi = GridPoint::new(hi.x.min(clip.max().x), hi.y.min(clip.max().y));
        (lo.x <= hi.x && lo.y <= hi.y).then(|| GridRect::new(lo, hi))
    })
}

/// Whether `outer` holds all of `inner`.
fn holds(outer: GridRect, inner: GridRect) -> bool {
    outer.contains(inner.min()) && outer.contains(inner.max())
}

/// The objects `wanted` keeps that may lie wholly inside `bounds` (a shape's), with their items:
/// those drawn there (an item meets them) none of whose items certainly draws past them. An item
/// with no clips of its own draws its bounds (to a quantum's rounding), so one past them rejects
/// its object. A clipped item's bounds (its mark's within its clips') only bound what it draws,
/// which may be nothing, so it never rejects: it is kept for the exact check, unless those bounds
/// are empty, when it certainly draws nothing. An object wholly inside the shape is drawn inside
/// its bounds, so the index of an area holding them finds it.
fn candidates(
    entries: &[Entry],
    regions: &[Region],
    chains: &[Vec<u32>],
    bounds: GridRect,
    wanted: impl Fn(ObjectId) -> bool,
) -> BTreeMap<ObjectId, Vec<usize>> {
    let (mut found, mut out, mut met) = (BTreeMap::<ObjectId, Vec<usize>>::new(), BTreeSet::new(), BTreeSet::new());
    let rounded = grown(bounds, 1);
    for (i, e) in entries.iter().enumerate() {
        if out.contains(&e.object) || !wanted(e.object) {
            continue;
        }
        let clipped = chains.get(usize::try_from(e.own).unwrap_or(usize::MAX)).is_some_and(|c| !c.is_empty());
        match drawn_bounds(e, regions, chains) {
            // Clipped to nothing: it draws nothing.
            None => {}
            Some(b) if !clipped && !holds(rounded, b) => {
                out.insert(e.object);
                found.remove(&e.object);
            }
            Some(b) => {
                if b.intersects(&bounds) {
                    met.insert(e.object);
                }
                found.entry(e.object).or_default().push(i);
            }
        }
    }
    found.retain(|id, _| met.contains(id));
    found
}

/// Checks items against one shape, remembering what it learns of each clip.
struct Check<'s> {
    s: &'s Region,
    limits: Limits,
    /// Whether each clip (by its region) lies in the shape.
    clip_in: BTreeMap<u32, bool>,
    /// What of each clip lies outside the shape.
    outside: BTreeMap<u32, Region>,
}

impl<'s> Check<'s> {
    fn new(s: &'s Region, limits: Limits) -> Check<'s> {
        Check { s, limits, clip_in: BTreeMap::new(), outside: BTreeMap::new() }
    }

    /// Whether everything `items` draw lies in the shape.
    fn all<'e>(&mut self, regions: &[Region], chains: &[Vec<u32>], items: impl IntoIterator<Item = &'e Entry>, work: &mut Work<'_>) -> Result<bool, Stop> {
        for e in items {
            if !self.item(regions, chains, e, work)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether what `e` draws, its mark within its own clips, lies in the shape.
    fn item(&mut self, regions: &[Region], chains: &[Vec<u32>], e: &Entry, work: &mut Work<'_>) -> Result<bool, Stop> {
        let region = |i: u32| regions.get(usize::try_from(i).unwrap_or(usize::MAX));
        // The mark alone, against `other`: inside it, or sharing no area with it.
        let mark = |other: &Region, inside: bool, limits: &Limits, work: &mut Work<'_>| -> Result<bool, Stop> {
            match (&e.mark, inside) {
                (Mark::Fill(g), true) => region(*g).map_or(Ok(false), |g| covers(other, g, limits, work)),
                (Mark::Fill(g), false) => region(*g).map_or(Ok(false), |g| apart(g, other, limits, work)),
                (Mark::Stroke { shape, half }, true) => region(*shape).map_or(Ok(false), |g| covers_band(other, g, *half, work)),
                (Mark::Stroke { shape, half }, false) => region(*shape).map_or(Ok(false), |g| apart_band(g, *half, other, work)),
                (Mark::Quad(q), true) => covers(other, &Quad::of(q), limits, work),
                (Mark::Quad(q), false) => apart(&Quad::of(q), other, limits, work),
            }
        };
        if mark(self.s, true, &self.limits, work)? {
            return Ok(true);
        }
        let own: &[u32] = chains.get(usize::try_from(e.own).unwrap_or(usize::MAX)).map_or(&[], Vec::as_slice);
        for &c in own {
            let inside = match self.clip_in.get(&c) {
                Some(&inside) => inside,
                None => {
                    let inside = region(c).map_or(Ok(false), |clip| covers(self.s, clip, &self.limits, work))?;
                    *self.clip_in.entry(c).or_insert(inside)
                }
            };
            if inside {
                return Ok(true);
            }
        }
        // What it draws outside the shape is its mark on what of a clip lies outside: none, and it
        // is inside.
        for &c in own.iter().rev() {
            if !self.outside.contains_key(&c) {
                let Some(clip) = region(c) else { continue };
                let vertices = clip.edge_count().saturating_add(self.s.edge_count());
                work.spend(vertices)?;
                let out = boolean(&clip.geom, &self.s.geom, BoolOp::Difference, &self.limits, &BooleanBudget::default())?;
                self.outside.insert(c, Region::own(Arc::new(out), STRIP_EDGES, work)?);
            }
            if let Some(out) = self.outside.get(&c)
                && mark(out, false, &self.limits, work)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn quad_contains(q: &[[f64; 2]; 4], p: [f64; 2]) -> bool {
    let (mut pos, mut neg) = (false, false);
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let c = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        pos |= c > 0.0;
        neg |= c < 0.0;
    }
    !(pos && neg)
}

/// The cells of an index: the entries whose bounds meet each, rows of `nx` cells of `side` quanta
/// from `origin`.
struct Grid {
    origin: GridPoint,
    side: i64,
    nx: i64,
    ny: i64,
    starts: Vec<u32>,
    entries: Vec<u32>,
}

impl Grid {
    fn new(over: GridRect, entries: &[Entry], work: &mut Work<'_>) -> Result<Grid, DeriveError> {
        let (lo, hi) = (over.min(), over.max());
        let side = ((hi.x - lo.x).max(hi.y - lo.y) / CELLS).saturating_add(1).max(1);
        let mut grid = Grid { origin: lo, side, nx: (hi.x - lo.x) / side + 1, ny: (hi.y - lo.y) / side + 1, starts: Vec::new(), entries: Vec::new() };
        let cells = usize::try_from(grid.nx * grid.ny).unwrap_or(0);
        let mut starts = vec![0u64; cells + 1];
        for e in entries {
            for c in grid.cells(e.bounds) {
                if let Some(n) = starts.get_mut(c + 1) {
                    *n += 1;
                }
            }
        }
        for c in 1..starts.len() {
            starts[c] += starts[c - 1];
        }
        let total = starts.last().copied().unwrap_or(0);
        if u32::try_from(total).is_err() || u32::try_from(entries.len()).is_err() {
            return Err(DeriveError::TooMany { field: "hit index cells", max: u64::from(u32::MAX) });
        }
        work.spend(total)?;
        // Its lists, and the counts they are made from.
        work.hold(room_for::<u32>(usize::try_from(total).unwrap_or(usize::MAX), 1))?;
        work.hold(room_for::<u64>(cells, 3))?;
        let mut at = starts.clone();
        let mut listed = vec![0u32; usize::try_from(total).unwrap_or(0)];
        for (i, e) in entries.iter().enumerate() {
            for c in grid.cells(e.bounds) {
                let Some(next) = at.get_mut(c) else { continue };
                if let Some(slot) = usize::try_from(*next).ok().and_then(|k| listed.get_mut(k)) {
                    *slot = u32::try_from(i).unwrap_or(u32::MAX);
                }
                *next += 1;
            }
        }
        grid.starts = starts.into_iter().map(|s| u32::try_from(s).unwrap_or(u32::MAX)).collect();
        grid.entries = listed;
        Ok(grid)
    }

    /// The cells `r` meets.
    fn cells(&self, r: GridRect) -> impl Iterator<Item = usize> + use<> {
        let cell = |v: i64, o: i64, n: i64| ((v.saturating_sub(o)) / self.side).clamp(0, n - 1);
        let (x0, x1) = (cell(r.min().x, self.origin.x, self.nx), cell(r.max().x, self.origin.x, self.nx));
        let (y0, y1) = (cell(r.min().y, self.origin.y, self.ny), cell(r.max().y, self.origin.y, self.ny));
        let nx = self.nx;
        let meets = r.max().x >= self.origin.x && r.max().y >= self.origin.y;
        (y0..=y1).filter(move |_| meets).flat_map(move |y| (x0..=x1).filter_map(move |x| usize::try_from(y * nx + x).ok()))
    }

    /// The entries listed in the cells `r` meets, each once, in order.
    fn entries_in(&self, r: GridRect) -> Vec<u32> {
        let mut found = Vec::new();
        for c in self.cells(r) {
            let (Some(&from), Some(&to)) = (self.starts.get(c), self.starts.get(c + 1)) else { continue };
            let range = usize::try_from(from).unwrap_or(0)..usize::try_from(to).unwrap_or(0);
            found.extend_from_slice(self.entries.get(range).unwrap_or_default());
        }
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// Where a drawn object sits on the map the index was built from.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    /// Its place bottom to top over the whole map (core layer, user layer, stacking).
    order: u32,
    place: [usize; 3],
    node: LayerId,
    locked: bool,
}

/// One object hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub object: ObjectId,
    /// Its user layer.
    pub layer: LayerId,
    /// It or a layer or group it is in is locked: listed, and the canvas takes the first unlocked.
    pub locked: bool,
    /// Of a Battle map's plan: the door, window or arch hit, when what is hit is drawn in the Openings layer (the
    /// opening of the plan's nearest there, by [`crate::rooms::Seen::opening_at`]), and whether that layer is locked.
    pub opening: Option<(u64, bool)>,
    /// Of a Battle map's plan: the room and the wall there.
    pub part: PlanPart,
    /// Whether something of it is drawn there: of a symbol it may be the box round it alone.
    pub drawn: bool,
    /// Whether it is drawn there so that what lies under it is not seen: a name anywhere on its strip, a title's panel, a road, a
    /// symbol's own ink; not a realm's wash.
    pub hides: bool,
    /// Its core layer's, layer node's and own index on the map the index was built from.
    place: [usize; 3],
}

/// What of a Battle map's plan is at a point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanPart {
    /// The room, by its id: the one it is in, or the one whose wall is there.
    pub room: Option<u64>,
    /// The wall, by its id, and whether it stands on its own.
    pub wall: Option<(u64, bool)>,
}

impl Hit {
    /// Its core layer, layer node and index on `map`, which must be the map the index was built
    /// from (the same view).
    pub(crate) fn place<'m>(&self, map: &'m Map) -> Option<crate::object::Place<'m>> {
        let [c, n, i] = self.place;
        let core = map.layers().get(c)?;
        Some((core, core.nodes.get(n)?, i))
    }
}

/// What a pick found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    /// Every object hit, topmost first.
    pub hits: Vec<Hit>,
    /// Groups of painted marks in the visible layers asked for: not drawn without brushes, so
    /// not tested (C3).
    pub skipped_marks: u64,
}

impl Picked {
    /// What a click selects: the topmost unlocked hit (C2).
    pub fn first_unlocked(&self) -> Option<&Hit> {
        self.hits.iter().find(|h| !h.locked)
    }

    /// The topmost unlocked hit in the user layers `layers`: the canvas prefers its active core layer's (D159), a town under a
    /// realm's wash, say. But a click takes what is seen (D343): one that another layer's drawing hides there gives way to that, and
    /// one of which the box alone is there to whatever is drawn there.
    pub fn first_unlocked_in(&self, layers: &[LayerId]) -> Option<&Hit> {
        let mut unlocked = self.hits.iter().filter(|h| !h.locked);
        let over = unlocked.clone().take_while(|h| !layers.contains(&h.layer)).find(|h| h.hides);
        let own = unlocked.find(|h| layers.contains(&h.layer))?;
        let first = self.first_unlocked()?;
        Some(over.unwrap_or(if !own.drawn && first.drawn { first } else { own }))
    }
}

/// What a shape holds ([`HitIndex::within`], C4), each list topmost first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Within {
    /// The unlocked objects drawn wholly inside it: what it selects.
    pub inside: Vec<Hit>,
    /// The locked objects drawn wholly inside it: left out, and to be named (Q5).
    pub locked: Vec<Hit>,
    /// The candidates that could not be checked against their whole drawing, with why: left out,
    /// and to be named.
    pub unchecked: Vec<(Hit, Message)>,
    /// The unlocked rooms of a Battle map's plan drawn wholly inside it, by their ids, each with its plan (which is itself among
    /// [`Self::inside`] when all of it is).
    pub rooms: Vec<(ObjectId, u64)>,
    /// As [`Picked::skipped_marks`].
    pub skipped_marks: u64,
}

/// The hit index of an area (see the [module](self) docs).
pub struct HitIndex {
    view: ViewId,
    area: GridRect,
    /// [`Inputs::digest`]: the look and packs it was drawn with.
    digest: Option<[u8; 32]>,
    /// The map it is of.
    map: Map,
    list: Arc<DisplayList>,
    shapes: Arc<Vec<Region>>,
    /// Each distinct list of clips around an entry, outermost first; the first is none.
    chains: Arc<Vec<Vec<u32>>>,
    entries: Vec<Entry>,
    grid: Grid,
    objects: BTreeMap<ObjectId, Drawn>,
    /// The objects cut away whole by what clips them, the paper's trim or a frame that ends the map: drawn nowhere, so not
    /// found, though one already selected keeps its outline.
    cut: BTreeSet<ObjectId>,
    /// The layer of each visible group of painted marks.
    marks: Vec<LayerId>,
    /// Each drawn Battle plan in map units, with its mark: what of it an opening's
    /// drawing hit is.
    plans: BTreeMap<ObjectId, PlanSeen>,
    /// The marks worked out so far that are no part of the list as it is ([`mark`]). A `RwLock`, held only to copy or put one there:
    /// `std::sync::Mutex` is banned here.
    made: RwLock<BTreeMap<ObjectId, Vec<Arc<MultiPolygon>>>>,
    /// The marks of rooms and walls by themselves worked out last ([`Self::part_marks`]), at most [`MAX_PARTS`].
    parts: RwLock<BTreeMap<PartKey, Vec<Arc<MultiPolygon>>>>,
    /// What the rest stands on, or is framed by: painted areas and the frame.
    ground: BTreeSet<ObjectId>,
}

/// Some rooms of a plan, or one wall of it.
type PartKey = (ObjectId, Vec<u64>, Option<u64>);

/// The most marks of rooms and walls by themselves that are kept.
const MAX_PARTS: usize = 1024;

/// A drawn Battle plan.
struct PlanSeen {
    seen: crate::rooms::Seen,
    shows: mark::Shows,
    /// Whether its Openings layer is locked.
    locked: bool,
    mark: Vec<Arc<MultiPolygon>>,
}

/// Whether `node` draws: its core layer, it and every group it is in visible and above 0 %.
pub(crate) fn shown(core: &CoreLayer, node: &LayerNode) -> bool {
    core.visible && node_shown(core, node)
}

/// [`shown`] but for `core` itself.
pub(crate) fn node_shown(core: &CoreLayer, node: &LayerNode) -> bool {
    let mut at = Some(node);
    for _ in 0..=core.nodes.len() {
        match at {
            Some(n) if !n.visible || n.opacity == 0 => return false,
            Some(n) => at = n.parent.and_then(|p| core.node(p)),
            None => return true,
        }
    }
    false
}

/// How opaque `node` of the core layer `core` is drawn, 0 to 1, by it and each group it is in.
fn shown_opacity(map: &Map, core: CoreKind, node: LayerId) -> f64 {
    let Some(core) = map.layer(core) else { return 1.0 };
    let up = |n: &&LayerNode| n.parent.and_then(|p| core.node(p));
    std::iter::successors(core.node(node), up).take(core.nodes.len()).map(|n| f64::from(n.opacity) / f64::from(FULL_OPACITY)).product()
}

/// What [`gather`] finds while it walks a list.
struct Gather {
    y0: i64,
    y1: i64,
    shapes: Vec<Region>,
    by_addr: BTreeMap<usize, u32>,
    chains: Vec<Vec<u32>>,
    chain_ids: BTreeMap<Vec<u32>, u32>,
    entries: Vec<Entry>,
}

impl Gather {
    fn shape(&mut self, geom: &Arc<MultiPolygon>, work: &mut Work<'_>) -> Result<u32, DeriveError> {
        let addr = Arc::as_ptr(geom).addr();
        if let Some(&s) = self.by_addr.get(&addr) {
            return Ok(s);
        }
        let s = u32::try_from(self.shapes.len()).map_err(|_| DeriveError::TooMany { field: "hit index shapes", max: u64::from(u32::MAX) })?;
        work.hold(room_for::<(Region, [u64; 4])>(1, 3))?;
        self.shapes.push(Region::new(Arc::clone(geom), self.y0, self.y1, work)?);
        self.by_addr.insert(addr, s);
        Ok(s)
    }

    fn chain(&mut self, parent: u32, clip: u32) -> u32 {
        let mut chain = self.chains.get(usize::try_from(parent).unwrap_or(0)).cloned().unwrap_or_default();
        chain.push(clip);
        if let Some(&c) = self.chain_ids.get(&chain) {
            return c;
        }
        let c = u32::try_from(self.chains.len()).unwrap_or(0);
        self.chain_ids.insert(chain.clone(), c);
        self.chains.push(chain);
        c
    }

    fn bounds(&self, shape: u32) -> Option<GridRect> {
        self.shapes.get(usize::try_from(shape).ok()?)?.bounds
    }
}

/// An index's regions, lists of clips and items.
struct Parts<'a> {
    shapes: &'a [Region],
    chains: &'a [Vec<u32>],
    entries: &'a [Entry],
}

impl Parts<'_> {
    /// The objects none of whose items reach inside every clip round them: each clip by the box round it, which for a frame's is the
    /// clip itself. One with letters is where they are: its pointer line and outline may reach inside while it is cut away.
    fn cut(&self) -> BTreeSet<ObjectId> {
        let (mut seen, mut cut) = (BTreeSet::new(), BTreeSet::new());
        let written: BTreeSet<ObjectId> = self.entries.iter().filter(|e| e.letters).map(|e| e.object).collect();
        for e in self.entries.iter().filter(|e| e.letters || !written.contains(&e.object)) {
            if !seen.contains(&e.object) && self.reaches_in(e) {
                seen.insert(e.object);
            }
        }
        cut.extend(self.entries.iter().map(|e| e.object).filter(|id| !seen.contains(id)));
        cut
    }

    fn reaches_in(&self, e: &Entry) -> bool {
        let clips = self.chains.get(usize::try_from(e.chain).unwrap_or(usize::MAX)).map_or(&[][..], Vec::as_slice);
        clips.iter().all(|&c| self.shape_at(c).and_then(|s| s.bounds).is_some_and(|clip| self.meets(e, clip)))
    }

    /// Whether any of `e` is inside `clip`.
    fn meets(&self, e: &Entry, clip: GridRect) -> bool {
        if !clip.intersects(&e.bounds) {
            return false;
        }
        holds(clip, e.bounds)
            || match &e.mark {
                Mark::Fill(s) => self.shape_at(*s).is_some_and(|r| reaches(r, clip) || r.contains(clip.min())),
                Mark::Stroke { shape, half } => self.shape_at(*shape).is_some_and(|r| reaches(r, grown(clip, *half))),
                Mark::Quad(q) => quad_meets(q, clip),
            }
    }

    fn shape_at(&self, s: u32) -> Option<&Region> {
        self.shapes.get(usize::try_from(s).ok()?)
    }
}

fn quad_meets(q: &[[f64; 2]; 4], clip: GridRect) -> bool {
    reaches(&Quad::of(q), clip) || quad_contains(q, [clip.min().x as f64, clip.min().y as f64])
}

/// Whether an edge of `rings` runs through `r`.
fn reaches(rings: &impl Rings, r: GridRect) -> bool {
    rings.any_edge(|a, b| crosses(a, b, r))
}

/// Whether the stretch from `a` to `b` runs through `r`.
pub(crate) fn crosses(a: GridPoint, b: GridPoint, r: GridRect) -> bool {
    let (lo, hi) = (r.min(), r.max());
    // What of it is left between each pair of the box's sides.
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (a, b, lo, hi) in [(a.x, b.x, lo.x, hi.x), (a.y, b.y, lo.y, hi.y)] {
        let (a, d, lo, hi) = (a as f64, b as f64 - a as f64, lo as f64, hi as f64);
        if d == 0.0 {
            if a < lo || a > hi {
                return false;
            }
            continue;
        }
        let (s, e) = ((lo - a) / d, (hi - a) / d);
        from = from.max(s.min(e));
        to = to.min(s.max(e));
    }
    from <= to
}

/// Whether any of the area `edges` go round is inside `r`: an edge runs through it, or they lie all round it.
pub(crate) fn lies_round(edges: impl Iterator<Item = (GridPoint, GridPoint)>, r: GridRect) -> bool {
    let p = r.min();
    let mut round = false;
    for (a, b) in edges {
        if crosses(a, b, r) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) {
            round ^= (p.x as f64) < a.x as f64 + (b.x - a.x) as f64 * (p.y - a.y) as f64 / (b.y - a.y) as f64;
        }
    }
    round
}

/// The objects among `ids` that a frame which ends the map cuts away whole, whether or not they are shown, for those the hit index of a
/// view does not hold: each by itself. A name is where its letters are drawn (one that is not drawn is not among them), a symbol where
/// its box is, anything else where it lies with what it draws past that. One that could not be worked out within `work` is not among them.
pub fn cut_away(inputs: &Inputs<'_>, ids: &BTreeSet<ObjectId>, extents: &mut Extents, work: &mut Work<'_>) -> BTreeSet<ObjectId> {
    let (map, look) = (inputs.map, inputs.look());
    let mut out = BTreeSet::new();
    let Some(end) = fantasymapcraft_derive::map_end(map).filter(|_| !ids.is_empty()) else { return out };
    let packs = fantasymapcraft_derive::map_text_packs(map, inputs.packs, Some(look));
    let (mut names, mut symbols) = (Vec::new(), Vec::new());
    // What the frame does not cut: the paper and what finishes the map.
    let whole = |c: &&CoreLayer| c.kind.is_paper() || matches!(c.kind, CoreKind::WorldFinish | CoreKind::CityFinish);
    let nodes = map.layers().iter().filter(|c| !whole(c)).flat_map(|c| c.nodes.iter().map(|n| (c.kind, n)));
    for (kind, node, id) in nodes.flat_map(|(kind, n)| n.objects().iter().map(move |id| (kind, n, id))) {
        let Some(object) = map.object(*id).filter(|_| ids.contains(id)) else { continue };
        if let Payload::Label(l) = object.payload() {
            if !well_inside(look, &packs, l, map.effective_scale(node.id, true), end) {
                names.push((kind, node.id, *id));
            }
            continue;
        }
        // Anything else that stores a point inside is seen there.
        if anchor(map, object, extents).is_some_and(|p| end.contains(p)) {
            continue;
        }
        if let Payload::Instance { choice, xform, .. } = object.payload() {
            symbols.push((*id, (choice, xform, map.effective_scale(node.id, false))));
        } else if extents.extent(object).is_some_and(|e| !lies_in(object.payload(), e, grown(end, past(object.payload(), look)))) {
            out.insert(*id);
        }
    }
    out.extend(letters_of(inputs, names, work).into_iter().filter(|(_, l)| l.cut).map(|(id, _)| id));
    let boxes = fantasymapcraft_derive::instance_boxes(inputs.packs, look, Some(map), symbols.iter().map(|(_, s)| *s), work).unwrap_or_default();
    let outside = |q: &Option<[(f64, f64); 4]>| q.is_some_and(|q| !quad_meets(&q.map(|(x, y)| [x, y]), end));
    out.extend(symbols.iter().zip(&boxes).filter(|(_, q)| outside(q)).map(|((id, _), _)| *id));
    out
}

/// Where a name's letters are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letters {
    /// The box round them all.
    pub bounds: GridRect,
    /// The middle of the letter nearest the middle of that box: on a bent name too it lies on the name.
    pub middle: GridPoint,
    /// Whether a frame that ends the map cuts all of them away. What finishes the map is not cut.
    pub cut: bool,
}

/// Where the letters of each of `names` are drawn, each in the core and user layer beside it, whether or not that is shown. One that
/// has none (no faces are loaded, say), or that could not be worked out within `work`, is left out.
pub fn letters_of(inputs: &Inputs<'_>, names: impl IntoIterator<Item = (CoreKind, LayerId, ObjectId)>, work: &mut Work<'_>) -> BTreeMap<ObjectId, Letters> {
    let end = fantasymapcraft_derive::map_end(inputs.map);
    let names: Vec<_> = names.into_iter().collect();
    let finish: BTreeSet<ObjectId> =
        names.iter().filter(|(core, ..)| matches!(core, CoreKind::WorldFinish | CoreKind::CityFinish)).map(|(.., id)| *id).collect();
    let mut out = BTreeMap::new();
    let view = View { id: inputs.view, map: inputs.map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
    // Those worked out before it stopped are as good.
    let _ = fantasymapcraft_derive::label_letters(view, inputs.look(), names, work, &mut |id, ink| {
        let Some(bounds) = ink.bounds() else { return };
        let mid = centre(bounds);
        let far = |p: &GridPoint| (p.x - mid.x).unsigned_abs().saturating_add((p.y - mid.y).unsigned_abs());
        let middle = ink.polygons().iter().map(|p| centre(p.outer().bounds())).min_by_key(far).unwrap_or(mid);
        let cut = end.is_some_and(|end| !finish.contains(&id) && !lies_round(ink.rings().flat_map(|r| r.edges()), end));
        out.insert(id, Letters { bounds, middle, cut });
    });
    out
}

/// Whether any of what `payload` stores, whose bounds are `extent`, is inside `r`.
fn lies_in(payload: &Payload, extent: GridRect, r: GridRect) -> bool {
    let along = |steps: &[GridPoint]| steps.windows(2).any(|w| if let [a, b] = w { crosses(*a, *b, r) } else { false });
    let of = |area: &MultiPolygon| lies_round(area.rings().flat_map(|r| r.edges()), r);
    extent.intersects(&r)
        && match payload {
            Payload::Painted { kind: PaintedKind::Region, painted } => lies_round(painted.outline.rings().flat_map(|r| r.edges()), r),
            Payload::FillArea(f) => of(&f.shape),
            Payload::Realm(x) => of(&x.intent),
            Payload::Biome(b) => of(&b.area),
            Payload::Surface(s) => of(&s.area),
            Payload::Quarter(q) => of(&q.area),
            Payload::Line(l) => along(&l.steps),
            Payload::Wall(w) => along(&w.steps) || w.closed && w.steps.last().zip(w.steps.first()).is_some_and(|(a, b)| crosses(*a, *b, r)),
            _ => true,
        }
}

/// Whether `label` surely has letters inside `end`: its points lie farther in than its letters, drawn at `scale`, may stand off them.
fn well_inside(look: &Look, packs: &[Arc<Pack>], label: &Label, scale: f64, end: GridRect) -> bool {
    let Ok(em) = crate::label::letters_size(look, packs, label, scale) else { return false };
    let off = (label.overrides.offset_mu.abs() + 2.0 * em) * QUANTA_PER_MU as f64;
    let Some(off) = fantasymapcraft_base::canon::to_grid(off) else { return false };
    let deep = |v: i64, lo: i64, hi: i64| v.saturating_sub(off) >= lo && v.saturating_add(off) <= hi;
    label.anchor.points().iter().all(|p| deep(p.x, end.min().x, end.max().x) && deep(p.y, end.min().y, end.max().y))
}

/// Whether `paint` is a solid colour with no alpha: it draws nothing. A pattern counts as drawn.
fn invisible(paint: &Paint) -> bool {
    matches!(paint, Paint::Solid(c) if c.0[3] == 0)
}

/// How opaque `colour` is in a group of `opacity`.
fn opaque(colour: fantasymapcraft_pack::Colour, opacity: f64) -> f64 {
    f64::from(colour.0[3]) / 255.0 * opacity
}

/// The corners of a `size` box through `xform`, and their bounds.
pub(crate) fn quad(xform: Xform, size: GridPoint) -> ([[f64; 2]; 4], GridRect) {
    let (w, h) = (size.x as f64, size.y as f64);
    let q = [xform.apply(0.0, 0.0), xform.apply(w, 0.0), xform.apply(w, h), xform.apply(0.0, h)];
    let lo = GridPoint::new(
        q.iter().map(|c| c[0]).fold(f64::INFINITY, f64::min).floor() as i64,
        q.iter().map(|c| c[1]).fold(f64::INFINITY, f64::min).floor() as i64,
    );
    let hi = GridPoint::new(
        q.iter().map(|c| c[0]).fold(f64::NEG_INFINITY, f64::max).ceil() as i64,
        q.iter().map(|c| c[1]).fold(f64::NEG_INFINITY, f64::max).ceil() as i64,
    );
    (q, GridRect::new(lo, hi))
}

/// The items of `list` that objects draw, each with its regions and clips, strips over
/// `y0..=y1`; only `keep`'s objects when it is given. Charged to `work`.
fn gather(list: &DisplayList, (y0, y1): (i64, i64), keep: Option<&BTreeSet<ObjectId>>, work: &mut Work<'_>) -> Result<Gather, DeriveError> {
    let mut g = Gather {
        y0,
        y1,
        shapes: Vec::new(),
        by_addr: BTreeMap::new(),
        chains: vec![Vec::new()],
        chain_ids: BTreeMap::from([(Vec::new(), 0)]),
        entries: Vec::new(),
    };
    // Each level being walked, with the object, the clips its items are in, the clips of the
    // object's own groups among them, and whether it is on the Battle Openings layer.
    // Last, how opaque the groups round them are together.
    type Level<'a> = (std::slice::Iter<'a, Item>, Option<ObjectId>, u32, u32, bool, f64);
    let mut stack: Vec<Level<'_>> = vec![(list.items().iter(), None, 0, 0, false, 1.0)];
    while let Some((items, object, chain, own, opening, opacity)) = stack.last_mut() {
        let (object, chain, own, opening, opacity) = (*object, *chain, *own, *opening, *opacity);
        let Some(item) = items.next() else {
            stack.pop();
            continue;
        };
        work.spend(1)?;
        if !matches!(item, Item::Group { .. }) {
            work.hold(room_for::<Entry>(1, 3))?;
        }
        match item {
            // A consequence (a coast's water line) is not the object: never hit (C3).
            Item::Group { consequence: true, .. } => {}
            // The ground of a symbol, whose whole came before.
            Item::Group { .. } if item.clips_as_one() => {}
            Item::Group { object: Some(inner), .. } if keep.is_some_and(|k| !k.contains(inner)) => {}
            Item::Group { object: inner, clip, items, layer, opacity: of_group, .. } => {
                // An object's own clips start at its group: those around it are not its drawing.
                let own = if object.is_none() && inner.is_some() { 0 } else { own };
                let (chain, own) = match clip.and_then(|c| list.defs().clip(c)) {
                    Some(geom) => {
                        let s = g.shape(geom, work)?;
                        // Two lists of clips at most, each kept and looked up.
                        work.hold(room_for::<[u64; 32]>(1, 2))?;
                        (g.chain(chain, s), g.chain(own, s))
                    }
                    None => (chain, own),
                };
                stack.push((items.iter(), inner.or(object), chain, own, opening || *layer == CoreKind::BattleOpenings, opacity * of_group.get()));
            }
            // Not an object's (the paper's sheet): not selectable here.
            _ if object.is_none() => {}
            // Fully transparent paint draws nothing, so it hits nothing.
            Item::Path { paint, .. } if invisible(paint) => {}
            Item::Glyphs { run } if run.colour().0[3] == 0 => {}
            Item::Path { geom, style, paint } => {
                let Some(object) = object else { continue };
                let shape = g.shape(geom, work)?;
                let Some(bounds) = g.bounds(shape) else { continue };
                let (mark, bounds) = match style {
                    PathStyle::Fill => (Mark::Fill(shape), bounds),
                    PathStyle::Stroke { width } => {
                        let half = width.0.saturating_add(1) / 2;
                        (Mark::Stroke { shape, half }, grown(bounds, half))
                    }
                    // A pixel wide on screen: picked along its line, within a quantum.
                    PathStyle::Hairline => (Mark::Stroke { shape, half: 1 }, grown(bounds, 1)),
                };
                let ground = match paint {
                    Paint::Solid(c) => Some(*c),
                    Paint::Pattern(p) => list.defs().pattern(*p).and_then(|p| p.ground()),
                };
                let opacity = ground.map_or(0.0, |c| opaque(c, opacity));
                g.entries.push(Entry { object, bounds, chain, own, mark, opening, letters: false, art: None, opacity, strip: None });
            }
            Item::Glyphs { run } => {
                let Some(object) = object else { continue };
                let shape = g.shape(run.ink(), work)?;
                let Some(bounds) = g.bounds(shape) else { continue };
                let (opacity, strip) = (opaque(run.colour(), opacity), strip(run.ink(), work)?);
                g.entries.push(Entry { object, bounds, chain, own, mark: Mark::Fill(shape), opening, letters: true, art: None, opacity, strip });
            }
            Item::Instance { symbol, xform, paints } => {
                let (Some(object), Some(def)) = (object, list.defs().symbol(*symbol)) else { continue };
                let (q, bounds) = quad(*xform, def.size());
                // Of a symbol drawn in pieces (its foot melting into the ground), the first is the whole, and those after it say in
                // what it is painted.
                if let Some(e) = g.entries.last_mut().filter(|e| e.object == object && matches!(&e.mark, Mark::Quad(last) if *last == q)) {
                    if let Some(art) = e.art.as_mut().filter(|a| a.paints.is_none()) {
                        art.paints = Some(Arc::clone(paints));
                    }
                    continue;
                }
                let art = Some(Art { def: def.clone(), xform: *xform, paints: said_by(def, paints) });
                g.entries.push(Entry { object, bounds, chain, own, mark: Mark::Quad(q), opening, letters: false, art, opacity, strip: None });
            }
        }
    }
    Ok(g)
}

/// Whether a list of an area may hold only part of what `object` draws: a line, a realm or a biome, drawn
/// against the land near the area only (`derive`'s `build/land.rs`), or a town's area, of which it
/// holds the parts near it.
fn drawn_in_part(object: &Object) -> bool {
    matches!(object.payload(), Payload::Line(_) | Payload::Realm(_) | Payload::Biome(_) | Payload::Surface(_) | Payload::Wall(_))
}

/// Where `object`'s whole drawing lies, at most: its stored extent grown by what it draws past
/// it in `look`. A river by its recipe's ([`fantasymapcraft_derive::build::river_reach`]); a route by its widest band; a realm by its border.
fn whole_reach(object: &Object, look: &Look, extents: &mut Extents) -> Option<GridRect> {
    let extent = extents.extent(object)?;
    Some(grown(extent, past(object.payload(), look)))
}

/// How far past what it stores `payload` draws in `look`, at most, in quanta.
fn past(payload: &Payload, look: &Look) -> i64 {
    let mu = |v: f64| (v * QUANTA_PER_MU as f64).ceil() as i64;
    let by = match payload {
        Payload::Line(l) => match &l.shape {
            // One without an amplitude curves through its steps as a smooth route does.
            LineShape::River { preset, .. } => {
                mu(fantasymapcraft_derive::build::river_reach(preset, river_bank_mu(look))).saturating_add(fantasymapcraft_derive::build::route_curve_reach(l))
            }
            LineShape::Route { style, .. } => {
                let curve = fantasymapcraft_derive::build::route_curve_reach(l);
                mu(style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu))).saturating_add(curve)
            }
        },
        Payload::Realm(_) => mu(BORDER_MU),
        Payload::Biome(b) => i64::from(b.softness),
        // Rock's face and shadow, in a Battle map's usual cells.
        Payload::Surface(s) if s.kind == fantasymapcraft_doc::SurfaceKind::Rock => mu(32.0),
        Payload::Surface(s) => mu(fantasymapcraft_derive::build::SURFACE_EDGE_MU).max(i64::from(s.softness)),
        // Its body: half its thickness past its steps, and as far again at a corner.
        Payload::Wall(w) => mu(w.width_mu),
        _ => 0,
    };
    by.saturating_add(1)
}

/// The most symbols [`HitIndex::followed`] draws anew.
const MAX_FOLLOWED: usize = 4096;

/// What an index is made of.
struct Pieces {
    list: Arc<DisplayList>,
    shapes: Arc<Vec<Region>>,
    chains: Arc<Vec<Vec<u32>>>,
    entries: Vec<Entry>,
}

impl HitIndex {
    /// The index of `area` drawn with `inputs`: its display list over `area` grown by
    /// [`MAX_TOLERANCE_MU`], charged to `work` with the grid and strips; refused as the build is
    /// (over its budget, cancelled).
    pub fn build(inputs: &Inputs<'_>, area: GridRect, work: &mut Work<'_>) -> Result<HitIndex, DeriveError> {
        let reach = grown(area, MAX_TOLERANCE);
        let view = View { id: inputs.view, map: inputs.map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
        // Without coast treatments and water lines (`LeaveOut::PICKING`): never hit, as consequences, and costly to
        // work out for nothing picked (the canvas draws them; R5 CO1b B2 step 5a-ii).
        let list = build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, reach, &Partition::none(), work)?.list;
        let g = gather(&list, (reach.min().y, reach.max().y), None, work)?;
        let Gather { shapes, chains, entries, .. } = g;
        Self::assembled(inputs, area, Pieces { list: Arc::new(list), shapes: Arc::new(shapes), chains: Arc::new(chains), entries }, work)
    }

    /// The index of `area` made of `pieces`: its grid, and where each object it draws sits on the map.
    fn assembled(inputs: &Inputs<'_>, area: GridRect, pieces: Pieces, work: &mut Work<'_>) -> Result<HitIndex, DeriveError> {
        let Pieces { list, shapes, chains, entries } = pieces;
        let grid = Grid::new(grown(area, MAX_TOLERANCE), &entries, work)?;
        let cut = Parts { shapes: &shapes, chains: &chains, entries: &entries }.cut();
        // Where each drawn object sits, and the visible marks, in one walk of the layers.
        let drawn: BTreeSet<ObjectId> = entries.iter().map(|e| e.object).collect();
        work.hold(room_for::<(ObjectId, ObjectId, Drawn)>(drawn.len(), 2))?;
        let (mut objects, mut marks, mut order, mut plans) = (BTreeMap::new(), Vec::new(), 0u32, BTreeMap::new());
        let mut ground = BTreeSet::new();
        let map = inputs.map;
        // Stacked as drawn: a layer's standing symbols in painter's order (`derive`'s `drawing_order`).
        let mut resolver = fantasymapcraft_derive::build::Resolver::of(Some(map), inputs.packs, inputs.look());
        // With the palette the list paints by, so a symbol it leaves unpainted orders nothing here either.
        let palette = fantasymapcraft_derive::build::map_palette(map, inputs.packs, inputs.look());
        for (c, core) in map.layers().iter().enumerate() {
            for (n, node) in core.nodes.iter().enumerate() {
                let objects_here = node.objects();
                work.spend(u64::try_from(objects_here.len()).unwrap_or(u64::MAX))?;
                let shows = shown(core, node);
                let drawing = fantasymapcraft_derive::build::Drawing {
                    map,
                    packs: inputs.packs,
                    leave: &LeaveOut::PICKING,
                    palette: palette.as_deref(),
                    scale: map.effective_scale(node.id, false),
                };
                let drawn_order = fantasymapcraft_derive::build::drawing_order(&drawing, &mut resolver, objects_here, work)?;
                // Where each object stands in its layer's list: the hit's place.
                let at: BTreeMap<ObjectId, usize> = match &drawn_order {
                    std::borrow::Cow::Borrowed(_) => BTreeMap::new(),
                    std::borrow::Cow::Owned(_) => objects_here.iter().enumerate().map(|(i, &id)| (id, i)).collect(),
                };
                for (k, &id) in drawn_order.iter().enumerate() {
                    let i = at.get(&id).copied().unwrap_or(k);
                    order = order.saturating_add(1);
                    let Some(o) = map.object(id) else { continue };
                    if drawn.contains(&id)
                        && let Payload::WallPlan(plan) = o.payload()
                    {
                        let locked = map.layer(CoreKind::BattleOpenings).is_none_or(|c| c.locked);
                        let layer = |kind| map.layer(kind).is_some_and(|c| c.visible);
                        let shows = mark::Shows {
                            floors: layer(CoreKind::BattleFloors),
                            walls: layer(CoreKind::BattleWalls),
                            openings: layer(CoreKind::BattleOpenings),
                        };
                        let mark = mark::plan(plan, shows, &map.meta().limits, work)?;
                        let seen = crate::rooms::seen_of(plan);
                        work.spend(u64::try_from(seen.walls.len() + seen.openings.len()).unwrap_or(u64::MAX))?;
                        work.hold(Some(mark.iter().map(|m| mark::bytes(m)).fold(seen.bytes(), u64::saturating_add)))?;
                        plans.insert(id, PlanSeen { seen, shows, locked, mark });
                    }
                    if drawn.contains(&id) {
                        if matches!(o.payload(), Payload::Painted { .. } | Payload::Decoration(Decoration::Frame(_))) {
                            ground.insert(id);
                        }
                        objects.insert(
                            id,
                            Drawn {
                                order,
                                place: [c, n, i],
                                node: node.id,
                                locked: o.locked()
                                    || core.is_locked(node.id)
                                    || crate::object::fill_owner(map, o).and_then(|f| map.object(f)).is_some_and(|f| f.locked()),
                            },
                        );
                    } else if shows && matches!(o.payload(), Payload::Painted { kind: PaintedKind::MarkGroup, .. }) {
                        work.hold(room_for::<LayerId>(1, 3))?;
                        marks.push(node.id);
                    }
                }
            }
        }
        Ok(HitIndex {
            view: inputs.view,
            area,
            digest: inputs.digest(),
            map: map.clone(),
            list,
            shapes,
            chains,
            entries,
            grid,
            objects,
            cut,
            marks,
            plans,
            made: RwLock::default(),
            parts: RwLock::default(),
            ground,
        })
    }

    /// The index of the same area for the map as it is now, `inputs`' (in the same look, with the same packs), made of this one's
    /// where only placed symbols changed since: those are drawn anew and all else is kept, which takes a fraction of the time a
    /// whole build does. `None` where anything else changed, or too much: then it is built whole.
    pub fn followed(&self, inputs: &Inputs<'_>, work: &mut Work<'_>) -> Result<Option<HitIndex>, DeriveError> {
        let (was, map) = (&self.map, inputs.map);
        let alike = map.kind() == fantasymapcraft_doc::MapKind::World
            && self.digest.is_some()
            && self.digest == inputs.digest()
            && was.meta() == map.meta()
            && was.settings() == map.settings()
            && was.look() == map.look()
            && was.packs() == map.packs()
            && was.layers().len() == map.layers().len();
        if !alike {
            return Ok(None);
        }
        // Each layer the same but for what is on it, so what clips and hides an object is as it was.
        let mut changed: BTreeSet<ObjectId> = BTreeSet::new();
        let mut placed: Vec<(ObjectId, LayerId, CoreKind)> = Vec::new();
        for (before, core) in was.layers().iter().zip(map.layers()) {
            if (before.kind, before.visible, before.nodes.len()) != (core.kind, core.visible, core.nodes.len()) {
                return Ok(None);
            }
            for (before, node) in before.nodes.iter().zip(&core.nodes) {
                let same = before.id == node.id
                    && (before.parent, before.visible, before.opacity, before.size_multiplier)
                        == (node.parent, node.visible, node.opacity, node.size_multiplier);
                if !same {
                    return Ok(None);
                }
                work.spend(u64::try_from(node.objects().len() + before.objects().len()).unwrap_or(u64::MAX))?;
                let there: BTreeSet<ObjectId> = before.objects().iter().copied().collect();
                for &id in node.objects() {
                    let kept = there.contains(&id) && was.object(id).zip(map.object(id)).is_some_and(|(a, b)| Arc::ptr_eq(a, b) || a == b);
                    if !kept {
                        changed.insert(id);
                        placed.push((id, node.id, core.kind));
                    }
                }
                let now: BTreeSet<ObjectId> = node.objects().iter().copied().collect();
                changed.extend(there.difference(&now));
            }
        }
        // Only symbols, which nothing else is drawn by but the names that point to them.
        let symbol = |map: &Map, id: ObjectId| map.object(id).is_none_or(|o| matches!(o.payload(), Payload::Instance { .. }));
        let pointed = |map: &Map| map.objects().iter().any(|o| matches!(o.payload(), Payload::Label(l) if l.leader.is_some_and(|id| changed.contains(&id))));
        if changed.len() > MAX_FOLLOWED || changed.iter().any(|&id| !symbol(was, id) || !symbol(map, id)) || pointed(was) || pointed(map) {
            return Ok(None);
        }
        let mut entries: Vec<Entry> = self.entries.iter().filter(|e| !changed.contains(&e.object)).cloned().collect();
        let reach = grown(self.area, MAX_TOLERANCE);
        // The clips round a layer's symbols, by one that was there; where there was none they are not known.
        let mut round: BTreeMap<LayerId, (u32, u32)> = BTreeMap::new();
        for e in self.entries.iter().filter(|e| e.art.is_some()) {
            if let Some(d) = self.objects.get(&e.object) {
                round.entry(d.node).or_insert((e.chain, e.own));
            }
        }
        for (id, layer, core) in placed {
            let Some(object) = map.object(id) else { continue };
            let Payload::Instance { choice, xform, placement, .. } = object.payload() else { continue };
            let shows = map.layer(core).and_then(|c| c.node(layer).map(|n| shown(c, n))).unwrap_or(false);
            if placement.tombstone || !shows || crate::object::fill_hidden(map, object) {
                continue;
            }
            let Some(&(chain, own)) = round.get(&layer) else { return Ok(None) };
            let scale = map.effective_scale(layer, false);
            // In its own colours too: what it paints with none is not there.
            let coloured = (choice, xform, &object.content().style);
            let Some((list, _)) = fantasymapcraft_derive::styled_instance_list(inputs.packs, inputs.look(), Some(map), coloured, scale, work)? else {
                continue;
            };
            let opacity = shown_opacity(map, core, layer);
            for item in list.items() {
                let Item::Instance { symbol, xform, paints } = item else { return Ok(None) };
                let Some(def) = list.defs().symbol(*symbol) else { continue };
                let (q, bounds) = quad(*xform, def.size());
                // The shadow of a tree is none of it: a consequence in the map's list ([`gather`]).
                let paints = &if fantasymapcraft_derive::shadow_apart(core, inputs.packs, choice) {
                    Arc::new(paints.without(fantasymapcraft_pack::Role::Shadow))
                } else {
                    Arc::clone(paints)
                };
                if bounds.intersects(&reach) {
                    let art = Some(Art { def: def.clone(), xform: *xform, paints: said_by(def, paints) });
                    let mark = Mark::Quad(q);
                    entries.push(Entry { object: id, bounds, chain, own, mark, opening: false, letters: false, art, opacity, strip: None });
                }
            }
        }
        let pieces = Pieces { list: Arc::clone(&self.list), shapes: Arc::clone(&self.shapes), chains: Arc::clone(&self.chains), entries };
        Self::assembled(inputs, self.area, pieces, work).map(Some)
    }

    /// Whether this index answers for `area` drawn with `inputs`: the same view, area, look and
    /// packs by their digest (§3's key; fonts, flat regions and the detail are fixed).
    pub fn serves(&self, inputs: &Inputs<'_>, area: GridRect) -> bool {
        self.view == inputs.view && self.area == area && self.digest.is_some() && self.digest == inputs.digest()
    }

    /// Whether `object` is drawn here but cut away whole by what clips it, the paper's trim or a frame that ends the map; `None` for
    /// one this index's area does not draw.
    pub fn cut_away(&self, object: ObjectId) -> Option<bool> {
        self.objects.contains_key(&object).then(|| self.cut.contains(&object))
    }

    /// The box round what is drawn of each object `keep` asks for, as far as this index draws it.
    pub fn boxes_of(&self, keep: impl Fn(ObjectId) -> bool) -> BTreeMap<ObjectId, GridRect> {
        let mut out: BTreeMap<ObjectId, GridRect> = BTreeMap::new();
        for e in self.entries.iter().filter(|e| keep(e.object) && !self.cut.contains(&e.object)) {
            // What its own clips leave of it: a floor's stones reach far past the walls.
            let Some(bounds) = drawn_bounds(e, &self.shapes, &self.chains) else { continue };
            out.entry(e.object).and_modify(|b| *b = b.union(bounds)).or_insert(bounds);
        }
        out
    }

    /// The area it answers for (it was built past it by [`MAX_TOLERANCE_MU`]).
    pub fn area(&self) -> GridRect {
        self.area
    }

    pub fn view(&self) -> ViewId {
        self.view
    }

    /// The display list it was built from; one that [followed](Self::followed) changes has the list it began with.
    pub fn list(&self) -> &DisplayList {
        &self.list
    }

    /// Every object hit at `at` within `tolerance` (clamped to 0 to [`MAX_TOLERANCE_MU`]), in the
    /// user layers `layers` (every one when `None`), topmost first; `None` when `at` is outside
    /// the index's area.
    pub fn pick(&self, at: GridPoint, tolerance: Quanta, layers: Option<&[LayerId]>) -> Option<Picked> {
        if !self.area.contains(at) {
            return None;
        }
        let t = tolerance.0.clamp(0, MAX_TOLERANCE);
        let (mut hit, mut openings): (BTreeSet<ObjectId>, BTreeSet<ObjectId>) = (BTreeSet::new(), BTreeSet::new());
        // Those of which more than a symbol's empty box is there.
        let mut drawn: BTreeSet<ObjectId> = BTreeSet::new();
        // Those that hide what is under them there.
        let mut hides: BTreeSet<ObjectId> = BTreeSet::new();
        for e in self.grid.entries_in(grown(GridRect::new(at, at), t)) {
            let Some(entry) = self.entries.get(usize::try_from(e).unwrap_or(usize::MAX)) else { continue };
            let settled = hit.contains(&entry.object)
                && (entry.art.is_none() || drawn.contains(&entry.object))
                && (entry.opacity < HIDES || hides.contains(&entry.object));
            if (settled && (!entry.opening || openings.contains(&entry.object))) || !grown(entry.bounds, t).contains(at) {
                continue;
            }
            if self.hits(entry, at, t) && self.inside_clips(entry.chain, at) {
                hit.insert(entry.object);
                if self.shows_at(entry, at, t) {
                    drawn.insert(entry.object);
                    if self.covers(entry, at, t) {
                        hides.insert(entry.object);
                    }
                }
                if entry.opening {
                    openings.insert(entry.object);
                }
            }
        }
        // An opening's drawing hit: which of the plan's openings, the nearest within the tolerance and a sub-cell.
        let opening = |id: ObjectId| {
            let PlanSeen { seen, locked, .. } = self.plans.get(&id).filter(|_| openings.contains(&id))?;
            let mu = |q: i64| q as f64 / QUANTA_PER_MU as f64;
            seen.opening_at([mu(at.x), mu(at.y)], mu(t) + seen.sub).map(|o| (o, *locked))
        };
        let part = |id: ObjectId| {
            let mu = |q: i64| q as f64 / QUANTA_PER_MU as f64;
            self.plans.get(&id).map_or_else(PlanPart::default, |p| p.seen.part_at([mu(at.x), mu(at.y)], mu(t)))
        };
        let wanted = |node: LayerId| layers.is_none_or(|l| l.contains(&node));
        let mut found: Vec<(u32, Hit)> = hit
            .iter()
            .filter_map(|id| self.objects.get(id).map(|d| (d, *id)))
            .filter(|(d, _)| wanted(d.node))
            .map(|(d, object)| {
                (
                    d.order,
                    Hit {
                        object,
                        layer: d.node,
                        locked: d.locked,
                        opening: opening(object),
                        part: part(object),
                        drawn: drawn.contains(&object),
                        hides: hides.contains(&object),
                        place: d.place,
                    },
                )
            })
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        // A symbol whose box alone is there gives way to all that is drawn there, but for the ground they stand on.
        let ground = |h: &Hit| self.ground.contains(&h.object);
        let last = found.iter().rposition(|(_, h)| drawn.contains(&h.object) && !ground(h)).map_or(0, |i| i + 1);
        if let Some(front) = found.get_mut(..last) {
            front.sort_by_key(|(_, h)| !drawn.contains(&h.object));
        }
        let skipped_marks = u64::try_from(self.marks.iter().filter(|&&n| wanted(n)).count()).unwrap_or(u64::MAX);
        Some(Picked { hits: found.into_iter().map(|(_, h)| h).collect(), skipped_marks })
    }

    /// What `shape` holds of what is drawn with `inputs` (the inputs this index serves), in the
    /// user layers `layers` (every one when `None`): the objects drawn wholly inside it, each
    /// checked against its whole drawing (see the [module](self) docs); `None` when the shape's
    /// bounds leave the index's area or the inputs are not the index's. Charged to `work`, which
    /// every caller makes fresh with [`allowance`] (not what an index build left), so the same
    /// inputs give the same answer: cancelled, it stops; a check it cannot afford leaves its
    /// candidate out, named.
    pub fn within(
        &self,
        inputs: &Inputs<'_>,
        shape: &Shape,
        layers: Option<&[LayerId]>,
        extents: &mut Extents,
        work: &mut Work<'_>,
    ) -> Result<Option<Within>, DeriveError> {
        if self.view != inputs.view || self.digest.is_none() || self.digest != inputs.digest() {
            return Ok(None);
        }
        let wanted = |node: LayerId| layers.is_none_or(|l| l.contains(&node));
        let skipped_marks = u64::try_from(self.marks.iter().filter(|&&n| wanted(n)).count()).unwrap_or(u64::MAX);
        let Some(bounds) = shape.bounds() else { return Ok(Some(Within { skipped_marks, ..Within::default() })) };
        if !holds(self.area, bounds) {
            return Ok(None);
        }
        let s = Region::own(Arc::clone(shape.region()), FINE_EDGES, work)?;
        let limits = inputs.map.meta().limits;
        work.spend(u64::try_from(self.entries.len()).unwrap_or(u64::MAX))?;
        let found = candidates(&self.entries, &self.shapes, &self.chains, bounds, |id| {
            !self.cut.contains(&id) && self.objects.get(&id).is_some_and(|d| wanted(d.node))
        });
        // Each candidate inside: `None`, or why it could not be checked.
        let mut verdicts: BTreeMap<ObjectId, Option<Message>> = BTreeMap::new();
        let mut whole = BTreeSet::new();
        let mut check = Check::new(&s, limits);
        for (&id, items) in &found {
            match check.all(&self.shapes, &self.chains, items.iter().filter_map(|&i| self.entries.get(i)), work) {
                Ok(true) if inputs.map.object(id).is_some_and(|o| drawn_in_part(o)) => {
                    whole.insert(id);
                }
                Ok(true) => {
                    verdicts.insert(id, None);
                }
                Ok(false) => {}
                Err(Stop::Cancelled) => return Err(DeriveError::Cancelled),
                Err(Stop::Unchecked(why)) => {
                    verdicts.insert(id, Some(why));
                }
            }
        }
        if !whole.is_empty() {
            check_whole(inputs, &s, bounds, &whole, extents, work, &mut verdicts)?;
        }
        let mut ordered: Vec<(u32, Hit, Option<Message>)> = verdicts
            .into_iter()
            .filter_map(|(object, why)| {
                let d = self.objects.get(&object)?;
                Some((d.order, self.whole_hit(object, d), why))
            })
            .collect();
        ordered.sort_by_key(|o| std::cmp::Reverse(o.0));
        let mut within = Within { skipped_marks, ..Within::default() };
        self.rooms_within(&s, bounds, wanted, &limits, work, &mut within)?;
        for (_, hit, why) in ordered {
            match why {
                Some(why) => within.unchecked.push((hit, why)),
                None if hit.locked => within.locked.push(hit),
                None => within.inside.push(hit),
            }
        }
        Ok(Some(within))
    }

    fn whole_hit(&self, object: ObjectId, d: &Drawn) -> Hit {
        Hit { object, layer: d.node, locked: d.locked, opening: None, part: PlanPart::default(), drawn: true, hides: true, place: d.place }
    }

    /// Adds to `within` the rooms of each plan `wanted` that are drawn wholly inside `s`, whose bounds are `bounds`.
    fn rooms_within(
        &self,
        s: &Region,
        bounds: GridRect,
        wanted: impl Fn(LayerId) -> bool,
        limits: &Limits,
        work: &mut Work<'_>,
        within: &mut Within,
    ) -> Result<(), DeriveError> {
        for (&id, plan) in &self.plans {
            let Some(d) = self.objects.get(&id).filter(|d| wanted(d.node) && !self.cut.contains(&id)) else { continue };
            for &(room, _) in &plan.seen.rooms {
                let near = plan
                    .seen
                    .room_box(room)
                    .and_then(|[a, b]| Some(GridRect::new(GridPoint::from_mu(Mu(a[0]), Mu(a[1])).ok()?, GridPoint::from_mu(Mu(b[0]), Mu(b[1])).ok()?)));
                if !near.is_some_and(|r| holds(bounds, r)) {
                    continue;
                }
                let mut inside = false;
                for area in self.part_marks(id, &BTreeSet::from([room]), None) {
                    let area = Region::own(area, FINE_EDGES, work)?;
                    inside = match covers(s, &area, limits, work) {
                        Ok(inside) => inside,
                        Err(Stop::Cancelled) => return Err(DeriveError::Cancelled),
                        Err(Stop::Unchecked(why)) => {
                            within.unchecked.push((self.whole_hit(id, d), why));
                            return Ok(());
                        }
                    };
                    if !inside {
                        break;
                    }
                }
                match (inside, d.locked) {
                    (true, false) => within.rooms.push((id, room)),
                    (true, true) => {
                        within.locked.push(self.whole_hit(id, d));
                        break;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// What marks `rooms` of the Battle map's plan `plan` together, or its wall `wall`, as [`Self::outlines_of`] marks a thing: nothing
    /// when it is not drawn here.
    pub fn part_marks(&self, plan: ObjectId, rooms: &BTreeSet<u64>, wall: Option<u64>) -> Vec<Arc<MultiPolygon>> {
        let (Some(drawn), Some(Payload::WallPlan(stored))) = (self.plans.get(&plan), self.map.object(plan).map(|o| o.payload())) else { return Vec::new() };
        let key = (plan, rooms.iter().copied().collect::<Vec<_>>(), wall);
        if let Some(made) = self.parts.read().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return made.clone();
        }
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let mut work = Work::new(Budget::new(mark::STEPS_A_CALL).unwrap_or_default(), &cancel, &NoProgress);
        let limits = &self.map.meta().limits;
        let marks = mark::plan(&mark::part(stored, rooms, wall), drawn.shows, limits, &mut work).unwrap_or_default();
        let entries: Vec<&Entry> = self.entries.iter().filter(|e| e.object == plan).collect();
        let marks = mark::cut(marks.clone(), &self.round(&entries), limits, &mut work).map_or(marks, |(cut, _)| cut);
        let mut kept = self.parts.write().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= MAX_PARTS {
            kept.clear();
        }
        kept.insert(key, marks.clone());
        marks
    }

    fn clips(&self, chain: u32) -> Vec<&Arc<MultiPolygon>> {
        let chain = self.chains.get(usize::try_from(chain).unwrap_or(usize::MAX)).map_or(&[][..], Vec::as_slice);
        chain.iter().filter_map(|&c| self.shape(c)).map(|r| &r.geom).collect()
    }

    /// The clips round all of a plan, drawn with `entries`: its parts' own keep a floor's pattern in its room.
    fn round(&self, entries: &[&Entry]) -> Vec<&Arc<MultiPolygon>> {
        entries.iter().map(|e| self.clips(e.chain)).min_by_key(Vec::len).unwrap_or_default()
    }

    /// The outlines that mark `object` in `style`, for the canvas's overlay ([`Self::outlines_of`]).
    pub fn outlines(&self, object: ObjectId, style: overlay::Style) -> Vec<overlay::Outline> {
        self.outlines_of(|id| (id == object).then_some(style)).into_iter().map(|(_, o)| o).collect()
    }

    /// The outlines that mark every object `style_of` gives a style, in one walk of the index (a
    /// selection of thousands reads each entry once): each with its object, symbols and names first.
    /// An area, a line or a Battle map's rooms by the edge of what is seen of it, once
    /// (`interact::mark`), a symbol by the box round what it draws, and a name by every path it is drawn with, which the
    /// canvas makes a box of.
    pub fn outlines_of(&self, style_of: impl Fn(ObjectId) -> Option<overlay::Style>) -> Vec<(ObjectId, overlay::Outline)> {
        let region = |s: u32| self.shape(s).map(|r| overlay::Geom::Region(Arc::clone(&r.geom)));
        let mut out: Vec<(ObjectId, overlay::Outline)> = Vec::new();
        // What each thing marked as a whole is drawn with, in the order they were come upon.
        let mut whole: Vec<(ObjectId, overlay::Style, Vec<&Entry>)> = Vec::new();
        let mut at: BTreeMap<ObjectId, usize> = BTreeMap::new();
        let mut boxes: BTreeMap<usize, GridRect> = BTreeMap::new();
        for e in &self.entries {
            if let Some((_, _, entries)) = at.get(&e.object).and_then(|&i| whole.get_mut(i)) {
                entries.push(e);
                continue;
            }
            let Some(style) = style_of(e.object) else { continue };
            let payload = self.map.object(e.object).map(|o| o.payload());
            let each = match payload {
                Some(Payload::Decoration(_)) => false,
                Some(Payload::Label(_)) | None => true,
                Some(_) => e.art.is_some(),
            };
            if !each {
                at.insert(e.object, whole.len());
                whole.push((e.object, style, vec![e]));
                continue;
            }
            // What a click would take is told apart from what stands round it by its own outline.
            let own = e.art.as_ref().filter(|_| style == overlay::Style::Hover);
            let geom = match (own.and_then(Art::outline), &e.mark) {
                (Some(shape), _) => Some(overlay::Geom::Region(Arc::new(shape))),
                (None, Mark::Fill(s) | Mark::Stroke { shape: s, .. }) => region(*s),
                (None, Mark::Quad(q)) => Some(overlay::Geom::Box(e.art.as_ref().map_or_else(|| Quad::of(q).0, |art| art.corners(&mut boxes)))),
            };
            out.extend(geom.map(|geom| (e.object, overlay::Outline { geom, style })));
        }
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let mut left = mark::STEPS_A_CALL;
        for (id, style, entries) in whole {
            let mut work = Work::new(Budget::new(mark::STEPS.min(left).max(1)).unwrap_or_default(), &cancel, &NoProgress);
            out.extend(self.whole_mark(id, &entries, &mut work).into_iter().map(|geom| (id, overlay::Outline { geom, style })));
            left = left.saturating_sub(work.spent());
        }
        out
    }

    /// What marks `id`, drawn with `entries`, as one thing.
    fn whole_mark(&self, id: ObjectId, entries: &[&Entry], work: &mut Work<'_>) -> Vec<overlay::Geom> {
        let areas = |areas: &[Arc<MultiPolygon>]| areas.iter().map(|a| overlay::Geom::Region(Arc::clone(a))).collect();
        let object = self.map.object(id);
        if matches!(object.map(|o| o.payload()), Some(Payload::Decoration(_))) {
            let round = entries.iter().filter_map(|e| drawn_bounds(e, &self.shapes, &self.chains)).reduce(GridRect::union);
            let corners = |r: GridRect| [r.min(), GridPoint::new(r.max().x, r.min().y), r.max(), GridPoint::new(r.min().x, r.max().y)];
            return round.map(|r| overlay::Geom::Box(corners(r))).into_iter().collect();
        }
        if let Some(made) = self.made.read().unwrap_or_else(PoisonError::into_inner).get(&id) {
            return areas(made);
        }
        let limits = &self.map.meta().limits;
        let marked = if let Some(plan) = self.plans.get(&id) {
            match mark::cut(plan.mark.clone(), &self.round(entries), limits, work) {
                Some((areas, made)) => mark::Marked { areas, made },
                None => mark::Marked { areas: plan.mark.clone(), made: false },
            }
        } else {
            let part = |e: &&Entry| {
                let (shape, half) = match e.mark {
                    Mark::Fill(s) => (s, None),
                    Mark::Stroke { shape, half } => (shape, Some(half)),
                    Mark::Quad(_) => return None,
                };
                let depth = self.chains.get(usize::try_from(e.own).ok()?)?.len();
                Some(mark::Part { geom: &self.shape(shape)?.geom, half, depth, clips: self.clips(e.chain) })
            };
            let parts: Vec<mark::Part<'_>> = entries.iter().filter_map(part).collect();
            mark::of(object.map(Arc::as_ref), &parts, limits, work)
        };
        let out = areas(&marked.areas);
        if marked.made {
            self.made.write().unwrap_or_else(PoisonError::into_inner).insert(id, marked.areas);
        }
        out
    }

    fn shape(&self, s: u32) -> Option<&Region> {
        self.shapes.get(usize::try_from(s).ok()?)
    }

    fn hits(&self, entry: &Entry, at: GridPoint, t: i64) -> bool {
        if entry.strip.as_ref().is_some_and(|s| s.contains(at)) {
            return true;
        }
        match entry.mark {
            Mark::Fill(s) => self.shape(s).is_some_and(|s| s.contains(at) || s.near(at, t)),
            Mark::Stroke { shape, half } => self.shape(shape).is_some_and(|s| s.near(at, half.saturating_add(t))),
            Mark::Quad(q) => {
                let p = [at.x as f64, at.y as f64];
                quad_contains(&q, p) || (t > 0 && (0..4).any(|i| near_f(q[i], q[(i + 1) % 4], p, t as f64)))
            }
        }
    }

    /// Whether `entry`, hit at `at`, is drawn there and not a symbol's empty box alone. Half the tolerance goes for it: a thin twig
    /// can be pointed at, and what stands a little further off does not take what is right under the pointer.
    fn shows_at(&self, entry: &Entry, at: GridPoint, t: i64) -> bool {
        entry.art.as_ref().is_none_or(|art| art.drawn_at(at, t as f64 / 2.0))
    }

    /// Whether `entry`, drawn at `at` as [`Self::shows_at`] has it, hides what is under it there. A line half the tolerance off is still
    /// under the pointer, as a symbol's twig, the edge of an area is not.
    fn covers(&self, entry: &Entry, at: GridPoint, t: i64) -> bool {
        entry.opacity >= HIDES
            && match &entry.art {
                Some(art) => entry.opacity * art.cover(at, t as f64 / 2.0) >= HIDES,
                None => self.hits(entry, at, if matches!(entry.mark, Mark::Stroke { .. }) { t / 2 } else { 0 }),
            }
    }

    fn inside_clips(&self, chain: u32, at: GridPoint) -> bool {
        self.chains.get(usize::try_from(chain).unwrap_or(usize::MAX)).is_some_and(|c| c.iter().all(|&s| self.shape(s).is_some_and(|s| s.contains(at))))
    }

    /// The bytes it holds, an upper bound of what it accounts as `DisplayList::retained_bytes`
    /// does: its own fields (the key is a fixed-size digest, so nothing of the look or packs is held
    /// beside them), the list, and its entries, grid, strips, clip lists and object places, by
    /// capacity (a map's entries counted twice, for its nodes' slack). `None` past `u64::MAX`.
    pub fn bytes(&self) -> Option<u64> {
        let n = |count: usize, each: usize| u64::try_from(count).ok()?.checked_mul(u64::try_from(each).ok()?);
        // Its own fields (the key's digest among them), then what they own.
        let mut total = self.list.retained_bytes()?.checked_add(u64::try_from(size_of::<HitIndex>()).ok()?)?;
        let mut add = |b: Option<u64>| -> Option<()> {
            total = total.checked_add(b?)?;
            Some(())
        };
        add(n(self.entries.capacity(), size_of::<Entry>()))?;
        for s in self.entries.iter().filter_map(|e| e.strip.as_ref()) {
            add(s.bytes())?;
        }
        add(n(self.grid.starts.capacity() + self.grid.entries.capacity(), size_of::<u32>()))?;
        add(n(self.shapes.capacity(), size_of::<Region>()))?;
        for s in self.shapes.iter() {
            add(n(s.rings.capacity(), size_of::<(u32, u32)>()))?;
            if let Some(strips) = &s.strips {
                add(n(strips.starts.capacity(), size_of::<u32>()))?;
                add(n(strips.edges.capacity(), size_of::<(u32, u32)>()))?;
            }
        }
        add(n(self.chains.capacity(), size_of::<Vec<u32>>()))?;
        for c in self.chains.iter() {
            add(n(c.capacity(), size_of::<u32>()))?;
        }
        add(n(self.objects.len(), 2 * size_of::<(ObjectId, Drawn)>()))?;
        add(n(self.cut.len() + self.ground.len(), 2 * size_of::<ObjectId>()))?;
        add(n(self.marks.capacity(), size_of::<LayerId>()))?;
        for plan in self.plans.values() {
            add(Some(plan.seen.bytes()))?;
            add(Some(plan.mark.iter().map(|m| mark::bytes(m)).fold(0, u64::saturating_add)))?;
        }
        add(n(self.plans.len(), 2 * size_of::<(ObjectId, PlanSeen)>()))?;
        for made in self.made.read().unwrap_or_else(PoisonError::into_inner).values() {
            add(Some(made.iter().map(|m| mark::bytes(m)).fold(64, u64::saturating_add)))?;
        }
        for ((_, rooms, _), made) in self.parts.read().unwrap_or_else(PoisonError::into_inner).iter() {
            add(n(rooms.len(), size_of::<u64>()))?;
            add(Some(made.iter().map(|m| mark::bytes(m)).fold(128, u64::saturating_add)))?;
        }
        Some(total)
    }
}

/// Checks `ids` (lines and realms inside by what an area's list draws of them) against one more
/// list, built over their whole reach, and records each verdict (see the [module](HitIndex) docs).
/// The build has its own meter holding what is left of `work`'s: refused, these are left out with
/// why; cancelled, the query stops.
fn check_whole(
    inputs: &Inputs<'_>,
    s: &Region,
    bounds: GridRect,
    ids: &BTreeSet<ObjectId>,
    extents: &mut Extents,
    work: &mut Work<'_>,
    verdicts: &mut BTreeMap<ObjectId, Option<Message>>,
) -> Result<(), DeriveError> {
    let mut left_out = |why: Message| {
        for &id in ids {
            verdicts.insert(id, Some(why.clone()));
        }
    };
    let reach = ids.iter().filter_map(|&id| inputs.map.object(id)).filter_map(|o| whole_reach(o, inputs.look(), extents)).reduce(GridRect::union);
    let Some(reach) = reach else {
        left_out(Message::new("Its whole drawing could not be found: it stores no extent."));
        return Ok(());
    };
    let cancel = work.cancel().clone();
    let mut sub = Work::new(Budget::new(work.budget().steps().saturating_sub(work.spent()).max(1))?, &cancel, &NoProgress);
    let built = {
        let view = View { id: inputs.view, map: inputs.map, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
        build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, reach, &Partition::none(), &mut sub)
            .and_then(|built| gather(&built.list, (bounds.min().y, bounds.max().y), Some(ids), &mut sub))
    };
    #[cfg(test)]
    let built = match tests::WHOLE.take() {
        Some(injected) => Err(injected),
        None => built,
    };
    let g = match built {
        Ok(g) => g,
        Err(DeriveError::Cancelled) => return Err(DeriveError::Cancelled),
        Err(e) => {
            work.spend(sub.spent())?;
            left_out(Message::new("Its whole drawing could not be built to check it ({why}).").with("why", e.message().english()));
            return Ok(());
        }
    };
    let mut check = Check::new(s, inputs.map.meta().limits);
    let found = candidates(&g.entries, &g.shapes, &g.chains, bounds, |id| ids.contains(&id));
    for (&id, items) in &found {
        match check.all(&g.shapes, &g.chains, items.iter().filter_map(|&i| g.entries.get(i)), &mut sub) {
            Ok(true) => {
                verdicts.insert(id, None);
            }
            Ok(false) => {}
            Err(Stop::Cancelled) => return Err(DeriveError::Cancelled),
            Err(Stop::Unchecked(why)) => {
                verdicts.insert(id, Some(why));
            }
        }
    }
    work.spend(sub.spent())
}

/// What a gesture found ([`Selection::apply`]).
#[derive(Clone, Copy, Debug)]
pub enum Found<'a> {
    /// A click: the topmost unlocked object there ([`Picked::first_unlocked`]), or none.
    Click(Option<ObjectId>),
    /// A shape: what it holds ([`Within::inside`]).
    Shape(&'a [ObjectId]),
    /// A shape that holds rooms of a Battle plan too ([`Within::rooms`]): each plan's id and the room's.
    Things(&'a [ObjectId], &'a [(ObjectId, u64)]),
    /// A click on a room of a Battle plan ([`PlanPart::room`]).
    Room(ObjectId, u64),
    /// A click on a wall of a Battle plan, reached from a room of it or by itself: the wall alone.
    Wall { plan: ObjectId, wall: u64, room: Option<u64> },
    /// A click on a door, window or arch of a Battle plan ([`Hit::opening`]): the plan's id and the opening's.
    Opening(ObjectId, u64),
}

/// The selection (see the [module](self) docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: BTreeSet<ObjectId>,
    /// One opening of a Battle plan, selected alone (R7): the plan's id and the opening's. The plan itself is not
    /// in [`Selection::ids`] then, so what acts on whole objects leaves it be.
    opening: Option<(ObjectId, u64)>,
    /// The rooms of a Battle plan selected, each with its plan, which is not in [`Selection::ids`] then either.
    rooms: BTreeSet<(ObjectId, u64)>,
    /// One wall of a Battle plan, selected alone, and the room it was reached from.
    wall: Option<(ObjectId, u64, Option<u64>)>,
}

impl Selection {
    pub fn new() -> Selection {
        Selection::default()
    }

    /// Applies what a gesture found, with Shift held or not; whether the selection changed. A
    /// click replaces it with the object (clears it on empty map); with Shift, adds or removes that
    /// object. A shape replaces it with what it holds; with Shift, adds those.
    pub fn apply(&mut self, found: Found<'_>, shift: bool) -> bool {
        let before = self.clone();
        // Shift on empty map keeps everything; every other gesture is about whole objects but a click on an opening.
        if !matches!((found, shift), (Found::Click(None), true)) {
            (self.opening, self.wall) = (None, None);
        }
        if !shift {
            self.rooms.clear();
        }
        match (found, shift) {
            (Found::Opening(plan, id), false) => {
                self.ids.clear();
                self.opening = Some((plan, id));
            }
            // With Shift, an opening counts as its plan.
            (Found::Click(Some(id)) | Found::Opening(id, _), true) => {
                if !self.ids.remove(&id) {
                    self.ids.insert(id);
                }
            }
            (Found::Click(None), true) => {}
            (Found::Click(id), false) => self.ids = id.into_iter().collect(),
            (Found::Shape(ids), true) => self.ids.extend(ids),
            (Found::Shape(ids), false) => self.ids = ids.iter().copied().collect(),
            (Found::Things(ids, rooms), _) => {
                if !shift {
                    self.ids.clear();
                }
                self.ids.extend(ids);
                self.rooms.extend(rooms);
            }
            (Found::Room(plan, room), false) => {
                self.ids.clear();
                self.rooms.insert((plan, room));
            }
            (Found::Room(plan, room), true) => {
                if !self.rooms.remove(&(plan, room)) {
                    self.rooms.insert((plan, room));
                }
            }
            (Found::Wall { plan, wall, room }, false) => {
                self.ids.clear();
                self.wall = Some((plan, wall, room));
            }
            // A wall is selected alone or not at all.
            (Found::Wall { .. }, true) => {}
        }
        *self != before
    }

    /// Escape: whether it held anything.
    pub fn clear(&mut self) -> bool {
        *self != Selection::default() && {
            *self = Selection::default();
            true
        }
    }

    /// Keeps the objects `keep` keeps (C6's pruning); those it drops, in order.
    pub fn retain(&mut self, mut keep: impl FnMut(ObjectId) -> bool) -> Vec<ObjectId> {
        let dropped: Vec<ObjectId> = self.ids.iter().copied().filter(|&id| !keep(id)).collect();
        for id in &dropped {
            self.ids.remove(id);
        }
        dropped
    }

    /// The opening selected alone, if one is: its plan's id and its own.
    pub fn opening(&self) -> Option<(ObjectId, u64)> {
        self.opening
    }

    /// Drops the opening selected unless `keep` keeps it; whether it was dropped.
    pub fn retain_opening(&mut self, keep: impl FnOnce(ObjectId, u64) -> bool) -> bool {
        let gone = self.opening.is_some_and(|(plan, id)| !keep(plan, id));
        if gone {
            self.opening = None;
        }
        gone
    }

    /// The rooms selected, each with its plan.
    pub fn rooms(&self) -> impl Iterator<Item = (ObjectId, u64)> + '_ {
        self.rooms.iter().copied()
    }

    /// The wall selected alone, if one is: its plan's id, its own, and the room's it was reached from.
    pub fn wall(&self) -> Option<(ObjectId, u64, Option<u64>)> {
        self.wall
    }

    /// Keeps the rooms and the wall `keep` keeps, asked with the plan's id, whether it is a room and its own id; those it drops.
    pub fn retain_parts(&mut self, mut keep: impl FnMut(ObjectId, bool, u64) -> bool) -> Vec<(bool, u64)> {
        let mut gone: Vec<(bool, u64)> = Vec::new();
        self.rooms.retain(|&(plan, room)| {
            let stays = keep(plan, true, room);
            if !stays {
                gone.push((true, room));
            }
            stays
        });
        if let Some((_, wall, _)) = self.wall.take_if(|(plan, wall, _)| !keep(*plan, false, *wall)) {
            gone.push((false, wall));
        }
        gone
    }

    /// The selected objects, by id.
    pub fn ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.ids.iter().copied()
    }

    pub fn contains(&self, id: ObjectId) -> bool {
        self.ids.contains(&id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// The extent of each payload that a walk of it gives, cached per (object, generation): an
/// object's edit gives it a new generation, so an entry never goes stale; [`Extents::retain`]
/// drops those of versions no longer on the map. Counted with the caches ([`Extents::bytes`]).
#[derive(Debug, Default)]
pub struct Extents {
    known: BTreeMap<(ObjectId, Generation), Option<GridRect>>,
}

impl Extents {
    pub fn new() -> Extents {
        Extents::default()
    }

    /// The bounds of what `object` stores (its outline, shape, steps or points); `None` for a
    /// frame, which is fitted to the page, and an empty payload.
    pub fn extent(&mut self, object: &Object) -> Option<GridRect> {
        *self.known.entry((object.id(), object.generation())).or_insert_with(|| payload_extent(object.payload()))
    }

    /// Keeps only the versions of objects on `map`.
    pub fn retain(&mut self, map: &Map) {
        self.known.retain(|(id, generation), _| map.object(*id).is_some_and(|o| o.generation() == *generation));
    }

    pub fn clear(&mut self) {
        self.known.clear();
    }

    /// What it holds, counting each entry twice (a map's nodes' slack).
    pub fn bytes(&self) -> u64 {
        Extents::bound(self.known.len())
    }

    /// What [`Extents::bytes`] counts for `entries` entries: the most one query on a map of that
    /// many objects can add (an entry an object at its generation), for a charge made before the
    /// query runs.
    pub fn bound(entries: usize) -> u64 {
        u64::try_from(entries.saturating_mul(2 * size_of::<((ObjectId, Generation), Option<GridRect>)>())).unwrap_or(u64::MAX)
    }
}

/// The first point a painted stack stores: its first entry's first knot or vertex.
fn first_point(painted: &fantasymapcraft_brush_model::Painted) -> Option<GridPoint> {
    match painted.entries.first()?.content() {
        EntryContent::Ribbon(r) => r.knots().next().map(|k| k.pos()),
        EntryContent::Polygon(p) => p.body.rings().next()?.points().first().copied(),
    }
}

pub(crate) fn payload_extent(payload: &Payload) -> Option<GridRect> {
    match payload {
        Payload::Painted { kind: PaintedKind::Region, painted } => painted.outline.bounds().or_else(|| first_point(painted).map(|p| GridRect::new(p, p))),
        Payload::Painted { kind: PaintedKind::MarkGroup, painted } => GridRect::bounding(painted.entries.iter().flat_map(|e| match e.content() {
            EntryContent::Ribbon(r) => r.knots().map(|k| k.pos()).collect::<Vec<_>>(),
            EntryContent::Polygon(p) => p.body.rings().flat_map(|r| r.points().iter().copied()).collect(),
        })),
        Payload::Instance { xform, .. } => Some(GridRect::new(xform.point(), xform.point())),
        Payload::FillArea(f) => f.shape.bounds(),
        Payload::Line(l) => GridRect::bounding(l.steps.iter().copied()),
        Payload::Label(l) => GridRect::bounding(l.anchor.points().iter().copied()),
        Payload::Realm(r) => r.intent.bounds(),
        Payload::Biome(b) => b.area.bounds(),
        Payload::Surface(s) => s.area.bounds(),
        Payload::Quarter(q) => q.area.bounds(),
        Payload::Wall(w) => GridRect::bounding(w.steps.iter().copied()),
        Payload::Decoration(Decoration::ScaleBar(s)) => {
            let length = (s.length_mu * QUANTA_PER_MU as f64).round() as i64;
            Some(GridRect::new(s.at, GridPoint::new(s.at.x.saturating_add(length), s.at.y)))
        }
        Payload::Decoration(Decoration::Frame(_)) => None,
        // What each stores: a corner or an edge's middle. The panel is as large as its text is laid out, which only a
        // drawing knows; a click on the panel hits it by what is drawn.
        Payload::Decoration(Decoration::PlaceKey(k)) => Some(GridRect::new(k.at, k.at)),
        Payload::Decoration(Decoration::Title(t)) => Some(GridRect::new(t.at, t.at)),
        Payload::Junction(j) => Some(GridRect::new(j.at, j.at)),
        // A payload added later stores no extent known here.
        _ => None,
    }
}

fn centre(r: GridRect) -> GridPoint {
    let (lo, hi) = (r.min(), r.max());
    GridPoint::new(lo.x + (hi.x - lo.x) / 2, lo.y + (hi.y - lo.y) / 2)
}

/// Where `object` of `map` is reached by keyboard (C7), from its payload alone: never from a
/// drawing, so labels without fonts, junctions and marks have one too. `None` only for a payload
/// that stores no point at all.
pub fn anchor(map: &Map, object: &Object, extents: &mut Extents) -> Option<GridPoint> {
    match object.payload() {
        Payload::Painted { kind: PaintedKind::Region, .. }
        | Payload::Realm(_)
        | Payload::Biome(_)
        | Payload::Surface(_)
        | Payload::FillArea(_)
        | Payload::Quarter(_) => extents.extent(object).map(centre),
        Payload::Wall(w) => w.steps.first().copied(),
        Payload::Painted { kind: PaintedKind::MarkGroup, painted } => first_point(painted),
        Payload::Instance { xform, .. } => Some(xform.point()),
        Payload::Line(l) => l.steps.get(l.steps.len() / 2).copied(),
        Payload::Label(l) => l.anchor.points().first().copied(),
        Payload::Junction(j) => Some(j.at),
        Payload::Decoration(Decoration::ScaleBar(s)) => Some(s.at),
        Payload::Decoration(Decoration::PlaceKey(k)) => Some(k.at),
        Payload::Decoration(Decoration::Title(t)) => Some(t.at),
        Payload::Decoration(Decoration::Frame(f)) => {
            let inset = (f.inset_mu * QUANTA_PER_MU as f64).round() as i64;
            let lo = map.meta().extent.min();
            Some(GridPoint::new(lo.x.saturating_add(inset), lo.y.saturating_add(inset)))
        }
        // A payload added later: none known here.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_derive::CancelToken;
    use fantasymapcraft_engine::{Authority, Caller};
    use std::cell::Cell;

    thread_local! {
        /// The allowance [`allowance`] gives on this thread, when set.
        pub(super) static ALLOWANCE: Cell<Option<u64>> = const { Cell::new(None) };
        /// What the next whole build on this thread gives instead of building ([`check_whole`]).
        pub(super) static WHOLE: Cell<Option<DeriveError>> = const { Cell::new(None) };
    }

    /// A star-shaped ring of `n` jagged vertices round the origin, in quanta.
    fn star(n: usize) -> MultiPolygon {
        let points: Vec<GridPoint> = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64;
                // Jagged: every other vertex pulled in by its own amount.
                let r = if i % 2 == 0 { 400_000.0 } else { 300_000.0 + (i % 7) as f64 * 20_000.0 };
                let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(a);
                GridPoint::new((r * c).round() as i64, (r * s).round() as i64)
            })
            .collect();
        MultiPolygon::from_loops(&[points], &Limits::default(), &BooleanBudget::default()).unwrap()
    }

    // The strips must answer exactly as walking every edge does, inside and near the boundary.
    #[test]
    fn strips_answer_as_walking_every_edge() {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let geom = Arc::new(star(2000));
        let striped = Region::new(Arc::clone(&geom), -500_000, 500_000, &mut work).unwrap();
        assert!(striped.strips.is_some(), "a ring this long gets strips");
        let plain = Region { geom, bounds: striped.bounds, rings: Vec::new(), strips: None };
        let mut checked = 0;
        for y in (-450_000..450_000).step_by(7919) {
            for x in (-450_000..450_000).step_by(6007) {
                let p = GridPoint::new(x, y);
                assert_eq!(striped.contains(p), plain.contains(p), "contains at {p:?}");
                assert_eq!(striped.near(p, 3000), plain.near(p, 3000), "near at {p:?}");
                checked += 1;
            }
        }
        // Every vertex is on the boundary.
        for ring in striped.geom.rings() {
            for &p in ring.points().iter().step_by(13) {
                assert!(striped.contains(p));
            }
        }
        assert!(checked > 10_000);
    }

    /// Which of `r`'s edges `edges_near(lo, hi)` calls `f` on, by (from, to).
    fn visited(r: &Region, lo: i64, hi: i64) -> BTreeSet<(GridPoint, GridPoint)> {
        let mut seen = BTreeSet::new();
        r.edges_near(lo, hi, |a, b| {
            seen.insert((a, b));
            false
        });
        seen
    }

    // Strips spanning every edge answer rows past them with nothing and rows across them by their
    // strips; strips spanning part of a region walk it whole for rows past them. Either way every
    // edge whose span of `y` meets the rows is visited.
    #[test]
    fn strips_answer_rows_outside_across_and_past_a_partial_span() {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let geom = Arc::new(star(2000));
        let all: BTreeSet<(GridPoint, GridPoint)> = geom.rings().flat_map(Ring::edges).collect();
        let meeting =
            |lo: i64, hi: i64| -> BTreeSet<(GridPoint, GridPoint)> { all.iter().copied().filter(|(a, b)| a.y.min(b.y) <= hi && a.y.max(b.y) >= lo).collect() };
        let whole = Region::new(Arc::clone(&geom), -500_000, 500_000, &mut work).unwrap();
        let part = Region::new(Arc::clone(&geom), -100_000, 100_000, &mut work).unwrap();
        assert!(whole.strips.is_some() && part.strips.is_some());
        for (lo, hi) in [(-600_000, -550_000), (550_000, 600_000), (-900_000, -500_001)] {
            assert!(visited(&whole, lo, hi).is_empty(), "rows {lo}..{hi} past the span read nothing");
        }
        for (lo, hi) in [(-550_000, -390_000), (390_000, 450_000), (-600_000, 600_000), (-10_000, 10_000), (150_000, 150_000)] {
            let want = meeting(lo, hi);
            for (name, r) in [("whole", &whole), ("part", &part)] {
                assert!(visited(r, lo, hi).is_superset(&want), "{name}: rows {lo}..{hi} visit every edge meeting them");
            }
        }
        // Rows across the span's end are read by strips, not by walking every edge.
        assert!(visited(&whole, -550_000, -390_000).len() < all.len() / 2);
        assert!(!meeting(150_000, 150_000).is_empty(), "the partial span's fallback has edges to find");
    }

    fn call(s: &mut Session, name: &str, params: Value) -> Value {
        let r = crate::registry().unwrap();
        r.invoke(s, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap().value
    }

    /// A World map queried with no session look hits with the look a host gives World maps, and
    /// says it stood in (#380).
    #[test]
    fn a_world_map_without_a_look_hits_with_the_host_look() {
        let mut s = Session::new();
        call(&mut s, "map.new", json!({"kind":"world","half_extent_mu":8192}));
        let (map, view) = s.view();
        let map = map.unwrap();
        let said = Inputs::new(map, view, None, &[]).unwrap().to_json();
        let host = crate::packs::host_look(map.kind()).unwrap();
        assert_eq!(said["look"], host.id.as_str(), "the host's look stands in");
        assert_eq!(said["look_stand_in"], true, "and the query says so");
    }

    /// A map with a near island at 0–200, a far one round (5100, 100) with a coast of 600
    /// vertices, and a realm over both; the ids of the near island and the realm.
    fn two_isles() -> (Session, u64, u64) {
        let mut s = Session::new();
        call(&mut s, "map.new", json!({"kind":"world","half_extent_mu":8192}));
        call(&mut s, "land.fill_polygon", json!({"rings":[[[0, 0], [200, 0], [200, 200], [0, 200]]]}));
        let near = call(&mut s, "object.list", json!({}))["objects"][0]["id"].as_u64().unwrap();
        let coast: Vec<Value> = (0..600)
            .map(|i| {
                let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 600.0);
                let r = if i % 2 == 0 { 100.0 } else { 90.0 };
                json!([5100.0 + r * cos, 100.0 + r * sin])
            })
            .collect();
        call(&mut s, "land.fill_polygon", json!({"rings":[coast]}));
        let rings = json!([[[-50, -50], [5250, -50], [5250, 250], [-50, 250]]]);
        let realm = call(&mut s, "realm.draw", json!({"name":"Two Isles","colour":"realm_2","rings":rings}))["ids"]["object"].as_u64().unwrap();
        (s, near, realm)
    }

    /// The box `[x0, y0, x1, y1]` in map units, as a shape.
    fn boxed(s: &Session, [x0, y0, x1, y1]: [i64; 4]) -> Shape {
        let q = QUANTA_PER_MU;
        Shape::rect(GridRect::new(GridPoint::new(x0 * q, y0 * q), GridPoint::new(x1 * q, y1 * q)), &s.map().unwrap().meta().limits).unwrap()
    }

    /// What the canvas's path selects with `shape`: its index of the shape's bounds and the query,
    /// each on a meter of [`allowance`]; the ids inside and unchecked, and each meter's spending.
    fn canvas(s: &Session, shape: &Shape) -> (Vec<u64>, Vec<u64>, u64, u64) {
        let cancel = CancelToken::new();
        let inputs = Inputs::of_session(s).unwrap();
        let mut build = Work::new(allowance(), &cancel, &NoProgress);
        let index = HitIndex::build(&inputs, shape.bounds().unwrap(), &mut build).unwrap();
        let mut query = Work::new(allowance(), &cancel, &NoProgress);
        let w = index.within(&inputs, shape, None, &mut Extents::new(), &mut query).unwrap().unwrap();
        let ids = |hits: &mut dyn Iterator<Item = &Hit>| hits.map(|h| h.object.raw()).collect();
        (ids(&mut w.inside.iter()), ids(&mut w.unchecked.iter().map(|(h, _)| h)), build.spent(), query.spent())
    }

    fn agent(s: &mut Session, b: [i64; 4]) -> (Vec<u64>, Vec<u64>) {
        let out = call(s, "object.within", json!({ "box": b }));
        let ids = |k: &str| out[k].as_array().unwrap().iter().map(|o| o["id"].as_u64().unwrap()).collect();
        (ids("objects"), ids("unchecked"))
    }

    // Ruling 3 of V2b2's review: the index build and the query each have an allowance of their
    // own, in `object.within` as on the canvas, so at an allowance holding each but not both they
    // answer in full and alike, and just short of the query they leave out the same, named.
    #[test]
    fn object_within_and_the_canvas_agree_at_the_allowance_boundary() {
        let (mut s, near, realm) = two_isles();
        // Round the near island: the realm is drawn inside it there, so it is drawn whole, and
        // found reaching the far island.
        let b = [-100, -100, 300, 300];
        let shape = boxed(&s, b);
        let (inside, unchecked, build, query) = canvas(&s, &shape);
        assert_eq!((inside, unchecked), (vec![near], vec![]));
        assert!(query > build, "the query, which draws the realm whole, costs more: {query} against {build}");
        ALLOWANCE.set(Some(query));
        let at = canvas(&s, &shape);
        assert_eq!((at.0.clone(), at.1.clone()), (vec![near], vec![]), "each fits its own allowance");
        assert_eq!(agent(&mut s, b), (at.0, at.1), "object.within answers as the canvas");
        ALLOWANCE.set(Some(query - 1));
        let short = canvas(&s, &shape);
        assert_eq!((short.0.clone(), short.1.clone()), (vec![near], vec![realm]), "one step short, the realm is left out, named");
        assert_eq!(agent(&mut s, b), (short.0, short.1), "and object.within leaves out the same");
        ALLOWANCE.set(None);
    }

    // M5c: a cancel while a candidate is drawn whole stops the query; a refusal there leaves only
    // that candidate out.
    #[test]
    fn a_cancel_during_the_whole_build_stops_the_query() {
        let (s, near, realm) = two_isles();
        let shape = boxed(&s, [-100, -100, 5300, 300]);
        let cancel = CancelToken::new();
        let inputs = Inputs::of_session(&s).unwrap();
        let index = HitIndex::build(&inputs, shape.bounds().unwrap(), &mut Work::new(allowance(), &cancel, &NoProgress)).unwrap();
        let query = |injected: Option<DeriveError>| {
            WHOLE.set(injected);
            let found = index.within(&inputs, &shape, None, &mut Extents::new(), &mut Work::new(allowance(), &cancel, &NoProgress));
            WHOLE.set(None);
            found
        };
        assert!(query(None).unwrap().unwrap().inside.iter().any(|h| h.object.raw() == realm), "drawn whole, the realm is inside");
        assert_eq!(query(Some(DeriveError::Cancelled)), Err(DeriveError::Cancelled));
        let refused = query(Some(DeriveError::OverBudget { max: 1 })).unwrap().unwrap();
        assert!(refused.inside.iter().any(|h| h.object.raw() == near) && refused.unchecked.iter().any(|(h, _)| h.object.raw() == realm));
    }
}
