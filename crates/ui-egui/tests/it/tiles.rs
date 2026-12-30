//! The canvas's tiles off the frame (#328 PR 2, plan §2.4): the tile lane builds the lists and
//! draws the tiles, the frame only uploads them, a few parts a frame (the rest carried to the next
//! frames); a tile drawn at a generation a change has left behind is dropped, never uploaded; the
//! tiles a change touches are swapped in one frame; and the canvas says exactly when it is drawn
//! (#531).

use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::{TILE_BYTES, UPLOAD_PARTS, frame_work};

use crate::{DRAWN_WITHIN, Machine, fill_triangle_by_clicks, gpu, new_world, paint_land, until_committed, until_drawn, until_settled, wave, wheel};

/// How long a test waits for the tile lane at most.
const WITHIN: Duration = Duration::from_secs(120);

/// A change that redraws every tile: the paper shown or hidden.
fn toggle_paper(h: &mut Harness<'_, Editor>, on: bool) {
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": on }));
    until_committed(h);
}

/// Steps frames until the tile lane holds a drawing ([`Editor::hold_canvas_tiles`]); whether it
/// does within [`WITHIN`].
fn until_held(h: &mut Harness<'_, Editor>) -> bool {
    let clock = fantasymapcraft_platform::SystemClock::new();
    while fantasymapcraft_base::Clock::now(&clock) < WITHIN {
        h.step();
        if h.state().wait_until_canvas_tile_held(Duration::from_millis(1)) {
            return true;
        }
    }
    false
}

/// A World map with land, drawn.
fn drawn_world(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    h
}

/// The frame builds no display list and renders no tile: a map opened, a zoom (a new grid), an
/// undo (a new view) and the navigator are all drawn by the tile lane (counted on the frame's
/// thread, which runs the editor's frames).
#[test]
fn the_frame_renders_no_tile_and_builds_no_list() {
    let before = frame_work();
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let centre = h.state().canvas_rect().center();
    wheel(&mut h, centre, 2.0);
    until_drawn(&mut h);
    h.state_mut().undo();
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles() > 0 && h.state().canvas_builds() > 0, "the canvas drew its tiles");
    let after = frame_work();
    let (lists, tiles) = (after.0 - before.0, after.1 - before.1);
    assert_eq!((lists, tiles), (0, 0), "the frame built {lists} lists and rendered {tiles} tiles");
}

/// #328 PR 3a: the scheduler's jobs run on the engine's lanes, never on the frame's thread: the
/// open land stroke's tail while the pen is down (the tail lane), its stored result and the looks
/// after it, and an undo's (the bulk lane). Counted on the frame's thread, which runs the
/// editor's frames.
#[test]
fn the_frame_runs_no_engine_job() {
    let before = fantasymapcraft_engine::jobs_run_here();
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let inline = h.state().session().work_trace().inline;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        for _ in 0..8 {
            h.step();
            assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN));
        }
    });
    until_committed(&mut h);
    until_drawn(&mut h);
    h.state_mut().undo();
    until_committed(&mut h);
    until_drawn(&mut h);
    let taken = h.state().session().lane_counts().taken;
    assert!(taken.iter().all(|&n| n > 0), "the engine's lanes ran: {taken:?}");
    let ran = fantasymapcraft_engine::jobs_run_here() - before;
    assert_eq!(ran, 0, "the frame ran {ran} engine jobs");
    // Nor computed inline what a lane had out (fix round 1, Codex 1): no commit evaluated a
    // stored result itself.
    assert_eq!(h.state().session().work_trace().inline, inline, "a commit computed a stored result inline");
}

/// Fix round 1 (Codex 3, Ember 4): an engine lane's thread that dies again and again (a test hook
/// ends it as a panic does) is not started for ever: after a few losses in a row the work is given
/// up, the editor says so once, the stroke does not stay pending, and the lanes go on with the
/// next stroke.
#[test]
fn engine_work_lost_again_and_again_is_given_up_said_and_the_editor_goes_on() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let panics = h.state().engine_lane_panics();
    panics.store(u32::MAX, std::sync::atomic::Ordering::SeqCst);
    let mut said_given_up = 0;
    let mut was_said = None;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        for _ in 0..8 {
            h.step();
            h.state_mut().wait_for_engine(DRAWN_WITHIN);
        }
    });
    for _ in 0..200 {
        h.step();
        h.state_mut().wait_for_engine(DRAWN_WITHIN);
        let said = h.state().said().map(str::to_owned);
        if said != was_said && said.as_deref().is_some_and(|s| s.contains("given up")) {
            said_given_up += 1;
        }
        was_said = said;
        if h.state().pending().is_empty() && h.state().session().pending().next().is_none() && !h.state().engine_busy() {
            break;
        }
    }
    let counts = h.state().engine_lane_counts();
    assert!(counts.given_up > 0, "the work lost again and again was not given up: {counts:?}");
    assert!(h.state().pending().is_empty(), "the stroke whose work was given up is still pending");
    assert!(said_given_up > 0, "the editor did not say the work was given up");
    let lost = counts.abandoned;
    let bound = u64::from(fantasymapcraft_engine::LOST_LIMIT) * (counts.given_up + 2);
    assert!(lost <= bound, "the lost work was taken again and again: {lost} lost, {} given up", counts.given_up);
    // The threads well again: the next stroke commits through the lanes.
    panics.store(0, std::sync::atomic::Ordering::SeqCst);
    let lands = crate::land_objects(h.state());
    paint_land(&mut h, &wave([200.0, 250.0], [420.0, 300.0], 12, 20.0), |_| {});
    until_committed(&mut h);
    assert!(crate::land_objects(h.state()) >= lands, "{:?}", h.state().said());
    assert_eq!(h.state().engine_lane_counts().given_up, counts.given_up, "the next stroke's work was given up too");
}

/// Fix round 2 (Codex 1, Sonnet P2-A): a lane's thread that cannot be started runs nothing, so
/// nothing is lost: more failed starts in a row than work lost is given up after leave the stroke
/// pending, said once, and it commits once threads start again.
#[test]
fn engine_threads_that_cannot_start_lose_nothing_and_the_stroke_commits_once_they_do() {
    threads_that_never_run_lose_nothing(Editor::engine_lane_spawn_fails);
}

/// Fix round 3 (Ember 6): a lane's thread that ends before it receives its batch (the send to it
/// fails) hands the batch back unstarted, as a thread that cannot be started does: nothing lost,
/// nothing given up.
#[test]
fn engine_threads_that_end_before_their_batch_lose_nothing() {
    threads_that_never_run_lose_nothing(Editor::engine_lane_ends_early);
}

fn threads_that_never_run_lose_nothing(hook: fn(&Editor) -> std::sync::Arc<std::sync::atomic::AtomicU32>) {
    use std::sync::atomic::Ordering;
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let before = h.state().session().map().unwrap().semantic_hash();
    let fails = hook(h.state());
    let failing = 2 * fantasymapcraft_engine::LOST_LIMIT + 2;
    fails.store(failing, Ordering::SeqCst);
    let mut said_failed = 0;
    let mut was_said = None;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |_| {});
    for _ in 0..2000 {
        h.step();
        h.state_mut().wait_for_engine(DRAWN_WITHIN);
        let said = h.state().said().map(str::to_owned);
        if said != was_said && said.as_deref().is_some_and(|s| s.contains("could not be started")) {
            said_failed += 1;
        }
        was_said = said;
        if h.state().pending().is_empty() && h.state().session().pending().next().is_none() {
            break;
        }
    }
    let counts = h.state().engine_lane_counts();
    assert_eq!(fails.load(Ordering::SeqCst), 0, "the starts asked to fail did not all fail: {counts:?}");
    assert!(counts.unstarted >= u64::from(failing), "{counts:?}");
    assert_eq!((counts.given_up, counts.abandoned), (0, 0), "a thread that never started lost work: {counts:?}");
    assert_eq!(said_failed, 1, "the failed starts were not said once");
    assert!(h.state().pending().is_empty(), "the stroke did not commit: {:?}", h.state().said());
    assert_ne!(h.state().session().map().unwrap().semantic_hash(), before, "the stroke changed nothing");
}

/// Fix round 2 (Codex 4, Sonnet P2-B): Save in the close prompt with an edit waiting for engine
/// batches out says so first, on a frame of its own, then waits for all of them within one
/// deadline, not one a batch: with two batches held past it (a stored result on the bulk lane, a
/// tail on the tail lane), the wait takes no more of its slices than one deadline holds, both are
/// still out after it, and the close is refused, the edits kept. Counted in slices, not timed
/// (fix round 3, rule 28).
#[test]
fn a_save_at_close_waits_for_every_batch_within_one_deadline() {
    use std::sync::atomic::Ordering;
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let slice = h.state().engine_wait_slice();
    let within = 20 * slice;
    h.state_mut().set_engine_wait(within);
    let hold = h.state().engine_lane_hold();
    let waited = h.state().engine_waited();
    let taken = h.state().engine_lane_counts().taken;
    // A stroke whose stored result is taken and held on the bulk lane.
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        for _ in 0..8 {
            h.step();
            assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN));
        }
        hold.store(true, Ordering::SeqCst);
    });
    for _ in 0..50 {
        if h.state().engine_lane_counts().taken[1] > taken[1] {
            break;
        }
        h.step();
    }
    let mut slices = None;
    // A second stroke whose tail is taken and held on the tail lane; Save while the pen is down.
    paint_land(&mut h, &wave([200.0, 250.0], [420.0, 300.0], 12, 20.0), |h| {
        assert_eq!(h.state().engine_batches_out(), 2, "two batches are not out: {:?}", h.state().engine_lane_counts());
        assert!(!h.state_mut().request_quit(), "asks Save / Don't save / Cancel");
        h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
        assert!(h.state().said().is_some_and(|s| s.contains("Finishing the map's work")), "the wait was not said first: {:?}", h.state().said());
        assert!(!h.state().is_closed());
        let before = waited.load(Ordering::SeqCst);
        for _ in 0..10 {
            h.step();
            if h.state().said().is_some_and(|s| s.contains("was not closed")) {
                break;
            }
        }
        slices = Some(waited.load(Ordering::SeqCst) - before);
        assert_eq!(h.state().engine_batches_out(), 2, "a held batch came back");
    });
    hold.store(false, Ordering::SeqCst);
    let (slices, deadline) = (slices.unwrap(), (within.as_nanos() / slice.as_nanos()) as u64);
    assert!(!h.state().is_closed(), "the map closed with its edits' batches out");
    assert!(h.state().said().is_some_and(|s| s.contains("was not closed")), "{:?}", h.state().said());
    assert!(slices > 0, "it did not wait for the batches");
    assert!(slices <= deadline, "each batch was waited for in turn: {slices} slices for two batches, one deadline is {deadline}");
}

/// Fix round 1 (Ember 5): a batch out reserves room the canvas's tiles leave to it, at once, with
/// no new view to measure the allowance on, and gives it back when it returns. Under a tight
/// budget: the tail's batch while the pen is down, and the stored result's after it is lifted,
/// each held on its thread.
#[test]
fn the_canvas_allowance_follows_the_engines_reservations_both_ways() {
    use std::sync::atomic::Ordering;
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(64 << 20), history_cap: 8 << 20, ..Default::default() };
    let mut h = drawn_world(&m);
    h.run_steps(2);
    let rest = h.state().canvas_allowance();
    let hold = h.state().engine_lane_hold();
    // Each frame while a batch is held: the room it reserves is left out of the allowance.
    let out = |h: &mut Harness<'_, Editor>, lane: usize, before: u64| {
        let mut seen = false;
        for _ in 0..6 {
            h.step();
            let reserved = h.state().session().work_reserved();
            let allowance = h.state().canvas_allowance();
            // What the measurement left less what the batches out reserve now (fix round 3).
            let base = h.state().canvas_allowance_base();
            assert_eq!(allowance, base.saturating_sub(reserved), "the allowance kept the room the batch out reserved ({reserved} reserved)");
            seen |= reserved > 0 && h.state().engine_lane_counts().taken[lane] > before;
        }
        assert!(seen, "no batch was out on lane {lane}");
    };
    hold.store(true, Ordering::SeqCst);
    let taken = h.state().engine_lane_counts().taken;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        out(h, 0, taken[0]);
        hold.store(false, Ordering::SeqCst);
        // The tail's revisions computed and finished, then the threads held again before the
        // pen is lifted: the stored result is taken after it, and held on its thread.
        for _ in 0..8 {
            h.step();
            assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN));
        }
        hold.store(true, Ordering::SeqCst);
    });
    out(&mut h, 1, taken[1]);
    hold.store(false, Ordering::SeqCst);
    until_committed(&mut h);
    until_drawn(&mut h);
    h.run_steps(2);
    assert_eq!(h.state().session().work_reserved(), 0);
    assert!(
        h.state().canvas_allowance().saturating_add(1 << 20) >= rest,
        "the room given back did not come back to the canvas: {} against {rest}",
        h.state().canvas_allowance()
    );
}

/// The same with a GPU and a wet stroke: the tiles it crosses are drawn split at the land layer,
/// on the lane too.
#[test]
fn gpu_the_frame_renders_no_tile_under_a_wet_stroke() {
    let Some(device) = gpu("gpu_the_frame_renders_no_tile_under_a_wet_stroke") else { return };
    let before = frame_work();
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut h = drawn_world(&m);
    let mut split = 0;
    paint_land(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        // The tiles the stroke crosses, split while it is wet.
        for _ in 0..200 {
            if h.state().canvas_split_tiles() > 0 {
                break;
            }
            h.step();
            std::thread::sleep(Duration::from_millis(1));
        }
        split = h.state().canvas_split_tiles();
    });
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(split > 0, "the tiles under the wet stroke were drawn split");
    let after = frame_work();
    let (lists, tiles) = (after.0 - before.0, after.1 - before.1);
    assert_eq!((lists, tiles), (0, 0), "the frame built {lists} lists and rendered {tiles} tiles");
}

/// A tile the lane drew at a generation a later change has left behind is dropped before upload
/// and drawn again: with the lane holding its first drawing, the paper is hidden and shown again,
/// and once let go that drawing comes back stale.
#[test]
fn a_tile_of_a_stale_generation_is_never_uploaded() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    h.state_mut().hold_canvas_tiles(true);
    toggle_paper(&mut h, false);
    assert!(until_held(&mut h), "the lane drew a tile of the change and holds it");
    let (_, held) = h.state().canvas_generations();
    toggle_paper(&mut h, true);
    h.run_steps(2);
    let (_, now) = h.state().canvas_generations();
    assert!(now > held, "the second change moved the generation on ({held} to {now})");
    let before = h.state().canvas_uploads();
    h.state_mut().hold_canvas_tiles(false);
    until_drawn(&mut h);
    let after = h.state().canvas_uploads();
    assert!(after.dropped > before.dropped, "the tile drawn at the older generation came back and was dropped");
    let (shown, now) = h.state().canvas_generations();
    assert_eq!(shown, vec![now], "every tile on screen is of the current generation");
}

/// Every frame shows the tiles on screen of one generation: a change that touches every tile (the
/// paper hidden) shows none of its tiles until all of them are ready, then all at once, though a
/// frame uploads at most [`UPLOAD_PARTS`] parts.
#[test]
fn the_tiles_a_change_touches_swap_in_one_frame() {
    let m = Machine::higher();
    let mut h = drawn_world(&m);
    let (shown, old) = h.state().canvas_generations();
    assert_eq!(shown, vec![old]);
    assert!(h.state().canvas_tiles() > UPLOAD_PARTS, "more tiles on screen ({}) than a frame uploads", h.state().canvas_tiles());
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
    let clock = fantasymapcraft_platform::SystemClock::new();
    loop {
        h.step();
        let (shown, now) = h.state().canvas_generations();
        assert!(shown.len() <= 1, "a frame showed tiles of generations {shown:?}");
        if now > old && shown == vec![now] && h.state().canvas_drawn().is_ok() {
            break;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock) < WITHIN, "the change was not drawn: {:?}", h.state().canvas_drawn());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A frame uploads at most [`UPLOAD_PARTS`] tile parts; what the lane drew beyond them waits for
/// the next frames.
#[test]
fn uploads_per_frame_stay_within_the_caps_and_the_rest_is_carried() {
    let m = Machine::higher();
    let mut h = drawn_world(&m);
    assert!(h.state().canvas_tiles() > UPLOAD_PARTS, "more tiles on screen ({}) than a frame uploads", h.state().canvas_tiles());
    h.state_mut().hold_canvas_tiles(true);
    toggle_paper(&mut h, false);
    assert!(until_held(&mut h), "the lane drew a tile of the change");
    h.state_mut().hold_canvas_tiles(false);
    assert!(h.state_mut().wait_for_canvas_tiles(WITHIN), "the lane drew every tile of the change");
    let carried = h.state().canvas_uploads().carried;
    let clock = fantasymapcraft_platform::SystemClock::new();
    loop {
        h.step();
        let u = h.state().canvas_uploads();
        assert!(u.last <= UPLOAD_PARTS, "a frame uploaded {} tile parts", u.last);
        if h.state().canvas_drawn().is_ok() {
            break;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock) < WITHIN, "the change was not drawn: {:?}", h.state().canvas_drawn());
    }
    let u = h.state().canvas_uploads();
    assert!(u.most <= UPLOAD_PARTS, "at most {UPLOAD_PARTS} parts a frame, {} once", u.most);
    assert!(u.carried > carried, "a frame left drawn tiles for the next");
}

/// #531: the canvas is not drawn while a tile on screen is missing. With the tile lane held, a new
/// map's tiles cannot come; `canvas_drawn` says what is outstanding until they do.
#[test]
fn the_canvas_is_not_drawn_while_a_tile_on_screen_is_missing() {
    let m = Machine::new();
    let mut h = m.editor();
    h.state_mut().hold_canvas_tiles(true);
    new_world(&mut h);
    assert!(until_held(&mut h), "the lane drew a tile and holds it");
    h.run_steps(8);
    let outstanding = h.state().canvas_drawn().expect_err("tiles on screen are missing");
    assert!(outstanding.contains("tile"), "it says the tiles are outstanding: {outstanding}");
    h.state_mut().hold_canvas_tiles(false);
    until_drawn(&mut h);
    assert!(h.state().canvas_drawn().is_ok());
}

/// The navigator's picture, the whole map drawn at once, comes after the tiles on screen: while more of them are to be
/// drawn than the lane takes at a time, it is not asked for, and so holds none of them back.
#[test]
fn the_navigator_waits_for_every_tile_on_screen() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    // Close enough for the map to fill the canvas with tiles near their own size.
    h.state_mut().canvas_look_at(Some(([0.0, 0.0], 1.01)));
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles_on_screen() > 16, "{} tiles on screen, more than a batch", h.state().canvas_tiles_on_screen());
    h.state_mut().hold_canvas_tiles(true);
    toggle_paper(&mut h, false);
    assert!(until_held(&mut h), "the lane drew a tile of the change and holds it");
    let outstanding = h.state().canvas_drawn().expect_err("tiles are to be drawn");
    assert!(outstanding.contains("the tile lane is drawing") && !outstanding.contains("and the navigator"), "{outstanding}");
    assert!(!h.state().canvas_view_current());
    h.state_mut().hold_canvas_tiles(false);
    until_drawn(&mut h);
    assert!(h.state().canvas_view_current());
}

/// Review of #328 PR 2 (Codex 2): where the memory cannot hold both the old tiles of a change and
/// the new, no frame mixes them: the change is drawn without the old picture, which the canvas
/// says as its memory limit until every tile on screen is of the new generation.
#[test]
fn short_of_memory_a_change_never_shows_two_generations_and_says_so() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1200.0, 900.0);
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(7 << 20), history_cap: 64 << 10, ..Default::default() };
    let mut h = drawn_world(&m);
    let tiles = h.state().canvas_tiles() as u64;
    let room = h.state().canvas_allowance() / TILE_BYTES;
    assert!(tiles <= room && room < 2 * tiles, "the allowance holds the tiles on screen ({tiles}) but not twice ({room})");
    let (_, old) = h.state().canvas_generations();
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
    let limit = "Part of the map is not drawn";
    let mut said = false;
    let clock = fantasymapcraft_platform::SystemClock::new();
    loop {
        h.step();
        let (shown, now) = h.state().canvas_generations();
        assert!(shown.len() <= 1, "a frame showed tiles of generations {shown:?}");
        said |= h.query_by_label_contains(limit).is_some();
        if now > old && shown == vec![now] && h.state().canvas_drawn().is_ok() {
            break;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock) < WITHIN, "the change was not drawn: {:?}", h.state().canvas_drawn());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(said, "the change drawn without the old picture was said");
    h.step();
    assert!(h.query_by_label_contains(limit).is_none(), "and no longer once it is drawn");
}

/// Review of #328 PR 2 (Sonnet F1, Codex 1): a batch whose thread stops (a panic in a drawing)
/// hands back each tile it had not drawn as failed: said, not asked again frame after frame, and
/// never counted as drawn; drawn again once something changes and the lane works.
#[test]
fn tiles_the_lane_stopped_on_are_said_never_drawn_and_not_asked_again() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    h.state_mut().break_canvas_tile_lane(true);
    toggle_paper(&mut h, false);
    let left = until_settled(&mut h);
    assert!(left.as_deref().is_some_and(|l| l.contains("could not be drawn")), "the tiles left are said: {left:?}");
    assert!(!h.state().canvas_view_current(), "a tile that failed is not the newest view");
    assert!(h.state().canvas_drawn().is_err(), "tiles that failed are not drawn");
    let notices = h.state().canvas_notices();
    assert!(notices.iter().any(|n| n.contains("The tile lane stopped.")), "the canvas says why: {notices:?}");
    let batches = h.state().canvas_uploads().batches;
    h.run_steps(30);
    assert_eq!(h.state().canvas_uploads().batches, batches, "the tiles that failed are not asked again each frame");
    h.state_mut().break_canvas_tile_lane(false);
    toggle_paper(&mut h, true);
    until_drawn(&mut h);
}

/// Review of #328 PR 2 (Codex 4): with the map entirely off screen, a change is still drawn: the
/// navigator's picture is asked and the canvas reaches drawn.
#[test]
fn with_the_map_off_screen_a_change_is_drawn() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let extent = h.state().session().map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (extent.min().to_mu(), extent.max().to_mu());
    let (x0, y0, x1, y1) = (x0.0, y0.0, x1.0, y1.0);
    h.state_mut().canvas_look_at(Some(([x1 + 20.0 * (x1 - x0), y1 + 20.0 * (y1 - y0)], 1.0)));
    h.run_steps(4);
    assert_eq!(h.state().canvas_tiles_on_screen(), 0, "no tile of the map is on screen");
    toggle_paper(&mut h, false);
    until_drawn(&mut h);
}

/// Review of #328 PR 2 (Codex verification 2): with the map off screen, a navigator's picture
/// the lane could not draw is said, final, and never counted as drawn.
#[test]
fn with_the_map_off_screen_a_navigator_picture_the_lane_stopped_on_is_said_and_not_drawn() {
    let m = Machine::new();
    let mut h = drawn_world(&m);
    let extent = h.state().session().map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (extent.min().to_mu(), extent.max().to_mu());
    let (x0, y0, x1, y1) = (x0.0, y0.0, x1.0, y1.0);
    h.state_mut().canvas_look_at(Some(([x1 + 20.0 * (x1 - x0), y1 + 20.0 * (y1 - y0)], 1.0)));
    h.run_steps(4);
    assert_eq!(h.state().canvas_tiles_on_screen(), 0, "no tile of the map is on screen");
    h.state_mut().break_canvas_tile_lane(true);
    toggle_paper(&mut h, false);
    let left = until_settled(&mut h);
    assert!(left.as_deref().is_some_and(|l| l.contains("navigator")), "the picture left out is said: {left:?}");
    assert!(h.state().canvas_drawn().is_err(), "a navigator picture that failed is not drawn");
    let notices = h.state().canvas_notices();
    assert!(notices.iter().any(|n| n.contains("The navigator's picture could not be drawn:") && n.contains("The tile lane stopped.")), "said: {notices:?}");
    h.state_mut().break_canvas_tile_lane(false);
    toggle_paper(&mut h, true);
    until_drawn(&mut h);
}

/// The Windows box (#328 PR 2): a GPU picture is marked complete only when every tile on screen is
/// there or cannot be (no room, said). With the atlas half the tiles short and the lane slow, a
/// tile without room while others are still being drawn no longer marks a picture with holes complete
/// (a complete picture is the one held and shown while a later change is drawn: "never blank").
#[test]
fn gpu_a_picture_with_tiles_still_to_draw_is_never_complete() {
    let Some(device) = gpu("gpu_a_picture_with_tiles_still_to_draw_is_never_complete") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut h = drawn_world(&m);
    let tiles = h.state().canvas_tiles();
    assert!(tiles > 3, "tiles on screen: {tiles}");
    h.state_mut().slow_canvas_tile_lane(20);
    h.state_mut().cap_canvas_atlas_slots(Some(u32::try_from(tiles / 2).unwrap()));
    let clock = fantasymapcraft_platform::SystemClock::new();
    loop {
        h.step();
        let settled = h.state().canvas_tiles_settled();
        let missing = settled.as_ref().err().is_some_and(|o| o.contains("missing"));
        let complete = h.state().canvas_picture_complete() == Some(true);
        assert!(!(complete && missing), "a picture was marked complete with tiles still to draw: {settled:?}");
        if settled.is_ok() {
            break;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock) < WITHIN, "the tiles did not settle: {settled:?}");
    }
    let left = h.state().canvas_settled();
    assert!(left.as_ref().is_ok_and(|l| l.as_deref().is_some_and(|l| l.contains("no room"))), "the tiles past the atlas had no room, said: {left:?}");
    h.step();
    assert_eq!(h.state().canvas_picture_complete(), Some(true), "once the rest are there, the picture is complete");
}

/// The map `steps` make on a map of `kind`, of the packs and look a program here has.
fn made_by(kind: fantasymapcraft_doc::MapKind, steps: &[serde_json::Value]) -> fantasymapcraft_doc::Map {
    use fantasymapcraft_engine::{Authority, Caller, Effects, Session};
    let registry = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new()
        .with_look(fantasymapcraft_tools::packs::host_look(kind).unwrap())
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
        .with_fonts(fantasymapcraft_tools::host_fonts());
    let authority = Authority::with_files(Caller::Mcp, std::sync::Arc::new(fantasymapcraft_testkit::reference::Draft::new().unwrap()));
    let mut results = std::collections::BTreeMap::new();
    for step in steps {
        let tool = step["tool"].as_str().unwrap();
        if registry.get(tool).unwrap().effects.contains(Effects::WRITES_FILES) {
            continue;
        }
        let args = fantasymapcraft_testkit::reference::filled(&step["args"], &results).unwrap();
        let out = registry.invoke(&mut s, tool, args, &authority, &fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress);
        let out = out.unwrap_or_else(|e| panic!("{tool}: {e:?}"));
        if let Some(name) = step["as"].as_str() {
            results.insert(name.to_owned(), out.value);
        }
    }
    s.map().unwrap().clone()
}

/// A town and a dungeon are on the canvas what one drawing of the whole map is, byte for byte: each tile makes a list of its own
/// of what may reach into it, and a house, a wall, a door or a name that such a list leaves out would be cut at the tile's edge.
/// Fitted, nearer, moved aside, after an edit and after its undo.
#[test]
fn gpu_a_town_and_a_dungeon_are_on_the_canvas_what_the_whole_map_is() {
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_testkit::reference::{dungeon_steps, town_steps};
    let Some(device) = gpu("gpu_a_town_and_a_dungeon_are_on_the_canvas_what_the_whole_map_is") else { return };
    for (kind, steps) in [(MapKind::City, town_steps().unwrap()), (MapKind::Battle, dungeon_steps().unwrap())] {
        let map = made_by(kind, &steps);
        let mut m = Machine::new();
        m.gpu = Some(device.clone());
        m.size = egui::Vec2::new(900.0, 900.0);
        let mut h = m.editor();
        crate::open_map(&m, &mut h, map, "made.fmap");
        let check = |h: &mut Harness<'_, Editor>, when: &str| {
            until_drawn(h);
            let p = h.state().canvas_picture().expect("the GPU canvas shows a picture").unwrap();
            assert!(p.warp.is_none() && p.complete, "{kind:?}, {when}: shown texel for texel, whole");
            let whole = crate::tiled_drawing(h, &p, |scene, part| {
                let side = fantasymapcraft_ui_egui::canvas::TILE;
                fantasymapcraft_ui_egui::canvas::draw_part(scene, h.state().rough_canvas(), p.area, part, side, side).unwrap()
            });
            let wrong = crate::unlike(&p, &whole, |_| true);
            assert!(wrong.is_empty(), "{kind:?}, {when}: {} pixels, first {:?}", wrong.len(), &wrong[..wrong.len().min(3)]);
            (p.pixels.rgba().to_vec(), p.area)
        };
        check(&mut h, "fitted");
        for _ in 0..2 {
            crate::press(&mut h, crate::CMD, egui::Key::Equals);
        }
        check(&mut h, "nearer");
        // Two tiles to the side and back by one: only those that come in are listed.
        for (when, by) in [("moved aside", -512.0), ("and back", 256.0)] {
            let from = h.state().screen_of([0.0, 0.0]);
            crate::drag_with(&mut h, egui::PointerButton::Middle, from, egui::Vec2::new(by, by / 2.0));
            check(&mut h, when);
        }
        let (near, area) = check(&mut h, "at rest");
        let middle = [(area.min().x + area.max().x) / 2, (area.min().y + area.max().y) / 2];
        // The house, or the prop that stands by itself, nearest the middle of the screen. Only the tiles it leaves and comes to are
        // listed anew, and what stands beside them reaches in.
        let map = h.state().session().map().unwrap();
        let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
            fantasymapcraft_doc::Payload::Instance { xform, area, placement, .. } if !placement.tombstone && (kind == MapKind::City || area.is_none()) => {
                Some(((xform.x - middle[0]).abs() + (xform.y - middle[1]).abs(), o.id().raw()))
            }
            _ => None,
        };
        let (_, id) = map.objects().iter().filter_map(|o| of(o)).min().expect("a symbol");
        h.state_mut().run("object.move", serde_json::json!({ "ids": [id], "offset": [30.0, 20.0] }));
        until_committed(&mut h);
        assert!(check(&mut h, "moved").0 != near, "{kind:?}: the edit is not on screen: {:?}", h.state().said());
        h.state_mut().undo();
        until_committed(&mut h);
        assert!(check(&mut h, "undone").0 == near, "{kind:?}: the undo is not on screen");
    }
}

/// #1013: what an object takes while the tiles' list is made is counted. A biome whose rough edge does not fit what the budget
/// leaves is left out, said, and the river beside it is drawn; what the session counts stays within its budget in every frame, and
/// a budget that has the room draws both.
#[test]
fn an_object_too_large_to_make_in_the_budget_is_left_out_and_said() {
    let drawn = |budget: u64| {
        let mut m = Machine::new();
        m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 64 << 10, ..Default::default() };
        let mut h = m.editor();
        new_world(&mut h);
        // Selecting's own index would take what there is first.
        h.state_mut().hold_index_builds(true);
        let to_and_fro = |i: i32| serde_json::json!({"x": -900 + i * 9 / 2, "y": if i % 20 < 10 { -700 } else { 700 }, "t_ms": i * 10});
        let samples: Vec<_> = (0..400).map(to_and_fro).collect();
        for (tool, params) in [
            ("land.fill_polygon", serde_json::json!({"rings":[[[-1000,-1000],[1000,-1000],[1000,1000],[-1000,1000]]]})),
            ("river.draw", serde_json::json!({"steps":[[-100,-100],[0,50],[100,-50]]})),
            ("biome.paint", serde_json::json!({"device":"mouse","radius":30,"samples":samples,"colour":"biome_grass","softness":20,"roughness":1})),
        ] {
            h.state_mut().run(tool, params);
            until_committed(&mut h);
        }
        let clock = fantasymapcraft_platform::SystemClock::new();
        while h.state().canvas_drawn().is_err() {
            assert!(h.state_mut().wait_for_coasts(crate::DRAWN_WITHIN));
            h.step();
            let counted = h.state().session().memory();
            assert!(counted.total() <= budget, "{counted:?} of {budget}");
            assert!(fantasymapcraft_base::Clock::now(&clock) < WITHIN, "{:?}", h.state().canvas_drawn());
        }
        let left_out = h.state().canvas_notices().iter().filter(|n| n.contains("too little memory is left to draw")).cloned().collect::<Vec<_>>();
        h.state_mut().hold_index_builds(false);
        left_out
    };
    let left_out = drawn(crate::beside_packs(48 << 20));
    assert!(matches!(&left_out[..], [one] if one.contains("biome")), "{left_out:?}");
    assert!(drawn(fantasymapcraft_engine::MemoryLimits::default().budget).is_empty());
}

/// The open map is drawn again with the packs it is given (D328): without the pack of its symbol the canvas says that a box stands for
/// it, though the edit before drew it, and with it the canvas is as it was; what can be clicked follows.
#[test]
fn the_canvas_follows_the_packs() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"item":"close-town.1","pack":"world-parchment","x":0,"y":0}));
    until_committed(&mut h);
    until_drawn(&mut h);
    let boxes = |h: &Harness<'_, Editor>| h.state().canvas_notices().iter().any(|n| n.contains("town") && n.contains("placeholder"));
    assert!(!boxes(&h));
    let all = h.state().session().packs().to_vec();
    let less: Vec<_> = all.iter().filter(|p| p.manifest().id.as_str() != "world-parchment").cloned().collect();
    let builds = h.state().canvas_builds();
    h.state_mut().set_packs(less).unwrap();
    until_drawn(&mut h);
    assert!(boxes(&h) && h.state().canvas_builds() > builds, "{:?}", h.state().canvas_notices());
    h.state_mut().set_packs(all).unwrap();
    until_drawn(&mut h);
    assert!(!boxes(&h), "{:?}", h.state().canvas_notices());
}
