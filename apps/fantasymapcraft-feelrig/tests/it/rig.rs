//! The rig on a device: replay is batching-independent, live equals replay, undo and redo restore
//! the canvas, the dry swap leaves no gap, and a frame past the queue's spill ends the stroke.

use fantasymapcraft_derive::Pixels;
use fantasymapcraft_gpu::Gpu;
use feelrig::input::{PointerEvent, RING, SPILL};
use feelrig::knobs::Knobs;
use feelrig::live::{Live, OVERFLOW};
use feelrig::record::{Recording, StrokeEnd};
use feelrig::replay::{Batch, replay};
use feelrig::view::{MapRect, View, ZOOM_ONE};
use feelrig::{Rig, RigConfig, Side, development_recipes};

use crate::gpu;

pub const MAP: MapRect = MapRect { width: 256, height: 192 };
pub const VIEW: View = View { quanta_per_px: ZOOM_ONE, offset: [0, 0], width: 256, height: 192 };
/// One frame, in milliseconds.
const FRAME: f64 = 16.0;

pub fn rig(gpu: &Gpu, side: Side) -> Rig {
    let knobs = Knobs::defaults(&development_recipes().unwrap());
    let mut rig = Rig::new(gpu.clone(), RigConfig { map: MAP, view: VIEW }, knobs).unwrap();
    rig.set_side(side).unwrap();
    rig
}

/// Pointer events at 1 ms steps (a mouse reporting at 1 kHz), cut into frames of [`FRAME`] ms: each
/// frame's events and the time it is drained.
#[derive(Default)]
struct Script {
    events: Vec<(f64, PointerEvent)>,
    t: f64,
}

impl Script {
    fn at(&mut self, e: PointerEvent) {
        self.events.push((self.t, e));
    }

    /// A press at `from`, then moves along `legs` (each `(to, ms)`, at one event a millisecond; a leg
    /// to the same point is a pause with no events), then the release.
    fn stroke(&mut self, from: [f64; 2], legs: &[([f64; 2], u32)]) {
        self.at(PointerEvent::Pressed { pos: from });
        let mut p = from;
        for &(to, ms) in legs {
            for i in 1..=ms {
                self.t += 1.0;
                if to != p {
                    let f = f64::from(i) / f64::from(ms);
                    self.at(PointerEvent::Moved { pos: [p[0] + (to[0] - p[0]) * f, p[1] + (to[1] - p[1]) * f] });
                }
            }
            p = to;
        }
        self.t += 1.0;
        self.at(PointerEvent::Released { pos: p });
        self.t += 40.0;
    }

    /// A tap: press and release in place.
    fn tap(&mut self, at: [f64; 2]) {
        self.at(PointerEvent::Pressed { pos: at });
        self.t += 2.0;
        self.at(PointerEvent::Released { pos: at });
        self.t += 40.0;
    }

    /// Fast, slow, a pause, on again; then a tap.
    fn fast_slow_pause_tap() -> Script {
        let mut s = Script::default();
        s.stroke([20.0, 30.0], &[([180.0, 40.0], 40), ([190.0, 90.0], 300), ([190.0, 90.0], 200), ([120.0, 150.0], 100)]);
        s.tap([60.0, 120.0]);
        s
    }

    /// A second, crossing stroke.
    fn crossing() -> Script {
        let mut s = Script::default();
        s.stroke([30.0, 160.0], &[([220.0, 20.0], 250)]);
        s
    }

    /// The events cut into frames: (drain time, events).
    fn frames(&self) -> Vec<(f64, Vec<PointerEvent>)> {
        let mut out: Vec<(f64, Vec<PointerEvent>)> = Vec::new();
        for &(t, e) in &self.events {
            let drain = 100.0 + ((t / FRAME).floor() + 1.0) * FRAME;
            match out.last_mut() {
                Some((d, v)) if *d == drain => v.push(e),
                _ => out.push((drain, vec![e])),
            }
        }
        out
    }
}

/// Runs `script` through input stage A into `rig`, as the window's frame loop does (without
/// waiting for the drying thread); the knot hashes of the strokes it finished.
fn live(rig: &mut Rig, script: &Script, clock: &mut f64) -> Vec<String> {
    let mut input = Live::new();
    let mut knots = Vec::new();
    for (t, events) in script.frames() {
        let now = *clock + t;
        let frame = input.frame(rig, &events, now);
        knots.extend(frame.finished.iter().map(|f| f.knots_hash()));
        rig.composite().unwrap();
    }
    *clock += script.t + 200.0;
    knots
}

fn recorded(gpu: &Gpu, side: Side) -> (Recording, Vec<String>, Rig) {
    let mut rig = rig(gpu, side);
    let mut clock = 0.0;
    let mut knots = live(&mut rig, &Script::fast_slow_pause_tap(), &mut clock);
    knots.extend(live(&mut rig, &Script::crossing(), &mut clock));
    rig.settle();
    (rig.recording().clone(), knots, rig)
}

#[test]
fn gpu_replay_is_batching_independent() {
    let Some(gpu) = gpu("gpu_replay_is_batching_independent") else { return };
    for side in [Side::Vector, Side::Raster] {
        let (rec, _, _) = recorded(&gpu, side);
        assert_eq!(rec.strokes.len(), 3, "{side:?}: the stroke, the tap and the crossing stroke");
        assert!(rec.strokes.iter().all(|s| s.end == StrokeEnd::Up && s.side == side));
        let base = replay(gpu.clone(), &rec, Batch::Frames).unwrap();
        assert!(base.strokes.iter().all(|s| s.knots.is_some()));
        if side == Side::Vector {
            assert!(base.strokes.iter().all(|s| s.body.is_some()), "every stroke dried");
        } else {
            assert!(base.rig.raster_canvas().unwrap().rgba().iter().any(|&b| b > 0), "the raster canvas has ink");
        }
        for batch in [Batch::Fixed(1), Batch::Fixed(64), Batch::Random(1), Batch::Random(2), Batch::Random(3)] {
            let other = replay(gpu.clone(), &rec, batch).unwrap();
            assert_eq!(other.strokes, base.strokes, "{side:?}: knots or dry bodies differ with {batch:?}");
            assert_eq!(other.raster, base.raster, "{side:?}: the raster canvas differs with {batch:?}");
        }
    }
}

#[test]
fn gpu_live_equals_replay() {
    let Some(gpu) = gpu("gpu_live_equals_replay") else { return };
    for side in [Side::Vector, Side::Raster] {
        let (rec, live_knots, mut live_rig) = recorded(&gpu, side);
        // Through the file format, as `replay` reads it.
        let rec = Recording::read(&rec.to_json().unwrap(), &development_recipes().unwrap()).unwrap();
        let again = replay(gpu.clone(), &rec, Batch::Frames).unwrap();
        let replay_knots: Vec<String> = again.strokes.iter().filter_map(|s| s.knots.clone()).collect();
        assert_eq!(live_knots, replay_knots, "{side:?}: knots");
        let bodies = |r: &Rig| r.vector_bodies().into_iter().map(|b| b.map(|b| feelrig::body_hash(&b))).collect::<Vec<_>>();
        assert_eq!(bodies(&live_rig), bodies(&again.rig), "{side:?}: dry bodies");
        let mut replay_rig = again.rig;
        assert_eq!(live_rig.picture(side).unwrap(), replay_rig.picture(side).unwrap(), "{side:?}: the canvas");
    }
}

/// The canvas as the window shows it, once everything has dried.
pub fn shown(rig: &mut Rig) -> Pixels {
    rig.settle();
    rig.composite().unwrap();
    rig.read_target().unwrap()
}

#[test]
fn gpu_undo_and_redo_restore_the_canvas() {
    let Some(gpu) = gpu("gpu_undo_and_redo_restore_the_canvas") else { return };
    for side in [Side::Vector, Side::Raster] {
        let mut rig = rig(&gpu, side);
        let mut clock = 0.0;
        live(&mut rig, &Script::fast_slow_pause_tap(), &mut clock);
        rig.undo().unwrap(); // the tap
        let a = shown(&mut rig);
        live(&mut rig, &Script::crossing(), &mut clock);
        let ab = shown(&mut rig);
        assert_ne!(a, ab, "{side:?}: stroke B changed the canvas");
        rig.undo().unwrap();
        assert_eq!(shown(&mut rig), a, "{side:?}: undo gives the canvas after A alone");
        rig.redo().unwrap();
        assert_eq!(shown(&mut rig), ab, "{side:?}: redo gives the canvas after A and B");
    }
}

#[test]
fn gpu_undo_withdraws_a_stroke_still_drying() {
    let Some(gpu) = gpu("gpu_undo_withdraws_a_stroke_still_drying") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    let empty = shown(&mut rig);
    let mut clock = 0.0;
    live(&mut rig, &Script::crossing(), &mut clock);
    // No poll yet: the stroke is still drying, shown by its overlay.
    assert_eq!(rig.drying(), 1);
    rig.undo().unwrap();
    assert_eq!(rig.drying(), 0, "its overlay goes at once");
    assert_eq!(shown(&mut rig), empty, "and its body, when it comes, is not drawn");
    rig.redo().unwrap();
    assert_ne!(shown(&mut rig), empty, "redo draws it");
}

#[test]
fn gpu_the_dry_swap_leaves_no_gap() {
    let Some(gpu) = gpu("gpu_the_dry_swap_leaves_no_gap") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    let mut clock = 0.0;
    live(&mut rig, &Script::fast_slow_pause_tap(), &mut clock);
    // Before any poll, the two strokes show by their overlays only.
    let coverage = rig.overlay_coverage().unwrap();
    assert_eq!(coverage.len(), 2);
    let dry = shown(&mut rig);
    assert_eq!(rig.drying(), 0, "the overlays went once the tiles were in");
    let (paper, ink) = (rig.colours().paper, rig.colours().ink);
    let is_ink = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= i64::from(VIEW.width) || y >= i64::from(VIEW.height) {
            return false;
        }
        let i = ((y * i64::from(VIEW.width) + x) * 4) as usize;
        // At least half way from the paper to the ink, in every channel.
        (0..3).all(|c| 2 * (i32::from(paper[c]) - i32::from(dry.rgba()[i + c])) >= i32::from(paper[c]) - i32::from(ink[c]))
    };
    // A regression bound citing C5 (P1-G4 measures conformance): every pixel the wet overlay
    // covered fully is ink in the dry tiles, or within one pixel of ink.
    let mut checked = 0;
    for cov in &coverage {
        for (i, &c) in cov.iter().enumerate() {
            if c < 255 {
                continue;
            }
            checked += 1;
            let (x, y) = ((i % VIEW.width as usize) as i64, (i / VIEW.width as usize) as i64);
            let near = (-1..=1).any(|dy| (-1..=1).any(|dx| is_ink(x + dx, y + dy)));
            assert!(near, "pixel ({x}, {y}) was ink when wet and has no ink within a pixel when dry");
        }
    }
    assert!(checked > 100, "the overlays covered pixels fully");
}

#[test]
fn gpu_a_frame_past_the_spill_ends_the_stroke_at_the_last_kept_sample() {
    let Some(gpu) = gpu("gpu_a_frame_past_the_spill_ends_the_stroke_at_the_last_kept_sample") else { return };
    let mut rig = rig(&gpu, Side::Raster);
    let mut input = Live::new();
    let n = RING + SPILL + 10;
    let mut events = vec![PointerEvent::Pressed { pos: [40.0, 40.0] }];
    events.extend((1..n).map(|i| PointerEvent::Moved { pos: [40.0 + i as f64 * 0.001, 40.0] }));
    let frame = input.frame(&mut rig, &events, 1000.0);
    let messages = [frame.messages, rig.take_messages()].concat();
    assert!(messages.iter().any(|m| m == OVERFLOW), "{messages:?}");
    assert!(!rig.stroke_open());
    let stroke = rig.recording().strokes.last().unwrap();
    assert_eq!(stroke.end, StrokeEnd::Cut);
    assert_eq!(stroke.input.samples.len(), RING + SPILL, "every sample kept was drawn");
    // The rest of the gesture is ignored, and the next press draws again.
    let after = input.frame(&mut rig, &[PointerEvent::Moved { pos: [50.0, 50.0] }, PointerEvent::Released { pos: [50.0, 50.0] }], 1100.0);
    assert!(after.reports.is_empty());
    input.frame(&mut rig, &[PointerEvent::Pressed { pos: [60.0, 60.0] }], 1200.0);
    assert!(rig.stroke_open());
}

/// P1-C2, land edge v2: land strokes paint land (its rough edge, in the land's colour) with the
/// worker's validated edge behind the displaced one while wet; the A/B is land edge v2 against
/// the displaced edge alone (D63); the dry land does not depend on the wet variant, and every
/// frame that takes the worker's results notes its lag; undo takes the last land stroke back.
#[test]
fn gpu_land_strokes_paint_land_with_the_worker_tail() {
    let Some(gpu) = gpu("gpu_land_strokes_paint_land_with_the_worker_tail") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    // Review of #66, finding 4: the first land stroke is drawn with A, whichever treatment the
    // random order made A; the switch moves to B and back.
    let ab = rig.land_ab();
    assert!(ab[0] != ab[1] && rig.land_wet() == ab[0] && rig.land_wet_label() == "A");
    assert!(ab.iter().all(|w| matches!(w, feelrig::land::LandWet::Joined | feelrig::land::LandWet::Displaced)), "the A/B is {ab:?}");
    rig.toggle_land_wet();
    assert!(rig.land_wet() == ab[1] && rig.land_wet_label() == "B");
    rig.toggle_land_wet();
    rig.set_recipe(feelrig::RECIPES.iter().position(|r| *r == "land-rough").unwrap()).unwrap();
    let mut clock = 0.0;
    live(&mut rig, &Script::fast_slow_pause_tap(), &mut clock);
    let first = shown(&mut rig);
    live(&mut rig, &Script::crossing(), &mut clock);
    let both = shown(&mut rig);
    let land = rig.colours().land;
    let is_land = |p: &Pixels| p.rgba().chunks(4).filter(|c| c[..3] == land[..3]).count();
    assert!(is_land(&first) > 1000 && is_land(&both) > is_land(&first), "land painted: {} then {}", is_land(&first), is_land(&both));
    rig.undo().unwrap();
    assert_eq!(shown(&mut rig), first, "undo gives the land after the first stroke");
    rig.redo().unwrap();
    assert_eq!(shown(&mut rig), both);

    // D60: the recording says which edge the window called A and which B, and replay reads it.
    let rec = rig.recording().clone();
    assert_eq!(rec.land_ab, Some(ab));
    let mut replays = Vec::new();
    for label in ["A", "B"] {
        let wet = rec.land_variant(label).unwrap();
        let options = feelrig::replay::ReplayOptions { land_wet: wet, ..Default::default() };
        let r = feelrig::replay::replay_with(gpu.clone(), &rec, Batch::Frames, &options).unwrap();
        assert!(r.strokes.iter().all(|s| s.body.is_some()), "{wet:?}: every land stroke dried");
        assert_eq!(r.tail.is_empty(), wet == feelrig::land::LandWet::Displaced, "{wet:?}: the worker's frames note their lag");
        replays.push(r);
    }
    assert_eq!(replays[0].strokes, replays[1].strokes, "the dry land does not depend on the wet variant");
    assert!(replays.iter().flat_map(|r| &r.tail).any(|l| l.compute_ms.is_some()), "the worker tail notes its compute time");
}

/// Review of #66, finding 2: with the pen held still after moving, the land stroke still takes
/// the worker's results; frames without input show the rough edge catching up (the lag falls to
/// nothing) and note their lag, while the stroke's input does not change.
#[test]
fn gpu_a_land_stroke_held_still_catches_up_with_its_worker() {
    use fantasymapcraft_base::{Sample, Tool};
    let Some(gpu) = gpu("gpu_a_land_stroke_held_still_catches_up_with_its_worker") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    rig.set_recipe(feelrig::RECIPES.iter().position(|r| *r == "land-rough").unwrap()).unwrap();
    rig.set_land_wet(feelrig::land::LandWet::Joined);
    rig.pen_down(fantasymapcraft_stroke::Device::Mouse).unwrap();
    let sample = |i: usize| Sample {
        t_ms: 1000.0 + i as f64,
        x: 20.0 + i as f64 * 0.8,
        y: 40.0 + (i as f64 * 0.05).sin() * 20.0,
        scale: 1.0,
        pressure: None,
        tilt: None,
        twist: None,
        tool: Tool::Mouse,
    };
    let mut moved = Vec::new();
    for frame in 0..12 {
        let samples: Vec<Sample> = (frame * 16..(frame + 1) * 16).map(sample).collect();
        moved.push(rig.feed(&samples));
    }
    assert!(moved.iter().all(|r| r.land_wet == Some(feelrig::land::LandWet::Joined) && r.tail_lag.is_some()));
    let recorded = |rig: &Rig| rig.recording().strokes.len();
    let before = recorded(&rig);
    let mut caught_up = false;
    for _ in 0..500 {
        let r = rig.feed(&[]);
        let lag = r.tail_lag.expect("a frame without input notes its lag");
        if lag.frames == 0 && lag.ms == 0.0 {
            caught_up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(caught_up, "the rough edge never caught up while the pen was held still");
    assert!(rig.stroke_open() && recorded(&rig) == before, "the stroke is still open, its input unchanged");
    rig.pen_up().unwrap();
    rig.settle();
}

/// Review of #73, finding 3: when a land result's factors do not fit the GPU (here a cap of no
/// corner), the edge near the pen is drawn without them, and the rig says so: once in its
/// messages, and on every such frame in its report (the trace's `land_unfactored`).
#[test]
fn gpu_a_land_frame_drawn_without_its_factors_is_said() {
    use fantasymapcraft_base::{Sample, Tool};
    let Some(gpu) = gpu("gpu_a_land_frame_drawn_without_its_factors_is_said") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    rig.set_recipe(feelrig::RECIPES.iter().position(|r| *r == "land-rough").unwrap()).unwrap();
    rig.set_land_wet(feelrig::land::LandWet::Joined);
    rig.set_land_factor_cap(0);
    rig.pen_down(fantasymapcraft_stroke::Device::Mouse).unwrap();
    // Rows back and forth closer than the edge's clearance, so the worker reduces its detail.
    let sample = |i: usize| {
        let (row, along) = (i / 60, (i % 60) as f64);
        let x = if row % 2 == 0 { 20.0 + along * 3.0 } else { 200.0 - along * 3.0 };
        Sample { t_ms: 1000.0 + i as f64 * 4.0, x, y: 30.0 + row as f64 * 43.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
    };
    let mut reports = Vec::new();
    for frame in 0..16 {
        let samples: Vec<Sample> = (frame * 15..(frame + 1) * 15).map(sample).collect();
        reports.push(rig.feed(&samples));
    }
    for _ in 0..200 {
        let r = rig.feed(&[]);
        let caught_up = r.tail_lag.is_some_and(|l| l.frames == 0);
        reports.push(r);
        if caught_up && reports.iter().any(|r| r.tail_lag.is_some_and(|l| l.unfactored)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let unfactored = reports.iter().filter(|r| r.tail_lag.is_some_and(|l| l.unfactored)).count();
    let messages = rig.take_messages();
    assert!(unfactored > 0, "no frame drew the edge near the pen unfactored");
    assert_eq!(messages.iter().filter(|m| m.contains("without the checks already done")).count(), 1, "{messages:?}");
    rig.pen_up().unwrap();
    rig.settle();
}

/// Fix round 6 (D65): an open land stroke's overlay takes the land tiles' place (it draws the
/// whole land), so a coast the stroke does not touch is drawn once on every frame: from the press,
/// while drawing, at pen-up, through drying and after the dried tiles come back, its antialiased
/// pixels keep their dry value: never the land twice (darker), never no land (paper). Both arms of
/// the A/B.
#[test]
fn gpu_a_land_stroke_never_draws_the_untouched_coast_twice_or_not_at_all() {
    let Some(gpu) = gpu("gpu_a_land_stroke_never_draws_the_untouched_coast_twice_or_not_at_all") else { return };
    for wet in [feelrig::land::LandWet::Joined, feelrig::land::LandWet::Displaced] {
        let mut rig = rig(&gpu, Side::Vector);
        rig.set_recipe(feelrig::RECIPES.iter().position(|r| *r == "land-rough").unwrap()).unwrap();
        rig.set_land_wet(wet);
        let mut clock = 0.0;
        // Land along the top; then a stroke along the bottom, far from its coast.
        let mut first = Script::default();
        first.stroke([20.0, 30.0], &[([220.0, 34.0], 300)]);
        live(&mut rig, &first, &mut clock);
        let dry = shown(&mut rig);
        let (w, h) = (dry.width() as usize, dry.height() as usize);
        let land = rig.colours().land;
        let px = |p: &Pixels, x: usize, y: usize| -> [u8; 4] {
            let i = 4 * (y * w + x);
            p.rgba()[i..i + 4].try_into().unwrap()
        };
        // A pixel's land coverage from its colour (the channel where land and paper differ most).
        let paper = px(&dry, 0, h - 1);
        let k = (0..3).max_by_key(|&k| land[k].abs_diff(paper[k])).unwrap_or(0);
        let cover = |c: [u8; 4]| (f64::from(c[k]) - f64::from(paper[k])) / (f64::from(land[k]) - f64::from(paper[k]));
        // The antialiased pixels of the land's lower coast, between a quarter and three quarters
        // covered (drawn twice they would gain at least 0.19), away from the stroke's ends.
        let coast: Vec<(usize, usize, [u8; 4])> =
            (60..180).filter_map(|x| (30..80).map(|y| (x, y, px(&dry, x, y))).find(|(_, _, c)| (0.25..=0.75).contains(&cover(*c)))).collect();
        assert!(coast.len() > 40, "{wet:?}: too few coast pixels ({})", coast.len());
        // Deep in the land: land on every frame, never paper.
        let inland: Vec<(usize, usize)> = (60..180).step_by(10).filter_map(|x| (20..60).find(|&y| px(&dry, x, y)[..3] == land[..3]).map(|y| (x, y))).collect();
        assert!(inland.len() > 5);
        // The joined arm draws the validated edge by area: each coast pixel its dry value within
        // rounding. The displaced arm draws the edge unvalidated at 8 samples a pixel, so a pixel
        // may move either way; the coast's mean coverage then stays within 0.05 (drawn twice it
        // would gain 0.19 or more).
        let check = |rig: &mut Rig, when: &str| {
            rig.composite().unwrap();
            let p = rig.read_target().unwrap();
            for &(x, y) in &inland {
                assert_eq!(px(&p, x, y)[..3], land[..3], "{wet:?}, {when}: no land at ({x}, {y})");
            }
            if wet == feelrig::land::LandWet::Joined {
                for &(x, y, c) in &coast {
                    let got = px(&p, x, y);
                    let off = (cover(got) - cover(c)).abs();
                    assert!(
                        off <= 2.5 / 255.0,
                        "{wet:?}, {when}: the coast pixel ({x}, {y}) is {got:?} (coverage {:.2}), dry {c:?} ({:.2})",
                        cover(got),
                        cover(c)
                    );
                }
            } else {
                let mean = coast.iter().map(|&(x, y, c)| cover(px(&p, x, y)) - cover(c)).sum::<f64>() / coast.len() as f64;
                assert!(mean.abs() <= 0.05, "{wet:?}, {when}: the coast's coverage moved {mean:.3} on average");
            }
        };
        let mut second = Script::default();
        second.stroke([20.0, 170.0], &[([220.0, 168.0], 300)]);
        let mut input = Live::new();
        for (t, events) in second.frames() {
            input.frame(&mut rig, &events, clock + t);
            check(&mut rig, "while drawing");
        }
        // Drying: frames until the dried tiles have taken the overlay's place.
        for _ in 0..1000 {
            rig.poll(false);
            check(&mut rig, "while drying");
            if !rig.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!rig.busy(), "{wet:?}: the stroke never dried");
        check(&mut rig, "after drying");
    }
}

/// A land rig of `slots` atlas tiles over `map` and `view`.
fn land_rig(gpu: &Gpu, map: MapRect, view: View, slots: u32, wet: feelrig::land::LandWet) -> Rig {
    let mut rig = Rig::with_atlas(gpu.clone(), RigConfig { map, view }, Knobs::defaults(&development_recipes().unwrap()), slots).unwrap();
    rig.set_side(Side::Vector).unwrap();
    rig.set_recipe(feelrig::RECIPES.iter().position(|r| *r == "land-rough").unwrap()).unwrap();
    rig.set_land_wet(wet);
    rig
}

/// Fix round 7, finding 1: between a land stroke's derived land and its tiles, the next land
/// stroke waits (its overlay would draw the land a second time over the first's); once the tiles
/// have taken the land, it may begin.
#[test]
fn gpu_the_next_land_stroke_waits_for_the_last_ones_tiles() {
    let Some(gpu) = gpu("gpu_the_next_land_stroke_waits_for_the_last_ones_tiles") else { return };
    let mut rig = land_rig(&gpu, MAP, VIEW, feelrig_slots(), feelrig::land::LandWet::Joined);
    let mut clock = 0.0;
    let mut first = Script::default();
    first.stroke([20.0, 30.0], &[([220.0, 34.0], 300)]);
    live(&mut rig, &first, &mut clock);
    // Take the drier's answers one at a time until the land is derived, its tiles still owed.
    let mut steps = 0;
    while rig.vector_bodies().last().is_none_or(Option::is_none) && steps < 50 {
        rig.poll_one();
        steps += 1;
    }
    assert!(rig.vector_bodies().last().is_some_and(Option::is_some), "the land was never derived");
    assert!(rig.busy(), "the tiles came with the land");
    assert!(rig.must_wait(), "the next land stroke may begin while the last one's overlay still draws the land");
    assert!(rig.pen_down(fantasymapcraft_stroke::Device::Mouse).is_err(), "a land stroke began over an overlay still drawing the land");
    rig.settle();
    assert!(!rig.must_wait() && rig.drying() == 0);
    assert!(rig.pen_down(fantasymapcraft_stroke::Device::Mouse).is_ok());
    rig.cancel();
}

fn feelrig_slots() -> u32 {
    fantasymapcraft_gpu::MAX_SLOTS
}

/// Fix round 7, finding 2: a land overlay refused after drawing drops out of the frame at once
/// (the land tiles come back, nothing stale above them), the refusal is said once, and the stroke
/// dries all the same.
#[test]
fn gpu_a_land_overlay_refused_after_a_good_preview_drops_out_and_the_stroke_dries() {
    let Some(gpu) = gpu("gpu_a_land_overlay_refused_after_a_good_preview_drops_out_and_the_stroke_dries") else { return };
    let mut rig = land_rig(&gpu, MAP, VIEW, feelrig_slots(), feelrig::land::LandWet::Joined);
    let mut clock = 0.0;
    let mut first = Script::default();
    first.stroke([20.0, 30.0], &[([220.0, 34.0], 300)]);
    live(&mut rig, &first, &mut clock);
    let dry = shown(&mut rig);
    rig.take_messages();
    // The next stroke, out at sea below the first's land, is refused after 6 good frames: by then
    // its overlay has drawn new land from x = 30 to past 60.
    rig.fail_land_overlay_after(Some(6));
    let mut second = Script::default();
    second.stroke([30.0, 110.0], &[([210.0, 112.0], 200)]);
    let mut input = Live::new();
    let (mut frames, mut after) = (0, 0);
    for (t, events) in second.frames() {
        input.frame(&mut rig, &events, clock + t);
        rig.composite().unwrap();
        frames += 1;
        let p = rig.read_target().unwrap();
        // Once refused, the frame shows the land tiles (the first stroke's dry land) and no
        // overlay: the strip the second stroke drew over water before the refusal is gone.
        if rig.overlay_coverage().unwrap().iter().all(|c| c.iter().all(|v| *v == 0)) || !rig.stroke_open() {
            after += 1;
            for (x, y) in [(60usize, 110usize), (100, 30)] {
                let i = 4 * (y * 256 + x);
                assert_eq!(p.rgba()[i..i + 3], dry.rgba()[i..i + 3], "frame {frames}: ({x}, {y}) shows a stale overlay or no land tiles");
            }
        }
    }
    let said = rig.take_messages();
    assert_eq!(said.iter().filter(|m| m.contains("refused")).count(), 1, "the refusal is said once: {said:?}");
    let mut steps = 0;
    while rig.busy() && steps < 200 {
        rig.poll(rig.busy());
        steps += 1;
    }
    assert!(!rig.busy() && rig.drying() == 0, "the stroke never dried");
    assert!(after > 0, "no frame after the refusal");
    assert!(rig.vector_bodies().iter().all(Option::is_some));

    // A refusal while drying (the last result's draw): said once, the drier's answers taken all
    // the same, and the stroke dries.
    rig.fail_land_overlay_after(None);
    let mut third = Script::default();
    third.stroke([30.0, 150.0], &[([210.0, 152.0], 200)]);
    clock += second.t + 400.0;
    live(&mut rig, &third, &mut clock);
    rig.fail_land_overlays_now();
    rig.take_messages();
    let mut steps = 0;
    while rig.busy() && steps < 400 {
        rig.poll(rig.busy());
        rig.composite().unwrap();
        steps += 1;
    }
    let said = rig.take_messages();
    assert!(!rig.busy() && rig.drying() == 0, "the stroke never dried after a refusal while drying: {said:?}");
    assert_eq!(said.iter().filter(|m| m.contains("refused")).count(), 1, "the refusal while drying is said once: {said:?}");
}

/// Fix round 7, finding 3: an overlay goes only when every visible land tile is published; with
/// the atlas too small for the land tiles, it stays and draws the land, said once, and the next
/// land stroke is not held back by it.
#[test]
fn gpu_a_land_overlay_stays_while_its_land_tiles_cannot_be_shown() {
    let Some(gpu) = gpu("gpu_a_land_overlay_stays_while_its_land_tiles_cannot_be_shown") else { return };
    let map = MapRect { width: 512, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [0, 0], width: 512, height: 192 };
    let mut rig = land_rig(&gpu, map, view, 1, feelrig::land::LandWet::Joined);
    let mut clock = 0.0;
    let mut first = Script::default();
    first.stroke([20.0, 60.0], &[([490.0, 64.0], 400)]);
    live(&mut rig, &first, &mut clock);
    rig.settle();
    let canvas = shown(&mut rig);
    let said = rig.take_messages();
    assert!(said.iter().any(|m| m.contains("land stays drawn")), "{said:?}");
    // Both ends of the land show (one of its two tiles has no slot: the overlay draws it).
    let land = rig.colours().land;
    for x in [60usize, 450] {
        let i = 4 * (62 * 512 + x);
        assert_eq!(canvas.rgba()[i..i + 3], land[..3], "no land at x = {x}");
    }
    assert_eq!(rig.drying(), 1, "the overlay went without its tiles");
    assert!(!rig.must_wait(), "the kept overlay holds back the next land stroke");
}

/// The channel where `a` and `b` differ most.
fn contrast(a: [u8; 4], b: [u8; 4]) -> usize {
    (0..3).max_by_key(|&k| a[k].abs_diff(b[k])).unwrap_or(0)
}

/// Architecture §5.3 (P1-G3): a pending stroke is drawn once in every tile, never also from the
/// canvas tiles and never missing, while it is drawn, at pen-up, through the per-tile handoff and
/// after a pan or a zoom while it dries. The first stroke crosses a tile border; the second, apart
/// from it, lies in the left tile only, so the left tile is asked again before its first answer
/// comes and the first stroke shows dry on the right while it is still wet on the left. Every pixel
/// is in one stroke at most: drawn once, it is either its wet value or its dry one (the canvas when
/// they have all dried); drawn twice, an antialiased pixel is darker than both, and missing,
/// lighter than both.
#[test]
fn gpu_a_stroke_is_drawn_once_in_every_tile_through_press_drying_and_a_view_change() {
    let Some(gpu) = gpu("gpu_a_stroke_is_drawn_once_in_every_tile_through_press_drying_and_a_view_change") else { return };
    let map = MapRect { width: 768, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [0, 0], width: 512, height: 192 };
    let panned = View { offset: [128, 0], ..view };
    let zoomed = view.zoomed(view.zoom_step(1), [256.0, 96.0]);
    for after in [None, Some(panned), Some(zoomed)] {
        let mut rig = Rig::new(gpu.clone(), RigConfig { map, view }, Knobs::defaults(&development_recipes().unwrap())).unwrap();
        let mut clock = 0.0;
        let mut s = Script::default();
        s.stroke([60.0, 60.0], &[([450.0, 64.0], 300)]);
        s.stroke([40.0, 130.0], &[([200.0, 126.0], 300)]);
        // While drawn: only wet, never a canvas tile.
        let mut input = Live::new();
        for (t, events) in s.frames() {
            input.frame(&mut rig, &events, clock + t);
            assert!(!rig.shows_wet_over_dry());
        }
        clock += s.t;
        let _ = clock;
        if let Some(v) = after {
            rig.set_view(v).unwrap();
        }
        // Every stroke wet, none dry yet.
        rig.composite().unwrap();
        let wet = rig.read_target().unwrap();
        let mut frames = Vec::new();
        let mut steps = 0;
        while rig.busy() && steps < 100 {
            rig.poll_one();
            steps += 1;
            assert!(!rig.shows_wet_over_dry(), "{after:?}, answer {steps}: a stroke is shown wet over its own dry tile");
            rig.composite().unwrap();
            frames.push(rig.read_target().unwrap());
        }
        assert!(!rig.busy() && frames.len() > 1, "{after:?}: the strokes dried, one answer at a time");
        let dry = shown(&mut rig);
        let (paper, ink) = (rig.colours().paper, rig.colours().ink);
        let k = contrast(paper, ink);
        let mut inked = 0;
        for (n, f) in frames.iter().enumerate() {
            for i in 0..(f.width() * f.height()) as usize {
                let (w, d, g) = (wet.rgba()[i * 4 + k], dry.rgba()[i * 4 + k], f.rgba()[i * 4 + k]);
                inked += usize::from(w != paper[k] || d != paper[k]);
                // Darker is a lower value in this channel (ink is darker than paper in every one).
                assert!(
                    g.saturating_add(2) >= w.min(d) && g <= w.max(d).saturating_add(2),
                    "{after:?}, frame {n}, pixel {i}: {g}, drawn wet {w} and dry {d}: drawn twice or not at all"
                );
            }
        }
        assert!(inked > 1000, "{after:?}: the strokes were drawn");
    }
}

/// Architecture §5.3 and CONCEPT B.3a: the coast's water line is published as one set per revision
/// of the land, under the land; in every frame its tiles on both sides of a tile border show the
/// same set at the same weight (no seam, whichever ink tiles are wet or dry), and a new set fades
/// in over `T_form`.
#[test]
fn gpu_the_coasts_water_line_swaps_as_one_set_and_fades_in() {
    let Some(gpu) = gpu("gpu_the_coasts_water_line_swaps_as_one_set_and_fades_in") else { return };
    // Eight pixels a map unit, so the line is more than a pixel wide; two tile columns.
    let map = MapRect { width: 64, height: 24 };
    let view = View { quanta_per_px: 128, offset: [0, 0], width: 512, height: 192 };
    let mut rig = land_rig(&gpu, map, view, feelrig_slots(), feelrig::land::LandWet::Joined);
    let mut clock = 0.0;
    let mut first = Script::default();
    first.stroke([30.0, 30.0], &[([480.0, 34.0], 300)]);
    live(&mut rig, &first, &mut clock);
    let before = shown(&mut rig);
    rig.set_form_ms(fantasymapcraft_gpu::T_FORM_MS).unwrap();
    let mut second = Script::default();
    second.stroke([30.0, 60.0], &[([480.0, 64.0], 300)]);
    live(&mut rig, &second, &mut clock);
    // Frames 16 ms apart through drying and the fade.
    let mut frames = Vec::new();
    let mut t = 10_000.0;
    for _ in 0..200 {
        rig.poll(false);
        rig.composite_at(t).unwrap();
        frames.push(rig.read_target().unwrap());
        t += 16.0;
        if !rig.busy() && frames.len() > 40 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let after = shown(&mut rig);
    let (w, h) = (after.width(), after.height());
    let water = feelrig::development_water().unwrap().ink;
    let paper = rig.colours().paper;
    let k = contrast(paper, water);
    let px = |p: &Pixels, x: u32, y: u32| p.rgba()[((y * w + x) * 4) as usize + k];
    // The new line: in each column, the lowest ink after the drying, with paper below and a gap of
    // paper above it, where the old canvas had paper.
    let mut line = Vec::new();
    for x in (20..490).filter(|x| !(250..262).contains(x)) {
        let Some(y) = (0..h).rev().find(|&y| px(&after, x, y).abs_diff(paper[k]) > 40) else { continue };
        if (1..=4).all(|d| y >= d && px(&after, x, y - d - 2).abs_diff(paper[k]) <= 2) && px(&before, x, y) == paper[k] {
            line.push((x, y));
        }
    }
    let left = line.iter().filter(|(x, _)| *x < 256).count();
    assert!(left > 50 && line.len() - left > 50, "the new water line was not found on both sides of the tile border ({left}, {})", line.len() - left);
    // Each frame's weight of the new line, on each side of the border.
    let weight = |f: &Pixels, side: bool| {
        let pts: Vec<f64> = line
            .iter()
            .filter(|(x, _)| (*x < 256) == side)
            .map(|&(x, y)| (f64::from(px(f, x, y)) - f64::from(paper[k])) / (f64::from(px(&after, x, y)) - f64::from(paper[k])))
            .collect();
        pts.iter().sum::<f64>() / pts.len() as f64
    };
    let mut between = 0;
    let mut last = 0.0;
    for (n, f) in frames.iter().enumerate() {
        let (l, r) = (weight(f, true), weight(f, false));
        assert!((l - r).abs() <= 0.05, "frame {n}: the line is at {l:.2} left of the tile border and {r:.2} right of it");
        assert!(l + 0.05 >= last, "frame {n}: the new line went back from {last:.2} to {l:.2}");
        last = l;
        between += usize::from((0.1..0.9).contains(&l));
    }
    assert!(between >= 2, "the new line faded in over several frames ({between})");
    assert!(last > 0.95, "and ended shown whole ({last:.2})");
}

/// The water-line rig of the tests below: eight pixels a map unit (the line more than a pixel
/// wide), two tile columns, land drawn as land edge v2, with `slots` atlas tiles.
fn water_rig(gpu: &Gpu, slots: u32) -> Rig {
    let map = MapRect { width: 64, height: 24 };
    let view = View { quanta_per_px: 128, offset: [0, 0], width: 512, height: 192 };
    land_rig(gpu, map, view, slots, feelrig::land::LandWet::Joined)
}

/// A land stroke along `y` across both tile columns, drawn but not polled.
fn coast(rig: &mut Rig, y: f64, clock: &mut f64) {
    let mut s = Script::default();
    s.stroke([30.0, y], &[([480.0, y + 4.0], 300)]);
    live(rig, &s, clock);
}

/// Polls until nothing is owed (without settling, which ends a fade).
fn dry(rig: &mut Rig) {
    for _ in 0..400 {
        if !rig.busy() {
            return;
        }
        rig.poll(true);
    }
    panic!("the rig never dried");
}

/// The pixels of the line `after` shows that `before` does not (paper there), in the channel where
/// paper and the water ink differ most: in each column, the lowest ink, with paper below and a gap
/// of paper above it. Tile column 0 or 1 for each.
fn new_line(rig: &Rig, before: &Pixels, after: &Pixels) -> (usize, Vec<(u32, u32)>) {
    let paper = rig.colours().paper;
    let k = contrast(paper, feelrig::development_water().unwrap().ink);
    let (w, h) = (after.width(), after.height());
    let px = |p: &Pixels, x: u32, y: u32| p.rgba()[((y * w + x) * 4) as usize + k];
    let mut line = Vec::new();
    for x in (20..490).filter(|x| !(250..262).contains(x)) {
        let Some(y) = (0..h).rev().find(|&y| px(after, x, y).abs_diff(paper[k]) > 40) else { continue };
        if (1..=4).all(|d| y >= d + 2 && px(after, x, y - d - 2).abs_diff(paper[k]) <= 2) && px(before, x, y) == paper[k] {
            line.push((x, y));
        }
    }
    (k, line)
}

/// The new line's mean weight in `f` (0: paper, 1: as `after` shows it) on tile column `side` (0
/// or 1), with `f` shifted `dx` pixels.
fn line_weight(rig: &Rig, f: &Pixels, after: &Pixels, line: &(usize, Vec<(u32, u32)>), side: u32, dx: i32) -> f64 {
    let (k, pts) = line;
    let paper = f64::from(rig.colours().paper[*k]);
    let px = |p: &Pixels, x: u32, y: u32| f64::from(p.rgba()[((y * p.width() + x) * 4) as usize + k]);
    let ws: Vec<f64> =
        pts.iter().filter(|(x, _)| x / 256 == side).map(|&(x, y)| (px(f, x.saturating_add_signed(dx), y) - paper) / (px(after, x, y) - paper)).collect();
    assert!(ws.len() > 50, "too few line pixels on side {side} ({})", ws.len());
    ws.iter().sum::<f64>() / ws.len() as f64
}

/// Fix round 1, finding 2: the first water line (nothing shown before it) fades in from
/// transparent, as later ones do.
#[test]
fn gpu_the_first_water_line_fades_in_from_transparent() {
    let Some(gpu) = gpu("gpu_the_first_water_line_fades_in_from_transparent") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    rig.set_side(Side::Vector).unwrap();
    let mut clock = 0.0;
    rig.composite().unwrap();
    let empty = rig.read_target().unwrap();
    coast(&mut rig, 30.0, &mut clock);
    dry(&mut rig);
    let mut frames = Vec::new();
    for i in 0..20 {
        rig.composite_at(10_000.0 + 16.0 * f64::from(i)).unwrap();
        frames.push(rig.read_target().unwrap());
    }
    let after = shown(&mut rig);
    let line = new_line(&rig, &empty, &after);
    let weights: Vec<f64> = frames.iter().map(|f| line_weight(&rig, f, &after, &line, 0, 0)).collect();
    assert!(weights[0] < 0.1, "the first line appeared at once ({:.2})", weights[0]);
    assert!(weights.iter().filter(|w| (0.1..0.9).contains(*w)).count() >= 2, "and did not fade in: {weights:?}");
    assert!(weights.windows(2).all(|p| p[1] + 0.02 >= p[0]) && *weights.last().unwrap() > 0.95);
}

/// Fix round 1, finding 1: a water set the atlas cannot take whole is not published in part: the
/// set shown stays whole (the same weight on both sides of the tile border), and it is said.
#[test]
fn gpu_a_water_set_the_atlas_cannot_take_whole_leaves_the_last_one_whole() {
    let Some(gpu) = gpu("gpu_a_water_set_the_atlas_cannot_take_whole_leaves_the_last_one_whole") else { return };
    // The picture with room for everything.
    let picture = |slots: u32| {
        let mut rig = water_rig(&gpu, slots);
        rig.set_form_ms(0.0).unwrap();
        let mut clock = 0.0;
        coast(&mut rig, 30.0, &mut clock);
        let first = shown(&mut rig);
        coast(&mut rig, 60.0, &mut clock);
        dry(&mut rig);
        rig.composite_at(1e6).unwrap();
        let second = rig.read_target().unwrap();
        (rig, first, second)
    };
    let (roomy, first, wanted) = picture(feelrig_slots());
    let line = new_line(&roomy, &first, &wanted);
    // Five slots: the land's two tiles, the line's two, and one: the new line needs two beside the
    // line shown.
    let (mut tight, _, got) = picture(5);
    let (l, r) = (line_weight(&tight, &got, &wanted, &line, 0, 0), line_weight(&tight, &got, &wanted, &line, 1, 0));
    assert!((l - r).abs() <= 0.05, "a partial set: the new line at {l:.2} left of the tile border and {r:.2} right of it");
    let said = tight.take_messages();
    assert!(said.iter().any(|m| m.contains("keeps its last form")), "the refusal is said: {said:?}");
}

/// Fix round 1, finding 3 (CONCEPT B.3a.3): a set arriving mid-fade starts again from the picture
/// shown: the frame just after the retarget equals the one just before, then the new set comes in.
#[test]
fn gpu_a_water_line_retargeted_mid_fade_does_not_jump() {
    let Some(gpu) = gpu("gpu_a_water_line_retargeted_mid_fade_does_not_jump") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    let first = shown(&mut rig);
    coast(&mut rig, 60.0, &mut clock);
    dry(&mut rig);
    let t = 50_000.0;
    let half = t + fantasymapcraft_gpu::T_FORM_MS * 0.5;
    rig.composite_at(t).unwrap();
    rig.composite_at(half).unwrap();
    let before = rig.read_target().unwrap();
    // Undo the second coast while its line forms: a new land, a new set, mid-fade.
    rig.undo().unwrap();
    dry(&mut rig);
    rig.composite_at(half).unwrap();
    let just_after = rig.read_target().unwrap();
    rig.composite_at(half + fantasymapcraft_gpu::T_FORM_MS * 2.0).unwrap();
    let end = rig.read_target().unwrap();
    // The second coast's line, as it would show whole.
    let mut whole = water_rig(&gpu, feelrig_slots());
    let mut c2 = 0.0;
    coast(&mut whole, 30.0, &mut c2);
    shown(&mut whole);
    coast(&mut whole, 60.0, &mut c2);
    let wanted = shown(&mut whole);
    let line = new_line(&rig, &first, &wanted);
    for side in [0, 1] {
        let (a, b) = (line_weight(&rig, &before, &wanted, &line, side, 0), line_weight(&rig, &just_after, &wanted, &line, side, 0));
        assert!((0.2..0.8).contains(&a), "side {side}: the line was not mid-fade ({a:.2})");
        assert!((a - b).abs() <= 0.03, "side {side}: the retarget jumped the line from {a:.2} to {b:.2}");
        assert!(line_weight(&rig, &end, &wanted, &line, side, 0) < 0.05, "side {side}: then the undone coast's line goes");
    }
}

/// Fix round 1, finding 5: a pan halfway through a water line's fade keeps it forming where it was.
#[test]
fn gpu_a_pan_halfway_through_a_water_lines_fade_keeps_it_forming() {
    let Some(gpu) = gpu("gpu_a_pan_halfway_through_a_water_lines_fade_keeps_it_forming") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    let first = shown(&mut rig);
    coast(&mut rig, 60.0, &mut clock);
    dry(&mut rig);
    let t = 50_000.0;
    let half = t + fantasymapcraft_gpu::T_FORM_MS * 0.5;
    rig.composite_at(t).unwrap();
    rig.composite_at(half).unwrap();
    let before = rig.read_target().unwrap();
    let v = rig.view();
    rig.set_view(View { offset: [v.offset[0] - 8, v.offset[1]], ..v }).unwrap();
    dry(&mut rig);
    rig.composite_at(half).unwrap();
    let panned = rig.read_target().unwrap();
    let wanted = {
        rig.composite_at(half + 1e6).unwrap();
        rig.set_view(v).unwrap();
        dry(&mut rig);
        rig.composite_at(half + 2e6).unwrap();
        rig.read_target().unwrap()
    };
    let line = new_line(&rig, &first, &wanted);
    for side in [0, 1] {
        let (a, b) = (line_weight(&rig, &before, &wanted, &line, side, 0), line_weight(&rig, &panned, &wanted, &line, side, 8));
        assert!((0.2..0.8).contains(&a), "side {side}: the line was not mid-fade ({a:.2})");
        assert!((a - b).abs() <= 0.03, "side {side}: the pan moved the fade from {a:.2} to {b:.2}");
    }
}

/// Takes the drier's answers, as many as come (blocking for each owed one), without settling.
fn drain(rig: &mut Rig) {
    for _ in 0..40 {
        rig.poll_one();
    }
}

/// Fix round 2, finding 1: with nothing owed by the drier, the idle window still asks for frames
/// while a water line fades in, until it has finished and its outgoing sets are freed, and then
/// waits for input. The window's own schedule (`feelrig::repaint`), not frames driven by hand.
#[test]
fn gpu_the_idle_window_keeps_drawing_until_a_water_lines_fade_has_finished() {
    let Some(gpu) = gpu("gpu_the_idle_window_keeps_drawing_until_a_water_lines_fade_has_finished") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    dry(&mut rig);
    // The window's loop: a frame, then its schedule; frames at 60 Hz while it asks for them.
    let mut now = 20_000.0;
    let mut frames = 0;
    loop {
        let start = now;
        rig.poll(false);
        rig.composite_at(now).unwrap();
        frames += 1;
        assert!(!rig.busy() || frames == 1, "the drier owes nothing: only the fade can keep the window drawing");
        match feelrig::repaint(&rig, false, Some(60.0), start, now) {
            feelrig::Repaint::OnInput => break,
            feelrig::Repaint::Now | feelrig::Repaint::After(_) => now += 1000.0 / 60.0,
        }
        assert!(frames < 100, "the window never stopped drawing");
    }
    assert!(frames >= 5, "the window stopped after {frames} frames, before the line had faded in");
    assert!(!rig.animating());
    let last = rig.read_target().unwrap();
    assert_eq!(last, shown(&mut rig), "it stopped on the line shown whole");
}

/// Fix round 2, finding 2: zooming a settled coast fades the new zoom's line in from transparent,
/// never showing it at full opacity at once.
#[test]
fn gpu_zooming_a_settled_coast_fades_the_new_zooms_line_in() {
    let Some(gpu) = gpu("gpu_zooming_a_settled_coast_fades_the_new_zooms_line_in") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    shown(&mut rig);
    let v = rig.view();
    rig.set_view(View { quanta_per_px: v.zoom_step(-1), ..v }).unwrap();
    dry(&mut rig);
    let mut frames = Vec::new();
    for i in 0..20 {
        rig.composite_at(30_000.0 + 16.0 * f64::from(i)).unwrap();
        frames.push(rig.read_target().unwrap());
    }
    let after = shown(&mut rig);
    let line = new_line(&rig, &frames[0], &after);
    let weights: Vec<f64> = frames.iter().map(|f| line_weight(&rig, f, &after, &line, 0, 0)).collect();
    assert!(weights[0] < 0.1, "the new zoom's line appeared at once ({:.2})", weights[0]);
    assert!(weights.iter().filter(|w| (0.1..0.9).contains(*w)).count() >= 2, "and did not fade in: {weights:?}");
}

/// Fix round 2, finding 3: a water set held back while a fade has its most sets is published by
/// `settle`: the next frame, with no poll between, shows it.
#[test]
fn gpu_settle_publishes_a_water_set_held_at_the_fades_most_sets() {
    let Some(gpu) = gpu("gpu_settle_publishes_a_water_set_held_at_the_fades_most_sets") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    let first = shown(&mut rig);
    coast(&mut rig, 60.0, &mut clock);
    // Every set published while the clock stands still: each retargets the fade, until it holds
    // its most sets (MAX_SETS) and the next one waits.
    let t = 70_000.0;
    drain(&mut rig);
    rig.composite_at(t).unwrap();
    rig.undo().unwrap();
    drain(&mut rig);
    rig.composite_at(t).unwrap();
    rig.redo().unwrap();
    drain(&mut rig);
    rig.composite_at(t).unwrap();
    rig.undo().unwrap();
    drain(&mut rig);
    rig.composite_at(t).unwrap();
    assert!(rig.animating() && !rig.busy(), "the fade holds its most sets, the last one waiting on it, not on the drier");
    rig.settle();
    rig.composite_at(t).unwrap();
    let got = rig.read_target().unwrap();
    // The second coast is undone: its line must be gone, as when it was never drawn.
    let mut whole = water_rig(&gpu, feelrig_slots());
    let mut c2 = 0.0;
    coast(&mut whole, 30.0, &mut c2);
    shown(&mut whole);
    coast(&mut whole, 60.0, &mut c2);
    let second = shown(&mut whole);
    let line = new_line(&rig, &first, &second);
    for side in [0, 1] {
        let w = line_weight(&rig, &got, &second, &line, side, 0);
        assert!(w < 0.05, "side {side}: after settle the undone coast's line still shows ({w:.2})");
    }
}

/// Fix round 3: a water set held at the fade's most sets waits on the vector side's frames, not on
/// a worker. With the raster side shown the window stops asking for frames (nothing is owed); with
/// the vector side shown again its frames finish the fade and publish the held set.
#[test]
fn gpu_a_water_set_held_on_the_hidden_vector_side_lets_the_window_rest_and_shows_when_it_returns() {
    let Some(gpu) = gpu("gpu_a_water_set_held_on_the_hidden_vector_side_lets_the_window_rest_and_shows_when_it_returns") else { return };
    let mut rig = water_rig(&gpu, feelrig_slots());
    let mut clock = 0.0;
    coast(&mut rig, 30.0, &mut clock);
    let first = shown(&mut rig);
    coast(&mut rig, 60.0, &mut clock);
    let t = 70_000.0;
    drain(&mut rig);
    rig.composite_at(t).unwrap();
    for step in [Rig::undo, Rig::redo, Rig::undo] {
        step(&mut rig).unwrap();
        drain(&mut rig);
        rig.composite_at(t).unwrap();
    }
    assert!(rig.animating(), "a set is held at the fade's most sets");
    // The raster side: nothing owed, nothing animating there: the window rests.
    rig.set_side(Side::Raster).unwrap();
    let mut now = t;
    for _ in 0..10 {
        rig.poll(false);
        rig.composite_at(now).unwrap();
        now += 1000.0;
    }
    assert_eq!(
        feelrig::repaint(&rig, false, Some(60.0), now, now),
        feelrig::Repaint::OnInput,
        "the raster side keeps the window drawing for the vector side's fade"
    );
    // The vector side again: its frames finish the fade and publish the held set, no settle.
    rig.set_side(Side::Vector).unwrap();
    let mut frames = 0;
    loop {
        rig.poll(false);
        rig.composite_at(now).unwrap();
        frames += 1;
        match feelrig::repaint(&rig, false, Some(60.0), now, now) {
            feelrig::Repaint::OnInput => break,
            _ => now += 1000.0 / 60.0,
        }
        assert!(frames < 200, "the vector side never came to rest");
    }
    let got = rig.read_target().unwrap();
    let mut whole = water_rig(&gpu, feelrig_slots());
    let mut c2 = 0.0;
    coast(&mut whole, 30.0, &mut c2);
    shown(&mut whole);
    coast(&mut whole, 60.0, &mut c2);
    let second = shown(&mut whole);
    let line = new_line(&rig, &first, &second);
    for side in [0, 1] {
        let w = line_weight(&rig, &got, &second, &line, side, 0);
        assert!(w < 0.05, "side {side}: the held set was not published when the vector side came back ({w:.2})");
    }
}
