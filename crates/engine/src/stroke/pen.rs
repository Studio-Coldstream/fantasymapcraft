//! A stroke while the pen is down: [`StrokeSession`]'s calls, the Hand and wet chain it feeds,
//! and the continuation at the per-stroke limit.

use std::ops::Range;
use std::sync::Arc;

use fantasymapcraft_base::{Message, Mu, Sample, TxId};
use fantasymapcraft_brush::hand::{self as adapter, MouseOutTaper};
use fantasymapcraft_brush::{ChainVertex, IncrementalChain};
use fantasymapcraft_brush_model::Knot;
use fantasymapcraft_brush_model::recipe::Kind;
use fantasymapcraft_stroke::Point;

use super::{
    CONTINUED, Conditioner, ENDED_EARLY, Eval, STROKE_REPORT_LIMIT, STROKE_SAMPLE_LIMIT, SealedInput, SealedStroke, StrokeContext, StrokeEvent, StrokeJob,
    StrokeOutput, StrokeSession, StrokeStart, StrokeTail, StrokeTarget, brush_error, hand_for, refused,
};
use crate::error::ToolError;
use crate::session::schedule::{FinalFeed, OpenFeed};
use crate::session::{STROKE_RESERVE, Session, seal_cost};
use crate::tx::{Authority, TxState};

/// The input sample `s` would be a new distinct sample time after `last`.
fn new_time(last: Option<f64>, s: &Sample) -> bool {
    last.is_none_or(|t| s.t_ms != t)
}

/// What one batch did to a stroke's Hand and wet chain.
struct Growth {
    final_knots: Vec<Knot>,
    provisional: Vec<Knot>,
    predicted: Vec<Point>,
    stable: Range<usize>,
    tail: Vec<ChainVertex>,
}

impl Growth {
    fn output(self, tx: TxId, revision: u64) -> StrokeOutput {
        let Growth { final_knots, provisional, predicted, stable, tail } = self;
        StrokeOutput { tx, revision, final_knots, provisional, predicted, stable, tail }
    }
}

impl Conditioner {
    /// Feeds `samples` to the Hand and the chain. Refused, leaving both as they were, when either
    /// refuses.
    fn grow(&mut self, samples: &[Sample]) -> Result<Growth, ToolError> {
        let before = self.hand.state();
        let tail = self.hand.push(samples).map_err(|e| ToolError::from_explain(&e))?;
        let final_knots: Vec<Knot> = tail.final_knots.into_iter().map(adapter::knot).collect();
        let provisional: Vec<Knot> = tail.provisional.into_iter().map(adapter::knot).collect();
        let out = self.taper.as_ref().map(MouseOutTaper::as_out_taper);
        match self.chain.push_with_tail(&final_knots, &provisional, out.as_ref()) {
            Ok((stable, wet)) => Ok(Growth { final_knots, provisional, predicted: tail.predicted, stable, tail: wet }),
            Err(e) => {
                self.hand.restore(before);
                Err(brush_error(&e))
            }
        }
    }

    /// Pen-up for the wet pass: the Hand flushed into the chain and the chain finished. The flush
    /// knots, the segments that became stable, the whole final chain, and its tolerance.
    fn finish(self) -> Result<Finished, ToolError> {
        let Conditioner { hand, first, mut chain, taper } = self;
        let tolerance = chain.evaluator().tolerance();
        let flush: Vec<Knot> = hand.flush().into_iter().map(adapter::knot).collect();
        let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
        let pushed = chain.push(&flush, out.as_ref()).map_err(|e| brush_error(&e))?;
        let finished = chain.finish(out.as_ref()).map_err(|e| brush_error(&e))?;
        Ok(Finished { draw_scale: first.scale, flush, stable: pushed.start..finished.end, chain: chain.stable_vertices().to_vec(), tolerance })
    }
}

/// A stroke finished for the wet pass ([`Conditioner::finish`]).
struct Finished {
    draw_scale: f64,
    flush: Vec<Knot>,
    stable: Range<usize>,
    chain: Vec<ChainVertex>,
    tolerance: Mu,
}

/// One stroke's share of a batch that crosses [`STROKE_SAMPLE_LIMIT`], conditioned and evaluated
/// before anything is sealed.
struct Leg {
    growth: Growth,
    /// The samples this leg's Hand was fed (a continuation's starts with the sample the stroke
    /// before it was sealed at).
    samples: Vec<Sample>,
    /// Distinct sample times and the newest sample after this leg.
    times: u64,
    last: Option<Sample>,
    end: LegEnd,
}

enum LegEnd {
    /// The last leg: its stroke stays open with this Hand and chain.
    Open(Box<Conditioner>),
    /// Every other leg: its stroke is sealed at the limit.
    Sealed(Finished),
}

/// Distinct sample times and the newest sample after `samples`, from `times` and `last`.
fn count_times(mut times: u64, mut last: Option<Sample>, samples: &[Sample]) -> (u64, Option<Sample>) {
    for s in samples {
        if new_time(last.map(|l| l.t_ms), s) {
            times += 1;
        }
        last = Some(*s);
    }
    (times, last)
}

impl StrokeSession {
    /// Pen-down: admits the stroke as an `Open` transaction (ids reserved, seed resolved), after
    /// the same checks `brush.stroke` makes (target, brush, layer). Refused while another stroke
    /// is open.
    pub fn begin(session: &mut Session, start: StrokeStart, authority: &Authority) -> Result<StrokeSession, ToolError> {
        if session.pending().any(|(_, s)| s == TxState::Open) {
            return Err(refused("A stroke is already being drawn."));
        }
        StrokeSession::open(session, start, authority, Vec::new())
    }

    /// The open transaction.
    pub fn tx(&self) -> TxId {
        self.tx
    }

    /// The knots final so far.
    pub fn knots(&self) -> &[Knot] {
        &self.knots
    }

    /// The wet chain so far: its stable vertices never change; `None` before the first sample.
    pub fn chain(&self) -> Option<&IncrementalChain> {
        self.conditioner.as_ref().map(|c| &c.chain)
    }

    /// Feeds samples: the Hand's output and the chain so far ([`StrokeTail`]). At
    /// [`STROKE_SAMPLE_LIMIT`] the stroke is sealed and a new one opened at the sample it was
    /// sealed at ([`StrokeEvent::Continued`]), as often as the batch reaches the limit.
    ///
    /// A refused batch leaves the stroke as it was: the Hand, the chain, the knots and the sample
    /// count, so the same batch, or another, can be sent again. A batch that reaches the limit is
    /// conditioned and evaluated whole, for every stroke it makes, before any is sealed; only a
    /// seal refused after that (its stored result does not apply) withdraws that stroke, as
    /// [`StrokeSession::seal`] does, and the error says why. With writes apart and the disk far
    /// behind, the gesture may end at the limit instead ([`StrokeEvent::Ended`]). Refused too once the transaction is
    /// no longer open (cancelled, closed anyway, or failed by a rebase).
    pub fn push(&mut self, session: &mut Session, samples: &[Sample]) -> Result<StrokeTail, ToolError> {
        if session.state(self.tx) != Some(TxState::Open) {
            return Err(ToolError::NotPending { tx: self.tx.get() });
        }
        let segments = self.split(samples);
        if segments.len() <= 1 {
            let growth = self.feed(samples)?;
            self.revision += 1;
            let output = growth.output(self.tx, self.revision);
            self.feed_tail(session, &output);
            return Ok(StrokeTail { tx: self.tx, events: vec![StrokeEvent::Grew(output)] });
        }
        let legs = self.plan(&segments)?;
        self.commit_legs(session, legs)
    }

    /// The batch cut where it reaches a per-stroke limit (distinct times, or samples with the
    /// repeated times): one segment when it does not.
    fn split<'s>(&self, samples: &'s [Sample]) -> Vec<&'s [Sample]> {
        let (mut times, mut last_t) = (self.times, self.last.map(|s| s.t_ms));
        let mut count = self.samples.len();
        let mut cuts = Vec::new();
        for (i, s) in samples.iter().enumerate() {
            let new = new_time(last_t, s);
            if (new && times == STROKE_SAMPLE_LIMIT) || count == STROKE_REPORT_LIMIT {
                cuts.push(i);
                // The continuation starts again at the sample its stroke was sealed at.
                (times, count) = (1, 1);
            }
            if new {
                times += 1;
                last_t = Some(s.t_ms);
            }
            count += 1;
        }
        let mut segments = Vec::with_capacity(cuts.len() + 1);
        let mut rest = samples;
        let mut at = 0;
        for cut in cuts {
            let (now, later) = rest.split_at(cut - at);
            segments.push(now);
            (rest, at) = (later, cut);
        }
        segments.push(rest);
        segments
    }

    /// A fresh Hand and wet chain for a stroke starting at `first`.
    fn conditioner(&self, first: &Sample) -> Result<Conditioner, ToolError> {
        let cx = StrokeContext {
            recipe: &self.recipe,
            device: self.start.device,
            draw_scale: first.scale,
            limits: self.limits,
            min_feature: self.min_feature,
            overrides: self.start.overrides(),
        };
        let hand = hand_for(&self.recipe, self.start.device, first, self.limits)?;
        Ok(Conditioner { hand, first: *first, chain: self.evaluator.wet_chain(&cx)?, taper: cx.out_taper() })
    }

    /// Conditions and evaluates every segment of a batch that reaches the limit, on copies:
    /// nothing changes here, so a refusal leaves the stroke as it was.
    fn plan(&self, segments: &[&[Sample]]) -> Result<Vec<Leg>, ToolError> {
        let mut legs: Vec<Leg> = Vec::with_capacity(segments.len());
        for (i, segment) in segments.iter().enumerate() {
            // The first leg continues this stroke; each later one starts at the sample the one
            // before was sealed at.
            let (mut cond, times, last, resumed) = match legs.last() {
                None => {
                    let cond = match (&self.conditioner, segment.first()) {
                        (Some(c), _) => {
                            // A copy of this stroke's Hand and chain (once per limit reached).
                            let mut copy = self.conditioner(&c.first)?;
                            copy.hand.restore(c.hand.state());
                            copy.chain = c.chain.clone();
                            copy
                        }
                        (None, Some(first)) => self.conditioner(first)?,
                        (None, None) => return Err(ToolError::internal("A stroke reached its limit with no sample.")),
                    };
                    (cond, self.times, self.last, segment.to_vec())
                }
                Some(before) => {
                    let at = before.last.ok_or(ToolError::internal("A stroke reached its limit with no sample."))?;
                    let mut resumed = Vec::with_capacity(segment.len() + 1);
                    resumed.push(at);
                    resumed.extend_from_slice(segment);
                    (self.conditioner(&at)?, 0, None, resumed)
                }
            };
            let growth = cond.grow(&resumed)?;
            let (times, last) = count_times(times, last, &resumed);
            let end = if i + 1 == segments.len() { LegEnd::Open(Box::new(cond)) } else { LegEnd::Sealed(cond.finish()?) };
            legs.push(Leg { growth, samples: resumed, times, last, end });
        }
        Ok(legs)
    }

    /// How many of `legs` can be drawn: each continuation needs the room of a whole stroke in the
    /// backlog of seals ([`crate::session::MAX_BACKLOG`]), as a pen put down does, beside the seals
    /// before it. Counted before anything is sealed.
    fn fitting(&self, session: &Session, legs: &[Leg]) -> usize {
        let (mut room, mut fed) = (session.seal_room(), self.samples.len());
        for (i, leg) in legs.iter().enumerate() {
            room = room.saturating_sub(seal_cost(fed.saturating_add(leg.samples.len())));
            if room < STROKE_RESERVE && matches!(leg.end, LegEnd::Sealed(_)) {
                return i + 1;
            }
            fed = 0;
        }
        legs.len()
    }

    /// Seals each planned stroke but the last and opens its continuation, in order; the last
    /// stays open with its planned Hand and chain. With no room for a continuation the stroke
    /// before it is the last, and no stroke stays open.
    fn commit_legs(&mut self, session: &mut Session, legs: Vec<Leg>) -> Result<StrokeTail, ToolError> {
        let mut events = Vec::with_capacity(legs.len() * 2);
        let fitting = self.fitting(session, &legs);
        for (i, leg) in legs.into_iter().take(fitting).enumerate() {
            let Leg { growth, samples, times, last, end } = leg;
            match end {
                LegEnd::Open(cond) => {
                    self.knots.extend_from_slice(&growth.final_knots);
                    self.samples.extend(samples);
                    (self.conditioner, self.times, self.last) = (Some(*cond), times, last);
                    self.revision += 1;
                    let output = growth.output(self.tx, self.revision);
                    self.feed_tail(session, &output);
                    events.push(StrokeEvent::Grew(output));
                }
                LegEnd::Sealed(Finished { draw_scale, flush, stable, chain, .. }) => {
                    let (tx, revision) = (self.tx, self.revision + 1);
                    let mut knots = std::mem::take(&mut self.knots);
                    knots.extend_from_slice(&growth.final_knots);
                    knots.extend_from_slice(&flush);
                    self.conditioner = None;
                    let mut fed = std::mem::take(&mut self.samples);
                    fed.extend(samples);
                    let tail = self.final_feed(draw_scale, chain.clone());
                    let _ = session.seal_stroke(tx, SealedInput { draw_scale, knots: Arc::new(knots) }, tail)?;
                    let warning = session.journal_seal(tx, &fed);
                    let mut final_knots = growth.final_knots;
                    final_knots.extend(flush);
                    let output = StrokeOutput {
                        tx,
                        revision,
                        final_knots,
                        provisional: Vec::new(),
                        predicted: Vec::new(),
                        stable: growth.stable.start..stable.end,
                        tail: Vec::new(),
                    };
                    if i + 1 == fitting {
                        events.push(StrokeEvent::Grew(output));
                        events.push(StrokeEvent::Ended { sealed: tx, notices: [Message::new(ENDED_EARLY)].into_iter().chain(warning).collect(), chain });
                        break;
                    }
                    // If its input could not be kept, the continuation's outcome says so.
                    let notices = [Message::new(CONTINUED)].into_iter().chain(warning).collect();
                    let target = match self.start.target {
                        StrokeTarget::New { .. } => {
                            StrokeTarget::Object(session.reported(tx, "object").ok_or(ToolError::internal("A sealed stroke reported no object."))?)
                        }
                        same => same,
                    };
                    let next = StrokeStart { target, ..self.start.clone() };
                    let authority = self.authority.clone();
                    *self = StrokeSession::open(session, next, &authority, notices)?;
                    events.push(StrokeEvent::Grew(output));
                    events.push(StrokeEvent::Continued { sealed: tx, next: self.tx, message: Message::new(CONTINUED), chain });
                }
            }
        }
        Ok(StrokeTail { tx: self.tx, events })
    }

    /// Feeds a land stroke's worker tail (run by [`Session::work`]) with `output`: the stable
    /// vertices new since the last feed and the provisional tail.
    fn feed_tail(&mut self, session: &mut Session, output: &StrokeOutput) {
        if self.recipe.kind != Kind::Region {
            return;
        }
        let Some(c) = &self.conditioner else { return };
        let stable = c.chain.stable_vertices();
        let new = stable.get(self.fed..).unwrap_or_default();
        let target = self.start.target.object();
        let feed = OpenFeed {
            target,
            mode: self.start.mode,
            recipe: &self.recipe,
            seed: self.start.seed,
            draw_scale: c.first.scale,
            min_feature: self.min_feature,
            overrides: self.start.overrides(),
            stable: new,
            tail: &output.tail,
        };
        session.feed_open(self.tx, output.revision, feed);
        self.fed = stable.len();
    }

    /// What a land stroke's final revision is made from at its seal (#328 PR 3b1, S11): its
    /// finished `chain` and its tail's start, as [`StrokeSession::feed_tail`] feeds them; `None`
    /// for a stroke that is not land, which has no tail (S4).
    fn final_feed(&self, draw_scale: f64, chain: Vec<ChainVertex>) -> Option<FinalFeed> {
        if self.recipe.kind != Kind::Region {
            return None;
        }
        let target = self.start.target.object();
        Some(FinalFeed {
            target,
            mode: self.start.mode,
            recipe: self.recipe.clone(),
            seed: self.start.seed,
            draw_scale,
            min_feature: self.min_feature,
            overrides: self.start.overrides(),
            chain: Arc::new(chain),
        })
    }

    /// Admits an open stroke transaction with `notices` for its outcome.
    fn open(session: &mut Session, start: StrokeStart, authority: &Authority, notices: Vec<Message>) -> Result<StrokeSession, ToolError> {
        let recipe = session.brush_recipe(&start.brush)?.clone();
        let map = session.view().0.ok_or(ToolError::NoMap)?;
        let (limits, min_feature) = (map.meta().limits, Mu(map.meta().min_feature_mu));
        let job = StrokeJob { start: start.clone(), sealed: None, notices, eval: Eval::Deferred(None) };
        let admitted = session.admit_stroke(job, authority)?;
        Ok(StrokeSession {
            tx: admitted.tx,
            start,
            authority: authority.clone(),
            recipe,
            limits,
            min_feature,
            evaluator: session.stroke_evaluator(),
            conditioner: None,
            knots: Vec::new(),
            samples: Vec::new(),
            times: 0,
            last: None,
            revision: 0,
            fed: 0,
        })
    }

    /// Runs the Hand over `samples` (all within the limit) and evaluates the chain so far; on a
    /// refusal nothing has changed.
    fn feed(&mut self, samples: &[Sample]) -> Result<Growth, ToolError> {
        let growth = match (&mut self.conditioner, samples.first()) {
            (Some(c), _) => c.grow(samples)?,
            (None, Some(first)) => {
                let mut c = self.conditioner(first)?;
                let growth = c.grow(samples)?;
                self.conditioner = Some(c);
                growth
            }
            (None, None) => return Ok(Growth { final_knots: Vec::new(), provisional: Vec::new(), predicted: Vec::new(), stable: 0..0, tail: Vec::new() }),
        };
        self.knots.extend_from_slice(&growth.final_knots);
        self.samples.extend_from_slice(samples);
        (self.times, self.last) = count_times(self.times, self.last, samples);
        Ok(growth)
    }

    /// Pen-up: flushes the Hand into the wet chain and finishes it (returning the final chain and
    /// its tolerance on [`SealedStroke`], as [`StrokeEvent::Continued`] does), and moves the
    /// transaction to `Sealed`, staged at once with its ids (its value says `"evaluating": true`);
    /// its stored result is computed by the scheduler ([`Session::work`]) or by its commit, which
    /// commits in admission order. A stroke with no sample is withdrawn and refused. Refused (and
    /// withdrawn) when it does not apply.
    ///
    /// With a recovery folder, its recovery envelope (the samples and everything else its
    /// re-application needs, `format::StrokeRecovery`) is journalled as its sealed input before
    /// this returns, so a crash before it commits loses nothing: the next recovery offers it
    /// ([`Session::recovered_strokes`]). If that cannot be written, the value's `warnings` say so.
    pub fn seal(mut self, session: &mut Session) -> Result<SealedStroke, ToolError> {
        if session.state(self.tx) != Some(TxState::Open) {
            return Err(ToolError::NotPending { tx: self.tx.get() });
        }
        let Some(c) = self.conditioner.take() else {
            session.withdraw(self.tx)?;
            return Err(crate::invalid!("input.samples", "must hold at least one sample"));
        };
        let Finished { draw_scale, flush, chain, tolerance, .. } = match c.finish() {
            Ok(finished) => finished,
            Err(e) => {
                session.withdraw(self.tx)?;
                return Err(e);
            }
        };
        self.knots.extend(flush);
        let tail = self.final_feed(draw_scale, chain.clone());
        let sealed = SealedInput { draw_scale, knots: Arc::new(self.knots) };
        let mut value = session.seal_stroke(self.tx, sealed, tail)?;
        if let Some(warning) = session.journal_seal(self.tx, &self.samples)
            && let Some(o) = value.as_object_mut()
        {
            let warnings = o.entry("warnings").or_insert_with(|| serde_json::Value::Array(Vec::new()));
            if let Some(list) = warnings.as_array_mut() {
                list.push(serde_json::Value::String(warning.english()));
            }
        }
        Ok(SealedStroke { tx: self.tx, value, chain, tolerance })
    }

    /// Withdraws this stroke only: earlier sealed transactions still commit, later ones are
    /// rebased.
    pub fn cancel(self, session: &mut Session) -> Result<(), ToolError> {
        session.withdraw(self.tx)
    }
}
