//! The samples of a stored outline and their displacement before validation: pieces, walks along
//! a ring, junctions, normals, clearance and the index of the pieces by cell.

use super::*;

use fantasymapcraft_brush_model::outline::{OutlineChunk, RingNode};

use super::rings::DetailedChunk;

/// An owner made ready: its amplitude, its noise at the level of detail and its sample step.
pub(super) struct Prep {
    pub(super) amp: f64,
    pub(super) fractal: Fractal,
    /// 0 for a smooth or silent owner: one step per piece.
    pub(super) step: f64,
    pub(super) kept: u8,
}

/// One owner over part of one stored edge, with the field it is drawn with (`style`, its slot).
pub(super) struct Piece {
    pub(super) a: GridPoint,
    pub(super) b: GridPoint,
    pub(super) len: f64,
    pub(super) style: usize,
    pub(super) owner: Owner,
}

impl Piece {
    pub(super) fn at(&self, offset: f64) -> [f64; 2] {
        let t = if self.len > 0.0 { offset / self.len } else { 0.0 };
        [self.a.x as f64 + (self.b.x - self.a.x) as f64 * t, self.a.y as f64 + (self.b.y - self.a.y) as f64 * t]
    }

    pub(super) fn steps(&self, step: f64) -> u64 {
        if step > 0.0 { ((self.len / step).ceil() as u64).max(1) } else { 1 }
    }
}

pub(super) struct Sample {
    pub(super) pos: [f64; 2],
    /// The stored grid point, at the start of a piece.
    pub(super) vertex: Option<GridPoint>,
    /// The displacement before validation.
    pub(super) disp: [f64; 2],
}

/// A stretch of a stored ring the derivation reads (P1b-O4c-b2): the whole ring (`stored`), or a
/// run of its chunks in ring order. Its pieces are numbered as in the whole ring (`base` is the
/// number of `pieces[0]`, of `total`), so whatever reads along it reads what a whole ring gives,
/// and a read past its ends is a miss ([`Work::missed`]).
pub(super) struct RingData<'a> {
    /// The stored ring, for a stretch that is the whole ring: borrowed, or a copy read from the
    /// outline's chunks.
    pub(super) stored: Option<std::borrow::Cow<'a, Ring>>,
    /// The ring's place in the outline (in a whole derivation, its place among the rings read).
    pub(super) id: u32,
    pub(super) polygon: usize,
    pub(super) ring: usize,
    pub(super) pieces: Vec<Piece>,
    /// The number in the whole ring of `pieces[0]`, and how many pieces the whole ring has.
    pub(super) base: usize,
    pub(super) total: usize,
    /// The whole ring's length; infinite for a stretch of a ring shown to be long enough that no
    /// sample's normal is shortened by it.
    pub(super) perimeter: f64,
    pub(super) samples: Vec<Sample>,
    /// The stored ring as the outline holds it, and its chunks in order (none for a ring not read
    /// from an outline, in this module's own tests).
    pub(super) node: Option<Arc<RingNode>>,
    pub(super) chunks: Vec<ChunkData>,
    /// For a stretch that runs across the ring's start (not from it), the place in `samples` of the
    /// ring's first sample, where the ring's emission starts.
    pub(super) seam: Option<usize>,
}

impl RingData<'_> {
    /// Whether it is the whole ring.
    pub(super) fn whole(&self) -> bool {
        self.stored.is_some()
    }

    /// The piece numbered `g` in the whole ring; `None`, and a miss, outside the stretch.
    pub(super) fn piece(&self, g: usize, work: &Work) -> Option<&Piece> {
        let n = self.total;
        if n == 0 {
            return None;
        }
        let local = (g % n + n - self.base % n) % n;
        let p = self.pieces.get(local);
        if p.is_none() {
            work.missed.set(true);
        }
        p
    }
}

/// A stored chunk of a ring, as the derivation reads it: the chunk, the vertex after its last,
/// the range of the stretch's pieces on its edges and of its samples, its place in the ring, the
/// derived chunk the derivation before made of it, and whether its samples are worked out again
/// (`work`) or read from that one.
pub(super) struct ChunkData {
    pub(super) stored: Arc<OutlineChunk>,
    pub(super) next: GridPoint,
    pub(super) pieces: std::ops::Range<usize>,
    pub(super) samples: std::ops::Range<usize>,
    pub(super) index: usize,
    pub(super) old: Option<Arc<DetailedChunk>>,
    pub(super) work: bool,
}

/// Each owner's place among the fields: one, or, for an owner whose edge changes along it (shore
/// tips), one per distinct style of its runs, found by the source segment a span names.
#[derive(Default)]
pub(super) struct Slots {
    one: BTreeMap<Owner, usize>,
    runs: BTreeMap<Owner, Vec<(u32, usize)>>,
}

impl Slots {
    pub(super) fn contains(&self, owner: &Owner) -> bool {
        self.one.contains_key(owner) || self.runs.contains_key(owner)
    }

    pub(super) fn insert_one(&mut self, owner: Owner, slot: usize) {
        self.one.insert(owner, slot);
    }

    /// `runs`: each run's first source segment and slot, the first segments increasing.
    pub(super) fn insert_runs(&mut self, owner: Owner, runs: Vec<(u32, usize)>) {
        self.runs.insert(owner, runs);
    }

    /// The slot of `owner`'s edge at its source segment `segment`: 0 for an owner without one. A
    /// segment before an owner's first run (which a tip table never has: its first run is at 0)
    /// takes the first run's slot, as `EdgeStyles::at` takes the first run's style.
    pub(super) fn of(&self, owner: &Owner, segment: u32) -> usize {
        match self.runs.get(owner) {
            Some(runs) => runs.get(runs.partition_point(|&(first, _)| first <= segment).saturating_sub(1)).map_or(0, |&(_, slot)| slot),
            None => self.one.get(owner).copied().unwrap_or(0),
        }
    }
}

/// The pieces of the edges of `chunk`, whose last edge runs to `next`: one per owner span, in
/// order, each with its slot in `slots` (its owner's, or its owner's run's at the span's source
/// segment; 0 for an owner without one). The ring's pieces are its chunks' pieces in order.
pub(super) fn chunk_pieces(chunk: &OutlineChunk, next: GridPoint, slots: &Slots, out: &mut Vec<Piece>) {
    let (points, spans) = (chunk.points(), chunk.spans());
    let mut at = 0usize;
    for k in 0..points.len() {
        let b = points.get(k + 1).copied().unwrap_or(next);
        // The next edge's first span starts at its first vertex; none of this edge's spans can.
        let end = match points.get(k + 1) {
            Some(_) => spans.iter().skip(at + 1).position(|s| s.from == b).map_or(spans.len(), |p| at + 1 + p),
            None => spans.len(),
        };
        let owned = spans.get(at..end).unwrap_or(&[]);
        at = end;
        for (i, span) in owned.iter().enumerate() {
            let (a, b) = (span.from, owned.get(i + 1).map_or(b, |n| n.from));
            let owner = span.interval.owner;
            let style = slots.of(&owner, span.interval.segment);
            out.push(Piece { a, b, len: (dot(a, b, b) as f64).sqrt(), style, owner });
        }
    }
}

fn step_from(n: usize, i: usize, forward: bool) -> usize {
    if n == 0 {
        0
    } else if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }
}

/// The point `dist` along the ring from offset `off` of piece `i`.
fn walk(ring: &RingData<'_>, mut i: usize, mut off: f64, mut dist: f64, forward: bool, work: &Work) -> [f64; 2] {
    for _ in 0..=ring.total {
        let Some(p) = ring.piece(i, work) else { break };
        let room = if forward { p.len - off } else { off };
        if dist <= room {
            return p.at(if forward { off + dist } else { off - dist });
        }
        if !work.take(1) {
            break;
        }
        dist -= room;
        i = step_from(ring.total, i, forward);
        off = if forward { 0.0 } else { ring.piece(i, work).map_or(0.0, |p| p.len) };
    }
    ring.piece(i, work).map_or([0.0; 2], |p| p.at(off))
}

/// The nearest change of owner within `reach` along the ring: its distance and the other owner.
fn junction(ring: &RingData<'_>, i: usize, off: f64, reach: f64, forward: bool, work: &Work) -> Option<(f64, usize)> {
    let own = ring.piece(i, work)?;
    let mut d = if forward { own.len - off } else { off };
    let mut j = i;
    for _ in 0..ring.total {
        if d >= reach || !work.take(1) {
            return None;
        }
        j = step_from(ring.total, j, forward);
        let q = ring.piece(j, work)?;
        if q.style != own.style {
            return Some((d, q.style));
        }
        d += q.len;
    }
    None
}

/// How many further pieces start within `dist` along the ring.
fn reached(ring: &RingData<'_>, i: usize, off: f64, dist: f64, forward: bool, work: &Work) -> usize {
    let mut d = ring.piece(i, work).map_or(0.0, |p| if forward { p.len - off } else { off });
    let (mut j, mut count) = (i, 0);
    while d < dist && count < ring.total && work.take(1) {
        j = step_from(ring.total, j, forward);
        count += 1;
        d += ring.piece(j, work).map_or(0.0, |p| p.len);
    }
    count
}

fn unit(v: [f64; 2]) -> Option<[f64; 2]> {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    (len > 0.0 && len.is_finite()).then(|| [v[0] / len, v[1] / len])
}

fn distance(p: [f64; 2], a: GridPoint, b: GridPoint) -> f64 {
    let (ax, ay) = (a.x as f64, a.y as f64);
    let (ex, ey) = (b.x as f64 - ax, b.y as f64 - ay);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 0.0 { (((p[0] - ax) * ex + (p[1] - ay) * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (p[0] - (ax + t * ex), p[1] - (ay + t * ey));
    (qx * qx + qy * qy).sqrt()
}

pub(super) struct Geometry<'a> {
    pub(super) rings: Vec<RingData<'a>>,
    pub(super) prep: Vec<Prep>,
    pub(super) size: CellSize,
    /// Pieces by the cells their bounds touch.
    pub(super) index: BTreeMap<CellId, Vec<IndexEntry>>,
    /// Half of `l_j`.
    pub(super) fade: f64,
    /// The owner of each entry of `prep`.
    pub(super) owners: Vec<Owner>,
}

/// A sample's displacement before validation, and what it is made of.
pub(super) struct Shift {
    /// The smoothed outward unit normal; `None` where nothing is displaced.
    pub(super) normal: Option<[f64; 2]>,
    /// The cross-faded sum of the fields along the normal, before the limit.
    pub(super) raw: f64,
    pub(super) limit: f64,
    pub(super) disp: [f64; 2],
    /// The weights of the fields: the sample's own owner, the next along the ring, the one before.
    pub(super) parts: [(f64, usize); 3],
}

/// The cells a segment can touch, sorted: those of its bounds when they are a thin band, else
/// those of its two halves, so a long slanted edge costs its length and not its bounds' area.
/// `None` when there are more than `room` (counted before any is listed, and before the cells two
/// halves share are counted once).
pub(super) fn cells_along(size: CellSize, p: GridPoint, q: GridPoint, room: u64) -> Option<Vec<CellId>> {
    fn collect(size: CellSize, p: GridPoint, q: GridPoint, room: u64, out: &mut Vec<CellId>) -> Option<()> {
        let range = size.cells_of(grow(GridRect::new(p, q), 1));
        let (wide, high) = (range.max.x.abs_diff(range.min.x), range.max.y.abs_diff(range.min.y));
        if wide.min(high) <= 1 || p.x.abs_diff(q.x).max(p.y.abs_diff(q.y)) <= 2 {
            let cells = (u128::from(wide) + 1) * (u128::from(high) + 1);
            if cells + out.len() as u128 > u128::from(room) {
                return None;
            }
            out.extend(range.iter());
        } else {
            let mid = |a: i64, b: i64| i64::try_from((i128::from(a) + i128::from(b)).div_euclid(2)).unwrap_or(a);
            let m = GridPoint::new(mid(p.x, q.x), mid(p.y, q.y));
            collect(size, p, m, room, out)?;
            collect(size, m, q, room, out)?;
        }
        Some(())
    }
    let mut out = Vec::new();
    collect(size, p, q, room, &mut out)?;
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// A piece in the index: its ring's place, its number in the ring, and its ends.
#[derive(Clone, Copy)]
pub(super) struct IndexEntry {
    pub(super) ring: u32,
    pub(super) piece: u32,
    pub(super) a: GridPoint,
    pub(super) b: GridPoint,
}

/// The pieces of whole rings by the cells they touch; refused over the index budget.
pub(super) fn index_pieces(rings: &[RingData<'_>], size: CellSize, cap: u64) -> Result<BTreeMap<CellId, Vec<IndexEntry>>, BrushError> {
    index_entries(rings.iter().flat_map(|ring| (0u32..).zip(&ring.pieces).map(move |(j, p)| IndexEntry { ring: ring.id, piece: j, a: p.a, b: p.b })), size, cap)
}

/// `entries` by the cells they touch, in the order given; refused over the index budget.
pub(super) fn index_entries(entries: impl Iterator<Item = IndexEntry>, size: CellSize, cap: u64) -> Result<BTreeMap<CellId, Vec<IndexEntry>>, BrushError> {
    let mut index: BTreeMap<CellId, Vec<IndexEntry>> = BTreeMap::new();
    let mut count = 0u64;
    for e in entries {
        let cells = cells_along(size, e.a, e.b, cap.saturating_sub(count)).ok_or(BrushError::TooManyEdgeCells { cap })?;
        count = count.saturating_add(cells.len() as u64);
        for cell in cells {
            index.entry(cell).or_default().push(e);
        }
    }
    Ok(index)
}

pub(super) fn cell_of(size: CellSize, pos: [f64; 2]) -> CellId {
    size.cell_of(GridPoint::new(pos[0].floor() as i64, pos[1].floor() as i64))
}

impl Geometry<'_> {
    /// The displacement before validation of the sample at offset `off` of piece `pi` of ring `ri`.
    pub(super) fn step_of(&self, piece: &Piece) -> f64 {
        self.prep.get(piece.style).map_or(0.0, |s| s.step)
    }

    /// `pi` is the piece's place in the stretch `ri`.
    pub(super) fn displace(&self, ri: usize, pi: usize, off: f64, pos: [f64; 2], work: &Work) -> Shift {
        let mut zero = Shift { normal: None, raw: 0.0, limit: 0.0, disp: [0.0; 2], parts: [(0.0, 0); 3] };
        let Some(ring) = self.rings.get(ri) else { return zero };
        let Some(own) = ring.pieces.get(pi) else { return zero };
        // Its number in the whole ring.
        let pi = (ring.base + pi) % ring.total.max(1);
        let weigh = |j: Option<(f64, usize)>| j.map(|(e, style)| (0.5 * (1.0 - e / self.fade), style));
        let (next, prev) = (weigh(junction(ring, pi, off, self.fade, true, work)), weigh(junction(ring, pi, off, self.fade, false, work)));
        let (next, prev) = (next.unwrap_or((0.0, own.style)), prev.unwrap_or((0.0, own.style)));
        let parts = [(1.0 - next.0 - prev.0, own.style), next, prev];
        zero.parts = parts;
        let (mut d, mut amp) = (0.0, 0.0f64);
        for (w, style) in parts {
            if let Some(p) = self.prep.get(style)
                && w > 0.0
                && p.amp > 0.0
            {
                amp = amp.max(p.amp);
                d += w * p.amp * p.fractal.at(pos[0], pos[1]);
            }
        }
        if d == 0.0 || !d.is_finite() {
            return zero;
        }
        let mut h = LAMBDA_AMPS * amp / 2.0;
        if ring.perimeter < 4.0 * h {
            h = ring.perimeter / 4.0;
        }
        let (before, after) = (walk(ring, pi, off, h, false, work), walk(ring, pi, off, h, true, work));
        let Some(chord) = unit([after[0] - before[0], after[1] - before[1]]) else { return zero };
        let mut limit = f64::INFINITY;
        if let (Some(tm), Some(tp)) = (unit([pos[0] - before[0], pos[1] - before[1]]), unit([after[0] - pos[0], after[1] - pos[1]])) {
            let turn = ((tp[0] - tm[0]) * (tp[0] - tm[0]) + (tp[1] - tm[1]) * (tp[1] - tm[1])).sqrt();
            if turn > 0.0 {
                limit = CURVATURE_FRACTION * h / turn;
            }
        }
        let rho = RHO_C_AMPS * amp;
        limit = limit.min(CLEARANCE_FRACTION * self.clearance(ri, pi, off, pos, rho, work));
        let limited = d.clamp(-limit, limit);
        // The region is on one side of every ring: this is the outward normal.
        Shift { normal: Some([-chord[1], chord[0]]), raw: d, limit, disp: [-chord[1] * limited, chord[0] * limited], parts }
    }

    /// The distance from `pos` to the nearest piece that is not adjacent to it, at most `rho`
    /// (`pi` the piece's number in the whole ring).
    fn clearance(&self, ri: usize, pi: usize, off: f64, pos: [f64; 2], rho: f64, work: &Work) -> f64 {
        let Some(ring) = self.rings.get(ri) else { return rho };
        let n = ring.total;
        let along = ADJACENT_RHO * rho;
        let (ahead, behind) = (reached(ring, pi, off, along, true, work), reached(ring, pi, off, along, false, work));
        let (lo, hi) = (cell_of(self.size, [pos[0] - rho, pos[1] - rho]), cell_of(self.size, [pos[0] + rho, pos[1] + rho]));
        let mut nearest = rho;
        for cell in (CellRange { min: lo, max: hi }).iter() {
            let Some(list) = self.index.get(&cell) else { continue };
            if !work.take(list.len()) {
                return nearest;
            }
            for e in list {
                let j = e.piece as usize;
                if e.ring == ring.id && ((j + n - pi) % n <= ahead || (pi + n - j) % n <= behind) {
                    continue;
                }
                nearest = nearest.min(distance(pos, e.a, e.b));
            }
        }
        nearest
    }
}
