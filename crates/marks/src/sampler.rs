//! Lattice sampling of a growing stroke (CONCEPT §2.4, §2.8 steps 2 and 4, B.3, R16): the samples
//! are computed once, here, on the CPU, as segments become stable, and stored for both evaluators.
//!
//! **Lattice points** lie at whole multiples of the ribbon's pitch `h` in map coordinates. A
//! segment **reaches** a point when the point's depth in the segment's capsule is at least
//! `−halo`, with `halo = amp + 1.25·h` (B.3).
//!
//! **Stable samples.** When a segment becomes stable, every lattice point it reaches is computed
//! again from *every* stable segment of the stroke (found through an index of segments by map
//! cell): the deepest pass in `f64`, ties to the later segment, the look evaluated
//! ([`crate::look`]), rounded to `f32`. A point's value is therefore a function of the set of
//! stable segments alone. It does not depend on how the knots were split into calls or on the
//! budget, it is final once no later segment can reach the point, and a point no segment reaches
//! is never written. After [`Sampler::finish`] (with nothing left over budget) the stable pages
//! are a function of the ribbon, the recipe and the paper's seed.
//!
//! **The provisional tail** (segments that can still change, the Hand's provisional knots and
//! predicted tip) is sampled in every call into the store's scratch pages, from the stable
//! segments and the tail together; the stable pages never see it.
//!
//! **The cost of a call** is bounded and counted; `brush` has no clock, the caller measures the
//! time. A call computes at most [`SampleBudget::max_points_per_call`] lattice points
//! ([`Frame::points`]), stable and tail together, and tests at most [`VISITS_PER_POINT`] times as
//! many lattice positions for whether a segment reaches them (consecutive segments overlap, so
//! most positions a segment covers were computed with an earlier one). Stable segments are sampled
//! oldest first, row by row; when the call's budget is spent the sampler keeps its place *inside*
//! the segment and goes on from there in the next call (a call without knots does that). The
//! stable segments not finished, the one in progress among them, are reported as
//! [`Frame::flat_body`], the declared overflow state of R16. The tail is sampled with what is left
//! of the budget, and is reported flat ([`Frame::tail_flat`], no scratch pages) when its points do
//! not fit, or lie in more than [`SampleBudget::max_scratch_pages`] pages: both are found while
//! its points are listed, before any of its values is computed. Overflow delays values and never
//! changes them. With a budget of 0 nothing is ever sampled.
//!
//! **Bounds, checked before the work they size.** A segment whose reach is estimated (from its
//! length and radius, without visiting anything) to cover more lattice points than the store can
//! hold (`max_pages` pages) is refused ([`BrushError::TooManyCells`]); so is a segment whose
//! entries in the index of stable segments would take the stroke's past
//! [`SampleBudget::max_index_entries`] ([`BrushError::TooManyIndexEntries`]), before they are
//! made: a stroke that goes over the same ground again and again is listed there again and again. Before a call computes a
//! value, the pages its points could need are counted, and the call is refused
//! ([`BrushError::TooManyPages`]) if the store would pass `max_pages` (the GPU's array layers);
//! the count is of pages touched, so a stroke may be refused a page before the store is quite
//! full. Knots off the map are refused by the spine. After a refusal the sampler is consistent and
//! holds what it held; the knots of that call are in the chain, and the next call meets the same
//! refusal: the caller ends the stroke. What a call holds besides the store is bounded by its
//! budget: the points it will compute, and nothing per position tested.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_brush_model::Knot;

use fantasymapcraft_brush::chain::{ChainVertex, Evaluator, OutTaper};
use fantasymapcraft_brush::incremental::IncrementalChain;
use fantasymapcraft_brush::spine::Spine;
use fantasymapcraft_brush::{BrushError, TaperedSeg, capsule_depth};

use crate::look::{LatticeSeg, Look, deepest_pass};
use crate::store::{PAGE_POINTS, PageKey, SampleStore};

/// What sampling may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleBudget {
    /// Most stable pages (the GPU's array layers for the mirror).
    pub max_pages: u32,
    /// Most scratch pages; a tail that needs more is shown flat.
    pub max_scratch_pages: u32,
    /// Most lattice points computed in one call, stable and tail together.
    pub max_points_per_call: u32,
    /// Most entries of the index of stable segments, over the whole stroke: a segment is listed
    /// in every index cell it can reach, so a stroke that passes over the same ground many times
    /// is listed there many times.
    pub max_index_entries: u64,
}

/// What one call did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The segments that became stable in this call. Segment `i` joins stable vertices `i` and
    /// `i + 1`; a tap's one disc is segment 0.
    pub newly_stable: Range<usize>,
    /// The stable segments whose sampling was completed in this call.
    pub sampled: Range<usize>,
    /// The stable segments not sampled to their end yet: over budget, shown as a flat body for
    /// now. The first of them may be partly sampled.
    pub flat_body: Range<usize>,
    /// Whether the provisional tail is shown as a flat body: it did not fit the budget.
    pub tail_flat: bool,
    /// Lattice points computed in this call.
    pub points: u64,
}

/// How many lattice positions a call may test per lattice point it may compute.
pub const VISITS_PER_POINT: u64 = 32;

/// Beyond this a lattice index is not asked for at all.
const INDEX_LIMIT: f64 = 1.0e12;

/// The lattice positions of pitch `pitch` that can lie within `reach` of a segment: row by row, a
/// range of columns that holds them all, computed as it is walked.
#[derive(Clone, Copy, Debug)]
struct Reach {
    a: [f64; 2],
    d: [f64; 2],
    reach: f64,
    pitch: f64,
}

fn index(v: f64) -> Option<i64> {
    (v.abs() < INDEX_LIMIT).then_some(v as i64)
}

impl Reach {
    fn new(c: &TaperedSeg, reach: f64, pitch: f64) -> Option<Self> {
        (reach >= 0.0 && pitch > 0.0).then_some(Self { a: c.a, d: [c.b[0] - c.a[0], c.b[1] - c.a[1]], reach, pitch })
    }

    /// The first and last row; `None` when the numbers are not usable.
    fn rows(&self) -> Option<(i64, i64)> {
        let (y0, y1) = (self.a[1].min(self.a[1] + self.d[1]), self.a[1].max(self.a[1] + self.d[1]));
        Some((index(((y0 - self.reach) / self.pitch).floor())?, index(((y1 + self.reach) / self.pitch).ceil())?))
    }

    /// The first and last column of row `j`.
    fn columns(&self, j: i64) -> Option<(i64, i64)> {
        // The part of the segment within `reach` of this row, as parameters from 0 to 1.
        let y = j as f64 * self.pitch;
        let (lo, hi) = if self.d[1] == 0.0 {
            (0.0, 1.0)
        } else {
            let (ta, tb) = ((y - self.reach - self.a[1]) / self.d[1], (y + self.reach - self.a[1]) / self.d[1]);
            (ta.min(tb).clamp(0.0, 1.0), ta.max(tb).clamp(0.0, 1.0))
        };
        let (xa, xb) = (self.a[0] + lo * self.d[0], self.a[0] + hi * self.d[0]);
        Some((index(((xa.min(xb) - self.reach) / self.pitch).floor())?, index(((xa.max(xb) + self.reach) / self.pitch).ceil())?))
    }

    /// An upper estimate of the positions, from the lengths alone: the band of width `2·reach`
    /// around the segment, with a position of slack on every side.
    fn estimate(&self) -> f64 {
        let length = (self.d[0] * self.d[0] + self.d[1] * self.d[1]).sqrt();
        ((length + 2.0 * self.reach) / self.pitch + 2.0) * (2.0 * self.reach / self.pitch + 2.0)
    }

    /// Whether the estimate is a number of at most `cap`.
    fn fits(&self, cap: u64) -> bool {
        self.estimate() <= cap as f64
    }
}

/// What a call may still do: lattice points to compute and positions to test.
#[derive(Clone, Copy, Debug)]
struct Allowance {
    points: u64,
    visits: u64,
}

/// A stroke's lattice sampler: its growing chain, its look and its sample store (see the
/// [module](self) docs).
#[derive(Clone, Debug)]
pub struct Sampler {
    chain: IncrementalChain,
    look: Look,
    budget: SampleBudget,
    store: SampleStore,
    /// The stable segments, in stroke order.
    segments: Vec<LatticeSeg>,
    /// For each map cell of side `bucket`, the stable segments that can reach a point in it, in
    /// stroke order.
    index: BTreeMap<(i64, i64), Vec<usize>>,
    bucket: f64,
    /// The entries `index` holds, over all its cells.
    index_entries: u64,
    /// How many stable segments have been sampled: the rest wait.
    sampled: usize,
    /// Where sampling of segment `sampled` goes on: the next lattice position `(j, i)` to test.
    cursor: Option<(i64, i64)>,
    /// The provisional tail of the last call, as segments.
    tail: Vec<LatticeSeg>,
}

impl Sampler {
    /// A sampler for the stroke of `spine` (whose knots, if any, count as final) painted by
    /// `evaluator`'s recipe with the look `look` made for the same ribbon.
    pub fn new(evaluator: Evaluator, spine: Spine, look: Look, budget: SampleBudget) -> Self {
        let pitch = f64::from(look.pitch());
        // A cell about a brush wide, so a point's cell lists little more than its neighbourhood.
        let diameter = evaluator.reference_diameter().0 * QUANTA_PER_MU as f64;
        let bucket = if diameter.is_finite() { diameter.max(8.0 * pitch) } else { 8.0 * pitch };
        Self {
            chain: IncrementalChain::new(evaluator, spine),
            look,
            budget,
            store: SampleStore::new(budget.max_pages),
            segments: Vec::new(),
            index: BTreeMap::new(),
            index_entries: 0,
            bucket,
            sampled: 0,
            cursor: None,
            tail: Vec::new(),
        }
    }

    pub fn chain(&self) -> &IncrementalChain {
        &self.chain
    }

    pub fn budget(&self) -> SampleBudget {
        self.budget
    }

    pub fn look(&self) -> &Look {
        &self.look
    }

    pub fn store(&self) -> &SampleStore {
        &self.store
    }

    /// The store, to drain its dirty pages.
    pub fn store_mut(&mut self) -> &mut SampleStore {
        &mut self.store
    }

    /// The stable segments, in stroke order.
    pub fn segments(&self) -> &[LatticeSeg] {
        &self.segments
    }

    /// The stable segments waiting to be sampled.
    pub fn waiting(&self) -> Range<usize> {
        self.sampled..self.segments.len()
    }

    /// The provisional tail of the last [`Sampler::push`], as segments after the stable ones
    /// (whether it was sampled or shown flat): ink that can still change, which the ink-swap
    /// predicate must keep clear of ([`crate::SwapView::provisional`]). Empty after
    /// [`Sampler::finish`].
    pub fn tail(&self) -> &[LatticeSeg] {
        &self.tail
    }

    /// The most lattice points one segment may reach: what the store can hold.
    fn cell_cap(&self) -> u64 {
        u64::from(self.budget.max_pages) * PAGE_POINTS as u64
    }

    /// The map position of lattice point `(i, j)`, in quanta (exact: both factors are whole).
    fn position(&self, i: i64, j: i64) -> [f64; 2] {
        let h = f64::from(self.look.pitch());
        [i as f64 * h, j as f64 * h]
    }

    /// The reach of `seg` on the lattice, refused when it could cover more points than the store
    /// holds.
    fn reach(&self, seg: &LatticeSeg) -> Result<Reach, BrushError> {
        let cap = self.cell_cap();
        let c = &seg.capsule;
        Reach::new(c, c.r0.max(c.r1) + self.look.halo(), f64::from(self.look.pitch())).filter(|r| r.fits(cap)).ok_or(BrushError::TooManyCells { cap })
    }

    /// Adds to `points` the lattice points `(j, i)` that `seg` reaches, row by row from `from` (or
    /// from its first row), while `allowance` lasts: a point costs one of its points when it is
    /// new to the set, and every position tested one of its visits. Returns where to go on when
    /// the allowance ran out before the segment's last position, or `admit` turned a new point
    /// `(i, j)` down.
    fn reached(
        &self,
        seg: &LatticeSeg,
        from: Option<(i64, i64)>,
        points: &mut BTreeSet<(i64, i64)>,
        allowance: &mut Allowance,
        mut admit: impl FnMut(i64, i64) -> bool,
    ) -> Result<Option<(i64, i64)>, BrushError> {
        let cap = self.cell_cap();
        let reach = self.reach(seg)?;
        let halo = self.look.halo();
        let (j0, j1) = reach.rows().ok_or(BrushError::TooManyCells { cap })?;
        for j in from.map_or(j0, |(j, _)| j.max(j0))..=j1 {
            let (i0, i1) = reach.columns(j).ok_or(BrushError::TooManyCells { cap })?;
            let start = match from {
                Some((row, i)) if row == j => i.max(i0),
                _ => i0,
            };
            for i in start..=i1 {
                if allowance.points == 0 || allowance.visits == 0 {
                    return Ok(Some((j, i)));
                }
                allowance.visits -= 1;
                if capsule_depth(&seg.capsule, self.position(i, j)).0 >= -halo && points.insert((j, i)) {
                    allowance.points -= 1;
                    if !admit(i, j) {
                        return Ok(Some((j, i)));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Takes the chain's stable segments that the sampler does not hold yet into its list and its
    /// index.
    fn admit(&mut self) -> Result<(), BrushError> {
        let vertices = self.chain.stable_vertices();
        let cap = self.cell_cap();
        loop {
            let k = self.segments.len();
            let seg = match (vertices.get(k), vertices.get(k + 1)) {
                (Some(a), Some(b)) => LatticeSeg::between(a, b),
                // A finished stroke of one knot: its disc.
                (Some(only), None) if k == 0 && self.chain.is_finished() => LatticeSeg::tap(only),
                _ => return Ok(()),
            };
            // Refuse a segment too large to sample before it is indexed.
            self.reach(&seg)?;
            // Every cell that holds a point the segment reaches has a corner within the reach and
            // the cell's diagonal of the segment. The cells are at least 8 lattice pitches wide,
            // so they are far fewer than the points just bounded.
            let c = &seg.capsule;
            let cells = Reach::new(c, c.r0.max(c.r1) + self.look.halo() + 1.5 * self.bucket, self.bucket).filter(|r| r.fits(cap));
            let refused = BrushError::TooManyCells { cap };
            let cells = cells.ok_or(refused.clone())?;
            let (j0, j1) = cells.rows().ok_or(refused.clone())?;
            // The entries it adds, counted against the stroke's before any is made.
            let mut entries = 0u64;
            for j in j0..=j1 {
                let (i0, i1) = cells.columns(j).ok_or(refused.clone())?;
                entries = entries.saturating_add(u64::try_from(i128::from(i1) - i128::from(i0) + 1).unwrap_or(0));
            }
            let total = self.index_entries.saturating_add(entries);
            if total > self.budget.max_index_entries {
                return Err(BrushError::TooManyIndexEntries { cap: self.budget.max_index_entries });
            }
            for j in j0..=j1 {
                let (i0, i1) = cells.columns(j).ok_or(refused.clone())?;
                for i in i0..=i1 {
                    self.index.entry((j, i)).or_default().push(k);
                }
            }
            self.index_entries = total;
            self.segments.push(seg);
        }
    }

    /// The value at lattice point `(i, j)` from the stable segments and then `tail`, in order.
    fn value(&self, i: i64, j: i64, tail: &[LatticeSeg]) -> f32 {
        let p = self.position(i, j);
        let cell = ((p[1] / self.bucket).floor() as i64, (p[0] / self.bucket).floor() as i64);
        let stable = self.index.get(&cell).into_iter().flatten().filter_map(|&k| self.segments.get(k));
        deepest_pass(stable.chain(tail), p).map_or(crate::look::EMPTY, |pass| self.look.value(&pass, p))
    }

    /// Samples waiting stable segments within the budget, then the tail when `tail` is given.
    fn work(&mut self, newly_stable: Range<usize>, tail: Option<&[ChainVertex]>) -> Result<Frame, BrushError> {
        let budget = u64::from(self.budget.max_points_per_call);
        let mut allowance = Allowance { points: budget, visits: budget.saturating_mul(VISITS_PER_POINT) };
        // The points of the waiting segments that fit, in lattice order, each once.
        let mut points: BTreeSet<(i64, i64)> = BTreeSet::new();
        let first = self.sampled;
        let (mut next, mut cursor) = (first, self.cursor);
        while let Some(seg) = self.segments.get(next) {
            cursor = self.reached(seg, cursor, &mut points, &mut allowance, |_, _| true)?;
            if cursor.is_some() {
                break;
            }
            next += 1;
        }
        // The pages they could need, before anything is computed.
        let mut pages: BTreeSet<PageKey> = BTreeSet::new();
        let limit = self.budget.max_pages;
        for &(j, i) in &points {
            let (key, _) = PageKey::of(i, j).ok_or(BrushError::TooManyPages { cap: limit })?;
            if !self.store.has_page(key) {
                pages.insert(key);
            }
        }
        if (self.store.page_count() + pages.len()) as u64 > u64::from(limit) {
            return Err(BrushError::TooManyPages { cap: limit });
        }
        for &(j, i) in &points {
            let value = self.value(i, j, &[]);
            self.store.set(i, j, value)?;
        }
        (self.sampled, self.cursor) = (next, cursor);
        let mut computed = points.len() as u64;

        let mut tail_flat = false;
        if let Some(vertices) = tail {
            let segments: Vec<LatticeSeg> = match vertices {
                [only] if self.chain.stable_vertices().is_empty() => vec![LatticeSeg::tap(only)],
                _ => vertices.windows(2).filter_map(|w| if let [a, b] = w { Some(LatticeSeg::between(a, b)) } else { None }).collect(),
            };
            // Listed first, within what is left of the budget and the scratch pages: a tail that
            // does not fit is flat before any of its values is computed.
            let mut reached: BTreeSet<(i64, i64)> = BTreeSet::new();
            let mut pages: BTreeSet<PageKey> = BTreeSet::new();
            let room = self.budget.max_scratch_pages as usize;
            let mut last = None;
            let mut within = |i: i64, j: i64| {
                let key = PageKey::of(i, j).map(|(key, _)| key);
                // Neighbouring points share a page: the set is asked only when the page changes.
                if key != last {
                    last = key;
                    pages.extend(key);
                }
                key.is_some() && pages.len() <= room
            };
            for seg in &segments {
                tail_flat = !matches!(self.reached(seg, None, &mut reached, &mut allowance, &mut within), Ok(None));
                if tail_flat {
                    break;
                }
            }
            if tail_flat {
                self.store.clear_scratch();
            } else {
                let samples: Vec<((i64, i64), f32)> = reached.iter().map(|&(j, i)| ((i, j), self.value(i, j, &segments))).collect();
                computed += samples.len() as u64;
                tail_flat = !self.store.set_scratch(&samples, self.budget.max_scratch_pages);
            }
            self.tail = segments;
        }
        Ok(Frame { newly_stable, sampled: first..next, flat_body: next..self.segments.len(), tail_flat, points: computed })
    }

    /// One frame of a stroke in progress (CONCEPT §2.8 step 2): adds `final_knots`, samples the
    /// segments that are stable and waiting, within the budget, and samples the tail, with the
    /// Hand's `provisional` knots and predicted tip after the final ones (they are not kept), into
    /// the scratch pages. With no knots at all it works off what waits.
    ///
    /// Refusals are listed in the [module](self) docs; the chain's are those of
    /// [`IncrementalChain::push`].
    pub fn push(&mut self, final_knots: &[Knot], provisional: &[Knot], out_taper: Option<&OutTaper<'_>>) -> Result<Frame, BrushError> {
        let before = self.segments.len();
        self.chain.push(final_knots, out_taper)?;
        self.admit()?;
        let tail = self.chain.tail(provisional, out_taper)?;
        self.work(before..self.segments.len(), Some(&tail))
    }

    /// Pen-up: the tail becomes stable as it stands and is sampled within the budget; the scratch
    /// pages are emptied. Call it again while [`Frame::flat_body`] is not empty: every call with a
    /// budget above 0 goes on where the last one stopped.
    pub fn finish(&mut self, out_taper: Option<&OutTaper<'_>>) -> Result<Frame, BrushError> {
        let before = self.segments.len();
        if !self.chain.is_finished() {
            self.chain.finish(out_taper)?;
        }
        self.store.clear_scratch();
        self.tail.clear();
        self.admit()?;
        self.work(before..self.segments.len(), None)
    }
}
