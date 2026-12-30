//! The rig's failure paths (review of PR #60): focus lost mid-stroke, a frame over the overlay's
//! budget, a soft raster fringe at pen-up, a pen-down while four strokes dry, the whole-stroke
//! wet→dry handoff, a replay that commits nothing, and settings that cannot be read.

use fantasymapcraft_base::{Sample, Tool};
use fantasymapcraft_brush_model::{Device as ModelDevice, StrokeInput};
use fantasymapcraft_stroke::Device;
use feelrig::input::PointerEvent;
use feelrig::knobs::Knobs;
use feelrig::live::Live;
use feelrig::record::{RecordedStroke, Recording, StrokeEnd};
use feelrig::replay::{Batch, check_batching, replay};
use feelrig::view::{MapRect, View, ZOOM_ONE};
use feelrig::{Rig, RigConfig, Side, development_recipes};

use crate::gpu;
use crate::rig::{MAP, VIEW, rig, shown};

fn moves(from: [f64; 2], to: [f64; 2], n: usize) -> Vec<PointerEvent> {
    (1..=n).map(|i| i as f64 / n as f64).map(|f| PointerEvent::Moved { pos: [from[0] + (to[0] - from[0]) * f, from[1] + (to[1] - from[1]) * f] }).collect()
}

#[test]
fn gpu_focus_loss_ends_the_stroke_at_the_last_kept_sample() {
    let Some(gpu) = gpu("gpu_focus_loss_ends_the_stroke_at_the_last_kept_sample") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    let mut input = Live::new();
    let mut first = vec![PointerEvent::Pressed { pos: [20.0, 30.0] }];
    first.extend(moves([20.0, 30.0], [120.0, 60.0], 30));
    input.frame(&mut rig, &first, 1000.0);
    // The window loses focus; the release happens elsewhere and never arrives.
    let lost = input.frame(&mut rig, &[PointerEvent::FocusLost], 1016.0);
    assert!(!rig.stroke_open(), "the stroke ended");
    assert!(lost.messages.iter().chain(&rig.take_messages()).any(|m| m.contains("focus")), "and the status line says why");
    let stroke = rig.recording().strokes.last().unwrap();
    assert_eq!((stroke.end, stroke.input.samples.len()), (StrokeEnd::Cut, first.len()), "at the last sample kept");
    // Hovering back in draws nothing; the next press starts a stroke, and undo works.
    let hover = input.frame(&mut rig, &moves([120.0, 60.0], [200.0, 100.0], 10), 1032.0);
    assert!(hover.reports.is_empty());
    rig.settle();
    rig.undo().unwrap();
    input.frame(&mut rig, &[PointerEvent::Pressed { pos: [50.0, 50.0] }], 1048.0);
    assert!(rig.stroke_open());
}

/// A snake of rows over the map at 8 pixels per map unit: one frame of it holds far more than
/// the overlay's 16,384 segments a frame.
fn snake(scale: f64) -> Vec<Sample> {
    let mut out = Vec::new();
    let mut t = 1000.0;
    for row in 0..40 {
        let y = 4.0 + f64::from(row) * 4.6;
        for i in 0..2400 {
            let along = f64::from(i) * 0.1;
            let x = if row % 2 == 0 { 4.0 + along } else { 244.0 - along };
            out.push(Sample { t_ms: t, x, y: y + (along * 1.7).sin() * 2.0, scale, pressure: None, tilt: None, twist: None, tool: Tool::Mouse });
            t += 0.05;
        }
    }
    out
}

#[test]
fn gpu_a_vector_frame_over_the_overlay_budget_still_dries() {
    let Some(gpu) = gpu("gpu_a_vector_frame_over_the_overlay_budget_still_dries") else { return };
    let view = View { quanta_per_px: 128, offset: [0, 0], width: 256, height: 192 };
    let mut rig = Rig::new(gpu, RigConfig { map: MAP, view }, Knobs::defaults(&development_recipes().unwrap())).unwrap();
    let samples = snake(view.scale());
    rig.pen_down(Device::Mouse).unwrap();
    let report = rig.feed(&samples);
    assert!(rig.stroke_open(), "the frame was drawn, not cut: {:?}", rig.take_messages());
    assert!(report.stable_segments + report.tail_segments > 16_384, "the frame is over the overlay's budget: {report:?}");
    rig.pen_up().unwrap();
    rig.settle();
    let bodies = rig.vector_bodies();
    assert!(bodies.len() == 1 && bodies[0].is_some(), "the stroke dried: {:?}", rig.take_messages());
    assert_eq!(rig.recording().strokes[0].input.samples.len(), samples.len());
}

/// How many rows of column `x` differ from the paper.
fn inked_rows(p: &fantasymapcraft_derive::Pixels, x: u32, paper: [u8; 4]) -> usize {
    (0..p.height())
        .filter(|&y| {
            let i = ((y * p.width() + x) * 4) as usize;
            (0..3).any(|c| p.rgba()[i + c].abs_diff(paper[c]) > 2)
        })
        .count()
}

#[test]
fn gpu_soft_raster_strokes_keep_their_fringe_when_committed() {
    let Some(gpu) = gpu("gpu_soft_raster_strokes_keep_their_fringe_when_committed") else { return };
    let mut rig = rig(&gpu, Side::Raster);
    let mut knobs = rig.knobs().clone();
    knobs.raster.hardness = 0.0;
    knobs.recipes.get_mut("solid-rough").unwrap().size_px = 64.0;
    rig.set_knobs(knobs).unwrap();
    rig.pen_down(Device::Mouse).unwrap();
    let samples: Vec<Sample> = (0..360)
        .map(|i| Sample {
            t_ms: 1000.0 + f64::from(i),
            x: 40.0 + f64::from(i) * 0.5,
            y: 96.0,
            scale: 1.0,
            pressure: None,
            tilt: None,
            twist: None,
            tool: Tool::Mouse,
        })
        .collect();
    for frame in samples.chunks(8) {
        rig.feed(frame);
    }
    rig.composite().unwrap();
    let paper = rig.colours().paper;
    let live = inked_rows(&rig.read_target().unwrap(), 128, paper);
    rig.pen_up().unwrap();
    let committed = inked_rows(&shown(&mut rig), 128, paper);
    assert!(live > 64, "the soft stroke is wide while drawn ({live} rows)");
    assert!(committed + 1 >= live, "the committed stroke keeps the live fringe: {committed} rows against {live}");
}

#[test]
fn gpu_a_stroke_begun_while_four_dry_waits_and_is_drawn() {
    let Some(gpu) = gpu("gpu_a_stroke_begun_while_four_dry_waits_and_is_drawn") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    let mut input = Live::new();
    let mut t = 1000.0;
    let mut frame = |rig: &mut Rig, input: &mut Live, events: &[PointerEvent]| {
        t += 16.0;
        input.frame(rig, events, t)
    };
    for k in 0..feelrig::vector::MAX_DRYING {
        let y = 20.0 + 30.0 * k as f64;
        frame(&mut rig, &mut input, &[PointerEvent::Pressed { pos: [20.0, y] }]);
        frame(&mut rig, &mut input, &moves([20.0, y], [200.0, y + 10.0], 20));
        frame(&mut rig, &mut input, &[PointerEvent::Released { pos: [200.0, y + 10.0] }]);
    }
    assert_eq!(rig.drying(), feelrig::vector::MAX_DRYING);
    // The fifth gesture, drawn in full while the others dry.
    let mut fifth = vec![PointerEvent::Pressed { pos: [30.0, 170.0] }];
    fifth.extend(moves([30.0, 170.0], [220.0, 150.0], 25));
    frame(&mut rig, &mut input, &fifth);
    frame(&mut rig, &mut input, &[PointerEvent::Released { pos: [220.0, 150.0] }]);
    rig.settle();
    frame(&mut rig, &mut input, &[]);
    rig.settle();
    let strokes = &rig.recording().strokes;
    assert_eq!(strokes.len(), feelrig::vector::MAX_DRYING + 1, "the fifth stroke was drawn once a slot freed");
    assert_eq!(strokes[4].input.samples.len(), fifth.len() + 1, "with every sample of its gesture");
    assert_eq!(strokes[4].end, StrokeEnd::Up);
}

#[test]
fn gpu_the_wet_to_dry_handoff_never_shows_a_stroke_wet_over_its_own_dry_tile() {
    let Some(gpu) = gpu("gpu_the_wet_to_dry_handoff_never_shows_a_stroke_wet_over_its_own_dry_tile") else { return };
    // Two tile columns on screen: map x 128..384, the tile edge at 256.
    let map = MapRect { width: 512, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [128, 0], width: 256, height: 192 };
    let mut rig = Rig::new(gpu, RigConfig { map, view }, Knobs::defaults(&development_recipes().unwrap())).unwrap();
    let mut input = Live::new();
    let mut t = 1000.0;
    // A crosses the tile edge; B, after it, overlaps A in the left tile only.
    for (from, to) in [([40.0, 96.0], [220.0, 100.0]), ([60.0, 80.0], [110.0, 120.0])] {
        for events in [vec![PointerEvent::Pressed { pos: from }], moves(from, to, 40), vec![PointerEvent::Released { pos: to }]] {
            t += 16.0;
            input.frame(&mut rig, &events, t);
        }
    }
    assert_eq!(rig.drying(), 2);
    let mut steps = 0;
    while rig.busy() && steps < 100 {
        rig.poll_one();
        steps += 1;
        assert!(!rig.shows_wet_over_dry(), "after answer {steps}, a stroke shows wet over its own dry tiles");
    }
    assert!(!rig.busy());
}

#[test]
fn gpu_replay_fails_when_a_committed_stroke_gives_nothing() {
    let Some(gpu) = gpu("gpu_replay_fails_when_a_committed_stroke_gives_nothing") else { return };
    let recipes = development_recipes().unwrap();
    let mut rec = Recording::new(MAP, Knobs::defaults(&recipes), [feelrig::land::LandWet::Worker, feelrig::land::LandWet::Displaced]);
    // On brush-model's widest map but off the rig's: the Hand refuses every sample.
    let samples: Vec<Sample> = (0..5)
        .map(|i| Sample { t_ms: f64::from(i), x: 1_040_000.0 + f64::from(i), y: 10.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Mouse })
        .collect();
    rec.strokes.push(RecordedStroke {
        side: Side::Vector,
        recipe: "solid-rough".into(),
        view: VIEW,
        input: StrokeInput { device: ModelDevice::Mouse, samples },
        frames: vec![5],
        end: StrokeEnd::Up,
    });
    assert!(replay(gpu.clone(), &rec, Batch::Frames).is_err(), "a committed stroke that replays to nothing fails the replay");
    assert!(check_batching(&gpu, &rec, 1, 2).is_err(), "and the batching check");
    // A cancelled stroke is a valid absence.
    rec.strokes[0].end = StrokeEnd::Cancelled;
    for s in &mut rec.strokes[0].input.samples {
        s.x -= 1_039_900.0;
    }
    assert!(replay(gpu, &rec, Batch::Frames).is_ok());
}

#[test]
fn settings_that_cannot_be_read_are_reported() {
    let recipes = development_recipes().unwrap();
    let dir = std::env::temp_dir().join(format!("feelrig-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let defaults = Knobs::defaults(&recipes);
    // Missing: the defaults, quietly.
    assert_eq!(feelrig::settings::load(&dir.join("missing.toml"), &recipes), (defaults.clone(), None));
    // A folder where the file should be, and a file over the bound: the defaults, said.
    let folder = dir.join("folder.toml");
    std::fs::create_dir_all(&folder).unwrap();
    let big = dir.join("big.toml");
    std::fs::write(&big, vec![b'#'; (feelrig::settings::MAX_SETTINGS_BYTES + 1) as usize]).unwrap();
    for path in [&folder, &big] {
        let (knobs, said) = feelrig::settings::load(path, &recipes);
        assert_eq!(knobs, defaults);
        assert!(said.is_some_and(|m| m.contains("was not used")), "{}", path.display());
    }
    // Saved knobs load.
    let mut tuned = defaults.clone();
    tuned.string_px = 3.0;
    let saved = dir.join("settings.toml");
    std::fs::write(&saved, toml::to_string(&tuned).unwrap()).unwrap();
    assert_eq!(feelrig::settings::load(&saved, &recipes).0, tuned);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gpu_the_handoff_completes_under_atlas_pressure() {
    let Some(gpu) = gpu("gpu_the_handoff_completes_under_atlas_pressure") else { return };
    // Two tiles on screen. With three slots the shown tiles fit but a second copy of both does
    // not; with one, not even the shown tiles fit.
    let map = MapRect { width: 512, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [0, 0], width: 512, height: 192 };
    for slots in [3, 1] {
        let mut rig = Rig::with_atlas(gpu.clone(), RigConfig { map, view }, Knobs::defaults(&development_recipes().unwrap()), slots).unwrap();
        let mut input = Live::new();
        let mut t = 1000.0;
        let mut said = Vec::new();
        for y in [90.0, 100.0] {
            for events in
                [vec![PointerEvent::Pressed { pos: [40.0, y] }], moves([40.0, y], [470.0, y + 5.0], 60), vec![PointerEvent::Released { pos: [470.0, y + 5.0] }]]
            {
                t += 16.0;
                input.frame(&mut rig, &events, t);
            }
            let mut steps = 0;
            while rig.busy() && steps < 50 {
                rig.poll_one();
                steps += 1;
            }
            said.extend(rig.take_messages());
            assert!(!rig.busy() && rig.drying() == 0, "{slots} slots: every stroke dried and every overlay went: {said:?}");
        }
        let canvas = shown(&mut rig);
        let paper = rig.colours().paper;
        // At x = 300 the strokes pass rows 93 and 103.
        let inked = |y: u32| (0..3).any(|c| canvas.rgba()[((y * 512 + 300) * 4) as usize + c] != paper[c]);
        if slots == 3 {
            assert!(inked(93) && inked(103), "both strokes are shown");
        } else {
            assert!(said.iter().any(|m| m.contains("show empty")), "the tiles the atlas cannot take are said: {said:?}");
        }
    }
}

/// Four strokes drawn and left drying, through `input`.
fn four_drying(rig: &mut Rig, input: &mut Live, t: &mut f64) {
    for k in 0..feelrig::vector::MAX_DRYING {
        let y = 20.0 + 30.0 * k as f64;
        for events in
            [vec![PointerEvent::Pressed { pos: [20.0, y] }], moves([20.0, y], [200.0, y + 10.0], 20), vec![PointerEvent::Released { pos: [200.0, y + 10.0] }]]
        {
            *t += 16.0;
            input.frame(rig, &events, *t);
        }
    }
    assert_eq!(rig.drying(), feelrig::vector::MAX_DRYING);
}

#[test]
fn gpu_a_waiting_stroke_takes_no_input_after_its_release_or_focus_loss() {
    let Some(gpu) = gpu("gpu_a_waiting_stroke_takes_no_input_after_its_release_or_focus_loss") else { return };
    for ending in [PointerEvent::Released { pos: [220.0, 150.0] }, PointerEvent::FocusLost] {
        let mut rig = rig(&gpu, Side::Vector);
        let mut input = Live::new();
        let mut t = 1000.0;
        four_drying(&mut rig, &mut input, &mut t);
        let mut fifth = vec![PointerEvent::Pressed { pos: [30.0, 170.0] }];
        fifth.extend(moves([30.0, 170.0], [220.0, 150.0], 25));
        let kept = fifth.len() + usize::from(matches!(ending, PointerEvent::Released { .. }));
        fifth.push(ending);
        t += 16.0;
        input.frame(&mut rig, &fifth, t);
        // While it still waits: hover, another whole gesture, movement after focus returns.
        let mut after = moves([220.0, 150.0], [100.0, 60.0], 10);
        after.push(PointerEvent::Pressed { pos: [100.0, 60.0] });
        after.extend(moves([100.0, 60.0], [150.0, 80.0], 10));
        after.push(PointerEvent::Released { pos: [150.0, 80.0] });
        after.extend(moves([150.0, 80.0], [10.0, 10.0], 10));
        t += 16.0;
        input.frame(&mut rig, &after, t);
        rig.settle();
        t += 16.0;
        input.frame(&mut rig, &[], t);
        rig.settle();
        let strokes = &rig.recording().strokes;
        assert_eq!(strokes.len(), feelrig::vector::MAX_DRYING + 1, "{ending:?}: the fifth stroke, and nothing else, was drawn");
        assert_eq!(strokes[4].input.samples.len(), kept, "{ending:?}: with its own samples only");
        assert!(!rig.stroke_open() && !input.waiting());
    }
}

#[test]
fn gpu_a_waiting_stroke_keeps_the_side_recipe_and_knobs_of_its_press() {
    let Some(gpu) = gpu("gpu_a_waiting_stroke_keeps_the_side_recipe_and_knobs_of_its_press") else { return };
    let mut rig = rig(&gpu, Side::Vector);
    let mut input = Live::new();
    let mut t = 1000.0;
    four_drying(&mut rig, &mut input, &mut t);
    let pressed_knobs = rig.knobs().clone();
    let mut fifth = vec![PointerEvent::Pressed { pos: [30.0, 170.0] }];
    fifth.extend(moves([30.0, 170.0], [220.0, 150.0], 25));
    fifth.push(PointerEvent::Released { pos: [220.0, 150.0] });
    t += 16.0;
    input.frame(&mut rig, &fifth, t);
    // Before it is admitted, the owner switches side, recipe and a knob.
    rig.set_side(Side::Raster).unwrap();
    rig.set_recipe(1).unwrap();
    let mut other = pressed_knobs.clone();
    other.string_px = 2.0;
    rig.set_knobs(other).unwrap();
    rig.settle();
    t += 16.0;
    let admitted = input.frame(&mut rig, &[], t);
    assert!(!admitted.reports.is_empty() && admitted.reports.iter().all(|r| r.side == Some(Side::Vector)), "the trace's side is the stroke's");
    rig.settle();
    let held: Vec<_> = rig.retired_recordings().iter().chain([rig.recording()]).flat_map(|r| r.strokes.iter().map(move |s| (s, &r.knobs))).collect();
    let (fifth, knobs) = held.last().copied().unwrap();
    assert_eq!((fifth.side, fifth.recipe.as_str()), (Side::Vector, "solid-rough"), "the side and recipe of its press");
    assert_eq!(knobs, &pressed_knobs, "recorded with the knobs of its press");
    assert_eq!(rig.vector_bodies().len(), 5, "drawn on the vector side");
}

#[test]
fn gpu_replay_fails_when_a_vector_stroke_does_not_dry() {
    let Some(gpu) = gpu("gpu_replay_fails_when_a_vector_stroke_does_not_dry") else { return };
    let recipes = development_recipes().unwrap();
    let mut rec = Recording::new(MAP, Knobs::defaults(&recipes), [feelrig::land::LandWet::Worker, feelrig::land::LandWet::Displaced]);
    // On the map, but so near its edge that the body's discs reach off it: the Hand takes the
    // samples, the drying thread refuses the body.
    let samples: Vec<Sample> = (0..8)
        .map(|i| Sample {
            t_ms: f64::from(i),
            x: 999_998.0 + f64::from(i) * 0.2,
            y: 10.0,
            scale: 1.0,
            pressure: None,
            tilt: None,
            twist: None,
            tool: Tool::Mouse,
        })
        .collect();
    rec.strokes.push(RecordedStroke {
        side: Side::Vector,
        recipe: "solid-rough".into(),
        view: VIEW,
        input: StrokeInput { device: ModelDevice::Mouse, samples },
        frames: vec![8],
        end: StrokeEnd::Up,
    });
    let err = replay(gpu, &rec, Batch::Frames).unwrap_err();
    assert!(err.contains("dried"), "{err}");
}

#[test]
fn gpu_the_handoff_moves_an_atlas_slot_from_a_later_tile_to_an_earlier_one() {
    let Some(gpu) = gpu("gpu_the_handoff_moves_an_atlas_slot_from_a_later_tile_to_an_earlier_one") else { return };
    // One slot, two tiles: the right-hand tile (later in tile order) holds it, then gives it up in
    // the same handoff in which the left-hand tile needs it.
    let map = MapRect { width: 512, height: 192 };
    let view = View { quanta_per_px: ZOOM_ONE, offset: [0, 0], width: 512, height: 192 };
    let mut rig = Rig::with_atlas(gpu, RigConfig { map, view }, Knobs::defaults(&development_recipes().unwrap()), 1).unwrap();
    let mut input = Live::new();
    let mut t = 1000.0;
    let mut stroke = |rig: &mut Rig, from: [f64; 2], to: [f64; 2]| {
        for events in [vec![PointerEvent::Pressed { pos: from }], moves(from, to, 40), vec![PointerEvent::Released { pos: to }]] {
            t += 16.0;
            input.frame(rig, &events, t);
        }
    };
    stroke(&mut rig, [300.0, 90.0], [480.0, 100.0]);
    rig.settle();
    rig.undo().unwrap();
    stroke(&mut rig, [40.0, 90.0], [200.0, 100.0]);
    let canvas = shown(&mut rig);
    let said = rig.take_messages();
    assert!(!said.iter().any(|m| m.contains("show empty")), "{said:?}");
    let paper = rig.colours().paper;
    assert!(inked_rows(&canvas, 120, paper) > 0, "the left-hand stroke is shown");
    assert_eq!(inked_rows(&canvas, 400, paper), 0, "the undone right-hand stroke is not");
}

#[test]
fn gpu_a_knob_change_between_strokes_retires_a_recording_and_both_replay() {
    let Some(gpu) = gpu("gpu_a_knob_change_between_strokes_retires_a_recording_and_both_replay") else { return };
    let recipes = development_recipes().unwrap();
    let mut rig = rig(&gpu, Side::Vector);
    let mut input = Live::new();
    let mut t = 1000.0;
    let mut knots = Vec::new();
    let mut stroke = |rig: &mut Rig, from: [f64; 2], to: [f64; 2], knots: &mut Vec<String>| {
        for events in [vec![PointerEvent::Pressed { pos: from }], moves(from, to, 40), vec![PointerEvent::Released { pos: to }]] {
            t += 16.0;
            knots.extend(input.frame(rig, &events, t).finished.iter().map(|f| f.knots_hash()));
        }
    };
    stroke(&mut rig, [20.0, 40.0], [220.0, 60.0], &mut knots);
    let mut other = rig.knobs().clone();
    other.string_px = 1.0;
    other.recipes.get_mut("solid-rough").unwrap().size_px = 9.0;
    rig.set_knobs(other.clone()).unwrap();
    stroke(&mut rig, [20.0, 120.0], [220.0, 150.0], &mut knots);
    rig.settle();
    let retired = rig.take_retired();
    assert_eq!(retired.len(), 1, "the knob change closed the first recording");
    let recordings = [retired[0].clone(), rig.recording().clone()];
    assert_eq!(recordings[1].knobs, other, "the second holds the new knobs");
    for (i, rec) in recordings.iter().enumerate() {
        assert_eq!(rec.strokes.len(), 1);
        let back = Recording::read(&rec.to_json().unwrap(), &recipes).unwrap();
        let again = replay(gpu.clone(), &back, Batch::Frames).unwrap();
        assert_eq!(again.strokes[0].knots.as_ref(), Some(&knots[i]), "recording {i} replays to the live stroke");
        assert!(again.strokes[0].body.is_some());
    }
}
