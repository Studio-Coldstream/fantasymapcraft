//! A derivation's validation as factors on the displacement before validation (land edge v2).

use super::*;

/// A derivation's validation as a field of factors on the displacement before validation (land
/// edge v2, P1): the cell factors blended as the derivation blended them for its last outline
/// (halvings and the cells its checks zeroed), or 0 everywhere when it gave the stored outline back
/// whole. A host's displaced edge near the pen multiplies its displacement by it, so it carries
/// the validation the result has seen and meets the result's validated edge where both stand on the
/// same outline. The stored rings given back as stored ([`EdgeStats::rings_kept`]) are kept too: a
/// piece of outline that lies on one of them takes the factor 0 ([`EdgeFactors::piece_factor`]),
/// as the derivation gave that whole ring back undisplaced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdgeFactors {
    log2: u32,
    /// The corners whose factor is below 1 (each the smallest of its four cells); 1 elsewhere.
    corners: Arc<BTreeMap<CellId, f64>>,
    all_zero: bool,
    /// The stored rings given back as stored, sorted.
    kept: KeptRings,
    /// Their edges by the cells they meet (built once per result), or `None` past
    /// [`MAX_KEPT_ENTRIES`] entries.
    kept_index: Arc<Option<KeptIndex>>,
}

/// The kept rings' edges by the cells their bounds meet.
type KeptIndex = BTreeMap<CellId, Vec<(GridPoint, GridPoint)>>;

/// The most entries the index of the kept rings' edges may have (an edge is listed in every cell
/// its bounds meet); past it a host draws the frame without the factors ([`EdgeFactors::kept_flags`]).
pub const MAX_KEPT_ENTRIES: u64 = 1 << 16;
/// The most comparisons of a piece with a kept edge one classification of a frame's pieces may
/// make ([`EdgeFactors::kept_flags`]); past it a host draws the frame without the factors.
pub const MAX_KEPT_WORK: u64 = 1 << 22;

/// The index of `rings`' edges by the cells of side `2^log2` their bounds meet; `None` past
/// [`MAX_KEPT_ENTRIES`] entries (counted before any is listed).
fn kept_index(rings: &[Arc<Ring>], log2: u32) -> Option<KeptIndex> {
    let size = CellSize::new(log2).ok()?;
    let mut entries = 0u64;
    for (a, b) in rings.iter().flat_map(|r| r.edges()) {
        let r = size.cells_of(GridRect::new(a, b));
        let n = (r.max.x.saturating_sub(r.min.x).saturating_add(1)).saturating_mul(r.max.y.saturating_sub(r.min.y).saturating_add(1));
        entries = entries.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if entries > MAX_KEPT_ENTRIES {
            return None;
        }
    }
    let mut cells = KeptIndex::new();
    for (a, b) in rings.iter().flat_map(|r| r.edges()) {
        for c in size.cells_of(GridRect::new(a, b)).iter() {
            cells.entry(c).or_default().push((a, b));
        }
    }
    Some(cells)
}

/// Whether `a` and `b` both lie on the segment `p → q`: collinear and within it, exact in `i128`
/// (all four points within one ring's bounds, so the products fit).
fn on_edge(p: GridPoint, q: GridPoint, a: GridPoint, b: GridPoint) -> bool {
    let within = |x: GridPoint| {
        let cross = (i128::from(q.x) - i128::from(p.x)) * (i128::from(x.y) - i128::from(p.y))
            - (i128::from(q.y) - i128::from(p.y)) * (i128::from(x.x) - i128::from(p.x));
        cross == 0 && GridRect::new(p, q).contains(x)
    };
    within(a) && within(b)
}

impl EdgeFactors {
    /// The factor at a map position in quanta: as the derivation's last outline took it at a
    /// sample's stored position.
    pub fn at(&self, pos: [f64; 2]) -> f64 {
        if self.all_zero {
            return 0.0;
        }
        if self.corners.is_empty() {
            return 1.0;
        }
        let Ok(size) = CellSize::new(self.log2) else { return 1.0 };
        let c = cell_of(size, pos);
        let k = |x: i64, y: i64| self.corners.get(&CellId { x, y }).copied().unwrap_or(1.0);
        let k = [k(c.x, c.y), k(c.x + 1, c.y), k(c.x, c.y + 1), k(c.x + 1, c.y + 1)];
        let side = size.side() as f64;
        let (fx, fy) = ((pos[0] - c.x as f64 * side) / side, (pos[1] - c.y as f64 * side) / side);
        let low = k[0] + fx * (k[1] - k[0]);
        let high = k[2] + fx * (k[3] - k[2]);
        (low + fy * (high - low)).clamp(0.0, 1.0)
    }

    /// The corners whose factor is below 1, with it: corner `(x, y)` is the low end of cell
    /// `(x, y)`, at `(x, y) · 2^cell_log2` quanta.
    pub fn corners(&self) -> impl Iterator<Item = (CellId, f64)> + '_ {
        self.corners.iter().map(|(c, f)| (*c, *f))
    }

    /// How many corners are below 1.
    pub fn len(&self) -> usize {
        self.corners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.corners.is_empty() && !self.all_zero
    }

    /// The side of a cell is `2^cell_log2` quanta.
    pub fn cell_log2(&self) -> u32 {
        self.log2
    }

    /// Whether the factor is 0 everywhere (the stored outline was given back whole).
    pub fn all_zero(&self) -> bool {
        self.all_zero
    }

    /// The stored rings the derivation gave back as stored, each shared with the derivations that
    /// kept it too.
    pub fn kept_rings(&self) -> &[Arc<Ring>] {
        &self.kept
    }

    /// Whether the piece of outline from `a` to `b` lies on a ring given back as stored: both its
    /// ends on one edge of it (exact, in integers). Through the index: the kept edges in the cell
    /// of `a`; without one (past [`MAX_KEPT_ENTRIES`]), every kept ring.
    pub fn on_kept_ring(&self, a: GridPoint, b: GridPoint) -> bool {
        if self.kept.is_empty() {
            return false;
        }
        match (self.kept_index.as_ref(), CellSize::new(self.log2)) {
            (Some(index), Ok(size)) => index.get(&size.cell_of(a)).is_some_and(|edges| edges.iter().any(|&(p, q)| on_edge(p, q, a, b))),
            _ => on_rings(self.kept.iter().map(|r| &**r), a, b),
        }
    }

    /// Which of a frame's `pieces` lie on a ring given back as stored, each classified once
    /// through the index, every comparison with a kept edge counted: `None` when the index was
    /// not built (past [`MAX_KEPT_ENTRIES`]) or the comparisons pass `max_work`. A host then
    /// draws the frame without the factors, and says so (`gpu`: `RegionReport::factored`).
    pub fn kept_flags(&self, pieces: impl IntoIterator<Item = (GridPoint, GridPoint)>, max_work: u64) -> Option<Vec<bool>> {
        let pieces = pieces.into_iter();
        if self.kept.is_empty() {
            return Some(pieces.map(|_| false).collect());
        }
        let (Some(index), Ok(size)) = (self.kept_index.as_ref(), CellSize::new(self.log2)) else { return None };
        let mut work = 0u64;
        let mut out = Vec::new();
        for (a, b) in pieces {
            let edges = index.get(&size.cell_of(a)).map_or(&[][..], Vec::as_slice);
            work = work.saturating_add(edges.len() as u64);
            if work > max_work {
                return None;
            }
            out.push(edges.iter().any(|&(p, q)| on_edge(p, q, a, b)));
        }
        Some(out)
    }

    /// Factors with `kept` rings given back as stored and no reduced cell, in cells of side
    /// `2^log2` (tests of the index).
    #[cfg(test)]
    pub(crate) fn with_kept(log2: u32, kept: Vec<Ring>) -> EdgeFactors {
        let kept: Vec<Arc<Ring>> = kept.into_iter().map(Arc::new).collect();
        let index = kept_index(&kept, log2);
        EdgeFactors { log2, corners: Arc::default(), all_zero: false, kept: Arc::new(kept), kept_index: Arc::new(index) }
    }

    /// The factor of a sample at `pos` on the piece from `a` to `b`: 0 on a ring given back as
    /// stored, else [`EdgeFactors::at`].
    pub fn piece_factor(&self, a: GridPoint, b: GridPoint, pos: [f64; 2]) -> f64 {
        if self.on_kept_ring(a, b) { 0.0 } else { self.at(pos) }
    }
}

/// Whether the segment from `a` to `b` lies on an edge of one of `rings`: both ends on the same
/// edge, collinear and within it. Exact in `i128` for coordinates within [`Limits`].
pub fn on_rings<'r>(rings: impl IntoIterator<Item = &'r Ring>, a: GridPoint, b: GridPoint) -> bool {
    let within = |p: GridPoint, q: GridPoint, x: GridPoint| {
        let cross = (i128::from(q.x) - i128::from(p.x)) * (i128::from(x.y) - i128::from(p.y))
            - (i128::from(q.y) - i128::from(p.y)) * (i128::from(x.x) - i128::from(p.x));
        cross == 0 && GridRect::new(p, q).contains(x)
    };
    rings.into_iter().filter(|r| r.bounds().contains(a) && r.bounds().contains(b)).any(|r| r.edges().any(|(p, q)| within(p, q, a) && within(p, q, b)))
}

impl Detailed {
    /// This derivation's validation as factors on a displacement before validation (see
    /// [`EdgeFactors`]).
    pub fn factors(&self) -> EdgeFactors {
        let c = &self.cache;
        let Ok(size) = CellSize::new(c.cell_log2) else { return EdgeFactors::default() };
        let field = Field::new(size, &c.halvings, &c.zeroed);
        let mut corners = BTreeMap::new();
        let mut cells = Vec::new();
        c.halvings.visit(&mut |cell, _| cells.push(cell));
        c.zeroed.0.visit(&mut |cell, _| cells.push(cell));
        for cell in cells {
            for (x, y) in [(cell.x, cell.y), (cell.x + 1, cell.y), (cell.x, cell.y + 1), (cell.x + 1, cell.y + 1)] {
                let f = field.corner(x, y);
                if f < 1.0 {
                    corners.insert(CellId { x, y }, f);
                }
            }
        }
        let index = if c.kept.is_empty() { None } else { kept_index(&c.kept, c.cell_log2) };
        EdgeFactors {
            log2: c.cell_log2,
            corners: Arc::new(corners),
            all_zero: self.stats.stored_fallback,
            kept: Arc::clone(&c.kept),
            kept_index: Arc::new(index),
        }
    }
}
