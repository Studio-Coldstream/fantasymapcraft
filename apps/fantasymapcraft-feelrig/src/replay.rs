//! `fantasymapcraft-feelrig replay`: a recording drawn again, headless, through the same rig, at
//! its recorded frame boundaries or another split of its samples; the knot and body hashes per
//! stroke, and with `--check-batching` a comparison over several seeded splits.

use fantasymapcraft_gpu::Gpu;
use fantasymapcraft_stroke::Device;

use crate::land::{LandWet, TailLag};
use crate::record::{Recording, StrokeEnd};
use crate::rig::{Rig, RigConfig};
use crate::view::View;
use crate::{RECIPES, Side, body_hash, bytes_hash};

/// How a stroke's samples are split into frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Batch {
    /// As recorded.
    Frames,
    /// `n` samples a frame.
    Fixed(usize),
    /// Frames of 0 to 12 samples, chosen by a seeded generator.
    Random(u64),
}

impl Batch {
    /// `frames`, a number, or `random:<seed>`.
    pub fn parse(s: &str) -> Result<Batch, String> {
        if s == "frames" {
            return Ok(Batch::Frames);
        }
        if let Some(seed) = s.strip_prefix("random:") {
            return seed.parse().map(Batch::Random).map_err(|_| format!("--batch {s}: the seed is not a whole number"));
        }
        match s.parse::<usize>() {
            Ok(n) if n > 0 => Ok(Batch::Fixed(n)),
            _ => Err(format!("--batch {s} is not frames, a number above 0 or random:<seed>")),
        }
    }

    /// The frame sizes for `n` samples recorded in `frames`.
    pub fn split(self, frames: &[u32], n: usize) -> Vec<usize> {
        match self {
            Batch::Frames => frames.iter().map(|&f| f as usize).collect(),
            Batch::Fixed(k) => {
                let k = k.max(1);
                (0..n.div_ceil(k)).map(|i| k.min(n - i * k)).collect()
            }
            Batch::Random(seed) => {
                let mut state = seed;
                let mut out = Vec::new();
                let mut left = n;
                while left > 0 {
                    let k = (splitmix(&mut state) % 13) as usize;
                    out.push(k.min(left));
                    left -= k.min(left);
                }
                out
            }
        }
    }
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// One replayed stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct Replayed {
    /// Its number in the recording, from 1.
    pub number: usize,
    pub side: Side,
    pub recipe: String,
    pub end: StrokeEnd,
    /// The knots' hash, for a committed stroke.
    pub knots: Option<String>,
    /// The dry body's hash, for a committed vector stroke.
    pub body: Option<String>,
}

/// How a replay is run besides its batching.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayOptions {
    /// Every stroke painted with this recipe instead of its recorded one (`--recipe`).
    pub recipe: Option<String>,
    /// Frames fed at the times their samples were recorded (`--paced`), so the land tail's lag is
    /// measured as it would be live.
    pub paced: bool,
    /// How land strokes are drawn wet.
    pub land_wet: LandWet,
}

impl Default for ReplayOptions {
    fn default() -> Self {
        ReplayOptions { recipe: None, paced: false, land_wet: LandWet::Joined }
    }
}

/// A replay's outcome.
#[derive(Debug)]
pub struct Replay {
    pub strokes: Vec<Replayed>,
    /// Per frame of a land stroke drawn with the worker tail: its lag.
    pub tail: Vec<TailLag>,
    /// The raster canvas's bytes, hashed, at the end.
    pub raster: String,
    /// The rig as the replay left it (settled).
    pub rig: Rig,
}

fn device(d: fantasymapcraft_brush_model::Device) -> Device {
    fantasymapcraft_brush::hand::device(d)
}

/// When each frame of `split` (sample counts) is drawn, ms on the samples' clock: a frame with
/// samples at its last sample; frames without samples (the pen held still) spread evenly between
/// the frames with samples around them, and after the last one at the median interval between
/// frames with samples.
pub fn frame_times(split: &[usize], samples: &[fantasymapcraft_base::Sample]) -> Vec<f64> {
    let mut at = 0usize;
    let known: Vec<Option<f64>> = split
        .iter()
        .map(|&k| {
            let end = (at + k).min(samples.len());
            let t = (end > at).then(|| samples.get(end - 1).map(|x| x.t_ms)).flatten();
            at = end;
            t
        })
        .collect();
    let mut steps: Vec<f64> = known.iter().flatten().zip(known.iter().flatten().skip(1)).map(|(a, b)| b - a).collect();
    steps.sort_by(f64::total_cmp);
    let step = steps.get(steps.len() / 2).copied().unwrap_or(16.0);
    let first = samples.first().map_or(0.0, |x| x.t_ms);
    let mut out = Vec::with_capacity(known.len());
    let mut i = 0;
    while i < known.len() {
        if let Some(Some(t)) = known.get(i) {
            out.push(*t);
            i += 1;
            continue;
        }
        let before = out.last().copied().unwrap_or(first);
        let j = (i..known.len()).find(|&j| known.get(j).is_some_and(Option::is_some)).unwrap_or(known.len());
        let gap = (j - i) as f64;
        let after = known.get(j).copied().flatten();
        for k in 1..=(j - i) {
            out.push(match after {
                Some(b) => before + (b - before) * k as f64 / (gap + 1.0),
                None => before + step * k as f64,
            });
        }
        i = j;
    }
    out
}

/// Replays `rec` on `gpu` with `batch` (see the [module](self) docs).
pub fn replay(gpu: Gpu, rec: &Recording, batch: Batch) -> Result<Replay, String> {
    replay_with(gpu, rec, batch, &ReplayOptions::default())
}

/// [`replay`] with `options`.
pub fn replay_with(gpu: Gpu, rec: &Recording, batch: Batch, options: &ReplayOptions) -> Result<Replay, String> {
    let first = rec.strokes.first().map_or(View::new(256, 256), |s| s.view);
    let mut rig = Rig::new(gpu, RigConfig { map: rec.map, view: first }, rec.knobs.clone())?;
    rig.set_land_wet(options.land_wet);
    let mut out = Vec::new();
    let mut tail = Vec::new();
    let mut vector_order = Vec::new();
    for (i, s) in rec.strokes.iter().enumerate() {
        let number = i + 1;
        let name = options.recipe.as_deref().unwrap_or(&s.recipe);
        let recipe = RECIPES.iter().position(|r| *r == name).ok_or_else(|| format!("stroke {number}: an unknown recipe"))?;
        rig.set_side(s.side)?;
        rig.set_recipe(recipe)?;
        if rig.drying() >= crate::vector::MAX_DRYING || rig.view() != s.view || rig.must_wait() {
            rig.settle();
        }
        rig.set_view(s.view).map_err(|e| format!("stroke {number}: {e}"))?;
        rig.pen_down(device(s.input.device)).map_err(|e| format!("stroke {number}: {e}"))?;
        let said = |rig: &mut Rig| rig.take_messages().join(" ");
        let mut at = 0;
        let (start, t0) = (std::time::Instant::now(), s.input.samples.first().map_or(0.0, |x| x.t_ms));
        let split = batch.split(&s.frames, s.input.samples.len());
        let due = frame_times(&split, &s.input.samples);
        for (n, k) in split.into_iter().enumerate() {
            let end = (at + k).min(s.input.samples.len());
            if options.paced
                && let Some(t) = due.get(n)
            {
                let due = std::time::Duration::from_secs_f64(((t - t0) / 1000.0).max(0.0));
                if let Some(wait) = due.checked_sub(start.elapsed()) {
                    std::thread::sleep(wait);
                }
            }
            let report = rig.feed(s.input.samples.get(at..end).unwrap_or_default());
            if report.land_wet.is_some_and(LandWet::uses_worker) {
                tail.extend(report.tail_lag);
            }
            at = end;
            if !rig.stroke_open() {
                // Every recorded sample was taken live, so the replay must take them all too.
                return Err(format!("stroke {number}: the replay ended it after {at} of {} samples: {}", s.input.samples.len(), said(&mut rig)));
            }
        }
        let finished = match s.end {
            StrokeEnd::Cancelled => {
                rig.cancel();
                None
            }
            StrokeEnd::Up | StrokeEnd::Cut => {
                let f = rig.pen_up().map_err(|e| format!("stroke {number}: {e}"))?;
                Some(f.ok_or_else(|| format!("stroke {number}: recorded as committed, but the replay committed nothing: {}", said(&mut rig)))?)
            }
        };
        if finished.as_ref().is_some_and(|f| f.side == Side::Vector) {
            vector_order.push(out.len());
        }
        out.push(Replayed { number, side: s.side, recipe: name.to_owned(), end: s.end, knots: finished.map(|f| f.knots_hash()), body: None });
        for m in rig.take_messages() {
            eprintln!("stroke {number}: {m}");
        }
    }
    rig.settle();
    let bodies = rig.vector_bodies();
    if bodies.len() != vector_order.len() || bodies.iter().any(Option::is_none) {
        let dried = bodies.iter().filter(|b| b.is_some()).count();
        return Err(format!("{dried} of {} vector strokes dried in the replay: {}", vector_order.len(), rig.take_messages().join(" ")));
    }
    for (body, &i) in bodies.iter().zip(&vector_order) {
        if let (Some(b), Some(r)) = (body, out.get_mut(i)) {
            r.body = Some(body_hash(b));
        }
    }
    let raster = bytes_hash(rig.raster_canvas()?.rgba());
    Ok(Replay { strokes: out, tail, raster, rig })
}

/// Replays `rec` at its recorded frames and at `splits` seeded splits from `seed`; the
/// differences in knots, bodies or the raster canvas, in words (empty when there are none).
pub fn check_batching(gpu: &Gpu, rec: &Recording, seed: u64, splits: u32) -> Result<Vec<String>, String> {
    let base = replay(gpu.clone(), rec, Batch::Frames)?;
    let mut diffs = Vec::new();
    for i in 0..u64::from(splits) {
        let batch = Batch::Random(seed.wrapping_add(i));
        let other = replay(gpu.clone(), rec, batch)?;
        for (a, b) in base.strokes.iter().zip(&other.strokes) {
            if a.knots != b.knots {
                diffs.push(format!("stroke {}: knots differ with {batch:?}", a.number));
            }
            if a.body != b.body {
                diffs.push(format!("stroke {}: the dry body differs with {batch:?}", a.number));
            }
        }
        if base.raster != other.raster {
            diffs.push(format!("the raster canvas differs with {batch:?}"));
        }
    }
    Ok(diffs)
}
