//! The frame's record (#328 3c-1): what each part of a frame took, for the canvas budgets program.

use fantasymapcraft_base::io::{DirCap, Name};
use fantasymapcraft_engine::Phase;
use fantasymapcraft_testkit::memfs::Fault;
use fantasymapcraft_ui_egui::FramePart;

use crate::{Machine, new_world, paint_land, tab, until_committed, wave};

/// Two land strokes' frames name each part they went through, and nothing is recorded before it is
/// asked for or after it is stopped.
#[test]
fn a_frames_parts_are_recorded_only_while_asked_for() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Land");
    assert!(h.state_mut().take_frame_parts().is_empty(), "recorded while off");
    h.state_mut().record_frame_parts(true);
    // The first stroke makes the land, the second changes it.
    for x in [-300.0, -200.0] {
        paint_land(&mut h, &wave([x, 0.0], [x + 600.0, 60.0], 12, 20.0), |_| {});
        until_committed(&mut h);
    }
    let frames = h.state_mut().take_frame_parts();
    let take = [Phase::Take, Phase::TakeRoom, Phase::TakeEstimate, Phase::TakeEvict];
    let edit = [Phase::Finish, Phase::Publish, Phase::Object, Phase::Rebase, Phase::Commit, Phase::CommitMemory, Phase::Seal];
    let canvas = [FramePart::Canvas, FramePart::Coasts, FramePart::Selection, FramePart::Tiles, FramePart::Picture];
    for part in take.into_iter().chain(edit).map(FramePart::Engine).chain(canvas) {
        assert!(frames.iter().any(|f| !f.time(part).is_zero()), "two land strokes painted and committed show no {part:?}");
    }
    // The disk's part of a commit is no frame's (#328).
    assert!(frames.iter().all(|f| f.entered(FramePart::Engine(Phase::Append)) == 0), "a frame waited for the disk");
    h.state_mut().record_frame_parts(false);
    paint_land(&mut h, &wave([-300.0, 100.0], [300.0, 160.0], 12, 20.0), |_| {});
    until_committed(&mut h);
    assert!(h.state_mut().take_frame_parts().is_empty(), "recorded after it was stopped");
}

/// A frame is marked as a rotation's exactly when the journal's `HEAD` moved in it.
#[test]
fn a_frame_a_rotation_fell_in_is_marked() {
    let m = Machine::new();
    let mut h = m.editor_then(true, |e| e.set_rotate_records(Some(6)));
    new_world(&mut h);
    let id = h.state().session().map().unwrap().meta().id.to_string();
    let head = || {
        let mut bytes = Vec::new();
        m.fs.dir(&format!("recovery-{id}")).open_read(&Name::new("HEAD").unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    h.state_mut().record_frame_parts(true);
    let (mut rotated, mut others) = (0, 0);
    let mut before = head();
    for i in 0..8 {
        h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": i % 2 == 1 }));
        for _ in 0..4 {
            h.step();
            let frames = h.state_mut().take_frame_parts();
            let now = head();
            assert_eq!(frames.iter().any(|f| f.rotated()), now != before, "edit {i}: {frames:?}");
            rotated += usize::from(now != before);
            others += usize::from(now == before && frames.iter().any(|f| f.entered(FramePart::Engine(Phase::CommitMemory)) > 0));
            before = now;
        }
    }
    assert!(rotated > 0 && others > 0, "{rotated} commits rotated, {others} did not");
}

/// A refused rotation is told as refused each time, though it is announced once; the one that then
/// works is not.
#[test]
fn rotations_refused_in_a_row_are_each_told_and_the_one_that_works_is_not() {
    let m = Machine::new();
    let mut h = m.editor_then(true, |e| e.set_rotate_records(Some(1)));
    new_world(&mut h);
    h.state_mut().record_frame_parts(true);
    let mut on = false;
    // An edit's rotations, and those refused.
    let mut edit = || {
        h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": on }));
        on = !on;
        until_committed(&mut h);
        let frames = h.state_mut().take_frame_parts();
        let rotations: u32 = frames.iter().map(|f| f.entered(FramePart::Engine(Phase::Rotate))).sum();
        (rotations, frames.iter().map(|f| f.rotations_refused).sum::<u32>())
    };
    edit();
    for i in 0..3 {
        m.fs.inject(m.fs.ops(), Fault::RenameFails);
        assert_eq!(edit(), (1, 1), "refused, time {i}");
    }
    assert_eq!(edit(), (1, 0), "the one that works");
}
