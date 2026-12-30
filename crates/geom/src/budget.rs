//! What a boolean operation may be given. The sweep finds every crossing of the inputs' segments,
//! and two segments can only cross where their bounds overlap. The pairs of overlapping bounds
//! are counted before the sweep, exactly and in O(n log n), and past the budget the operation is
//! refused as [`crate::GeomError::TooComplex`]: one compact self-crossing ring could otherwise make
//! millions of crossings.
//!
//! The engine's working memory is bounded from the same input before it runs (#271), and refused
//! past [`BooleanBudget::max_bytes`] as [`crate::GeomError::TooMuchMemory`]:
//!
//! `bytes ≤ BYTES_PER_EDGE · n + BYTES_PER_MARK · M + BYTES_PER_REPEAT · R + BYTES_PER_FRAGMENT · F + BYTES_PER_SITE · S`
//!
//! - `n`: the input edges.
//! - `M`: the crossing marks the engine's first split round keeps, an upper bound counted on the
//!   segments it builds ([`engine_segments`]: its input filter, which joins edges through
//!   straight-through vertices) with its own exact test, pair by pair ([`sweep_within`]; two a pair where
//!   that would read too much).
//! - `R`: the repeats it pushes before removing them, in its column layout: a pair's marks once
//!   per column both segments reach, and once more at a column's border.
//! - `F`: the fragments of that layout, which it uses above [`FRAGMENT_MIN_SEGMENTS`] segments:
//!   one per segment and column it reaches ([`Columns`]).
//! - `S`: the near misses (#276), counted in the same sweep: an endpoint within a quantum or two of
//!   a segment it is not on, or a crossing that near a third segment ([`sweep_within`] defines
//!   them).
//!
//! What the engine holds is a fixed size per segment after the split (an input edge, or a piece a
//! mark cut off), per mark pushed, per fragment, or per output vertex (at most one per segment),
//! so each term is linear in what it counts; the fragment and repeat terms are the ones that are
//! not linear in `n`: about `n·√n` for edges as long as the input is wide. The layout mirrors
//! `i_overlay` 9.2.0 (`split/grid_layout.rs`, `split/solver_fragment.rs`) and the sizes its
//! dependencies `i_tree` 0.20.0 and `i_key_sort` 0.12.0 give, which is why those versions are
//! pinned. The constants are the sizes of the engine's and geom's structures on a 64-bit target,
//! with `Vec` doubling.
//!
//! **The rounds after the first.** The engine splits in rounds: it marks every crossing, cuts the
//! segments there, and goes round again while any crossing of the round was rounded to the grid
//! (off the lattice), with a snap radius that starts at one quantum and grows by √2 each round,
//! with no limit on the rounds. A rounded crossing turns the pieces it cuts by less than a
//! quantum, so a later round can only cut where a segment comes that near another away from the
//! crossings they share. Where an input has no near miss, the second round makes no mark and the
//! first round's terms are the whole bound: **proven** ([`sweep_within`] gives the argument). Where it
//! has near misses, their later rounds are not bounded by any argument here: `S` charges each
//! [`BYTES_PER_SITE`], **measured, not proven** (#276, owner decision D137): on near-collinear
//! stacks of slivers, where each near miss is cut again and again along its whole stretch,
//! the peaks of the current finite guards (10, 16 and 22 slivers of heights one to three; 20 of heights one
//! to six) pass the other terms by less than 55 B a near miss; the allowance is over 5.8 times
//! that. Random triangles, the hostile seeds and brush bodies, which
//! have near misses too, stayed within the other terms. The margins of `BYTES_PER_MARK` cover the later rounds of
//! dense crossings, measured too: at most 1.5 % of the first round's marks, on random triangles.
//! The memory tests (`crates/testkit/tests/geom_memory`) check the bound on coasts, brush bodies,
//! long edges, crossing edges and near-miss stacks, in each of the engine's split solvers, capped
//! and uncapped.
//!
//! Where counting the near misses would read more than twice the pairs' work (dense sliver
//! stacks within a few quanta of each other), `S` is taken as
//! infinite: the bound saturates and any cap refuses the operation. For the memory corpus this
//! starts at 24 slivers (heights 1–3 or 1–6). Staggered-100/200 count 3,180/6,380
//! sites. Inputs whose crossings are all on the lattice incur no crossing near-miss reads:
//! triples are considered only if one of their segments carries a rounded mark.
//!
//! Without a byte cap ([`DEFAULT_MAX_BYTES`]) nothing is counted, so a caller that sets none pays
//! nothing for the bound; [`crate::boolean_bound`] counts it for a caller that reserves, and a
//! counted operation ([`crate::boolean_counted`], #673) for its run's [`crate::Account`].
//!
//! Adapted from storytold/vectorcraft 1759064, `crates/pathops/src/budget.rs` (MIT OR
//! Apache-2.0; notices in `third_party/vectorcraft/`): the boxes are integer grid rectangles
//! instead of `f64` ones, so the signed-zero and total-order handling is gone, and the segments
//! are ring edges instead of Bézier segments.

use crate::{GeomError, GridPoint, GridRect};

/// Most pairs of segments whose bounds overlap that one boolean operation accepts by default.
/// Neighbouring edges of a ring always overlap at their shared vertex; a coast of a few hundred
/// thousand vertices overlaps a few times per edge, far below this.
pub const DEFAULT_MAX_SEGMENT_PAIRS: usize = 1 << 22;

/// Most vertices (each loop counting at least one) that one boolean operation accepts by default:
/// about 4 million, which bounds the memory the operation prepares before its sweep.
pub const DEFAULT_MAX_VERTICES: usize = 1 << 22;

/// Most bytes of working memory one boolean operation may need by default: no cap. Within the
/// default vertex and pair caps, the edge and mark terms of the bound come to at most about 2.4 GB,
/// but the fragment term of edges as long as the input is wide can reach hundreds of GB on
/// hostile input; any finite default would refuse operations that succeed today wherever the
/// memory is there. A caller that reserves memory before it runs (the engine) sets its
/// reservation here, or asks for the bound first ([`crate::boolean_bound`]).
pub const DEFAULT_MAX_BYTES: u64 = u64::MAX;

/// Bytes of the bound per input edge: the engine's segment (24 B, its `Vec` up to twice its
/// length), its link, end, node, fill and output vertex in the graph (about 100 B), and geom's
/// output: canonical rings and the pairing rule (about 50 B a vertex). The counting before the
/// engine runs, under a cap (the edges' bounds, the pair sweeps' events and trees, the segments
/// and the mark sweep: at most about 200 B an edge, measured; and the sweep's list of the places
/// two segments meet, for the near misses, 40 B for each segment there, at most 160 B a mark with `Vec` doubling), is
/// freed before the engine
/// allocates, and fits in this term and the mark term; [`crate::boolean_bound`] allocates it
/// before a caller can have reserved anything, so a caller reserves these terms first.
pub const BYTES_PER_EDGE: u64 = 224;

/// Bytes of the bound per crossing mark the first split round keeps: the mark (`LineMark<i32>`:
/// an index and a point, 16 B; its `Vec` up to twice its length, and the sort buffer of as many),
/// the piece it cuts off (a 24 B segment and the graph's link, end, node and output vertex for
/// it), in the column layout the 40 B fragment a piece adds when a later round reserves a column
/// for its `counts + marks`, and the snapping rounds' share. Measured: at most about 130 B a mark,
/// on crossing bars.
pub const BYTES_PER_MARK: u64 = 176;

/// Bytes of the bound per repeat of a mark in the column layout, pushed before the engine removes
/// repeats: the `LineMark` (16 B) in a `Vec` up to twice its length, and its place in the sort
/// buffer as long as that `Vec` (16 B).
pub const BYTES_PER_REPEAT: u64 = 48;

/// Bytes of the bound per fragment of the engine's column layout: 40 B a fragment (`Fragment<i32>`:
/// an index, a rectangle and a segment), its column's `Vec` reserved again, up to twice, in later
/// rounds.
pub const BYTES_PER_FRAGMENT: u64 = 80;

/// Bytes of the bound per near miss (#276), for the marks the engine's later rounds can make there
/// (a mark, the piece it cuts and its place in the graph each time a piece is cut again): measured,
/// not proven. On near-collinear stacks of 10 to 60 slivers 20,000 to 1,000,000 quanta long, one to
/// twenty high and one to thirty apart, the peak passed the bound's other terms by up to 144 B a
/// near miss; this is 2.2 times the most (the [module](self) docs).
pub const BYTES_PER_SITE: u64 = 320;

/// `i_overlay` 9.2.0 splits more than this many segments in a column layout (`Solver::
/// MIN_FRAGMENT_COUNT`), whatever strategy it is given.
pub const FRAGMENT_MIN_SEGMENTS: u64 = 32_000;

/// The budget of one boolean operation. The limits are checked before anything sized by the input
/// is allocated: the vertex count by counting, the edge pairs after that, then the working memory
/// they bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BooleanBudget {
    /// Most vertices of all inputs together, each loop counting at least one.
    pub max_vertices: usize,
    /// Most pairs of edges whose bounds overlap (touching counts).
    pub max_segment_pairs: usize,
    /// Most bytes of working memory a boolean's engine may need, by the bound
    /// ([`crate::boolean_bound`]); [`DEFAULT_MAX_BYTES`] is no cap, and the bound is not counted
    /// at all. [`crate::grow`] applies it to the union after its outline, not to the outline.
    pub max_bytes: u64,
    /// Most bytes of working memory [`crate::grow`]'s outline may need, by its own bound
    /// ([`crate::grow_bound`]), a different and far looser one than a boolean's (it bounds
    /// segments the engine makes itself: measured 400× to 11,000× the outline's peak), so a cap of
    /// its own: a caller that reserves a boolean's memory in `max_bytes` does not refuse ordinary
    /// halos by it. [`DEFAULT_MAX_BYTES`] is no cap, and nothing is counted.
    pub max_outline_bytes: u64,
}

impl Default for BooleanBudget {
    fn default() -> Self {
        Self {
            max_vertices: DEFAULT_MAX_VERTICES,
            max_segment_pairs: DEFAULT_MAX_SEGMENT_PAIRS,
            max_bytes: DEFAULT_MAX_BYTES,
            max_outline_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

/// What one boolean operation's working memory is bounded by: its input edges, the crossing marks
/// of the engine's first split round and their repeats in its column layout, that layout's
/// fragments (zero when it does not use one), and the near misses where later rounds can cut
/// again. See the [module](self) docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BooleanBound {
    /// Input edges (each loop as many as its vertices).
    pub edges: u64,
    /// Pairs of the engine's segments whose bounds overlap (touching counts).
    pub pairs: u64,
    /// The marks the engine's first split round can keep: on its segments, one per end of a
    /// segment inside another, two per proper crossing ([`sweep_within`]); or two per pair,
    /// where counting them would read more than the pairs allow.
    pub marks: u64,
    /// The marks it can push again before it removes repeats: in its column layout, a pair is tested
    /// in every column both segments reach, and once more at a column's border.
    pub repeats: u64,
    /// Fragments of the engine's column layout, or zero.
    pub fragments: u64,
    /// Near misses (#276): places where a segment passes within a quantum or two of an endpoint or
    /// a crossing it is not part of, where the engine's later rounds can cut pieces again
    /// (`u64::MAX` where the sweep gave up counting them, so the bound saturates).
    pub sites: u64,
}

impl BooleanBound {
    /// The bound in bytes, saturating.
    pub fn bytes(&self) -> u64 {
        BYTES_PER_EDGE
            .saturating_mul(self.edges)
            .saturating_add(BYTES_PER_MARK.saturating_mul(self.marks))
            .saturating_add(BYTES_PER_REPEAT.saturating_mul(self.repeats))
            .saturating_add(BYTES_PER_FRAGMENT.saturating_mul(self.fragments))
            .saturating_add(BYTES_PER_SITE.saturating_mul(self.sites))
    }

    /// An **estimate**, not a proven bound, of how many vertices the result has, saturating: every
    /// input edge, the first split round's marks, and one more vertex per near miss. The later
    /// rounds can cut a near miss again and again (this module's docs: their terms are
    /// measured, not proven), so a result can have more. For a caller that reserves the result's
    /// size before the engine runs and charges any excess after; what bounds the operation itself
    /// is the budget it is checked against before its engine runs ([`crate::boolean()`]).
    pub fn vertex_estimate(&self) -> u64 {
        self.edges.saturating_add(self.marks).saturating_add(self.sites)
    }

    /// `Ok` if the bound is within `budget.max_bytes`.
    pub(crate) fn within(&self, budget: &BooleanBudget) -> Result<(), GeomError> {
        let needed = self.bytes();
        if needed > budget.max_bytes { Err(GeomError::TooMuchMemory { needed, cap: budget.max_bytes }) } else { Ok(()) }
    }
}

/// `Ok` if `loops` hold at most `budget.max_vertices` vertices, each loop counting at least one.
/// Counts without allocating, and stops as soon as the count passes the budget.
pub(crate) fn within_vertices<'a>(loops: impl IntoIterator<Item = &'a [GridPoint]>, budget: &BooleanBudget) -> Result<(), GeomError> {
    let mut count = 0usize;
    for l in loops {
        count = count.saturating_add(l.len().max(1));
        if count > budget.max_vertices {
            return Err(GeomError::TooManyVertices { cap: budget.max_vertices });
        }
    }
    Ok(())
}

/// The bounds of every edge of `loops`, each loop closed (a loop of one vertex is one edge).
pub(crate) fn edge_boxes<'a>(loops: impl IntoIterator<Item = &'a [GridPoint]>) -> Vec<GridRect> {
    loops.into_iter().flat_map(|l| l.iter().zip(l.iter().cycle().skip(1)).map(|(&p, &q)| GridRect::new(p, q))).collect()
}

/// How the engine prepares a loop's points before it makes segments of them
/// (`IntOverlayOptions::preserve_input_collinear`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputPoints {
    /// Straight-through vertices are dropped, and their edges joined (`boolean`, `from_loops`).
    DropCollinear,
    /// Only vertices where the loop turns back on itself are dropped (the restricted path).
    KeepCollinear,
}

/// One segment the engine builds: its operand, its ends from the lesser (by x, then y), and
/// whether its loop ran from that end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    operand: usize,
    a: GridPoint,
    b: GridPoint,
    forward: bool,
}

impl Segment {
    /// The segment from `p` to `q` of operand `operand`, its ends ordered as the engine orders them.
    pub(crate) fn new(operand: usize, p: GridPoint, q: GridPoint) -> Segment {
        let forward = (p.x, p.y) < (q.x, q.y);
        let (a, b) = if forward { (p, q) } else { (q, p) };
        Segment { operand, a, b, forward }
    }
}

/// The segments the engine builds of `operands`' loops: the points of each loop filtered as
/// `i_overlay` 9.2.0 filters them (`segm/build.rs`, `build_segments_with_filter`), so a vertex
/// straight through between the last point kept and the next is dropped and its edges are one
/// segment; with [`InputPoints::KeepCollinear`], only one where the loop turns straight back.
/// Adapted from that function (MIT, `i_overlay` 9.2.0): the same walk, the same closing pass over
/// the first two points kept.
pub(crate) fn engine_segments(operands: &[&[&[GridPoint]]], points: InputPoints) -> Vec<Segment> {
    let include = |p0: GridPoint, p1: GridPoint, p2: GridPoint| {
        let (ax, ay) = (i128::from(p1.x) - i128::from(p0.x), i128::from(p1.y) - i128::from(p0.y));
        let (bx, by) = (i128::from(p1.x) - i128::from(p2.x), i128::from(p1.y) - i128::from(p2.y));
        ax * by - ay * bx != 0 || (points == InputPoints::KeepCollinear && ax * bx + ay * by < 0)
    };
    let mut out = Vec::new();
    for (operand, loops) in operands.iter().enumerate() {
        for l in loops.iter() {
            let mut push = |p: GridPoint, q: GridPoint| out.push(Segment::new(operand, p, q));
            let mut it = l.iter().copied();
            let Some(mut p0) = it.next() else { continue };
            let Some(mut p1) = it.find(|&p| p != p0) else { continue };
            let q0 = p0;
            for p2 in &mut it {
                if include(p0, p1, p2) {
                    p0 = p1;
                    p1 = p2;
                    break;
                }
                p1 = p2;
            }
            let q1 = p0;
            for p2 in it.chain([q0, q1]) {
                if !include(p0, p1, p2) {
                    p1 = p2;
                    continue;
                }
                push(p0, p1);
                p0 = p1;
                p1 = p2;
            }
            if p1 != p0 {
                push(p0, p1);
            }
        }
    }
    out
}

/// The bound of an operation on `operands` (each a list of loops) with `edges` input edges, its
/// points prepared as `points`, to be compared with `cap` bytes (`u64::MAX`: none). Its own working
/// memory: the segments (48 B each) and their bounds for the pair count (about 100 B a segment with
/// the sweep's events and trees), then the mark sweep (about 100 B a segment), freed before it
/// returns; within [`BYTES_PER_EDGE`]; and the near misses' list of meetings, within the mark term
/// as far as it is kept: only while the bound counted so far is within `cap` ([`sweep_within`]),
/// so a bound past the cap is refused without that list passing it.
pub(crate) fn bound_of(operands: &[&[&[GridPoint]]], edges: u64, points: InputPoints, cap: u64) -> BooleanBound {
    segments_bound(&engine_segments(operands, points), edges, cap)
}

/// [`bound_of`] of the engine's `segments` themselves, with `edges` input edges: its working memory
/// as [`bound_of`]'s, the segments aside.
pub(crate) fn segments_bound(segments: &[Segment], edges: u64, cap: u64) -> BooleanBound {
    let pairs = {
        let boxes: Vec<GridRect> = segments.iter().map(|s| GridRect::new(s.a, s.b)).collect();
        overlap_pairs(&boxes, usize::MAX).unwrap_or(u64::MAX)
    };
    let columns = Columns::of(segments);
    let fragments = columns.fragments(segments);
    // Reading the pairs again to test them reads about as many entries as there are pairs; past
    // eight times as many (and a few per segment), counting is given up for two marks a pair.
    let n = u64::try_from(segments.len()).unwrap_or(u64::MAX);
    let work = pairs.saturating_add(n).saturating_mul(8);
    let fixed = BYTES_PER_EDGE.saturating_mul(edges).saturating_add(BYTES_PER_FRAGMENT.saturating_mul(fragments));
    let counted = sweep_within(segments, &columns, work, if cap == u64::MAX { u64::MAX } else { cap.saturating_sub(fixed) });
    let (marks, repeats) = counted.marks.unwrap_or_else(|| {
        let marks = pairs.saturating_mul(2);
        (marks, columns.repeats(marks, pairs, columns.all()))
    });
    BooleanBound { edges, pairs, marks, repeats, fragments, sites: counted.sites.unwrap_or(u64::MAX) }
}

/// The engine's column layout (`split/grid_layout.rs`) as far as the bound needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Columns {
    /// No layout: at most [`FRAGMENT_MIN_SEGMENTS`] segments, or an x-range under 4 quanta.
    None,
    /// Columns of `2^power` quanta from `min_x`, at least as narrow as the engine's and aligned
    /// with them; `all` of them.
    Grid { min_x: i64, power: u32, all: u64 },
    /// A layout whose range may be narrower than the segments' (an end of it held only by segments
    /// that could cancel): every segment is taken to reach all `all` columns the engine can make.
    Any { all: u64 },
}

impl Columns {
    /// The layout of `segments`. The engine cuts its segments' x-range into columns of
    /// `2^power` quanta from its least x, `power = ⌊log₂ extent⌋ − ⌊⌊log₂ n⌋ / 2⌋` (at least 1),
    /// so about √n columns, above [`FRAGMENT_MIN_SEGMENTS`] of them. Its segments are these once it
    /// has merged coincident ones (and dropped those whose windings cancel), so at most as many:
    /// its columns are as wide or wider, aligned at the same least x where it keeps a segment at
    /// both ends of the range, each a whole number of these. A segment it keeps there is one with
    /// no segment of its operand running back along it; where none reaches an end, its range and
    /// columns may be narrower, up to `2^(⌊⌊log₂ n⌋/2⌋ + 1)` of them.
    pub(crate) fn of(segments: &[Segment]) -> Columns {
        let n = u64::try_from(segments.len()).unwrap_or(u64::MAX);
        if n <= FRAGMENT_MIN_SEGMENTS {
            return Columns::None;
        }
        let (Some(min_x), Some(max_x)) = (segments.iter().map(|s| s.a.x).min(), segments.iter().map(|s| s.b.x).max()) else { return Columns::None };
        let extent = max_x.saturating_sub(min_x);
        if extent < 4 {
            return Columns::None;
        }
        let max_power = n.ilog2() >> 1;
        let all = 1u64 << (max_power + 1);
        if !kept_at(segments, |s| s.a.x == min_x) || !kept_at(segments, |s| s.b.x == max_x) {
            return Columns::Any { all };
        }
        let log = extent.ilog2();
        let power = if log > max_power { log - max_power } else { 1 };
        Columns::Grid { min_x, power, all: u64::try_from(extent >> power).unwrap_or(u64::MAX).saturating_add(1) }
    }

    /// Every column the engine can make, or zero without a layout.
    fn all(&self) -> u64 {
        match *self {
            Columns::None => 0,
            Columns::Grid { all, .. } | Columns::Any { all } => all,
        }
    }

    /// The first and last column a segment reaches, as `GridLayout::index` and
    /// `FragmentBuffer::add_segment` give them: from the column of its lesser x to that of the last
    /// quantum it covers.
    fn span(&self, s: &Segment) -> Option<(u64, u64)> {
        let Columns::Grid { min_x, power, .. } = *self else { return None };
        let column = |x: i64| u64::try_from(x.saturating_sub(min_x) >> power).unwrap_or(u64::MAX);
        Some((column(s.a.x), column(s.b.x.saturating_sub(1).max(s.a.x))))
    }

    /// The fragments the engine's first round makes of `segments`: one per segment and column it
    /// reaches.
    pub(crate) fn fragments(&self, segments: &[Segment]) -> u64 {
        match *self {
            Columns::None => 0,
            Columns::Any { all } => u64::try_from(segments.len()).unwrap_or(u64::MAX).saturating_mul(all),
            Columns::Grid { .. } => segments.iter().filter_map(|s| self.span(s)).map(|(i0, i1)| i1 - i0 + 1).fold(0, u64::saturating_add),
        }
    }

    /// The repeats `marks` marks of one pair (or of `pairs` pairs together) can make when the pair
    /// shares `shared` columns: `bin_split` tests a pair in every column where both segments have a
    /// fragment, pushing its marks each time, and `on_border_split` one more for an upright segment
    /// on a column's border; `apply` removes the repeats only after sorting them all.
    fn repeats(&self, marks: u64, pairs: u64, shared: u64) -> u64 {
        match self {
            Columns::None => 0,
            _ => marks.saturating_mul(shared.max(1).saturating_sub(1)).saturating_add(pairs),
        }
    }

    /// The columns both `e` and `f` reach, at least one: the engine's are as many or fewer.
    fn shared(&self, e: &Segment, f: &Segment) -> u64 {
        match (self, self.span(e), self.span(f)) {
            (Columns::Grid { .. }, Some((e0, e1)), Some((f0, f1))) => (e1.min(f1) + 1).saturating_sub(e0.max(f0)).max(1),
            (Columns::Any { all }, _, _) => *all,
            _ => 1,
        }
    }
}

/// Whether the engine surely keeps a segment `at` an end of the range: one with no segment of its
/// operand between the same two points the other way (which could cancel it when merged).
fn kept_at(segments: &[Segment], at: impl Fn(&Segment) -> bool) -> bool {
    type Key = (usize, i64, i64, i64, i64, bool);
    let key = |s: &Segment, forward: bool| -> Key { (s.operand, s.a.x, s.a.y, s.b.x, s.b.y, forward) };
    let mut ends: Vec<Key> = segments.iter().filter(|s| at(s)).map(|s| key(s, s.forward)).collect();
    ends.sort_unstable();
    ends.dedup();
    let mut reversed: Vec<Key> = segments.iter().map(|s| key(s, !s.forward)).filter(|k| ends.binary_search(k).is_ok()).collect();
    reversed.sort_unstable();
    reversed.dedup();
    ends.iter().any(|e| reversed.binary_search(e).is_err())
}

/// How far beyond a segment's bounds the sweep looks for near misses, in quanta: past both widths
/// below.
const NEAR_REACH: i64 = 3;

/// An endpoint nearer a segment than this (squared, quanta²) is a near miss: past `1 + √½`, the
/// farthest a crossing the engine's first round rounds, or snaps to an end within its radius of one
/// quantum, moves a segment off its line.
pub(crate) const NEAR_VERTEX: u128 = 3;

/// A crossing (its rounded point) nearer a third segment than this (squared, quanta²) is a
/// near miss: `√2` between the original parts, plus `√½` for rounding the measured point.
/// The squared threshold is 6 for margin; `distance2` floors, admitting distances below √7.
pub(crate) const NEAR_CROSSING: u128 = 6;

/// What one sweep over the engine's segments counts: the first round's marks and repeats, or
/// `None` once it read more than its work; and the near misses, or `None` once it read more than
/// twice that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sweep {
    pub(crate) marks: Option<(u64, u64)>,
    pub(crate) sites: Option<u64>,
}

/// The marks and repeats of [`sweep`], for the tests.
#[cfg(test)]
pub(crate) fn first_round_marks(segments: &[Segment], columns: &Columns, work: u64) -> Option<(u64, u64)> {
    sweep(segments, columns, work).marks
}

/// What a sweep in x has open, by its least and greatest y: held by how high each is, to a power of two, and in order of its least y.
/// What is near a range is looked for among those of each height, no farther below it than that height. So beside one as high as a whole
/// straight coast, the chain of short ones up that coast is still read a few at a time: looked for by the greatest height of all, every
/// one of them was read for every other, and the counting gave up on a few thousand of them.
#[derive(Default)]
struct Open(std::collections::BTreeMap<u32, std::collections::BTreeSet<(i64, usize)>>);

impl Open {
    /// The bits the height of `lo` to `hi` takes.
    fn bits((lo, hi): (i64, i64)) -> u32 {
        i64::BITS - hi.saturating_sub(lo).leading_zeros()
    }

    fn insert(&mut self, at: (i64, i64), i: usize) {
        self.0.entry(Open::bits(at)).or_default().insert((at.0, i));
    }

    fn remove(&mut self, at: (i64, i64), i: usize) {
        if let std::collections::btree_map::Entry::Occupied(mut of) = self.0.entry(Open::bits(at)) {
            of.get_mut().remove(&(at.0, i));
            if of.get().is_empty() {
                of.remove();
            }
        }
    }

    /// Those that may reach `lo` to `hi`, each with its least y: every one that does, and few that end below it.
    fn near(&self, (lo, hi): (i64, i64)) -> impl Iterator<Item = (i64, usize)> + '_ {
        self.0.iter().flat_map(move |(&bits, of)| {
            // The greatest height of so many bits.
            let tallest = 1i64.checked_shl(bits).map_or(i64::MAX, |h| h.wrapping_sub(1));
            of.range((lo.saturating_sub(tallest), 0)..=(hi, usize::MAX)).copied()
        })
    }
}

/// The crossing marks the engine's first split round keeps on `segments`, at most, and the repeats
/// it pushes before removing them (in its column layout `columns`), or `None` once the sweep has
/// read more than `work` entries; and the near misses (#276), or `None` once it has read more than
/// twice that.
///
/// The engine (`split/cross_solver.rs`) tests the pairs of segments whose bounds overlap with
/// exact orientations and marks, for a pair, each end of one that lies inside the other, or both
/// where they cross inside each other: so a pair makes two marks at most, none where they only
/// share an end. Each pair of the engine's segments is tested here the same way, exactly; merging
/// coincident segments can only remove marks. A sweep in x keeps the open segments ([`Open`]); a segment
/// is tested against those near its own range. The same sweep reads each segment's bounds grown by [`NEAR_REACH`]
/// for the near-miss tests; the marks are counted on the pairs whose bounds touch, as before, and
/// the near misses are charged to a work of their own.
///
/// A near miss is one of:
/// - an endpoint of one segment whose floored squared distance to another is at most
///   [`NEAR_VERTEX`], and that it is neither on nor an end of, whatever the segments do;
/// - a crossing, on or off the lattice, whose rounded point has floored squared distance at
///   most [`NEAR_CROSSING`] to a third segment that crosses or touches one
///   of the two and does not pass exactly through it, counted on each of the two it meets,
///   provided at least one of the three segments carries a rounded mark.
///
/// Why an input without one needs no more than the first round: a third segment near a
/// crossing that neither crosses nor touches one of its two comes nearest that one at an end of one
/// of them, so it is a near miss of the first kind. Where there is no near miss, no crossing of the first
/// round has an end within its snap radius (one quantum of the rounded point, `1 + √½` of the
/// crossing), so it snaps none; every piece it cuts lies within `√½` of the part of its segment
/// between the piece's two marks, and those marks keep their order along the segment. Two pieces
/// can then cross in the second round only where their segments' parts come within `√2` of each
/// other without crossing there: at an end of one part, which is an endpoint or a crossing of a
/// third segment within `√2`, a near miss. This includes lattice crossings: although that end
/// stays on its segment, the other end of its piece may move. At least one of the three
/// segments must carry a rounded mark: otherwise their pieces are exact sub-segments and
/// cannot acquire a new crossing. This flag concerns every mark on each segment, not just
/// the two meetings in this triple, so a rounded far end still includes a lattice near end.
/// So the second round makes no mark and the engine stops.
///
/// Under a cap, the list of meetings the near misses are counted from is kept only while the mark
/// and repeat terms of what the sweep has met so far are within `room` bytes (`u64::MAX`: always).
/// Each pair it lists holds at least one mark, and the list's 80 B a pair (160 B with `Vec`
/// doubling) is within the mark term, so the list stays within `room`; past it, the bound is
/// already past its cap, and its near misses are counted no further (a lower bound).
pub(crate) fn sweep_within(segments: &[Segment], columns: &Columns, work: u64, room: u64) -> Sweep {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let reach = NEAR_REACH;
    let mut order: Vec<usize> = (0..segments.len()).collect();
    order.sort_unstable_by_key(|&i| segments.get(i).map(|s| (s.a.x, s.a.y, s.b.x, s.b.y)));
    let (mut open, mut closing) = (Open::default(), BinaryHeap::<Reverse<(i64, usize)>>::new());
    let (mut read, mut marks, mut repeats) = (0u64, 0u64, 0u64);
    let (near_work, mut near_read, mut sites) = (work.saturating_mul(2), 0u64, 0u64);
    let mut counting_marks = true;
    // The places where two segments meet, per segment: (segment, place along it, other, point).
    let mut anchors: Vec<(u32, i64, u32, GridPoint)> = Vec::new();
    // One byte per segment, within BYTES_PER_EDGE; a rounded mark can move either adjacent piece.
    let mut rounded_segments = vec![false; segments.len()];
    // The pairs listed so far (at least one mark each), and whether the list is still kept.
    let (mut met, mut listing) = (0u64, true);
    // Indices fit in 32 bits below any vertex cap that fits in memory; past it, nothing is counted.
    if u32::try_from(segments.len()).is_err() {
        return Sweep { marks: None, sites: None };
    }
    let index = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
    // Giving up on the near misses gives up on the marks too: the count so far is partial.
    let gave_up = Sweep { marks: None, sites: None };
    for &i in &order {
        let Some(s) = segments.get(i) else { continue };
        let (lo, hi) = (s.a.y.min(s.b.y), s.a.y.max(s.b.y));
        // Segments that end more than twice the reach before this one begins are closed; the
        // marks only read those that touch it.
        while let Some(&Reverse((end, j))) = closing.peek() {
            if end.saturating_add(2 * reach) >= s.a.x {
                break;
            }
            closing.pop();
            if let Some(o) = segments.get(j) {
                open.remove((o.a.y.min(o.b.y), o.a.y.max(o.b.y)), j);
            }
        }
        for (olo, j) in open.near((lo.saturating_sub(2 * reach), hi.saturating_add(2 * reach))) {
            near_read += 1;
            if near_read > near_work {
                return gave_up;
            }
            let Some(o) = segments.get(j) else { continue };
            let ohi = o.a.y.max(o.b.y);
            let touches = o.b.x >= s.a.x && olo <= hi;
            if touches && counting_marks {
                read += 1;
                if read > work {
                    counting_marks = false;
                }
            }
            if ohi.saturating_add(2 * reach) < lo {
                continue;
            }
            near_vertices(o, s, &mut sites);
            near_vertices(s, o, &mut sites);
            if !(touches && ohi >= lo) {
                continue;
            }
            let m = pair_marks((o.a, o.b), (s.a, s.b));
            if m > 0 && counting_marks {
                marks += m;
                repeats = repeats.saturating_add(columns.repeats(m, 1, columns.shared(o, s)));
            }
            if m > 0 && listing {
                met += 1;
                listing = BYTES_PER_MARK.saturating_mul(met.max(marks)).saturating_add(BYTES_PER_REPEAT.saturating_mul(repeats)) <= room;
            }
            if m > 0
                && listing
                && let Some((p, rounded)) = meeting(o, s)
            {
                if rounded {
                    rounded_segments[i] = true;
                    rounded_segments[j] = true;
                }
                anchors.push((index(j), along(o, p), index(i), p));
                anchors.push((index(i), along(s, p), index(j), p));
            }
        }
        open.insert((lo, hi), i);
        closing.push(Reverse((s.b.x, i)));
    }
    // Split each segment's meetings into two sorted windows, rounded other segments first.
    // If neither s nor w carries a rounded mark, read only the rounded-t window. Filtering
    // before the window reads avoids charging crossing near-miss work on lattice-only inputs.
    let rounded = |i: u32| rounded_segments.get(i as usize).copied().unwrap_or(false);
    anchors.sort_unstable_by_key(|a| (a.0, !rounded(a.2), a.1));
    for list in anchors.chunk_by(|a, b| a.0 == b.0) {
        let Some(&(si, ..)) = list.first() else { continue };
        let Some(s) = segments.get(si as usize) else { continue };
        let split = list.partition_point(|a| rounded(a.2));
        let (moved, exact) = list.split_at(split);
        for &(_, at, wi, _) in list {
            let Some(w) = segments.get(wi as usize) else { continue };
            let reach = crossing_reach(s, w);
            for window in [moved, if rounded(si) || rounded(wi) { exact } else { &[] }] {
                let (from, to) = (window.partition_point(|a| a.1 < at.saturating_sub(reach)), window.partition_point(|a| a.1 <= at.saturating_add(reach)));
                for &(_, _, ti, p) in window.get(from..to).unwrap_or(&[]) {
                    near_read += 1;
                    if near_read > near_work {
                        return gave_up;
                    }
                    if ti == wi || distance2(p, w) > NEAR_CROSSING {
                        continue;
                    }
                    if segments.get(ti as usize).and_then(|t| crossing_on(s, t, w)) != Some(true) {
                        sites += 1;
                    }
                }
            }
        }
    }
    Sweep { marks: counting_marks.then_some((marks, repeats)), sites: Some(sites) }
}

/// [`sweep_within`] without a cap, for the tests.
#[cfg(test)]
pub(crate) fn sweep(segments: &[Segment], columns: &Columns, work: u64) -> Sweep {
    sweep_within(segments, columns, work, u64::MAX)
}

/// Counts the endpoints of `q` that are near misses of `p` into `sites`.
fn near_vertices(p: &Segment, q: &Segment, sites: &mut u64) {
    if p.a == p.b {
        return;
    }
    let (lo, hi) = (p.a.y.min(p.b.y), p.a.y.max(p.b.y));
    for v in [q.a, q.b] {
        if v == p.a || v == p.b || v.x < p.a.x - 2 || v.x > p.b.x + 2 || v.y < lo - 2 || v.y > hi + 2 {
            continue;
        }
        let d = distance2(v, p);
        if d <= NEAR_VERTEX && !(d == 0 && cross(p.a, p.b, v) == 0) {
            *sites += 1;
        }
    }
}

/// The squared distance from `p` to the segment `s`, rounded down (so a near miss is counted up to
/// a whole quantum² past its width, never short of it).
fn distance2(p: GridPoint, s: &Segment) -> u128 {
    let (dx, dy) = (i128::from(s.b.x) - i128::from(s.a.x), i128::from(s.b.y) - i128::from(s.a.y));
    let (vx, vy) = (i128::from(p.x) - i128::from(s.a.x), i128::from(p.y) - i128::from(s.a.y));
    let (t, len) = (vx * dx + vy * dy, dx * dx + dy * dy);
    if t <= 0 || len == 0 {
        return (vx * vx + vy * vy).unsigned_abs();
    }
    if t >= len {
        let (wx, wy) = (i128::from(p.x) - i128::from(s.b.x), i128::from(p.y) - i128::from(s.b.y));
        return (wx * wx + wy * wy).unsigned_abs();
    }
    let c = (dx * vy - dy * vx).unsigned_abs();
    c.saturating_mul(c) / len.unsigned_abs()
}

/// Where `p`, a point within `s`'s bounds, lies along `s`: `(p − s.a)·(s.b − s.a)`, which fits in
/// an `i64` for coordinates within the engine's `±2³⁰`.
fn along(s: &Segment, p: GridPoint) -> i64 {
    let v = (i128::from(p.x) - i128::from(s.a.x)) * (i128::from(s.b.x) - i128::from(s.a.x))
        + (i128::from(p.y) - i128::from(s.a.y)) * (i128::from(s.b.y) - i128::from(s.a.y));
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX })
}

/// Where `s` and `t`, not collinear, meet (cross or touch), rounded to the nearest lattice point,
/// and whether the engine rounds it there (they cross inside each other off the lattice); `None`
/// where they do not meet or are collinear.
fn meeting(s: &Segment, t: &Segment) -> Option<(GridPoint, bool)> {
    let (e0, e1) = (cross(s.a, s.b, t.a).signum(), cross(s.a, s.b, t.b).signum());
    let (f0, f1) = (cross(t.a, t.b, s.a).signum(), cross(t.a, t.b, s.b).signum());
    if (e0 == 0 && e1 == 0) || (e0 == e1 && e0 != 0) || (f0 == f1 && f0 != 0) {
        return None;
    }
    // A touch: the end that lies on the other.
    for (o, p) in [(e0, t.a), (e1, t.b), (f0, s.a), (f1, s.b)] {
        if o == 0 {
            return Some((p, false));
        }
    }
    let (rx, ry) = (i128::from(s.b.x) - i128::from(s.a.x), i128::from(s.b.y) - i128::from(s.a.y));
    let (qx, qy) = (i128::from(t.b.x) - i128::from(t.a.x), i128::from(t.b.y) - i128::from(t.a.y));
    let (wx, wy) = (i128::from(t.a.x) - i128::from(s.a.x), i128::from(t.a.y) - i128::from(s.a.y));
    let (den, num) = (rx * qy - ry * qx, wx * qy - wy * qx);
    if den == 0 {
        return None;
    }
    // The point is s.a + r·num/den; each coordinate rounded to the nearest, halves up.
    let round = |n: i128| {
        let (n, d) = if den < 0 { (-n, -den) } else { (n, den) };
        let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
        (q + i128::from(2 * r >= d), r == 0)
    };
    let ((ox, ex), (oy, ey)) = (round(rx * num), round(ry * num));
    let at = |a: i64, o: i128| i64::try_from(i128::from(a) + o).unwrap_or(a);
    Some((GridPoint::new(at(s.a.x, ox), at(s.a.y, oy)), !(ex && ey)))
}

/// Whether the exact crossing of `s` and `t` lies on `w`'s line; `None` where the exact arithmetic
/// would overflow.
fn crossing_on(s: &Segment, t: &Segment, w: &Segment) -> Option<bool> {
    let (rx, ry) = (i128::from(s.b.x) - i128::from(s.a.x), i128::from(s.b.y) - i128::from(s.a.y));
    let (qx, qy) = (i128::from(t.b.x) - i128::from(t.a.x), i128::from(t.b.y) - i128::from(t.a.y));
    let (wx, wy) = (i128::from(t.a.x) - i128::from(s.a.x), i128::from(t.a.y) - i128::from(s.a.y));
    let (den, num) = (rx * qy - ry * qx, wx * qy - wy * qx);
    // den·(x − w.a) = (s.a − w.a)·den + r·num.
    let (ox, oy) = (i128::from(s.a.x) - i128::from(w.a.x), i128::from(s.a.y) - i128::from(w.a.y));
    let px = ox.checked_mul(den)?.checked_add(rx.checked_mul(num)?)?;
    let py = oy.checked_mul(den)?.checked_add(ry.checked_mul(num)?)?;
    let (ux, uy) = (i128::from(w.b.x) - i128::from(w.a.x), i128::from(w.b.y) - i128::from(w.a.y));
    Some(ux.checked_mul(py)?.checked_sub(uy.checked_mul(px)?)? == 0)
}

/// How far along `s` (in [`along`]'s units) from its crossing with `w` the sweep looks for a rounded
/// crossing near `w`: `3·|s|²·|w| / |s × w|`, plus `2·|s| + 2` for the rounding, which covers the
/// `(√2 + √½) / sin θ` the argument needs. The distance test, rounded down, admits points a little
/// farther (up to `√7`), and the sweep can miss those.
fn crossing_reach(s: &Segment, w: &Segment) -> i64 {
    let (rx, ry) = (i128::from(s.b.x) - i128::from(s.a.x), i128::from(s.b.y) - i128::from(s.a.y));
    let (qx, qy) = (i128::from(w.b.x) - i128::from(w.a.x), i128::from(w.b.y) - i128::from(w.a.y));
    let (s2, w2) = ((rx * rx + ry * ry).unsigned_abs(), (qx * qx + qy * qy).unsigned_abs());
    let c = (rx * qy - ry * qx).unsigned_abs().max(1);
    let (sl, wl) = (s2.isqrt() + 1, w2.isqrt() + 1);
    let reach = s2.saturating_mul(wl).saturating_mul(3) / c + 2 * sl + 2;
    i64::try_from(reach).unwrap_or(i64::MAX)
}

/// The pairs of the things `boxes` hold that can meet, where box `i` holds `weights[i]` of them:
/// for each pair of boxes that overlap (touching counts) the product of their weights, and for
/// each box the pairs within it; or `None` once the sweep has read more than `work` entries. The
/// same sweep as [`sweep_within`]'s, over the boxes.
pub(crate) fn weighted_pairs(boxes: &[GridRect], weights: &[u64], work: u64) -> Option<u64> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let weight = |i: usize| weights.get(i).copied().unwrap_or(1);
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_unstable_by_key(|&i| boxes.get(i).map(|b| (b.min().x, b.min().y)));
    let (mut open, mut closing) = (Open::default(), BinaryHeap::<Reverse<(i64, usize)>>::new());
    let (mut read, mut pairs) = (0u64, 0u64);
    for &i in &order {
        let Some(b) = boxes.get(i) else { continue };
        let (lo, hi) = (b.min().y, b.max().y);
        while let Some(&Reverse((end, j))) = closing.peek() {
            if end >= b.min().x {
                break;
            }
            closing.pop();
            if let Some(o) = boxes.get(j) {
                open.remove((o.min().y, o.max().y), j);
            }
        }
        let w = weight(i);
        pairs = pairs.saturating_add(w.saturating_mul(w.saturating_sub(1)) / 2);
        for (_, j) in open.near((lo, hi)) {
            read += 1;
            if read > work {
                return None;
            }
            if boxes.get(j).is_some_and(|o| o.max().y >= lo) {
                pairs = pairs.saturating_add(w.saturating_mul(weight(j)));
            }
        }
        open.insert((lo, hi), i);
        closing.push(Reverse((b.max().x, i)));
    }
    Some(pairs)
}

/// The marks the engine's cross test makes for segments `e` and `f` (each from its lesser end): two
/// where they cross inside both, one where an end of one lies inside the other, none where they
/// miss or only share an end; collinear, one for each end of either strictly inside the other.
fn pair_marks(e: (GridPoint, GridPoint), f: (GridPoint, GridPoint)) -> u64 {
    let side = |p: GridPoint, q: GridPoint, r: GridPoint| cross(p, q, r).signum();
    let (e0, e1) = (side(e.0, e.1, f.0), side(e.0, e.1, f.1));
    let (f0, f1) = (side(f.0, f.1, e.0), side(f.0, f.1, e.1));
    if e0 == 0 && e1 == 0 {
        // Collinear: the ends of each strictly between the other's (ends ordered by x, then y).
        let key = |p: GridPoint| (p.x, p.y);
        let inside = |p: GridPoint, s: (GridPoint, GridPoint)| key(s.0) < key(p) && key(p) < key(s.1);
        return [inside(f.0, e), inside(f.1, e), inside(e.0, f), inside(e.1, f)].into_iter().map(u64::from).sum();
    }
    if (e0 == e1 && e0 != 0) || (f0 == f1 && f0 != 0) {
        return 0;
    }
    match [e0, e1, f0, f1].into_iter().filter(|&o| o == 0).count() {
        0 => 2,
        1 => 1,
        _ => 0,
    }
}

/// Two Fenwick trees of counts over the same slots, side by side: an update and a query of each touch the same memory.
struct Counts(Vec<[u32; 2]>);

fn fenwick_step(i: usize) -> usize {
    1 << i.trailing_zeros()
}

impl Counts {
    /// One more in slot `slot` of tree `T`, or one fewer.
    fn count<const T: usize>(&mut self, slot: u32, more: bool) {
        let mut i = slot as usize + 1;
        while let Some(c) = self.0.get_mut(i) {
            if let Some(c) = c.get_mut(T) {
                *c = if more { c.wrapping_add(1) } else { c.wrapping_sub(1) };
            }
            i += fenwick_step(i);
        }
    }

    /// The sum of tree `T`'s slots before `end`.
    fn before<const T: usize>(&self, end: usize) -> u32 {
        let (mut i, mut s) = (end.min(self.0.len().saturating_sub(1)), 0u32);
        while i > 0 {
            s = s.wrapping_add(self.0.get(i).and_then(|c| c.get(T)).copied().unwrap_or(0));
            i -= fenwick_step(i);
        }
        s
    }
}

/// The pairs of `boxes` that overlap (touching counts), or `None` past `cap`. A sweep in x keeps
/// the open boxes in two Fenwick trees over the ranks of their y extents, so this costs O(n log n) however they
/// lie, and stops as soon as the count passes `cap`. Public for a caller that reserves a boolean's
/// memory from boxes of its own before it has the edges (`engine`'s reservation of a body's union
/// from its hulls, #271b).
pub fn overlap_pairs(boxes: &[GridRect], cap: usize) -> Option<u64> {
    // An end is twice its box's place, and one more for the far one: past this many boxes they could not be held at all.
    let count = u32::try_from(boxes.len()).ok().filter(|&n| n < u32::MAX / 2)?;
    let ends = |of: fn(&GridRect) -> [i64; 2]| (0..count).zip(boxes).flat_map(move |(i, b)| [(of(b)[0], 2 * i), (of(b)[1], 2 * i + 1)]).collect::<Vec<_>>();
    // Each y extent's rank among all of them, from one sort.
    let mut sorted = ends(|b| [b.min().y, b.max().y]);
    sorted.sort_unstable();
    let mut ranks = vec![0u32; sorted.len()];
    let (mut rank, mut last) = (0u32, None);
    for &(y, end) in &sorted {
        rank += u32::from(last.is_some_and(|l| l != y));
        last = Some(y);
        if let Some(slot) = ranks.get_mut(end as usize) {
            *slot = rank;
        }
    }
    let (ranks, _) = ranks.as_chunks::<2>();
    // Starts sort before ends at the same x since touching boxes overlap.
    let mut sorted = ends(|b| [b.min().x, b.max().x]);
    sorted.sort_unstable_by_key(|&(x, end)| (x, end & 1));
    let mut open = Counts(vec![[0; 2]; rank as usize + 2]);
    let mut overlaps = 0usize;
    for (_, end) in sorted {
        let Some(&[low, high]) = ranks.get(end as usize / 2) else { continue };
        let starts = end & 1 == 0;
        if starts {
            // The open boxes that begin no higher than this one ends, but for those that end below it.
            let overlapping = open.before::<0>(high as usize + 1).wrapping_sub(open.before::<1>(low as usize));
            overlaps = overlaps.saturating_add(overlapping as usize);
            if overlaps > cap {
                return None;
            }
        }
        open.count::<0>(low, starts);
        open.count::<1>(high, starts);
    }
    u64::try_from(overlaps).ok()
}

/// `Ok` with the pairs of `boxes` that overlap, or [`GeomError::TooComplex`] past the budget.
pub(crate) fn pairs_within(boxes: &[GridRect], budget: &BooleanBudget) -> Result<u64, GeomError> {
    overlap_pairs(boxes, budget.max_segment_pairs).ok_or(GeomError::TooComplex { cap: budget.max_segment_pairs })
}

/// The cross product of `b − a` and `c − b`, exact.
fn cross(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    let (ux, uy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let (vx, vy) = (i128::from(c.x) - i128::from(b.x), i128::from(c.y) - i128::from(b.y));
    ux * vy - uy * vx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> GridRect {
        GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1))
    }

    /// Pairs of overlapping boxes are counted exactly: a grid of n crossing bars makes n² pairs.
    #[test]
    fn crossing_bars_count_as_their_pairs() {
        let bars = |n: i64| -> Vec<GridRect> {
            let across = (0..n).map(|i| rect(0, i * 2, 100, i * 2 + 1));
            let down = (0..n).map(|i| rect(i * 2, 0, i * 2 + 1, 100));
            across.chain(down).collect()
        };
        assert_eq!(overlap_pairs(&bars(10), 100), Some(100));
        assert_eq!(overlap_pairs(&bars(10), 99), None);
        // Disjoint boxes, many of them: none overlap.
        let apart: Vec<GridRect> = (0..10_000).map(|i| rect(i * 3, 0, i * 3 + 1, 1)).collect();
        assert_eq!(overlap_pairs(&apart, 0), Some(0));
        // Boxes anyhow on few lines, so that many touch, share a side or have none: as asked pair by pair.
        let mut x = 7u64;
        let mut next = |n: u64| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            i64::try_from((x >> 33) % n).unwrap()
        };
        let any: Vec<GridRect> = (0..300)
            .map(|_| {
                let (a, b) = (next(40), next(40));
                rect(a, b, a + next(6), b + next(6))
            })
            .collect();
        let each = any.iter().enumerate().map(|(i, a)| any.iter().skip(i + 1).filter(|b| a.intersects(b)).count()).sum::<usize>();
        assert_eq!(overlap_pairs(&any, each), Some(each as u64));
        assert_eq!(overlap_pairs(&any, each - 1), None);
    }

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// The engine's marks for one pair: two for a crossing, one for an end inside the other, none
    /// for a shared end or a miss, and one per end strictly inside the other when collinear.
    #[test]
    fn a_pair_makes_the_marks_the_engine_makes() {
        let e = (p(0, 0), p(10, 0));
        assert_eq!(pair_marks(e, (p(5, -5), p(5, 5))), 2, "a crossing");
        assert_eq!(pair_marks(e, (p(5, 0), p(5, 5))), 1, "an end on the other's inside");
        assert_eq!(pair_marks(e, (p(10, 0), p(12, 5))), 0, "a shared end");
        assert_eq!(pair_marks(e, (p(11, -5), p(11, 5))), 0, "a miss");
        assert_eq!(pair_marks(e, (p(5, 0), p(15, 0))), 2, "collinear, overlapping: an end inside each");
        assert_eq!(pair_marks(e, (p(2, 0), p(8, 0))), 2, "collinear, inside: both its ends");
        assert_eq!(pair_marks(e, (p(10, 0), p(20, 0))), 0, "collinear, end to end");
        assert_eq!(pair_marks(e, (p(12, 0), p(20, 0))), 0, "collinear, apart");
    }

    /// The engine's input filter: straight-through vertices are dropped and their edges joined, or
    /// with collinear points kept, only where the loop turns straight back.
    #[test]
    fn segments_are_the_engines_after_its_input_filter() {
        let ends = |s: &[Segment]| {
            let mut v: Vec<_> = s.iter().map(|s| (s.a.x, s.a.y, s.b.x, s.b.y)).collect();
            v.sort_unstable();
            v
        };
        let square = [p(0, 0), p(5, 0), p(10, 0), p(10, 10), p(0, 10)];
        let joined = engine_segments(&[&[&square[..]]], InputPoints::DropCollinear);
        assert_eq!(ends(&joined), vec![(0, 0, 0, 10), (0, 0, 10, 0), (0, 10, 10, 10), (10, 0, 10, 10)]);
        let kept = engine_segments(&[&[&square[..]]], InputPoints::KeepCollinear);
        assert_eq!(kept.len(), 5);
        let spike = [p(0, 0), p(10, 0), p(10, 10), p(10, 20), p(10, 10), p(0, 10)];
        assert_eq!(engine_segments(&[&[&spike[..]]], InputPoints::KeepCollinear).len(), 4);
        // Two loops straight through one point: their pieces only share ends there, their joined
        // segments cross (#277, P1b).
        let (one, two) = ([p(-10, 0), p(0, 0), p(10, 0), p(10, 5)], [p(0, -10), p(0, 0), p(0, 10), p(-5, 10)]);
        let loops = [&one[..], &two[..]];
        let (marks, _) = first_round_marks(&engine_segments(&[&loops], InputPoints::DropCollinear), &Columns::None, u64::MAX).unwrap();
        let (pieces, _) = first_round_marks(&engine_segments(&[&loops], InputPoints::KeepCollinear), &Columns::None, u64::MAX).unwrap();
        assert_eq!(marks, pieces + 2, "the crossing at the shared point");
    }

    /// The sweep counts what testing every pair of overlapping bounds counts, on seeded segments
    /// that cross, touch, run along each other and stand upright, and gives up past its work.
    #[test]
    fn the_sweep_counts_the_marks_of_every_pair() {
        let mut seed = 0x2710u64;
        let mut next = |m: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            i64::try_from((seed >> 33) % u64::try_from(m).unwrap_or(1)).unwrap_or(0)
        };
        for round in 0..40 {
            let size = 3 + 4 * (round % 5);
            let loops: Vec<Vec<GridPoint>> = (0..8).map(|_| (0..3 + round % 4).map(|_| p(next(size), next(size))).collect()).collect();
            let refs: Vec<&[GridPoint]> = loops.iter().map(Vec::as_slice).collect();
            let segments = engine_segments(&[refs.as_slice()], InputPoints::DropCollinear);
            let mut brute = 0;
            for (i, e) in segments.iter().enumerate() {
                for f in segments.iter().skip(i + 1) {
                    if GridRect::new(e.a, e.b).intersects(&GridRect::new(f.a, f.b)) {
                        brute += pair_marks((e.a, e.b), (f.a, f.b));
                    }
                }
            }
            assert_eq!(first_round_marks(&segments, &Columns::None, u64::MAX), Some((brute, 0)), "round {round}");
        }
        let crossing: Vec<Vec<GridPoint>> = (0..20).map(|i| vec![p(0, i), p(100, i + 50), p(0, i + 1)]).collect();
        let refs: Vec<&[GridPoint]> = crossing.iter().map(Vec::as_slice).collect();
        assert_eq!(first_round_marks(&engine_segments(&[refs.as_slice()], InputPoints::DropCollinear), &Columns::None, 10), None);
    }

    /// The near misses, counted by testing every pair and every triple of segments: each endpoint
    /// near a segment it is not on, and each crossing near a third segment that meets one of
    /// its two, on that one.
    fn brute_sites(segments: &[Segment]) -> u64 {
        let mut sites = 0;
        let mut meets: Vec<Vec<(usize, GridPoint, bool)>> = vec![Vec::new(); segments.len()];
        for (i, s) in segments.iter().enumerate() {
            for (j, t) in segments.iter().enumerate() {
                if i == j {
                    continue;
                }
                near_vertices(s, t, &mut sites);
                if GridRect::new(s.a, s.b).intersects(&GridRect::new(t.a, t.b))
                    && pair_marks((s.a, s.b), (t.a, t.b)) > 0
                    && let Some((p, rounded)) = meeting(s, t)
                {
                    meets[i].push((j, p, rounded));
                }
            }
        }
        let rounded: Vec<bool> = meets.iter().map(|list| list.iter().any(|a| a.2)).collect();
        for (si, list) in meets.iter().enumerate() {
            for &(wi, _, _) in list {
                for &(ti, p, _) in list {
                    if (rounded[si] || rounded[ti] || rounded[wi])
                        && ti != wi
                        && distance2(p, &segments[wi]) <= NEAR_CROSSING
                        && crossing_on(&segments[si], &segments[ti], &segments[wi]) != Some(true)
                    {
                        sites += 1;
                    }
                }
            }
        }
        sites
    }

    /// The sweep counts the near misses testing every pair and triple counts, on these seeded
    /// tangles of short segments and stacks of long near-collinear ones (where a rounded crossing's
    /// neighbours along a segment lie far from it); none where crossings are far from everything
    /// else; and gives up past its work. (In general it counts at least the
    /// near misses the argument needs, not every one the rounded-down distance test admits: see
    /// `crossing_reach`.)
    #[test]
    fn the_sweep_counts_the_near_misses_of_every_pair_and_triple() {
        let mut seed = 0x276u64;
        let mut next = |m: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            i64::try_from((seed >> 33) % u64::try_from(m).unwrap_or(1)).unwrap_or(0)
        };
        let mut found = 0;
        for round in 0..60 {
            let loops: Vec<Vec<GridPoint>> = if round % 2 == 0 {
                let size = 6 + 5 * (round % 7);
                (0..8).map(|_| (0..3 + round % 4).map(|_| p(next(size), next(size))).collect()).collect()
            } else {
                let length = 2_000 + 3_000 * (round % 5);
                (0..6)
                    .map(|_| {
                        let (x, h) = (next(50), 1 + next(4));
                        vec![p(x, next(3)), p(x + length, next(3)), p(x + length / 2 + next(40), h)]
                    })
                    .collect()
            };
            let refs: Vec<&[GridPoint]> = loops.iter().map(Vec::as_slice).collect();
            let segments = engine_segments(&[refs.as_slice()], InputPoints::DropCollinear);
            let brute = brute_sites(&segments);
            found += brute;
            assert_eq!(sweep(&segments, &Columns::None, u64::MAX / 4).sites, Some(brute), "round {round}");
        }
        assert!(found > 0, "no near misses in the seeded sets");
        // Crossings on the lattice, and one off it with nothing near it: no near miss.
        let bars: Vec<Vec<GridPoint>> = (0..5)
            .flat_map(|i| {
                [
                    vec![p(0, 10 * i), p(100, 10 * i), p(100, 10 * i + 3), p(0, 10 * i + 3)],
                    vec![p(10 * i, 0), p(10 * i + 3, 0), p(10 * i + 3, 100), p(10 * i, 100)],
                ]
            })
            .collect();
        let refs: Vec<&[GridPoint]> = bars.iter().map(Vec::as_slice).collect();
        assert_eq!(sweep(&engine_segments(&[refs.as_slice()], InputPoints::DropCollinear), &Columns::None, u64::MAX / 4).sites, Some(0));
        let apart = [vec![p(0, 0), p(1000, 5), p(500, 400)], vec![p(0, 11), p(1000, 1), p(500, -400)]];
        let refs: Vec<&[GridPoint]> = apart.iter().map(Vec::as_slice).collect();
        let segments = engine_segments(&[refs.as_slice()], InputPoints::DropCollinear);
        assert_eq!(sweep(&segments, &Columns::None, u64::MAX / 4).sites, Some(0));
        assert_eq!(sweep(&segments, &Columns::None, 1).sites, None);
    }

    /// A chain of short segments up a straight coast beside one as long as the whole of it, as a coast's ripples cut to a square are:
    /// each is near a few others, and what is read is in keeping with that, so nothing is given up, however long the coast.
    #[test]
    fn a_long_edge_beside_a_chain_of_short_ones_does_not_end_the_count() {
        let chain = |x: i64, n: i64| (0..n).map(move |i| segment(p(x + i % 2 * 40, i * 150), p(x + (i + 1) % 2 * 40, (i + 1) * 150)));
        for n in [100, 1000, 4000] {
            let segments: Vec<Segment> = chain(0, n).chain(chain(900, n)).chain([segment(p(500, 0), p(501, n * 150))]).collect();
            let boxes: Vec<GridRect> = segments.iter().map(|s| GridRect::new(s.a, s.b)).collect();
            let pairs = overlap_pairs(&boxes, usize::MAX).unwrap();
            let work = 8 * (pairs + segments.len() as u64);
            let counted = sweep(&segments, &Columns::None, work);
            assert_eq!(counted, sweep(&segments, &Columns::None, u64::MAX / 4), "{n}: all of it, as with no end to the reading");
            assert!(counted.sites.is_some() && counted.marks.is_some(), "{n}");
            assert_eq!(weighted_pairs(&boxes, &vec![1; boxes.len()], work), Some(pairs), "{n}");
        }
    }

    fn segment(a: GridPoint, b: GridPoint) -> Segment {
        let forward = (a.x, a.y) < (b.x, b.y);
        let (a, b) = if forward { (a, b) } else { (b, a) };
        Segment { operand: 0, a, b, forward }
    }

    /// The distance from `p` to the segment `a b`, in floating point (the oracle).
    fn oracle(p: (f64, f64), a: GridPoint, b: GridPoint) -> f64 {
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (ex, ey) = (p.0 - ax - t * dx, p.1 - ay - t * dy);
        (ex * ex + ey * ey).sqrt()
    }

    /// The near misses reach as far as the argument needs (the docs of `sweep`): every endpoint
    /// within `1 + √½` of a segment it is not on (how far the first round's crossings, rounded or
    /// snapped, can move a segment), and every third segment within `√2` of a rounded crossing of
    /// two it meets. An endpoint two quanta away or more is not one.
    #[test]
    fn near_misses_reach_as_far_as_the_first_round_moves_a_piece() {
        let s = segment(p(0, 0), p(1000, 377));
        let (mut near, mut far) = (0, 0);
        for x in 400..440 {
            for y in 145..170 {
                let v = p(x, y);
                let d = oracle((x as f64, y as f64), s.a, s.b);
                let mut sites = 0;
                near_vertices(&s, &segment(v, p(x + 3, y + 500)), &mut sites);
                if d <= 1.0 + 0.5f64.sqrt() && d > 0.0 {
                    near += 1;
                    assert_eq!(sites, 1, "{v:?} at {d}");
                } else if d >= 2.0 {
                    far += 1;
                    assert_eq!(sites, 0, "{v:?} at {d}");
                }
            }
        }
        assert!(near > 20 && far > 20, "{near} {far}");
        // A steep segment crosses s off the lattice; a third crosses s beside it, at each offset.
        let t = segment(p(500, -50), p(503, 450));
        let Some((_, true)) = meeting(&s, &t) else { panic!("the crossing is on the lattice") };
        let x = {
            let (rx, ry, qx, qy) = (1000.0, 377.0, 3.0, 500.0);
            let u = ((500.0) * qy - (-50.0) * qx) / (rx * qy - ry * qx);
            (u * rx, u * ry)
        };
        let mut counted = 0;
        for off in -40..=40 {
            let w = segment(p(470 + off, -300), p(560 + off, 700));
            let d = oracle(x, w.a, w.b);
            let sites = sweep(&[s, t, w], &Columns::None, u64::MAX / 4).sites.unwrap();
            if d <= 2.0f64.sqrt() {
                counted += 1;
                assert!(sites > 0, "offset {off} at {d}");
            }
        }
        assert!(counted > 0);
        // A third segment 1.32 from a rounded crossing, which meets only one of its two there and
        // has no endpoint near anything (#284's review): the crossing kind alone counts it.
        let (s, t, w) = (segment(p(-52, 4000), p(51, -4000)), segment(p(-936, -343), p(936, 360)), segment(p(-1556, -3688), p(1549, 3684)));
        let mut ends = 0;
        for (a, b) in [(s, t), (t, s), (s, w), (w, s), (t, w), (w, t)] {
            near_vertices(&a, &b, &mut ends);
        }
        assert_eq!(ends, 0);
        assert!(sweep(&[s, t, w], &Columns::None, u64::MAX / 4).sites.unwrap() > 0);
    }

    /// Lattice marks can bound pieces whose other ends moved: count their neighbours too.
    #[test]
    fn lattice_crossings_near_a_third_segment_are_counted() {
        let segments = [segment(p(-100, 0), p(100, 0)), segment(p(0, -100), p(0, 100)), segment(p(-100, 101), p(101, -100)), segment(p(50, -10), p(51, 10))];
        assert!(!meeting(&segments[0], &segments[1]).unwrap().1);
        assert!(meeting(&segments[0], &segments[3]).unwrap().1);
        let mut ends = 0;
        for s in &segments {
            for t in &segments {
                near_vertices(s, t, &mut ends);
            }
        }
        assert_eq!(ends, 0);
        assert_eq!(sweep(&segments[..3], &Columns::None, u64::MAX / 4).sites, Some(0));
        assert!(sweep(&segments, &Columns::None, u64::MAX / 4).sites.unwrap() > 0);
    }

    /// Own constructed coordinates: only w carries a rounded mark, far from s and t's crossing.
    #[test]
    fn a_third_segment_with_a_rounded_mark_charges_a_lattice_crossing() {
        let segments = [segment(p(-100, 0), p(100, 0)), segment(p(0, -100), p(0, 100)), segment(p(-100, 101), p(101, -100)), segment(p(40, -29), p(61, -72))];
        assert!(meeting(&segments[2], &segments[3]).unwrap().1);
        for s in &segments[..2] {
            for t in &segments {
                assert!(!meeting(s, t).is_some_and(|(_, rounded)| rounded));
            }
        }
        let mut ends = 0;
        for s in &segments {
            for t in &segments {
                near_vertices(s, t, &mut ends);
            }
        }
        assert_eq!(ends, 0);
        assert_eq!(sweep(&segments[..3], &Columns::None, u64::MAX / 4).sites, Some(0));
        // Each of the three distinct nearby crossings needs a site; duplicate orderings
        // may charge more. Counting only rounded t misses two of those crossings.
        assert!(sweep(&segments, &Columns::None, u64::MAX / 4).sites.unwrap() >= 3);
    }

    /// Own constructed coordinates: only the crossing kind can charge this near miss.
    #[test]
    fn a_crossing_more_than_two_quanta_from_a_third_segment_is_counted() {
        let (s, t, w) = (segment(p(-52, 4000), p(51, -4000)), segment(p(-936, -343), p(936, 360)), segment(p(-1568, -3707), p(1537, 3665)));
        let (point, rounded) = meeting(&s, &t).unwrap();
        assert!(rounded);
        let d = oracle((point.x as f64, point.y as f64), w.a, w.b);
        assert!(d > 2.0 && d < 2.12, "distance {d}");
        let mut ends = 0;
        for (a, b) in [(s, t), (t, s), (s, w), (w, s), (t, w), (w, t)] {
            near_vertices(&a, &b, &mut ends);
        }
        assert_eq!(ends, 0);
        assert!(sweep(&[s, t, w], &Columns::None, u64::MAX / 4).sites.unwrap() > 0);
    }

    /// The weighted pair sweep (`grow`'s bound) counts, for every pair of overlapping boxes, the
    /// product of their weights, and the pairs within each box, as testing every pair does; and
    /// gives up past its work.
    #[test]
    fn weighted_pairs_count_every_pair_of_what_the_boxes_hold() {
        let mut seed = 0x277u64;
        let mut next = |m: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            i64::try_from((seed >> 33) % u64::try_from(m).unwrap_or(1)).unwrap_or(0)
        };
        for round in 0..30 {
            let boxes: Vec<GridRect> = (0..40)
                .map(|_| {
                    let (x, y) = (next(100), next(100));
                    rect(x, y, x + next(12 + round), y + next(12))
                })
                .collect();
            let weights: Vec<u64> = (0..40).map(|_| 1 + next(5).unsigned_abs()).collect();
            let mut brute = 0;
            for (i, a) in boxes.iter().enumerate() {
                brute += weights[i] * (weights[i] - 1) / 2;
                for (j, b) in boxes.iter().enumerate().skip(i + 1) {
                    if a.intersects(b) {
                        brute += weights[i] * weights[j];
                    }
                }
            }
            assert_eq!(weighted_pairs(&boxes, &weights, u64::MAX), Some(brute), "round {round}");
        }
        let stack: Vec<GridRect> = (0..30).map(|i| rect(0, i, 10, i + 5)).collect();
        assert_eq!(weighted_pairs(&stack, &[1; 30], 10), None);
    }

    /// A serpentine of long rows, `rows` of them 8,192 quanta wide, closed by a wall at x = −1.
    fn rows(rows: i64) -> Vec<GridPoint> {
        let mut ring: Vec<GridPoint> = (0..rows).flat_map(|r| if r % 2 == 0 { [p(0, 4 * r), p(8192, 4 * r)] } else { [p(8192, 4 * r), p(0, 4 * r)] }).collect();
        ring.extend([p(-1, 4 * rows), p(-1, -1)]);
        ring
    }

    /// Above the engine's threshold, a segment counts once per column of its layout it reaches; where
    /// only segments that could cancel hold an end of the range, every segment counts every column
    /// the engine could make.
    #[test]
    fn fragments_follow_the_engines_columns() {
        // 32,002 segments, 8,193 quanta wide: columns of 2^(13 − 7) = 64.
        let ring = rows(16_000);
        let segments = engine_segments(&[&[ring.as_slice()]], InputPoints::DropCollinear);
        let columns = Columns::of(&segments);
        assert!(matches!(columns, Columns::Grid { power: 6, .. }), "{columns:?}");
        let f = columns.fragments(&segments);
        // Each long row reaches 8,192 / 64 = 128 columns, or 129; the short edges one or two.
        assert!((128 * 16_000..130 * 16_000 + 3 * 2_002).contains(&f), "{f}");
        // Fewer segments: no column layout.
        let few = rows(14_000);
        assert_eq!(Columns::of(&engine_segments(&[&[few.as_slice()]], InputPoints::DropCollinear)), Columns::None);
        // A spike out to the left is dropped by the engine's filter, so it moves no column.
        let mut spiked = ring.clone();
        spiked.splice(1..1, [p(-500, 0), p(0, 0)]);
        let spiked_segments = engine_segments(&[&[spiked.as_slice()]], InputPoints::DropCollinear);
        assert_eq!(Columns::of(&spiked_segments), columns);
        // The least x held only by a loop and its reverse, which cancel when merged: the engine's
        // range may be narrower; every segment counts all the columns it could make.
        let far = [p(-500_000, 0), p(-499_000, 0), p(-499_000, 1000)];
        let back: Vec<GridPoint> = far.iter().rev().copied().collect();
        let loops = [ring.as_slice(), &far[..], back.as_slice()];
        let segments = engine_segments(&[&loops[..]], InputPoints::DropCollinear);
        assert_eq!(Columns::of(&segments), Columns::Any { all: 1 << 8 });
        assert_eq!(Columns::of(&segments).fragments(&segments), 32_008 * (1 << 8));
    }

    /// In the column layout, a marking pair's marks repeat once per column both segments reach,
    /// and once more at a border (#277, P1a): two long crossing rows, sharing all their columns.
    #[test]
    fn marks_repeat_in_every_column_a_pair_shares() {
        let mut ring = rows(16_000);
        // A long diagonal across the first rows: it crosses each row it spans once.
        ring.splice(0..0, [p(-1, -3), p(8000, 40)]);
        let segments = engine_segments(&[&[ring.as_slice()]], InputPoints::DropCollinear);
        let columns = Columns::of(&segments);
        let (marks, repeats) = first_round_marks(&segments, &columns, u64::MAX).unwrap();
        assert!(marks > 0 && repeats > 0, "{marks} {repeats}");
        let (none, zero) = first_round_marks(&segments, &Columns::None, u64::MAX).unwrap();
        assert_eq!((none, zero), (marks, 0));
    }

    /// Boxes that share only an edge or a corner overlap.
    #[test]
    fn touching_boxes_overlap() {
        assert_eq!(overlap_pairs(&[rect(0, 0, 1, 1), rect(1, 1, 2, 2)], 0), None);
        assert_eq!(overlap_pairs(&[rect(0, -1, 1, 0), rect(0, 0, 1, 1)], 0), None);
        assert_eq!(overlap_pairs(&[rect(0, 0, 1, 1), rect(2, 2, 3, 3)], 0), Some(0));
    }
}
