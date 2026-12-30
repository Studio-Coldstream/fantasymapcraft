//! The chain of a growing stroke (CONCEPT §2.8): the stable vertices are kept, and each call
//! computes only the segments that became stable and, on request, the provisional tail. The cost of
//! a call follows the new knots and the length of the tail, not the length of the stroke.
//!
//! **What is stable.** [`IncrementalChain::push`] takes *final* knots only. A segment is stable
//! when both its ends lie in spans the final knots define and at least a taper's length (the
//! longer of the recipe's end taper and the caller's out-taper) before the last final knot. That
//! is `Evaluator::chain`'s rule on the spine of the final knots, and a stable vertex never changes
//! afterwards: later knots only move the end further away. The stable segments are a prefix of the
//! chain, in order.
//!
//! **The tail** is everything after the last stable vertex: the segments within a taper's length
//! of the end, the provisional last span, and whatever provisional knots (the Hand's provisional
//! knots and predicted tip) the caller hands to [`IncrementalChain::tail`]. Those knots are read
//! and forgotten: they never enter the spine.
//!
//! **Equality.** At every step, [`IncrementalChain::chain`] with provisional knots `p` has the
//! vertices of `Evaluator::chain` on a spine of the final knots followed by `p`, bit for bit; its
//! `stable_segments` is that of `Evaluator::chain` on the spine of the final knots alone.
//!
//! `push` does not flatten the provisional last span, so when that span alone would take the spine
//! past its point budget, `Evaluator::chain` refuses the whole chain while `push` still succeeds;
//! [`IncrementalChain::tail`], [`IncrementalChain::chain`] and [`IncrementalChain::finish`] then
//! meet the same refusal.
//!
//! **Pen-up.** [`IncrementalChain::finish`] makes the tail stable as it stands, with the end taper
//! on the stroke's real end; no knot is accepted afterwards. The stable vertices are then the
//! whole of `Evaluator::chain` on the ribbon's spine.
//!
//! **The out-taper** must be the same in every call (the same length, and a pure factor): a
//! different length is refused, because it would move the boundary of what is stable.

use std::ops::Range;

use fantasymapcraft_brush_model::Knot;

use crate::chain::{Chain, ChainVertex, Evaluator, OutTaper, out_length};
use crate::spine::{Spine, SpinePoint};
use crate::{BrushError, TaperedSeg};

/// A stroke's chain, grown knot by knot (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct IncrementalChain {
    evaluator: Evaluator,
    spine: Spine,
    /// The stable vertices: none, or one more than the stable segments.
    stable: Vec<ChainVertex>,
    /// The out-taper's length in quanta, from the first call that gave one.
    out_length: Option<f64>,
    finished: bool,
}

impl IncrementalChain {
    /// The chain of `spine`, which may already hold knots (they count as final): nothing is stable
    /// until the first [`IncrementalChain::push`], which may be given no knots.
    pub fn new(evaluator: Evaluator, spine: Spine) -> Self {
        Self { evaluator, spine, stable: Vec::new(), out_length: None, finished: false }
    }

    pub fn evaluator(&self) -> &Evaluator {
        &self.evaluator
    }

    /// The spine of the final knots.
    pub fn spine(&self) -> &Spine {
        &self.spine
    }

    /// The stable vertices: none, or one more than [`IncrementalChain::stable_segments`] (after
    /// [`IncrementalChain::finish`] a tap has one vertex and no segment).
    pub fn stable_vertices(&self) -> &[ChainVertex] {
        &self.stable
    }

    pub fn stable_segments(&self) -> usize {
        self.stable.len().saturating_sub(1)
    }

    /// Whether [`IncrementalChain::finish`] has run.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// The capsule of stable segment `index`.
    pub fn stable_capsule(&self, index: usize) -> Option<TaperedSeg> {
        let (a, b) = (self.stable.get(index)?, self.stable.get(index + 1)?);
        Some(capsule(a, b))
    }

    fn taper_length(&mut self, out_taper: Option<&OutTaper<'_>>) -> Result<f64, BrushError> {
        if self.finished {
            return Err(BrushError::StrokeFinished);
        }
        let length = out_length(out_taper)?;
        match self.out_length {
            Some(before) if before != length => Err(BrushError::TaperChanged),
            _ => Ok(length),
        }
    }

    /// Adds final knots and returns the segments that became stable in this call, as a range of
    /// segment indices (segment `i` joins stable vertices `i` and `i + 1`).
    ///
    /// Refused, leaving the chain as it was, when the knots are refused by the spine, the
    /// out-taper is not usable or differs in length from an earlier call's, or the stroke is
    /// finished.
    pub fn push(&mut self, knots: &[Knot], out_taper: Option<&OutTaper<'_>>) -> Result<Range<usize>, BrushError> {
        let length = self.taper_length(out_taper)?;
        let mark = self.spine.mark();
        self.spine.push(knots)?;
        // A stable vertex lies beyond every taper, so the out-taper's factor is never asked for one;
        // should evaluating one fail all the same, the knots come out again.
        match self.advance(out_taper, length) {
            Ok(stable) => {
                self.out_length = Some(length);
                Ok(stable)
            }
            Err(e) => {
                self.spine.rollback(mark);
                Err(e)
            }
        }
    }

    /// [`IncrementalChain::push`] then [`IncrementalChain::tail`] as one step: the segments that
    /// became stable and the provisional tail. Refused, leaving the chain as it was, when either
    /// is refused.
    pub fn push_with_tail(
        &mut self,
        knots: &[Knot],
        provisional: &[Knot],
        out_taper: Option<&OutTaper<'_>>,
    ) -> Result<(Range<usize>, Vec<ChainVertex>), BrushError> {
        let (mark, stable_len, out_length) = (self.spine.mark(), self.stable.len(), self.out_length);
        let stable = self.push(knots, out_taper)?;
        match self.tail(provisional, out_taper) {
            Ok(tail) => Ok((stable, tail)),
            Err(e) => {
                // `push` only appends, so truncating undoes it.
                self.spine.rollback(mark);
                self.stable.truncate(stable_len);
                self.out_length = out_length;
                Err(e)
            }
        }
    }

    /// Extends the stable vertices as far as the spine allows.
    fn advance(&mut self, out_taper: Option<&OutTaper<'_>>, out_length: f64) -> Result<Range<usize>, BrushError> {
        let Some(end) = self.spine.end().map(|p| p.u) else { return Ok(0..0) };
        let reach = self.evaluator.reach(out_length);
        let defined = self.spine.defined_points();
        let old = self.stable_segments();
        let stable = old + defined.iter().skip(old + 1).take_while(|p| end - p.u >= reach).count();
        if stable == old {
            return Ok(old..old);
        }
        // The vertices not held yet: from the first when none is, else after the last.
        let have = self.stable.len();
        let new = defined.iter().take(stable + 1).skip(have).map(|p| self.evaluator.vertex(p, end, out_taper, out_length)).collect::<Result<Vec<_>, _>>()?;
        self.stable.extend(new);
        Ok(old..stable)
    }

    /// The points after the last stable vertex, starting with it, of the spine followed by
    /// `provisional` knots.
    fn tail_points(&self, provisional: &[Knot]) -> Result<Vec<SpinePoint>, BrushError> {
        let start = self.stable.len().saturating_sub(1);
        let mut points: Vec<SpinePoint> = self.spine.defined_points().iter().skip(start).copied().collect();
        points.extend(self.spine.tail_points(provisional)?);
        Ok(points)
    }

    /// The provisional tail of the stroke as it stands, with `provisional` knots after the final
    /// ones (they are not kept): its vertices in order. The first is the last stable vertex when
    /// there is one, so the tail's segments are its consecutive pairs; one vertex alone is a tap.
    /// After [`IncrementalChain::finish`] the tail is empty.
    pub fn tail(&self, provisional: &[Knot], out_taper: Option<&OutTaper<'_>>) -> Result<Vec<ChainVertex>, BrushError> {
        if self.finished {
            return Ok(Vec::new());
        }
        let length = out_length(out_taper)?;
        if self.out_length.is_some_and(|before| before != length) {
            return Err(BrushError::TaperChanged);
        }
        let points = self.tail_points(provisional)?;
        let Some(end) = points.last().map(|p| p.u) else { return Ok(Vec::new()) };
        points.iter().map(|p| self.evaluator.vertex(p, end, out_taper, length)).collect()
    }

    /// The whole chain as it stands, with `provisional` knots after the final ones: the stable
    /// vertices, then the tail. Its cost follows the stroke's length; the lattice does not use it.
    pub fn chain(&self, provisional: &[Knot], out_taper: Option<&OutTaper<'_>>) -> Result<Chain, BrushError> {
        let stable_segments = self.stable_segments();
        if self.finished {
            return Ok(Chain { vertices: self.stable.clone(), stable_segments });
        }
        let tail = self.tail(provisional, out_taper)?;
        let mut vertices: Vec<ChainVertex> = self.stable.iter().take(self.stable.len().saturating_sub(1)).copied().collect();
        vertices.extend(tail);
        Ok(Chain { vertices, stable_segments })
    }

    /// Pen-up: the tail becomes stable as it stands, and no further knot is accepted. Returns the
    /// segments that became stable. A stroke of one knot ends with one stable vertex and no
    /// segment: a tap.
    pub fn finish(&mut self, out_taper: Option<&OutTaper<'_>>) -> Result<Range<usize>, BrushError> {
        let length = self.taper_length(out_taper)?;
        let tail = self.tail(&[], out_taper)?;
        let old = self.stable_segments();
        self.stable.truncate(self.stable.len().saturating_sub(1));
        self.stable.extend(tail);
        self.out_length = Some(length);
        self.finished = true;
        Ok(old..self.stable_segments())
    }
}

/// The tapered capsule between two chain vertices, in quanta.
pub fn capsule(a: &ChainVertex, b: &ChainVertex) -> TaperedSeg {
    TaperedSeg { a: [a.pos.x as f64, a.pos.y as f64], b: [b.pos.x as f64, b.pos.y as f64], r0: a.radius, r1: b.radius }
}
