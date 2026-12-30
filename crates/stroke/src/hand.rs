//! The Hand: samples in, knots out (CONCEPT §2.7).
//!
//! # The rules
//!
//! **Refusals, before any work (G2).** A `push` checks its whole batch first and changes nothing
//! if any sample is refused: one that fails `Sample::check`, lies outside the map's extent, has a
//! scale outside [`MIN_SCALE`]..=[`MAX_SCALE`], is **earlier than the last accepted sample**, ends
//! more than [`MAX_DURATION_MS`] after the first, or would be distinct sample time number
//! [`MAX_SAMPLES`]` + 1`. The sample's `tool` is not read: the device is the Hand's.
//!
//! **Duplicate timestamps: the last wins, across calls.** Samples are grouped by `t_ms`. The newest
//! group is held *pending*: it moves the provisional knots, the prediction and the lag (display
//! only), but it reaches the filters and the knot writer only when a sample with a later `t_ms`
//! arrives or at `flush`. A sample with the same `t_ms`, in this call or a later one, replaces it.
//!
//! **De-jitter.** The 1€ filter (Casiez, Roussel and Vogel, CHI 2012) on the position. The speed
//! is the length of the low-passed velocity **in screen pixels per second, using each sample's own
//! scale**; the cutoff is `(min_cutoff_hz + beta × speed) / strength` and one smoothing factor
//! `α = 1 / (1 + τ / T_e)`, `τ = 1 / (2π f_c)`, is applied to both axes (so the filter has no
//! preferred direction). The filtered position is kept in map units: the low pass is linear in the
//! position, so only the speed needs pixels, and a pan during the stroke changes nothing. `T_e` is
//! the time since the previous sample, at least [`MIN_DT_MS`]. Strength 0 passes the position
//! through. Within the parameters' ranges and the sample limits every value on the way is finite:
//! the speed is at most about `2·10¹⁸` px/s, so the cutoff is at most about `2·10²⁴` Hz.
//!
//! **Stabiliser**, on the de-jittered position: none, a pulled string of `px × scale` map units,
//! or an exponential pull whose time constant is
//! `strength × adaptive_tau_ms / (1 + speed / adaptive_ref_speed)`.
//!
//! **Knot writer.** Each committed sample offers a candidate knot at the stabilised position,
//! rounded half to even to the grid. Against the newest *settled* knot:
//! - a candidate on the same grid point is dropped (a zero-length span), and takes a loose knot
//!   with it;
//! - a candidate closer than `spacing_px × scale` (the candidate's own scale) is the **loose**
//!   knot: it replaces the previous loose knot and follows the pen;
//! - any other candidate becomes the newest settled knot.
//!
//! The first sample's knot is settled. A settled knot never changes again, and is reported
//! **final** as soon as a successor exists; the newest knot is **provisional**. `u` is the sum of
//! the distances between consecutive knots' grid points, each rounded half to even and at least
//! one quantum; `dt_ms` is the difference of the two knots' times since the first sample, each
//! rounded to a millisecond; `speed` is the filter's speed estimate.
//!
//! **Pressure.** `Pen` and `Synthetic`: as the sample gives it, and where it gives none, the
//! speed-to-pressure map of the speed. `Mouse` and `Touch`: always the map, times the in-taper of
//! the knot's distance from the start in screen pixels ([`crate::taper`]); the out-taper is never
//! written. **Start spike:** a pen's first knot takes the lesser of the first two committed
//! samples' pressures (a tap keeps its own).
//!
//! **Prediction.** One point: the tip moved on by its latest step's velocity for
//! `min(prediction_ms, frame_ms)`. There is none when the latest raw step does not point the way
//! the tip moved (the pen turned back or stopped), so an overshoot is retracted in the same call.
//! It is returned apart from the knots and never written to them.
//!
//! **Flush.** The pending group is committed; then a last candidate is offered at the last real
//! sample's own position, which moves the tip by the lag [`Hand::lag`] reported; then every
//! remaining knot is final.

use std::fmt;

use fantasymapcraft_base::canon::{round_half_even, to_grid};
use fantasymapcraft_base::{Limits, QUANTA_PER_MU, Quanta, Sample};

use crate::error::HandError;
use crate::knot::{HandKnot, Point, quantise_pressure, quantise_tilt, quantise_twist, saturating_u32};
use crate::params::{Device, HandParams, Stabiliser};
use crate::taper::taper_in_factor;

/// The most distinct sample times in one stroke (as `brush-model`'s `MAX_SAMPLES`).
pub const MAX_SAMPLES: u64 = 1 << 17;
/// The longest stroke, first sample to last, in milliseconds (one day).
pub const MAX_DURATION_MS: f64 = 86_400_000.0;
/// The smallest and largest view scale, in map units per screen pixel.
pub const MIN_SCALE: f64 = 1.0e-6;
pub const MAX_SCALE: f64 = 1.0e6;
/// The shortest time step the filters use, in milliseconds: two samples closer in time than this
/// are filtered as if this far apart, so no velocity overflows.
pub const MIN_DT_MS: f64 = 0.001;

/// The pressure a device without pressure is given when the caller supplied no map.
const UNMAPPED_PRESSURE: f64 = 1.0;

/// The speed, in screen pixels per second, to a pressure from 0 to 1. Pure: the knots depend on
/// it. Values outside 0 to 1 are clamped.
pub type SpeedToPressure = Box<dyn Fn(f64) -> f64 + Send + Sync>;

/// What one `push` gives back.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tail {
    /// Knots that became final in this call, in order. Over a stroke these, followed by what
    /// `flush` returns, are the ribbon's knots.
    pub final_knots: Vec<HandKnot>,
    /// The knots after the final ones as they stand now, the pending sample included: drawn wet,
    /// replaced by the next call's. At most two; none when the pen has come back onto the
    /// last final knot's grid point.
    pub provisional: Vec<HandKnot>,
    /// The predicted tip, in map units: none or one point, replaced by the next call's.
    pub predicted: Vec<Point>,
}

/// How far the displayed tip is behind the pen (CONCEPT §2.7: filter delay is part of latency).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Lag {
    /// From the newest sample to the tip (de-jitter and stabiliser together), in screen pixels at
    /// that sample's scale. This is how far `flush` would move the tip.
    pub distance_px: f64,
    /// The de-jitter filter's share: from the newest sample to the filtered position.
    pub dejitter_px: f64,
    /// The time constants at the current speed, in milliseconds: the 1€ filter's, plus the
    /// adaptive stabiliser's. A pulled string adds distance but no time constant.
    pub time_ms: f64,
}

struct Ctx<'a> {
    params: &'a HandParams,
    device: Device,
    map: Option<&'a (dyn Fn(f64) -> f64 + Send + Sync)>,
}

impl Ctx<'_> {
    fn mapped(&self, speed: f64) -> f64 {
        let p = self.map.map_or(UNMAPPED_PRESSURE, |f| f(speed));
        if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) }
    }

    fn tapered(&self) -> bool {
        matches!(self.device, Device::Mouse | Device::Touch)
    }
}

/// A written knot with what the next one is measured from.
#[derive(Clone, Copy, Debug)]
struct Rec {
    knot: HandKnot,
    /// The unrounded position, in map units.
    x: f64,
    y: f64,
    /// Distance from the start along the knots, in screen pixels.
    dist_px: f64,
    /// Whole milliseconds since the first sample.
    t_round: f64,
}

/// What a committed sample offers the knot writer.
#[derive(Clone, Copy, Debug)]
struct Cand {
    x: f64,
    y: f64,
    scale: f64,
    /// Before the in-taper.
    pressure: f64,
    tilt_x: i16,
    tilt_y: i16,
    twist: u16,
    speed: u32,
    t_round: f64,
}

fn grid(mu: f64) -> i64 {
    // Samples are checked against the extent and every position here is a weighted mean of
    // samples, so the conversion cannot fail; 0 keeps the function total.
    to_grid(mu * QUANTA_PER_MU as f64).unwrap_or(0)
}

fn length(dx: f64, dy: f64) -> f64 {
    (dx * dx + dy * dy).sqrt()
}

/// The low-pass factor for cutoff `hz` over a step of `dt_s` seconds.
fn alpha(hz: f64, dt_s: f64) -> f64 {
    let tau = 1.0 / (std::f64::consts::TAU * hz);
    1.0 / (1.0 + tau / dt_s)
}

/// The filter and writer state: a function of the committed samples only.
#[derive(Clone, Debug, Default)]
struct Core {
    ticks: u64,
    t0: f64,
    // The last committed sample.
    raw_t: f64,
    raw_x: f64,
    raw_y: f64,
    raw_scale: f64,
    first_pressure: Option<f32>,
    // De-jitter: position in map units, velocity in screen pixels per second.
    fx: f64,
    fy: f64,
    vx: f64,
    vy: f64,
    tau_ms: f64,
    // Stabiliser.
    sx: f64,
    sy: f64,
    stab_tau_ms: f64,
    /// The predicted tip's offset from the stabilised position, in map units.
    predict: Option<(f64, f64)>,
    settled: Option<Rec>,
    /// Whether `settled` has been given out as final.
    reported: bool,
    loose: Option<Rec>,
    last: Option<Cand>,
}

impl Core {
    /// Commits one sample: filters, stabiliser, knot writer. Newly final knots go to `out`.
    fn tick(&mut self, ctx: &Ctx<'_>, s: &Sample, out: &mut Vec<HandKnot>) {
        let p = ctx.params;
        let first = self.ticks == 0;
        if first {
            self.t0 = s.t_ms;
            (self.fx, self.fy, self.sx, self.sy) = (s.x, s.y, s.x, s.y);
            self.first_pressure = s.pressure;
        } else {
            let dt_s = (s.t_ms - self.raw_t).max(MIN_DT_MS) / 1000.0;
            let (raw_dx, raw_dy) = (s.x - self.raw_x, s.y - self.raw_y);
            // Speed estimate, in screen pixels per second at this sample's scale.
            let ad = alpha(p.tuning.d_cutoff_hz, dt_s);
            self.vx += ad * (raw_dx / s.scale / dt_s - self.vx);
            self.vy += ad * (raw_dy / s.scale / dt_s - self.vy);
            let speed = length(self.vx, self.vy);
            // De-jitter.
            if p.dejitter > 0.0 {
                let hz = (p.tuning.min_cutoff_hz + p.tuning.beta * speed) / p.dejitter;
                let a = alpha(hz, dt_s);
                self.fx += a * (s.x - self.fx);
                self.fy += a * (s.y - self.fy);
                self.tau_ms = 1000.0 / (std::f64::consts::TAU * hz);
            } else {
                (self.fx, self.fy, self.tau_ms) = (s.x, s.y, 0.0);
            }
            // Stabiliser.
            let (old_sx, old_sy) = (self.sx, self.sy);
            self.stab_tau_ms = 0.0;
            match p.stabiliser {
                Stabiliser::None => (self.sx, self.sy) = (self.fx, self.fy),
                Stabiliser::Pulled { px } => {
                    let string = px * s.scale;
                    let (dx, dy) = (self.fx - self.sx, self.fy - self.sy);
                    let d = length(dx, dy);
                    if d > string {
                        let k = (d - string) / d;
                        self.sx += dx * k;
                        self.sy += dy * k;
                    }
                }
                Stabiliser::Adaptive { strength } => {
                    let tau_s = strength * p.tuning.adaptive_tau_ms / 1000.0 / (1.0 + speed / p.tuning.adaptive_ref_speed);
                    let a = 1.0 / (1.0 + tau_s / dt_s);
                    self.sx += a * (self.fx - self.sx);
                    self.sy += a * (self.fy - self.sy);
                    self.stab_tau_ms = tau_s * 1000.0;
                }
            }
            // Prediction: only while the pen still goes the way the tip went.
            let (step_x, step_y) = (self.sx - old_sx, self.sy - old_sy);
            let ahead_s = f64::from(p.prediction_ms).min(p.tuning.frame_ms) / 1000.0;
            let agrees = step_x * raw_dx + step_y * raw_dy > 0.0;
            self.predict = (agrees && ahead_s > 0.0).then(|| (step_x / dt_s * ahead_s, step_y / dt_s * ahead_s));
        }
        (self.raw_t, self.raw_x, self.raw_y, self.raw_scale) = (s.t_ms, s.x, s.y, s.scale);

        let speed = length(self.vx, self.vy);
        let given = if ctx.tapered() { None } else { s.pressure };
        let cand = Cand {
            x: self.sx,
            y: self.sy,
            scale: s.scale,
            pressure: given.map_or_else(|| ctx.mapped(speed), f64::from),
            tilt_x: s.tilt.map_or(0, |t| quantise_tilt(t.x)),
            tilt_y: s.tilt.map_or(0, |t| quantise_tilt(t.y)),
            twist: s.twist.map_or(0, quantise_twist),
            speed: saturating_u32(speed * s.scale * QUANTA_PER_MU as f64),
            t_round: round_half_even(s.t_ms - self.t0),
        };
        if first {
            let pressure = cand.pressure * if ctx.tapered() { taper_in_factor(0.0, p.mouse.in_px) } else { 1.0 };
            let knot = HandKnot {
                x: grid(cand.x),
                y: grid(cand.y),
                u: 0,
                dt_ms: 0,
                pressure: quantise_pressure(pressure),
                tilt_x: cand.tilt_x,
                tilt_y: cand.tilt_y,
                twist: cand.twist,
                speed: cand.speed,
            };
            self.settled = Some(Rec { knot, x: cand.x, y: cand.y, dist_px: 0.0, t_round: cand.t_round });
        } else {
            if self.ticks == 1 && ctx.device == Device::Pen {
                self.guard_start_spike(s.pressure);
            }
            self.place(ctx, &cand, out);
        }
        self.last = Some(cand);
        self.ticks += 1;
    }

    /// The start-spike guard: the first knot takes the lesser of the first two samples' pressures.
    fn guard_start_spike(&mut self, second: Option<f32>) {
        if let (Some(first), Some(second), Some(rec)) = (self.first_pressure, second, self.settled.as_mut())
            && second < first
        {
            rec.knot.pressure = quantise_pressure(f64::from(second));
        }
    }

    /// The knot writer's rule for one candidate (the module's doc).
    fn place(&mut self, ctx: &Ctx<'_>, c: &Cand, out: &mut Vec<HandKnot>) {
        let Some(prev) = self.settled else { return };
        let (gx, gy) = (grid(c.x), grid(c.y));
        if (gx, gy) == (prev.knot.x, prev.knot.y) {
            self.loose = None;
            return;
        }
        let d = length(c.x - prev.x, c.y - prev.y);
        let dist_px = prev.dist_px + d / c.scale;
        let grid_d = length((gx - prev.knot.x) as f64, (gy - prev.knot.y) as f64);
        let pressure = c.pressure * if ctx.tapered() { taper_in_factor(dist_px, ctx.params.mouse.in_px) } else { 1.0 };
        let knot = HandKnot {
            x: gx,
            y: gy,
            u: prev.knot.u.saturating_add(to_grid(grid_d).unwrap_or(i64::MAX).max(1)),
            dt_ms: saturating_u32(c.t_round - prev.t_round),
            pressure: quantise_pressure(pressure),
            tilt_x: c.tilt_x,
            tilt_y: c.tilt_y,
            twist: c.twist,
            speed: c.speed,
        };
        let rec = Rec { knot, x: c.x, y: c.y, dist_px, t_round: c.t_round };
        // `prev` now has a successor, so it is final.
        if !self.reported {
            out.push(prev.knot);
        }
        if d < ctx.params.tuning.spacing_px * c.scale {
            self.loose = Some(rec);
            self.reported = true;
        } else {
            self.settled = Some(rec);
            self.loose = None;
            self.reported = false;
        }
    }

    /// The knots not yet given out as final, in order.
    fn remaining(&self, out: &mut Vec<HandKnot>) {
        if let Some(rec) = self.settled.filter(|_| !self.reported) {
            out.push(rec.knot);
        }
        out.extend(self.loose.map(|rec| rec.knot));
    }

    /// The flush transition: the tip goes to the last committed sample's own position.
    fn finish(&mut self, ctx: &Ctx<'_>, out: &mut Vec<HandKnot>) {
        if let Some(last) = self.last {
            (self.fx, self.fy, self.sx, self.sy) = (self.raw_x, self.raw_y, self.raw_x, self.raw_y);
            self.predict = None;
            self.place(ctx, &Cand { x: self.raw_x, y: self.raw_y, ..last }, out);
        }
        self.remaining(out);
    }

    fn lag(&self) -> Lag {
        if self.ticks == 0 {
            return Lag::default();
        }
        Lag {
            distance_px: length(self.raw_x - self.sx, self.raw_y - self.sy) / self.raw_scale,
            dejitter_px: length(self.raw_x - self.fx, self.raw_y - self.fy) / self.raw_scale,
            time_ms: self.tau_ms + self.stab_tau_ms,
        }
    }
}

/// One stroke's Hand. Feed it samples with [`Hand::push`] as they arrive, in any batches, and end
/// the stroke with [`Hand::flush`].
pub struct Hand {
    params: HandParams,
    device: Device,
    limits: Limits,
    map: Option<SpeedToPressure>,
    core: Core,
    /// The newest timestamp group's last sample: not yet committed.
    pending: Option<Sample>,
    /// Distinct sample times accepted so far.
    count: u64,
    first_t: Option<f64>,
}

/// A Hand's state between pushes ([`Hand::state`]).
#[derive(Clone, Debug)]
pub struct HandState {
    core: Core,
    pending: Option<Sample>,
    count: u64,
    first_t: Option<f64>,
}

impl fmt::Debug for Hand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hand")
            .field("params", &self.params)
            .field("device", &self.device)
            .field("core", &self.core)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl Hand {
    /// A Hand for one stroke of `device` with checked `params` (see
    /// [`crate::DeviceDefaults::resolve`]), the default map extent and no speed-to-pressure map (a
    /// device without pressure then gets full pressure).
    pub fn new(params: HandParams, device: Device) -> Result<Self, HandError> {
        params.validate()?;
        Ok(Self { params, device, limits: Limits::default(), map: None, core: Core::default(), pending: None, count: 0, first_t: None })
    }

    /// The same Hand, refusing samples outside `limits`' extent instead of the default one.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    /// The same Hand, taking the pressure of a device that has none from `map` (the brush's
    /// speed-to-pressure curve).
    #[must_use]
    pub fn with_speed_to_pressure(self, map: SpeedToPressure) -> Self {
        Self { map: Some(map), ..self }
    }

    pub fn params(&self) -> &HandParams {
        &self.params
    }

    pub fn device(&self) -> Device {
        self.device
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx { params: &self.params, device: self.device, map: self.map.as_deref() }
    }

    /// Checks a batch against the limits and the samples before it, changing nothing; returns the
    /// count of distinct sample times and the first time as they would be after it.
    fn check(&self, samples: &[Sample]) -> Result<(u64, Option<f64>), HandError> {
        let mut last_t = self.pending.map(|p| p.t_ms);
        let (mut count, mut first_t) = (self.count, self.first_t);
        for s in samples {
            s.check()?;
            let inside = |v: f64| to_grid(v * QUANTA_PER_MU as f64).is_some_and(|q| self.limits.check_coordinate(Quanta(q)).is_ok());
            if !(inside(s.x) && inside(s.y)) {
                return Err(HandError::OutsideExtent);
            }
            if !(MIN_SCALE..=MAX_SCALE).contains(&s.scale) {
                return Err(HandError::Scale);
            }
            match last_t {
                Some(last) if s.t_ms < last => return Err(HandError::EarlierTime),
                Some(last) if s.t_ms == last => {}
                _ => {
                    count += 1;
                    if count > MAX_SAMPLES {
                        return Err(HandError::TooManySamples);
                    }
                }
            }
            let origin = *first_t.get_or_insert(s.t_ms);
            // Both times are finite, so the difference is a number or infinite.
            if s.t_ms - origin > MAX_DURATION_MS {
                return Err(HandError::TooLong);
            }
            last_t = Some(s.t_ms);
        }
        Ok((count, first_t))
    }

    /// Takes the next samples of the stroke, in time order. The whole batch is checked first; on
    /// an error nothing has changed. The final knots do not depend on how the stroke's samples
    /// were divided between calls.
    pub fn push(&mut self, samples: &[Sample]) -> Result<Tail, HandError> {
        let (count, first_t) = self.check(samples)?;
        (self.count, self.first_t) = (count, first_t);
        let mut final_knots = Vec::new();
        for s in samples {
            if let Some(held) = self.pending.replace(*s)
                && held.t_ms != s.t_ms
            {
                let ctx = Ctx { params: &self.params, device: self.device, map: self.map.as_deref() };
                self.core.tick(&ctx, &held, &mut final_knots);
            }
        }
        let (shown, provisional) = self.shown();
        let predicted = shown.predict.map(|(dx, dy)| Point { x: shown.sx + dx, y: shown.sy + dy }).into_iter().collect();
        Ok(Tail { final_knots, provisional, predicted })
    }

    /// Everything [`Hand::push`] changes, to put back with [`Hand::restore`] when a caller refuses
    /// what a push gave (its own later step failed). It costs what a push's display copy costs.
    pub fn state(&self) -> HandState {
        HandState { core: self.core.clone(), pending: self.pending, count: self.count, first_t: self.first_t }
    }

    /// Puts the Hand back as it was when `state` was taken from it: the pushes since are undone.
    pub fn restore(&mut self, state: HandState) {
        let HandState { core, pending, count, first_t } = state;
        (self.core, self.pending, self.count, self.first_t) = (core, pending, count, first_t);
    }

    /// The state as displayed: the committed state with the pending sample applied to a copy.
    fn shown(&self) -> (Core, Vec<HandKnot>) {
        let mut core = self.core.clone();
        let mut knots = Vec::new();
        if let Some(held) = &self.pending {
            core.tick(&self.ctx(), held, &mut knots);
        }
        core.remaining(&mut knots);
        (core, knots)
    }

    /// The lag of the displayed tip behind the newest sample, the pending one included.
    pub fn lag(&self) -> Lag {
        self.shown().0.lag()
    }

    /// Ends the stroke (pen-up): commits the pending sample, moves the tip to the last real
    /// sample and returns the knots not yet returned as final, which are final now. The
    /// prediction is gone with the Hand. A stroke without samples has no knots.
    pub fn flush(mut self) -> Vec<HandKnot> {
        let mut out = Vec::new();
        let ctx = Ctx { params: &self.params, device: self.device, map: self.map.as_deref() };
        if let Some(held) = self.pending.take() {
            self.core.tick(&ctx, &held, &mut out);
        }
        self.core.finish(&ctx, &mut out);
        out
    }
}
