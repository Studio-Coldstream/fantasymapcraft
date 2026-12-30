//! The per-frame trace (`--trace` or `F6`): JSON lines in `target/feelrig/trace-<ms>.jsonl`, a
//! header then one line per frame, and `report`, which reads one back and prints the p50, p95 and
//! maximum of sample → submit and of each stage, per stroke and overall (criterion 7's first
//! numbers).
//!
//! **The land tail** (P1-C2): for a land stroke drawn with the worker tail, how many frames and
//! milliseconds the rough edge shown was behind the frame, and each result's compute time.
//!
//! **Sample → submit** is from the oldest sample a frame drained (its synthetic stamp, see
//! [`crate::input`]) to the frame's `queue.submit` of the rig's composite, on the same clock.
//! **`WetOverlay::update` reads the whole chain each frame**, so the vector side's `draw_ms` grows
//! with the stroke (criterion 8 is P1-R2's and P1-G3's); the header says so too.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Side;
use crate::input::Stamping;

/// The trace format's version.
pub const TRACE_VERSION: u32 = 1;
/// The note every trace's header carries.
pub const NOTE: &str = "WetOverlay::update reads the whole chain each frame, so the vector side's draw_ms grows with the stroke (criterion 8 is P1-R2's and P1-G3's). Sample times are synthetic: a frame's events spread over the time since the previous drain.";

/// A trace's first line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub version: u32,
    pub stamping: Stamping,
    pub present_mode: String,
    pub frame_latency: u32,
    pub frame_cap_hz: Option<f64>,
    pub note: String,
    /// The land's wet edges as the window names them: the treatment shown as A, then as B
    /// (`worker` or `displaced`; drawn at random when the rig starts, P1-C2's blind comparison).
    #[serde(default)]
    pub land_ab: Option<[String; 2]>,
}

/// One frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameLine {
    pub frame: u64,
    /// The stroke drawn in the frame, if any.
    pub stroke: Option<u64>,
    pub side: Option<Side>,
    pub samples: usize,
    pub stamping: Option<Stamping>,
    /// From the oldest and the newest sample drained to the submit, in ms.
    pub sample_to_submit_ms: Option<f64>,
    pub newest_to_submit_ms: Option<f64>,
    /// The Hand's lag behind the newest sample.
    pub lag_px: Option<f64>,
    pub lag_ms: Option<f64>,
    pub stable_segments: usize,
    pub tail_segments: usize,
    pub hand_ms: f64,
    pub chain_ms: f64,
    /// The overlay update (vector) or the dabs (raster).
    pub draw_ms: f64,
    pub composite_ms: f64,
    pub drying: usize,
    pub present_mode: String,
    pub frame_latency: u32,
    /// A land stroke's wet variant (`worker` or `displaced`; the window calls them A and B only).
    #[serde(default)]
    pub land_wet: Option<String>,
    /// How far the land's rough edge shown was behind the frame (P1-C2): revisions (frames), and
    /// milliseconds since the frame of the revision shown; and the compute time of a result taken
    /// in the frame.
    #[serde(default)]
    pub tail_lag_frames: Option<u64>,
    #[serde(default)]
    pub tail_lag_ms: Option<f64>,
    #[serde(default)]
    pub tail_compute_ms: Option<f64>,
    /// Land edge v2: the edge near the pen drawn without the shown result's validation (its
    /// factors did not fit the GPU).
    #[serde(default)]
    pub land_unfactored: Option<bool>,
    /// Land edge v2: capsules of the zone counted as changing the land unclassified, past its
    /// work budget (conservative: more displaced edge, never less).
    #[serde(default)]
    pub land_zone_unchecked: Option<usize>,
    /// Land: the wet edge drawn undisplaced, past the GPU's work bound.
    #[serde(default)]
    pub land_undisplaced: Option<bool>,
}

/// A trace line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Line {
    Header(Header),
    Frame(FrameLine),
}

/// p50, p95 and the maximum of a series (nearest rank).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    pub n: usize,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

/// The value at quantile `q` (0 to 1) of sorted `v` by the nearest-rank rule: the smallest value
/// with at least `q · n` values at or below it.
fn rank(v: &[f64], q: f64) -> f64 {
    let n = v.len();
    let i = ((q * n as f64).ceil() as usize).clamp(1, n.max(1)) - 1;
    v.get(i).copied().unwrap_or(f64::NAN)
}

impl Spread {
    /// The spread of `values` (those that are numbers); `None` when there are none.
    pub fn of(values: impl IntoIterator<Item = f64>) -> Option<Spread> {
        let mut v: Vec<f64> = values.into_iter().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        Some(Spread { n: v.len(), p50: rank(&v, 0.5), p95: rank(&v, 0.95), max: v.last().copied().unwrap_or(f64::NAN) })
    }
}

/// The stages a report shows, by name.
pub const STAGES: [&str; 9] =
    ["sample_to_submit_ms", "hand_ms", "chain_ms", "draw_ms", "composite_ms", "lag_ms", "tail_lag_frames", "tail_lag_ms", "tail_compute_ms"];

fn stage(f: &FrameLine, name: &str) -> Option<f64> {
    match name {
        "sample_to_submit_ms" => f.sample_to_submit_ms,
        "hand_ms" => Some(f.hand_ms),
        "chain_ms" => Some(f.chain_ms),
        "draw_ms" => Some(f.draw_ms),
        "composite_ms" => Some(f.composite_ms),
        "lag_ms" => f.lag_ms,
        "tail_lag_frames" => f.tail_lag_frames.map(|v| v as f64),
        "tail_lag_ms" => f.tail_lag_ms,
        "tail_compute_ms" => f.tail_compute_ms,
        _ => None,
    }
}

/// A report: the spread of each stage over the frames that drew a stroke, overall and per stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub header: Option<Header>,
    pub frames: usize,
    pub overall: BTreeMap<&'static str, Spread>,
    pub strokes: BTreeMap<u64, BTreeMap<&'static str, Spread>>,
}

fn spreads(frames: &[&FrameLine]) -> BTreeMap<&'static str, Spread> {
    STAGES.iter().filter_map(|&s| Some((s, Spread::of(frames.iter().filter_map(|f| stage(f, s)))?))).collect()
}

/// The report of a trace's text: refused at the first line that is not a trace line.
pub fn report(text: &str) -> Result<Report, String> {
    let mut header = None;
    let mut frames = Vec::new();
    for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        match serde_json::from_str::<Line>(line).map_err(|e| format!("line {}: not a trace line: {e}", i + 1))? {
            Line::Header(h) => {
                if h.version != TRACE_VERSION {
                    return Err(format!("a trace of version {}; this rig reads version {TRACE_VERSION}", h.version));
                }
                header = Some(h);
            }
            Line::Frame(f) => frames.push(f),
        }
    }
    let drawing: Vec<&FrameLine> = frames.iter().filter(|f| f.stroke.is_some() && f.samples > 0).collect();
    let mut by_stroke: BTreeMap<u64, Vec<&FrameLine>> = BTreeMap::new();
    for f in &drawing {
        if let Some(s) = f.stroke {
            by_stroke.entry(s).or_default().push(f);
        }
    }
    Ok(Report { header, frames: frames.len(), overall: spreads(&drawing), strokes: by_stroke.into_iter().map(|(s, f)| (s, spreads(&f))).collect() })
}

impl Report {
    /// The report as text.
    pub fn text(&self) -> String {
        let mut out = String::new();
        if let Some(h) = &self.header {
            out.push_str(&format!(
                "present mode {}, frame latency {}, frame cap {}, stamping {}\n",
                h.present_mode,
                h.frame_latency,
                h.frame_cap_hz.map_or("none".into(), |c| format!("{c} Hz")),
                h.stamping.name()
            ));
        }
        let table = |out: &mut String, title: String, s: &BTreeMap<&'static str, Spread>| {
            out.push_str(&title);
            out.push('\n');
            for name in STAGES {
                if let Some(x) = s.get(name) {
                    out.push_str(&format!("  {name:<20} p50 {:>8.3}  p95 {:>8.3}  max {:>8.3}  (n {})\n", x.p50, x.p95, x.max, x.n));
                }
            }
        };
        let n = self.overall.get("hand_ms").map_or(0, |s| s.n);
        table(&mut out, format!("overall: {n} drawing frames of {} (ms)", self.frames), &self.overall);
        for (stroke, s) in &self.strokes {
            let n = s.get("hand_ms").map_or(0, |x| x.n);
            table(&mut out, format!("stroke {stroke}: {n} frames"), s);
        }
        out
    }
}
