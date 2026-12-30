//! One stroke's conditioning, shared by both sides: samples → `stroke`'s Hand → knots →
//! `brush`'s [`IncrementalChain`] (positions, radii, the end taper and the Hand's out-taper), as the
//! engine's open stroke does it (P1-7), without a session.
//!
//! The core is made at the stroke's first sample, whose scale is the ribbon's `draw_scale`. At
//! pen-up [`StrokeCore::finish`] flushes the Hand, finishes the chain and builds the ribbon as P1-7
//! builds it: the first sample's scale, the recipe's lattice pitch at it, `HAND_VERSION`, the knots
//! in linked parts of at most 2,048.

use std::time::Instant;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Sample, Seed};
use fantasymapcraft_brush::hand::{self as adapter, MouseOutTaper};
use fantasymapcraft_brush::{BodyBudget, Chain, ChainVertex, Evaluator, IncrementalChain, Spine};
use fantasymapcraft_brush_model::ribbon::MAX_KNOTS_PER_PART;
use fantasymapcraft_brush_model::{BrushRef, Knot, Mode, Part, Recipe, Ribbon};
use fantasymapcraft_stroke::{Device, HAND_VERSION, Hand, HandParams, Lag};

use crate::knobs::Knobs;
use crate::say;

/// The smallest feature of the rig's map, in map units: a new map's default (the engine's
/// `DEFAULT_MIN_FEATURE_MU`), which with the draw scale sets the flattening tolerance.
pub const MIN_FEATURE_MU: f64 = 0.5;

/// What one frame's samples did.
#[derive(Debug)]
pub struct Step {
    /// The chain as it stands: stable segments first, then the provisional tail.
    pub chain: Chain,
    /// The provisional tail of the chain, from the last stable vertex on.
    pub tail: Vec<ChainVertex>,
    /// The predicted tip, in quanta.
    pub predicted: Option<[f64; 2]>,
    pub lag: Lag,
    pub hand_ms: f64,
    pub chain_ms: f64,
}

/// A finished stroke.
#[derive(Debug)]
pub struct Finished {
    pub knots: Vec<Knot>,
    /// The finished chain's stable vertices (all of them).
    pub stable: Vec<ChainVertex>,
    /// The whole chain, every segment stable.
    pub chain: Chain,
    pub ribbon: Ribbon,
    pub params: HandParams,
    pub tolerance: Mu,
}

/// One stroke's Hand and chain (see the [module](self) docs).
pub struct StrokeCore {
    recipe: Recipe,
    device: Device,
    params: HandParams,
    hand: Hand,
    chain: IncrementalChain,
    taper: Option<MouseOutTaper>,
    draw_scale: f64,
    knots: Vec<Knot>,
}

impl std::fmt::Debug for StrokeCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StrokeCore")
            .field("device", &self.device)
            .field("draw_scale", &self.draw_scale)
            .field("knots", &self.knots.len())
            .finish_non_exhaustive()
    }
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

impl StrokeCore {
    /// A stroke of `device` painted with the tuned `recipe` and `knobs`, drawn at `draw_scale` (its
    /// first sample's scale).
    pub fn new(recipe: Recipe, knobs: &Knobs, device: Device, draw_scale: f64) -> Result<StrokeCore, String> {
        let params = knobs.hand_params(&recipe, device, draw_scale);
        let limits = Limits::default();
        let hand = Hand::new(params, device).map_err(|e| say(&e))?.with_limits(limits).with_speed_to_pressure(knobs.speed_map(&recipe)?);
        let evaluator = Evaluator::new(&recipe, draw_scale, &Default::default(), Mu(MIN_FEATURE_MU)).map_err(|e| say(&e))?;
        let budget = BodyBudget::of(&recipe.budget);
        let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).map_err(|e| say(&e))?;
        let taper = MouseOutTaper::new(&params, device, draw_scale);
        Ok(StrokeCore { recipe, device, params, hand, chain: IncrementalChain::new(evaluator, spine), taper, draw_scale, knots: Vec::new() })
    }

    pub fn draw_scale(&self) -> f64 {
        self.draw_scale
    }

    pub fn tolerance(&self) -> Mu {
        self.chain.evaluator().tolerance()
    }

    pub fn lag(&self) -> Lag {
        self.hand.lag()
    }

    /// The chain's stable vertices so far (they only grow).
    pub fn stable_vertices(&self) -> &[ChainVertex] {
        self.chain.stable_vertices()
    }

    /// The recipe made ready for this stroke.
    pub fn evaluator(&self) -> &Evaluator {
        self.chain.evaluator()
    }

    /// The knots final so far.
    pub fn knots(&self) -> &[Knot] {
        &self.knots
    }

    /// Feeds one frame's samples. Refused, with nothing changed, when the Hand or the chain refuses.
    pub fn push(&mut self, samples: &[Sample]) -> Result<Step, String> {
        let t = Instant::now();
        let before = self.hand.state();
        let tail = self.hand.push(samples).map_err(|e| say(&e))?;
        let hand_ms = ms(t);
        let t = Instant::now();
        let fresh: Vec<Knot> = tail.final_knots.into_iter().map(adapter::knot).collect();
        let provisional: Vec<Knot> = tail.provisional.into_iter().map(adapter::knot).collect();
        let out = self.taper.as_ref().map(MouseOutTaper::as_out_taper);
        // `push_with_tail` leaves the chain as it was when it refuses; the Hand is put back too.
        let tail_vertices = match self.chain.push_with_tail(&fresh, &provisional, out.as_ref()) {
            Ok((_, t)) => t,
            Err(e) => {
                self.hand.restore(before);
                return Err(say(&e));
            }
        };
        // The whole chain, as `IncrementalChain::chain` assembles it: the stable vertices but the
        // last, then the tail, which starts with that one.
        let stable = self.chain.stable_vertices();
        let mut vertices = stable.get(..stable.len().saturating_sub(1)).unwrap_or_default().to_vec();
        vertices.extend(tail_vertices.iter().copied());
        let chain = Chain { vertices, stable_segments: self.chain.stable_segments() };
        self.knots.extend(fresh);
        let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
        let predicted = tail.predicted.first().map(|p| [p.x * q, p.y * q]);
        Ok(Step { chain, tail: tail_vertices, predicted, lag: self.hand.lag(), hand_ms, chain_ms: ms(t) })
    }

    /// Pen-up: the Hand flushed into the chain, the chain finished, the ribbon built. `id` names the
    /// ribbon. `None` for a stroke without knots.
    pub fn finish(self, id: ObjectId) -> Result<Option<Finished>, String> {
        let StrokeCore { recipe, device, params, hand, mut chain, taper, draw_scale, mut knots } = self;
        let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
        let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
        chain.push(&flush, out.as_ref()).map_err(|e| say(&e))?;
        chain.finish(out.as_ref()).map_err(|e| say(&e))?;
        knots.extend(flush);
        if knots.is_empty() {
            return Ok(None);
        }
        let tolerance = chain.evaluator().tolerance();
        let stable = chain.stable_vertices().to_vec();
        let chain = chain.chain(&[], out.as_ref()).map_err(|e| say(&e))?;
        let lattice_pitch = recipe.lattice_pitch(draw_scale).map_err(|e| say(&e))?;
        let per_part = usize::try_from(MAX_KNOTS_PER_PART).unwrap_or(usize::MAX);
        let ribbon = Ribbon {
            id,
            brush: BrushRef { id: recipe.id.clone(), version: recipe.version },
            seed: Seed(0),
            hand_version: HAND_VERSION,
            mode: Mode::Add,
            draw_scale,
            lattice_pitch,
            device: adapter::model_device(device),
            parts: knots.chunks(per_part).map(|c| Part { knots: c.to_vec() }).collect(),
            overrides: Default::default(),
        };
        Ok(Some(Finished { knots, stable, chain, ribbon, params, tolerance }))
    }
}
