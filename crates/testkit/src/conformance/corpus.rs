//! The conformance corpus: the owner's mouse recordings first (D48), then scripted gestures for
//! what a recording may not hold (self-crossings, tight turns, pressure jumps, marks thinner than
//! three lattice cells, erasing, a narrow channel between two coasts).
//!
//! Everything is **samples**, as a device gives them: each gesture goes through `stroke`'s Hand
//! like a live stroke, frame by frame at its recorded (or scripted) frame boundaries, so the
//! knots, the chain and the pen-up transitions are the ones painting gives.

use std::collections::BTreeMap;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Sample, Tool};
use fantasymapcraft_brush_model::recipe::Length;
use fantasymapcraft_brush_model::{Mode, Recipe, StrokeInput};
use fantasymapcraft_stroke::Device;
use serde::Deserialize;

/// One gesture: the samples of a stroke from pen-down to pen-up and how they were split into frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    pub device: Device,
    /// Positions in map units, each with its scale (map units per screen pixel).
    pub samples: Vec<Sample>,
    /// Samples drained per frame, in order; they add up to the samples.
    pub frames: Vec<u32>,
    /// Painting or erasing.
    pub mode: Mode,
}

impl Gesture {
    /// The same hand movement on screen made at `zoom` times the scale: positions and scales over
    /// `zoom`, so the screen path, the times and the pressures are unchanged and the stroke lies
    /// `zoom` times smaller on the map.
    pub fn at_zoom(&self, zoom: f64) -> Gesture {
        let samples = self.samples.iter().map(|s| Sample { x: s.x / zoom, y: s.y / zoom, scale: s.scale / zoom, ..*s }).collect();
        Gesture { samples, ..self.clone() }
    }

    /// The bounds of the samples' positions, in map units: `[x0, y0, x1, y1]`.
    pub fn bounds(&self) -> [f64; 4] {
        self.samples
            .iter()
            .fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, s| [b[0].min(s.x), b[1].min(s.y), b[2].max(s.x), b[3].max(s.y)])
    }

    /// The scale of the first sample: the ribbon's draw scale.
    pub fn draw_scale(&self) -> f64 {
        self.samples.first().map_or(1.0, |s| s.scale)
    }
}

/// Which target a scene paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// A mark group: Solid-rough and Dry.
    Marks,
    /// A land region: Land-rough.
    Land,
}

/// Where a scene comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Stroke `stroke` (from 1) of a recording.
    Recorded {
        file: String,
        stroke: usize,
    },
    Scripted,
    /// A new-coverage case (E13): a file of `testdata/conformance/cases/` ([`super::coverage`]).
    Case {
        file: String,
    },
}

/// One scene: strokes already committed to the target (`before`), then the gesture measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub name: String,
    pub source: Source,
    /// The targets it is painted on.
    pub targets: Vec<Target>,
    pub before: Vec<Gesture>,
    /// Land only: the stack built after `before` and before the gesture ([`super::stack`]; empty
    /// for the corpus's scenes).
    pub stack: Vec<super::stack::Step>,
    pub gesture: Gesture,
    /// The Hand's tuning the gestures were made with.
    pub hand: HandKnobs,
    /// Land only: the coast table B.3a's look draws round the land (a new-coverage case's, R5
    /// CO1b B2); none for the corpus's scenes, which judge the water line alone.
    pub coast: Option<fantasymapcraft_pack::CoastStyle>,
}

/// The Hand's tuning of a recording (the feel rig's knobs that reach the Hand), laid over the
/// recipe's hand as the rig lays them (`feelrig::knobs::Knobs::hand_params`): de-jitter, string
/// and prediction for mouse and touch, the 1€ cutoff and beta for every device, and the mouse's
/// speed-to-pressure map.
#[derive(Clone, Debug, PartialEq)]
pub struct HandKnobs {
    pub dejitter: f64,
    pub string_px: f64,
    pub prediction_ms: u32,
    pub min_cutoff_hz: f64,
    pub beta: f64,
    pub speed_to_pressure: Vec<[f64; 2]>,
    pub full_speed_px_per_s: f64,
}

impl HandKnobs {
    /// The Hand's parameters for a stroke of `device` with `recipe` at `draw_scale`: `brush::hand`'s
    /// precedence with these knobs laid over the recipe's override, as the rig lays them.
    pub fn params(&self, recipe: &Recipe, device: Device, draw_scale: f64) -> fantasymapcraft_stroke::HandParams {
        let mouse_like = matches!(device, Device::Mouse | Device::Touch);
        fantasymapcraft_brush::hand::hand_params(&recipe.hand, device, draw_scale, |o| {
            if mouse_like {
                o.dejitter = Some(self.dejitter);
                o.stabiliser = Some(if self.string_px > 0.0 {
                    fantasymapcraft_stroke::Stabiliser::Pulled { px: self.string_px }
                } else {
                    fantasymapcraft_stroke::Stabiliser::None
                });
                o.prediction_ms = Some(self.prediction_ms);
            }
            o.tuning = Some(fantasymapcraft_stroke::Tuning { min_cutoff_hz: self.min_cutoff_hz, beta: self.beta, ..Default::default() });
        })
    }

    /// Every knob checked as the rig checks it (`feelrig::knobs::Knobs::validate`): the speed curve
    /// monotone, the full speed above 0 and at most [`MAX_FULL_SPEED`], the string and prediction
    /// within the Hand's bounds, and the Hand's parameters valid for a mouse and a pen with each
    /// recipe.
    pub fn validate(&self, recipes: &[Recipe]) -> Result<(), String> {
        let say = |e: &dyn fantasymapcraft_base::Explain| e.message().english();
        fantasymapcraft_brush::MonotoneCurve::new(&fantasymapcraft_brush_model::recipe::Curve { points: self.speed_to_pressure.clone() })
            .map_err(|e| format!("the speed → pressure curve: {}", say(&e)))?;
        if !(self.full_speed_px_per_s.is_finite() && self.full_speed_px_per_s > 0.0 && self.full_speed_px_per_s <= MAX_FULL_SPEED) {
            return Err(format!("the full speed must be above 0 and at most {MAX_FULL_SPEED} px/s"));
        }
        if !(self.string_px.is_finite() && (0.0..=fantasymapcraft_stroke::MAX_STRING_PX).contains(&self.string_px)) {
            return Err(format!("the string must be 0 to {} px", fantasymapcraft_stroke::MAX_STRING_PX));
        }
        if self.prediction_ms > fantasymapcraft_stroke::MAX_PREDICTION_MS {
            return Err(format!("prediction must be at most {} ms", fantasymapcraft_stroke::MAX_PREDICTION_MS));
        }
        for r in recipes {
            for d in [Device::Mouse, Device::Pen] {
                self.params(r, d, 1.0).validate().map_err(|e| format!("the Hand ({d:?}) with {}: {}", r.id.as_str(), say(&e)))?;
            }
        }
        Ok(())
    }

    /// What the rig's defaults give: the recipe's own mouse map and `stroke`'s device defaults.
    pub fn defaults(recipe: &Recipe) -> HandKnobs {
        let tuning = fantasymapcraft_stroke::Tuning::default();
        HandKnobs {
            dejitter: fantasymapcraft_stroke::DEJITTER_MEDIUM,
            string_px: fantasymapcraft_stroke::MOUSE_STRING_PX,
            prediction_ms: fantasymapcraft_stroke::ONE_FRAME_MS,
            min_cutoff_hz: tuning.min_cutoff_hz,
            beta: tuning.beta,
            speed_to_pressure: recipe.hand.mouse.speed_to_pressure.points.clone(),
            full_speed_px_per_s: fantasymapcraft_brush::SPEED_FULL_PX_PER_S,
        }
    }
}

/// The fastest speed that may read as full, in screen pixels per second (the rig's bound).
pub const MAX_FULL_SPEED: f64 = 1.0e6;

/// The feel rig's recording format (`apps/fantasymapcraft-feelrig/src/record.rs`, version 1): only
/// the fields the corpus reads. The rig is an app, which no crate may depend on, so its reader is
/// not reused; this one checks the same format name and version.
#[derive(Deserialize)]
struct RecordingFile {
    format: String,
    version: u32,
    knobs: RecordedKnobs,
    strokes: Vec<RecordedStroke>,
}

#[derive(Deserialize)]
struct RecordedKnobs {
    version: u32,
    speed_to_pressure: Vec<[f64; 2]>,
    full_speed_px_per_s: f64,
    taper_in_px: f64,
    taper_out_px: f64,
    recipes: BTreeMap<String, RecordedRecipe>,
    string_px: f64,
    dejitter: f64,
    min_cutoff_hz: f64,
    beta: f64,
    prediction_ms: u32,
}

#[derive(Deserialize)]
struct RecordedRecipe {
    size_px: f64,
    min_size_ratio: f64,
    end_taper_px: f64,
}

/// Which canvas a recorded stroke went to: only vector strokes are corpus.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Side {
    Vector,
    Raster,
}

/// How a recorded stroke ended: `up` and `cut` were committed, `cancelled` was not.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum End {
    Up,
    Cancelled,
    Cut,
}

#[derive(Deserialize)]
struct RecordedStroke {
    side: Side,
    recipe: String,
    input: StrokeInput,
    frames: Vec<u32>,
    end: End,
}

/// The owner's recordings in `testdata/conformance/`, each with the SHA-256 of the file as the rig wrote it
/// (`target/feelrig/recording-1795302908514.json`, copied unchanged).
pub const OWNER_RECORDINGS: [(&str, &str); 1] = [("owner-mouse-1.json", "a2b7a869a8f2d0e1d112ae3f92c98ac5b52501bb4d33344db01d782554439e6c")];

/// The format name and version the feel rig writes.
pub const RECORDING_FORMAT: (&str, u32) = ("fantasymapcraft-feelrig-recording", 1);

fn px(l: Length) -> f64 {
    match l {
        Length::Px(v) | Length::MapUnits(v) => v,
    }
}

/// The scenes of a feel rig recording `file` (its bytes): every committed vector stroke, on both
/// targets (marks alone; land laid over the strokes before it, so later strokes enter and leave the
/// coast of earlier ones). Refused: another format or version, a side or an ending the rig does
/// not write, frames that do not add up, knobs out of the rig's bounds ([`HandKnobs::validate`]),
/// knobs that tune a recipe away from the development pack's (the dry side draws with the pack's
/// recipes, so the two would not be the same brush), and a recording without a committed vector
/// stroke, or one painted with a recipe the pack does not have. Every recipe's body knobs are
/// checked against the recipe's bounds, as the rig checks them; the speed curve is compared only for
/// recipes it reaches (not one that draws at a set width, as the rig leaves those as they are), and a
/// recipe's body knobs with the pack's only when the recording painted with it (a recording made
/// before a recipe changed still reads).
pub fn recording(file: &str, bytes: &[u8], recipes: &[Recipe]) -> Result<Vec<Scene>, String> {
    let r: RecordingFile = serde_json::from_slice(bytes).map_err(|e| format!("{file}: not a feel rig recording: {e}"))?;
    if (r.format.as_str(), r.version) != RECORDING_FORMAT {
        return Err(format!("{file}: a recording of format {} version {}; the corpus reads {RECORDING_FORMAT:?}", r.format, r.version));
    }
    let k = &r.knobs;
    if k.version != 1 {
        return Err(format!("{file}: knobs of version {}", k.version));
    }
    for recipe in recipes {
        let m = &recipe.hand.mouse;
        let curve_differs = fantasymapcraft_brush::hand::speed_sets_pressure(&recipe.hand) && k.speed_to_pressure != m.speed_to_pressure.points;
        if curve_differs || k.taper_in_px != px(m.taper_in) || k.taper_out_px != px(m.taper_out) {
            return Err(format!("{file}: its mouse knobs differ from {}'s; the dry side would draw another brush", recipe.id.as_str()));
        }
        let Some(t) = k.recipes.get(recipe.id.as_str()) else { continue };
        let mut tuned = recipe.clone();
        tuned.body.size = Length::Px(t.size_px);
        tuned.body.min_size_ratio = t.min_size_ratio;
        tuned.body.end_taper.length = Length::Px(t.end_taper_px);
        tuned.validate().map_err(|e| format!("{file}: its knobs for {}: {}", recipe.id.as_str(), fantasymapcraft_base::Explain::message(&e).english()))?;
        let painted = r.strokes.iter().any(|s| s.recipe == recipe.id.as_str());
        if painted
            && (t.size_px != px(recipe.body.size) || t.min_size_ratio != recipe.body.min_size_ratio || t.end_taper_px != px(recipe.body.end_taper.length))
        {
            return Err(format!("{file}: its knobs tune {} away from the development pack's", recipe.id.as_str()));
        }
    }
    let hand = HandKnobs {
        dejitter: k.dejitter,
        string_px: k.string_px,
        prediction_ms: k.prediction_ms,
        min_cutoff_hz: k.min_cutoff_hz,
        beta: k.beta,
        speed_to_pressure: k.speed_to_pressure.clone(),
        full_speed_px_per_s: k.full_speed_px_per_s,
    };
    hand.validate(recipes).map_err(|e| format!("{file}: its knobs: {e}"))?;
    let mut gestures = Vec::new();
    for (i, s) in r.strokes.iter().enumerate() {
        let n = i + 1;
        if !recipes.iter().any(|x| x.id.as_str() == s.recipe) {
            return Err(format!("{file}: stroke {n}: a recipe the development pack does not have"));
        }
        let framed: u64 = s.frames.iter().map(|&f| u64::from(f)).sum();
        if framed != s.input.samples.len() as u64 {
            return Err(format!("{file}: stroke {n}: its frames do not add up to its samples"));
        }
        if s.side != Side::Vector || s.end == End::Cancelled {
            continue;
        }
        let device = fantasymapcraft_brush::hand::device(s.input.device);
        gestures.push((n, Gesture { device, samples: s.input.samples.clone(), frames: s.frames.clone(), mode: Mode::Add }));
    }
    if gestures.is_empty() {
        return Err(format!("{file}: no committed vector stroke"));
    }
    let mut out = Vec::new();
    for (i, (n, g)) in gestures.iter().enumerate() {
        let source = Source::Recorded { file: file.to_owned(), stroke: *n };
        let name = format!("{file} #{n}");
        out.push(Scene {
            name: name.clone(),
            source: source.clone(),
            targets: vec![Target::Marks],
            before: Vec::new(),
            stack: Vec::new(),
            gesture: g.clone(),
            hand: hand.clone(),
            coast: None,
        });
        let before = gestures[..i].iter().map(|(_, g)| g.clone()).collect();
        out.push(Scene { name, source, targets: vec![Target::Land], before, stack: Vec::new(), gesture: g.clone(), hand: hand.clone(), coast: None });
    }
    Ok(out)
}

/// Samples along `path` (screen pixels at scale 1, from `t` = 0 to 1) over `ms` milliseconds,
/// every `dt` ms, with `pressure` for a pen; frames of 16 ms.
pub(crate) fn gesture(device: Device, mode: Mode, ms: f64, dt: f64, path: impl Fn(f64) -> [f64; 2], pressure: impl Fn(f64) -> f32) -> Gesture {
    let n = (ms / dt).round() as usize + 1;
    let tool = if device == Device::Pen { Tool::Pen } else { Tool::Mouse };
    let samples: Vec<Sample> = (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            let [x, y] = path(t);
            Sample { t_ms: 1000.0 + i as f64 * dt, x, y, scale: 1.0, pressure: (device == Device::Pen).then(|| pressure(t)), tilt: None, twist: None, tool }
        })
        .collect();
    let per_frame = (16.0 / dt).round().max(1.0) as usize;
    let frames = samples.chunks(per_frame).map(|c| c.len() as u32).collect();
    Gesture { device, samples, frames, mode }
}

/// A smooth ease, so a scripted mouse speeds up and slows down as a hand does.
pub(crate) fn ease(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// The sine of `a` radians, the same on every target: a system's own differs in its last bits, and
/// `cargo xtask determinism` compares the gestures themselves.
fn sin(a: f64) -> f64 {
    canon_sin_cos(a / std::f64::consts::TAU).0
}

/// The cosine, as [`sin`].
fn cos(a: f64) -> f64 {
    canon_sin_cos(a / std::f64::consts::TAU).1
}

/// The scripted scenes, at scale 1 near (600, 600) on the map, with `recipe`'s mouse map and the
/// Hand's defaults (every recorded stroke is replayed with every brush of its target too, whatever
/// brush it was drawn with).
pub fn scripted(recipe: &Recipe) -> Vec<Scene> {
    let hand = HandKnobs::defaults(recipe);
    let o = [600.0, 600.0];
    let at = move |x: f64, y: f64| [o[0] + x, o[1] + y];
    let tau = std::f64::consts::TAU;
    let scene = |name: &str, targets: &[Target], before: Vec<Gesture>, g: Gesture| Scene {
        name: name.to_owned(),
        source: Source::Scripted,
        targets: targets.to_vec(),
        before,
        stack: Vec::new(),
        gesture: g,
        hand: hand.clone(),
        coast: None,
    };
    let both = [Target::Marks, Target::Land];
    // Loops that cross themselves, at a hand's changing speed.
    let loops = gesture(
        Device::Mouse,
        Mode::Add,
        1400.0,
        4.0,
        move |t| {
            let a = ease(t) * 2.6 * tau;
            at(70.0 * cos(a) + 30.0 * a, 55.0 * sin(a))
        },
        |_| 1.0,
    );
    // Out, a turn of a few pixels' radius, and back.
    let hairpin = gesture(
        Device::Mouse,
        Mode::Add,
        700.0,
        4.0,
        move |t| {
            let s = ease(t);
            if s < 0.45 {
                at(s / 0.45 * 220.0, 0.0)
            } else if s < 0.55 {
                let a = (s - 0.45) / 0.1 * std::f64::consts::PI;
                at(220.0 + 5.0 * sin(a), 5.0 - 5.0 * cos(a))
            } else {
                at(220.0 - (s - 0.55) / 0.45 * 220.0, 10.0)
            }
        },
        |_| 1.0,
    );
    // A pen whose pressure jumps between light and full every 60 ms.
    let jumps = gesture(
        Device::Pen,
        Mode::Add,
        900.0,
        4.0,
        move |t| at(320.0 * t, 25.0 * sin(t * tau)),
        |t| if ((t * 900.0) / 60.0) as i64 % 2 == 0 { 0.08 } else { 1.0 },
    );
    // The lightest pen: Solid-rough at its smallest size is under three lattice cells across.
    let thin = gesture(Device::Pen, Mode::Add, 800.0, 4.0, move |t| at(300.0 * t, 30.0 * sin(1.5 * t * tau)), |_| 0.0);
    // A stroke, then an eraser across it.
    let line = gesture(Device::Pen, Mode::Add, 700.0, 4.0, move |t| at(260.0 * t, 8.0 * sin(t * tau)), |_| 0.85);
    let eraser = gesture(Device::Pen, Mode::Remove, 400.0, 4.0, move |t| at(90.0 + 80.0 * t, -60.0 + 120.0 * t), |_| 0.6);
    // An island of two fat strokes, and a mouse stroke that leaves it, comes back across a bay and
    // leaves again.
    let island = vec![
        gesture(
            Device::Pen,
            Mode::Add,
            900.0,
            4.0,
            move |t| {
                let a = t * 2.2 * tau;
                let r = 90.0 * (1.0 - 0.8 * t);
                at(150.0 + 1.3 * r * cos(a), 100.0 + r * sin(a))
            },
            |_| 1.0,
        ),
        gesture(Device::Pen, Mode::Add, 400.0, 4.0, move |t| at(60.0 + 200.0 * t, 100.0 + 20.0 * sin(t * tau)), |_| 1.0),
    ];
    let coast = gesture(
        Device::Mouse,
        Mode::Add,
        1100.0,
        4.0,
        move |t| {
            let s = ease(t);
            at(-40.0 + 380.0 * s, 100.0 + 120.0 * sin(s * 1.5 * tau))
        },
        |_| 1.0,
    );
    let bay = gesture(Device::Mouse, Mode::Remove, 600.0, 4.0, move |t| at(120.0 + 180.0 * ease(t), -10.0 + 140.0 * ease(t)), |_| 1.0);
    // Two land strokes whose bodies lie 3 map units (3 px at the drawing zoom) apart: Land-rough at
    // full pressure is 40 px across, so centres 43 apart.
    let left = gesture(Device::Pen, Mode::Add, 600.0, 4.0, move |t| at(300.0 * t, 0.0), |_| 1.0);
    let right = gesture(Device::Pen, Mode::Add, 600.0, 4.0, move |t| at(300.0 * t, 43.0), |_| 1.0);
    vec![
        scene("scripted: loops crossing themselves", &both, Vec::new(), loops),
        scene("scripted: a tight turn", &both, Vec::new(), hairpin),
        scene("scripted: pressure jumps", &both, Vec::new(), jumps),
        scene("scripted: thinner than 3 cells", &[Target::Marks], Vec::new(), thin),
        scene("scripted: erasing across a stroke", &[Target::Marks], vec![line], eraser),
        scene("scripted: in and out of a coast", &[Target::Land], island.clone(), coast),
        scene("scripted: erasing a bay", &[Target::Land], island, bay),
        scene("scripted: a channel 3 mu wide", &[Target::Land], vec![left], right),
    ]
}
