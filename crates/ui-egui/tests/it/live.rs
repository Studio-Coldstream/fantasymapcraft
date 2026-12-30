//! The live coast under a wet land stroke (R5 CO1b B2 step 5b): the coast's ripples and shallows
//! move with a wet Land or Sea stroke before the pen lifts, worked out on a worker the frame never
//! waits for, and hand off to the dry tiles at pen-up without a jump; past the guard, or past the
//! atlas, the canvas says so (rule 15).

use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_engine::{LookState, TxState};
use fantasymapcraft_testkit::conformance::consequence::FINAL_TOLERANCE;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::gpu::FrameCheck;
use fantasymapcraft_ui_egui::canvas::{Shown, TILE};

use crate::{DRAWN_WITHIN, Machine, fill_triangle_by_clicks, gpu, new_world, press, scene_of, until_committed, until_drawn, until_tiles_settled, wave};

/// What the canvas says of a coast past the guard while a Land or Sea brush is in hand.
const LARGE: &str = "Coast ripples follow when the pen lifts on a coast this large";
/// What it says (5a-ii) where the ripples are redrawn only at pen-up.
const AT_PEN_UP: &str = "ripples and shallows are redrawn when the pen lifts";

/// The labels holding `text` but the live region's, and whether one is the canvas's name.
fn saying(h: &Harness<'_, Editor>, text: &str) -> (usize, bool) {
    let labels: Vec<String> = h
        .query_all_by_label_contains(text)
        .filter(|n| n.accesskit_node().live() != egui::accesskit::Live::Polite)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    (labels.len(), labels.iter().any(|l| l.starts_with("Map canvas")))
}

/// A GPU editor showing a World map with the triangle's land, drawn with its coast treatment.
fn triangle(m: &mut Machine, test: &str) -> Option<Harness<'static, Editor>> {
    m.gpu = Some(gpu(test)?);
    m.size = Vec2::new(900.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    crate::smooth_coasts(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    // Near enough that the ripples are lines a few pixels apart.
    press(&mut h, crate::CMD, Key::Equals);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_coast_bytes() > 0, "the triangle's treatment is drawn");
    Some(h)
}

/// The pen put down at `path`'s first point and moved along it, a frame a point; where it is.
fn pen_down(h: &mut Harness<'_, Editor>, path: &[[f64; 2]]) -> Pos2 {
    if h.state().brush().is_none() {
        press(h, Modifiers::NONE, Key::B);
    }
    let screen: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::PointerMoved(screen[0]));
    h.step();
    h.event(Event::PointerButton { pos: screen[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in &screen[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    *screen.last().unwrap()
}

fn pen_up(h: &mut Harness<'_, Editor>, at: Pos2) {
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
}

/// Frames until the newest batch's set is shown, its fade run out on the editor's clock, and the
/// cells it covers drawn out; whether it was shown within [`DRAWN_WITHIN`].
pub(crate) fn until_live(h: &mut Harness<'_, Editor>, m: &Machine) -> bool {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    while fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN {
        h.step();
        let c = h.state().live_counts();
        // The newest batch published, and its run shown whole: in every cell it draws in.
        if c.published.last() == Some(&c.fed) && h.state().live_settled() {
            m.later.fetch_add(400_000, Ordering::SeqCst);
            h.run_steps(16);
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Frames until the canvas's picture is complete (every tile on screen drawn for the view) and the
/// live coast's run, if any, is shown whole in every cell it draws in; within [`DRAWN_WITHIN`].
fn until_settled(h: &mut Harness<'_, Editor>) {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    loop {
        h.step();
        if h.state().canvas_picture_complete() == Some(true) && h.state().live_settled() {
            h.run_steps(2);
            return;
        }
        assert!(
            fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN,
            "the picture was not complete within {DRAWN_WITHIN:?}: {:?}",
            h.state().live_counts()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A pixel's centre of picture `p` in map units.
fn at(p: &Shown, i: usize) -> [f64; 2] {
    let w = i64::from(p.pixels.width());
    let q = (p.area.max().x - p.area.min().x) / w;
    let (x, y) = (i as i64 % w, i as i64 / w);
    let mu = |o: i64, v: i64| (o + v * q + q / 2) as f64 / QUANTA_PER_MU as f64;
    [mu(p.area.min().x, x), mu(p.area.min().y, y)]
}

/// The distance from `p` to the polyline `path`, in map units.
fn to_path(path: &[[f64; 2]], p: [f64; 2]) -> f64 {
    path.windows(2)
        .map(|s| {
            let (a, b) = (s[0], s[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
            (ex * ex + ey * ey).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Whether a wet stroke's outline crosses pixel `i` of the frame checked or one beside it, just outside the frame too.
fn near_edge(check: &FrameCheck, i: usize) -> bool {
    let w = i64::from(check.got.width());
    let (x, y) = (i as i64 % w, i as i64 / w);
    (-1..=1).any(|dy| (-1..=1).any(|dx| check.crossed(x + dx, y + dy)))
}

/// `got`, the frame checked, against `dry` but beside a wet stroke's outline: how many pixels were compared, how many differ by
/// more than [`FINAL_TOLERANCE`], and the most any does.
fn past_the_outline(got: &[u8], dry: &[u8], check: &FrameCheck) -> (usize, usize, u8) {
    let (mut seen, mut off, mut worst) = (0, 0, 0);
    for (_, (a, b)) in got.chunks(4).zip(dry.chunks(4)).enumerate().filter(|(i, _)| !near_edge(check, *i)) {
        let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        (seen, off, worst) = (seen + 1, off + usize::from(d > FINAL_TOLERANCE), worst.max(d));
    }
    (seen, off, worst)
}

fn differs(a: &[u8], b: &[u8], by: u8) -> bool {
    a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > by)
}

/// A wet Land stroke out to sea grows its coast's ripples before the pen lifts: around its new
/// shore, outside the wet ink, the mid-stroke frame already shows (within 3 per channel) most of
/// what the committed land's coast draws there that the land before it did not. Before 5b the
/// new shore stayed bare until pen-up.
#[test]
fn gpu_ripples_form_around_a_wet_land_strokes_new_shore_before_pen_up() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_ripples_form_around_a_wet_land_strokes_new_shore_before_pen_up") else { return };
    // D213: the triangle's zoom no longer narrows the brush. Keep this scenario's shore
    // narrow enough to inspect coast pixels away from the stroke's tip, as before.
    press(&mut h, Modifiers::NONE, Key::B);
    let width = h.state().brush_width().unwrap() / 2.0;
    crate::type_brush_size(&mut h, width);
    let rest = h.state().canvas_picture().unwrap().unwrap();
    // From the land across its top edge (y = -300) out to sea.
    let path = wave([0.0, -180.0], [30.0, -470.0], 14, 8.0);
    let end = pen_down(&mut h, &path);
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    assert!(!h.state().live_cells().is_empty(), "its run draws in the cells it covers");
    let mid = h.state().canvas_picture().unwrap().unwrap();
    let half = h.state().brush_width().unwrap() / 2.0;
    pen_up(&mut h, end);
    until_committed(&mut h);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    assert!(rest.area == mid.area && mid.area == dry.area, "the three frames show the same view");
    let px = ((rest.area.max().x - rest.area.min().x) / i64::from(rest.pixels.width())) as f64 / QUANTA_PER_MU as f64;
    let (mut new, mut formed) = (0, 0);
    let rows = rest.pixels.rgba().chunks(4).zip(mid.pixels.rgba().chunks(4)).zip(dry.pixels.rgba().chunks(4));
    for (i, ((was, wet), now)) in rows.enumerate() {
        let p = at(&rest, i);
        let d = to_path(&path, p);
        // Around the new shore, outside the wet ink (its rough edge, and a pixel or two, aside),
        // and away from its tip, which the pen-up's flush takes on further.
        let tip = path.last().map_or(0.0, |e| ((p[0] - e[0]) * (p[0] - e[0]) + (p[1] - e[1]) * (p[1] - e[1])).sqrt());
        if d < half + 2.0 * px || d > half * 2.0 || tip < half * 3.0 {
            continue;
        }
        if differs(was, now, 3) {
            new += 1;
            formed += usize::from(!differs(wet, now, 3));
        }
    }
    assert!(new > 100, "the committed land's coast draws around its new shore ({new} pixels)");
    assert!(formed * 5 >= new * 4, "{formed} of {new} pixels of the new shore's coast show before pen-up");
}

/// At pen-up the live coast hands off to the dry tiles without a jump: with the canvas's coast
/// treatment of the committed outline held back, the frame shows the sealed stroke's set in the
/// cells it covers, under the stroke still wet there; once the treatment arrives and those cells
/// are drawn whole again (5a-ii's dry tiles), they are the same within `FINAL_TOLERANCE` per
/// channel but where the wet stroke's outline crosses a pixel and the pixel beside it, and the run
/// is gone. Those edge pixels do differ: on this stroke about 226 of 301 056 pixels of the cells,
/// by up to 16 per channel (50 of them, up to 15, with only the outline's own pixels left out).
/// The frame before still draws the stroke wet, and the wet capsules' edge lies about half a
/// pixel from the dry body's (B.3's boundary, 0.49 px with the live coast off in
/// `gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper`), so the anti-aliased pixels
/// there change at the hand-off whatever the coast beneath does; that test measures them.
#[test]
fn gpu_the_settled_run_equals_the_dry_tiles_at_hand_off() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_the_settled_run_equals_the_dry_tiles_at_hand_off") else { return };
    // Recording forgets every tile (and the live coast's), so it starts before the stroke.
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let rest = h.state().canvas_picture().unwrap().unwrap();
    let path = wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0);
    let end = pen_down(&mut h, &path);
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    pen_up(&mut h, end);
    assert!(until_live(&mut h, &m), "the sealed stroke's set was shown: {:?}", h.state().live_counts());
    until_committed(&mut h);
    // Past the new view's wait for its treatment: its tiles are drawn, the cells out without it.
    m.later.fetch_add(1_000_000, Ordering::SeqCst);
    until_settled(&mut h);
    let cells = h.state().live_cells();
    assert!(!cells.is_empty(), "the run still draws the coast where the stroke changed it");
    h.state_mut().check_canvas_frames(true);
    let _ = h.state_mut().canvas_frame_checks();
    h.step();
    let check = h.state_mut().canvas_frame_checks().pop().expect("a frame was composited").unwrap();
    h.state_mut().check_canvas_frames(false);
    let before = h.state().canvas_picture().unwrap().unwrap();
    assert_eq!(check.got.rgba(), before.pixels.rgba(), "the frame checked is the one shown");
    hold.store(false, Ordering::SeqCst);
    until_drawn(&mut h);
    assert!(h.state().live_cells().is_empty(), "the cells are drawn whole again and the run is gone");
    let after = h.state().canvas_picture().unwrap().unwrap();
    assert!(before.area == after.area && rest.area == after.area, "the frames show the same view");
    let w = i64::from(after.pixels.width());
    let q = (after.area.max().x - after.area.min().x) / w;
    let (ox, oy) = (after.area.min().x / q, after.area.min().y / q);
    let side = i64::from(TILE);
    let (mut seen, mut moved, mut off, mut worst) = (0, 0, 0, 0);
    let rows = rest.pixels.rgba().chunks(4).zip(before.pixels.rgba().chunks(4)).zip(after.pixels.rgba().chunks(4));
    for (i, ((was, a), b)) in rows.enumerate() {
        let (x, y) = (ox + i as i64 % w, oy + i as i64 / w);
        if !cells.contains(&(x.div_euclid(side), y.div_euclid(side))) || near_edge(&check, i) {
            continue;
        }
        seen += 1;
        moved += usize::from(differs(was, b, 3));
        let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        off += usize::from(d > FINAL_TOLERANCE);
        worst = worst.max(d);
    }
    assert!(seen > 0 && moved > 200, "the cells handed off show the stroke and its coast ({moved} of {seen} pixels changed)");
    assert_eq!(off, 0, "{off} of {seen} pixels jump at the hand-off (worst {worst})");
}

/// One update at a time, the newest batch winning: with the worker held, a newer batch cancels
/// the update under way and starts its own; released, only the newest batch's set is shown, the
/// cancelled one's never.
#[test]
fn gpu_a_newer_batch_cancels_the_older_update_and_only_the_newest_is_drawn() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_a_newer_batch_cancels_the_older_update_and_only_the_newest_is_drawn") else { return };
    let hold = h.state().live_coast_hold();
    hold.store(true, Ordering::SeqCst);
    // The pen down and moved once: an update under way, held.
    let end = pen_down(&mut h, &[[0.0, -200.0], [4.0, -240.0]]);
    let first = h.state().live_counts();
    assert!(!first.started.is_empty() && first.cancelled < 3, "an update under way: {first:?}");
    // One batch more.
    let end = end + egui::vec2(0.0, -30.0);
    h.event(Event::PointerMoved(end));
    h.step();
    let second = h.state().live_counts();
    assert_eq!(second.cancelled, first.cancelled + 1, "the newer batch cancelled the update under way: {second:?}");
    assert_eq!(second.started.last(), Some(&second.fed), "and started its own: {second:?}");
    hold.store(false, Ordering::SeqCst);
    assert!(until_live(&mut h, &m), "the newest set was shown: {:?}", h.state().live_counts());
    let done = h.state().live_counts();
    assert_eq!(done.published, vec![second.fed], "only the newest batch's set was shown: {done:?}");
    pen_up(&mut h, end);
    until_committed(&mut h);
}

/// Past the atlas, never blank: when the atlas has no slot left for the live coast's tiles, the
/// frame is simplified and says why (the status line and the canvas's name), and it shows every
/// tile on screen, the map where it lies.
#[test]
fn gpu_past_the_atlas_the_live_coast_simplifies_the_frame_and_says_so_never_blank() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_past_the_atlas_the_live_coast_simplifies_the_frame_and_says_so_never_blank") else { return };
    let hold = h.state().live_coast_hold();
    hold.store(true, Ordering::SeqCst);
    let path = wave([0.0, -200.0], [20.0, -440.0], 10, 6.0);
    let end = pen_down(&mut h, &path);
    // The tiles are drawn off the frame: wait for them, not a count of frames.
    until_tiles_settled(&mut h);
    // Exactly the slots the tiles under the wet stroke take: none left for the live coast (a
    // smaller atlas is made anew and its tiles drawn again, until they fill it).
    for _ in 0..4 {
        let used = h.state().canvas_atlas_used();
        if used == h.state().canvas_atlas_slots() {
            break;
        }
        h.state_mut().cap_canvas_atlas_slots(Some(u32::try_from(used).unwrap()));
        until_tiles_settled(&mut h);
    }
    let used = h.state().canvas_atlas_used();
    assert!(h.state().canvas_atlas_slots() == used, "the atlas's {} slots are full: {used}", h.state().canvas_atlas_slots());
    assert!(h.state().canvas_simplified().is_none(), "nothing is simplified before the live coast needs room");
    hold.store(false, Ordering::SeqCst);
    for _ in 0..30_000 {
        if h.state().canvas_simplified().is_some() {
            break;
        }
        h.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    let why = h.state().canvas_simplified().map(str::to_owned).expect("the frame is simplified");
    assert!(why.contains("ripples"), "{why}");
    h.run_steps(2);
    assert_eq!(h.query_all_by_label_contains("Simplified: ").count(), 2, "said in the status line and the canvas's name");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert!(p.complete, "every tile on screen is held");
    let s = h.state().session();
    let (Some(map), view) = s.view() else { panic!("no map") };
    let (want, _) =
        fantasymapcraft_ui_egui::canvas::draw(scene_of(s, map, view), h.state().rough_canvas(), p.area, p.pixels.width(), p.pixels.height()).unwrap();
    let empty = p.pixels.rgba().chunks(4).zip(want.rgba().chunks(4)).filter(|(a, b)| a[3] == 0 && b[3] > 0).count();
    assert_eq!(empty, 0, "no pixel of the map is drawn blank");
    pen_up(&mut h, end);
    until_committed(&mut h);
}

/// The guard: with a Land brush in hand over a coast within it, nothing is said of pen-up (the
/// ripples follow the pen); over a coast past it no live update is made, the status line and the
/// canvas's name say the ripples follow when the pen lifts, the live region announces it once,
/// and the frames go on.
#[test]
fn gpu_past_the_guard_no_live_coast_is_made_it_is_said_and_the_frame_does_not_wait() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_past_the_guard_no_live_coast_is_made_it_is_said_and_the_frame_does_not_wait") else { return };
    press(&mut h, Modifiers::NONE, Key::B);
    h.run_steps(2);
    assert_eq!(saying(&h, AT_PEN_UP).0, 0, "a coast within the guard: nothing said of pen-up");
    assert_eq!(saying(&h, LARGE).0, 0);
    // The triangle's three vertices past a guard of two.
    h.state_mut().set_live_max_vertices(2);
    h.run_steps(2);
    assert_eq!(saying(&h, LARGE), (2, true), "the status line and the canvas's name say so");
    let path = wave([0.0, -200.0], [20.0, -440.0], 10, 6.0);
    let end = pen_down(&mut h, &path);
    h.run_steps(8);
    let c = h.state().live_counts();
    assert!(c.started.is_empty() && c.refused == 1, "no live update: {c:?}");
    assert!(h.state().said().unwrap_or_default().contains(LARGE), "announced: {:?}", h.state().said());
    pen_up(&mut h, end);
    until_committed(&mut h);
    until_drawn(&mut h);
    // Something else said; a second stroke on the same land is not announced again.
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    let end = pen_down(&mut h, &wave([-60.0, -200.0], [-40.0, -420.0], 8, 6.0));
    h.run_steps(8);
    assert!(!h.state().said().unwrap_or_default().contains(LARGE), "announced once: {:?}", h.state().said());
    assert!(h.state().live_counts().started.is_empty(), "still no live update");
    assert_eq!(saying(&h, LARGE), (2, true), "and still said where it is read");
    pen_up(&mut h, end);
    until_committed(&mut h);
}

/// The sea with no land in the view drawn now: the land layer hidden, drawn on the CPU, and shown
/// again.
fn sea_alone(h: &mut Harness<'_, Editor>, area: fantasymapcraft_geom::GridRect, w: u32, ht: u32) -> fantasymapcraft_derive::Pixels {
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.land", "on": false }));
    until_committed(h);
    let s = h.state().session();
    let (Some(map), view) = s.view() else { panic!("no map") };
    let (bare, _) = fantasymapcraft_ui_egui::canvas::draw(scene_of(s, map, view), h.state().rough_canvas(), area, w, ht).unwrap();
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.land", "on": true }));
    until_committed(h);
    until_drawn(h);
    bare
}

/// Nothing floats under a wet Sea stroke (N132 Q2): a bay cut across the coast, its tip in the
/// land, with an update held back mid-stroke so the set shown is of the bay's first half (its
/// ripples lie round that half's tip, inside the newer coverage). In every frame, mid-stroke
/// (inside the coverage drawn so far), at pen-up and through the fade and hand-off, with
/// animations on, the core of the stroke's coverage is the sea with no land (the land layer
/// hidden) within 3 per channel, or, once the sealed set shows or the stroke is dry, what the
/// committed map draws there: never a stored or stale coast's ink. Before the fix round the live
/// sets were a run of their own above the land's surface and the stale ripples showed in the bay.
#[test]
fn gpu_under_a_wet_sea_stroke_no_stale_coast_shows_mid_stroke_at_pen_up_or_in_the_fade() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_under_a_wet_sea_stroke_no_stale_coast_shows_mid_stroke_at_pen_up_or_in_the_fade") else { return };
    h.ctx.all_styles_mut(|s| s.animation_time = 1.0 / 12.0);
    let rest = h.state().canvas_picture().unwrap().unwrap();
    let (w, ht) = (rest.pixels.width(), rest.pixels.height());
    let bare = sea_alone(&mut h, rest.area, w, ht);
    crate::tab(&mut h, "Land");
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    assert_eq!(h.state().brush(), Some(fantasymapcraft_ui_egui::canvas::brush::Brush::Sea));
    let reach = h.state().brush_width().unwrap() / 4.0;
    // From the sea across the top edge (y = -300) into the land: half of it, then the rest.
    let path = wave([-20.0, -440.0], [20.0, -160.0], 16, 6.0);
    let (mut core, mut changed) = (0, 0);
    for (i, (was, want)) in rest.pixels.rgba().chunks(4).zip(bare.rgba().chunks(4)).enumerate() {
        if to_path(&path, at(&rest, i)) <= reach {
            core += 1;
            changed += usize::from(differs(was, want, 3));
        }
    }
    assert!(core > 200 && changed > core / 4, "the coverage crosses the land and its coast ({changed} of {core} pixels were land or its ink)");
    // Each frame: where it shows neither the sea alone nor (`dry_too`) a picture kept to be read
    // against the committed map's. Kept: (frame, its picture, the path drawn).
    let mut kept: Vec<(usize, Shown, usize)> = Vec::new();
    let mut frame = 0;
    let mut look = |h: &Harness<'_, Editor>, drawn: usize, dry_too: bool| {
        frame += 1;
        let p = h.state().canvas_picture().unwrap().unwrap();
        assert_eq!(p.area, rest.area, "frame {frame} shows the same view");
        let mut off = Vec::new();
        for (i, (got, sea)) in p.pixels.rgba().chunks(4).zip(bare.rgba().chunks(4)).enumerate() {
            if to_path(&path[..drawn], at(&rest, i)) <= reach && differs(got, sea, 3) {
                off.push(i);
            }
        }
        if off.is_empty() {
            return;
        }
        assert!(dry_too, "frame {frame}: {} pixels under the wet stroke show a coast's ink", off.len());
        if kept.last().is_none_or(|(_, k, _)| k.pixels.rgba() != p.pixels.rgba()) {
            kept.push((frame, p, drawn));
        }
    };
    let half = path.len() / 2;
    let mut at_pen = pen_down(&mut h, &path[..=half]);
    assert!(until_live(&mut h, &m), "the first half's set was shown: {:?}", h.state().live_counts());
    look(&h, half + 1, false);
    // The rest with the next update held back: the first half's set stays shown.
    let hold = h.state().live_coast_hold();
    hold.store(true, Ordering::SeqCst);
    for (i, p) in path.iter().enumerate().skip(half + 1) {
        at_pen = h.state().screen_of(*p);
        h.event(Event::PointerMoved(at_pen));
        h.step();
        look(&h, i + 1, false);
    }
    assert!(h.state().live_counts().published.last() < Some(&h.state().live_counts().fed), "a stale set is shown");
    // Released: the newest set fades in on the editor's clock.
    hold.store(false, Ordering::SeqCst);
    let mut fading = None;
    for _ in 0..30_000 {
        m.later.fetch_add(20_000, Ordering::SeqCst);
        h.step();
        look(&h, path.len(), false);
        let c = h.state().live_counts();
        if c.published.last() == Some(&c.fed) {
            let left = fading.get_or_insert(12);
            if *left == 0 {
                break;
            }
            *left -= 1;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(fading, Some(0), "the newest set was shown and faded in");
    pen_up(&mut h, at_pen);
    look(&h, path.len(), false);
    // Through the fade of the sealed set and the hand-off: the stroke dry, or its sealed set shown.
    for _ in 0..30_000 {
        m.later.fetch_add(20_000, Ordering::SeqCst);
        h.step();
        let c = h.state().live_counts();
        let dry_too = h.state().canvas_wet_strokes() == 0 || c.published.last() == Some(&c.fed);
        look(&h, path.len(), dry_too);
        if h.state().pending().is_empty()
            && h.state().session().pending().next().is_none()
            && h.state().live_cells().is_empty()
            && h.state().canvas_wet_strokes() == 0
            && !h.state().canvas_wants_frame()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(h.state().live_cells().is_empty() && h.state().canvas_wet_strokes() == 0, "the stroke settled: {:?}", h.state().live_counts());
    let done = h.state().canvas_picture().unwrap().unwrap();
    for (k, p, drawn) in &kept {
        let mut off = 0;
        let rows = p.pixels.rgba().chunks(4).zip(bare.rgba().chunks(4)).zip(done.pixels.rgba().chunks(4));
        for (i, ((got, sea), dry)) in rows.enumerate() {
            if to_path(&path[..*drawn], at(&rest, i)) <= reach && differs(got, sea, 3) && differs(got, dry, 3) {
                off += 1;
            }
        }
        assert_eq!(off, 0, "frame {k}: {off} pixels under the stroke show neither the sea nor the committed map");
    }
}

/// The live path's pen-up frames against the dry frame (the case
/// `gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` reads with the live coast off): a
/// Land stroke out to sea, and every frame from pen-up until the hand-off that shows the sealed
/// chain's set with the stroke still wet equals the committed map's settled frame within
/// `FINAL_TOLERANCE` per channel, but on the pixels a wet stroke's outline crosses and the pixel
/// beside them (the capsules' edge, which B.3 measures there).
#[test]
fn gpu_live_pen_up_frames_with_the_sealed_set_equal_the_dry_frame() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_live_pen_up_frames_with_the_sealed_set_equal_the_dry_frame") else { return };
    // Recording forgets every tile (and the live coast's), so it starts before the stroke.
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let path = wave([-30.0, -190.0], [20.0, -460.0], 14, 8.0);
    let end = pen_down(&mut h, &path);
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    h.state_mut().check_canvas_frames(true);
    let _ = h.state_mut().canvas_frame_checks();
    pen_up(&mut h, end);
    let mut checked = Vec::new();
    for _ in 0..30_000 {
        let c = h.state().live_counts();
        let sealed = c.published.last() == Some(&c.fed);
        for check in h.state_mut().canvas_frame_checks() {
            checked.push((check.unwrap(), sealed, h.state().canvas_wet_strokes() > 0));
        }
        if h.state().pending().is_empty()
            && h.state().session().pending().next().is_none()
            && h.state().live_cells().is_empty()
            && h.state().canvas_wet_strokes() == 0
        {
            break;
        }
        h.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    h.state_mut().check_canvas_frames(false);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    let w = dry.pixels.width() as usize;
    let (mut measured, mut seen, mut planted) = (0, 0, 0);
    for (k, (check, sealed, wet)) in checked.iter().enumerate() {
        if !(*sealed && *wet) {
            continue;
        }
        let q = i64::from(check.q);
        assert_eq!(dry.area.min(), fantasymapcraft_geom::GridPoint::new(check.origin[0] * q, check.origin[1] * q), "frame {k} shows the same view");
        let (compared, off, worst) = past_the_outline(check.got.rgba(), dry.pixels.rgba(), check);
        (measured, seen) = (measured + 1, seen + compared);
        assert_eq!(off, 0, "pen-up frame {k}: {off} pixels differ from the dry frame (worst {worst})");
        // A stray pixel is seen at the picture's border as anywhere (#1003 lay beside an outline just past it).
        let (last, across) = (check.got.rgba().len() / 4 - 1, w - 1);
        for at in [0, across, last - across, last].into_iter().filter(|at| !near_edge(check, *at)) {
            let mut stray = check.got.rgba().to_vec();
            stray[at * 4] ^= 0x10;
            assert_eq!(past_the_outline(&stray, dry.pixels.rgba(), check).1, 1, "a stray pixel at {at} of {last}");
            planted += 1;
        }
    }
    assert!(planted > 0);
    assert!(measured > 0 && seen > 0, "a pen-up frame showed the sealed set with the stroke wet ({} frames checked)", checked.len());
}

/// An undo during the hand-off ends the live coast (the stored outline is the one beneath the
/// stroke again, the same storage, which the outline's identity alone took for no change): a Land
/// stroke lifted with the canvas's coast treatment held back, so its run still draws, then undone;
/// no cell is drawn out any more and the picture is the one before the stroke within 1.
#[test]
fn gpu_an_undo_during_the_hand_off_ends_the_live_coast_and_draws_the_map_restored() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_an_undo_during_the_hand_off_ends_the_live_coast_and_draws_the_map_restored") else { return };
    let rest = h.state().canvas_picture().unwrap().unwrap();
    let path = wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0);
    let end = pen_down(&mut h, &path);
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    pen_up(&mut h, end);
    assert!(until_live(&mut h, &m), "the sealed stroke's set was shown: {:?}", h.state().live_counts());
    until_committed(&mut h);
    m.later.fetch_add(1_000_000, Ordering::SeqCst);
    until_settled(&mut h);
    assert!(!h.state().live_cells().is_empty(), "the hand-off waits for the treatment: the run still draws");
    press(&mut h, crate::CMD, Key::Z);
    until_committed(&mut h);
    hold.store(false, Ordering::SeqCst);
    until_drawn(&mut h);
    h.run_steps(8);
    assert!(h.state().live_cells().is_empty(), "no cell is drawn out after the undo");
    let p = h.state().canvas_picture().unwrap().unwrap();
    assert_eq!(p.area, rest.area, "the same view");
    let off = p.pixels.rgba().chunks(4).zip(rest.pixels.rgba().chunks(4)).filter(|(a, b)| differs(a, b, 1)).count();
    assert_eq!(off, 0, "{off} pixels differ from the picture before the stroke");
}

/// A stroke begun while the canvas's coast treatment of the stroke before is still being worked
/// out gets its live coast all the same (its first update works the stored coast's treatment out
/// itself), and once it settles the canvas stops asking for frames. Before the fix round it got
/// none and asked for frames for ever.
#[test]
fn gpu_a_stroke_begun_while_the_last_ones_treatment_is_pending_gets_its_live_coast() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_a_stroke_begun_while_the_last_ones_treatment_is_pending_gets_its_live_coast") else { return };
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    let end = pen_down(&mut h, &wave([-40.0, -200.0], [-30.0, -420.0], 10, 6.0));
    pen_up(&mut h, end);
    until_committed(&mut h);
    h.run_steps(4);
    // The second stroke, the first's treatment still held back.
    let before = h.state().live_counts().published.len();
    let end = pen_down(&mut h, &wave([30.0, -200.0], [40.0, -420.0], 10, 6.0));
    assert!(until_live(&mut h, &m), "the second stroke's live coast was shown: {:?}", h.state().live_counts());
    assert!(h.state().live_counts().published.len() > before, "{:?}", h.state().live_counts());
    assert!(!h.state().live_cells().is_empty(), "its run draws");
    hold.store(false, Ordering::SeqCst);
    pen_up(&mut h, end);
    until_committed(&mut h);
    until_drawn(&mut h);
    for _ in 0..600 {
        if h.state().live_cells().is_empty() && !h.state().canvas_wants_frame() {
            break;
        }
        m.later.fetch_add(50_000, Ordering::SeqCst);
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.state().live_cells().is_empty(), "the run is gone");
    assert!(!h.state().canvas_wants_frame(), "the canvas stops asking for frames");
}

/// `PATIENCE`: under a steady run of batches an update still lands (past three cancelled in a
/// row the one running is let finish), and the sealed batch cancels the one running whatever the
/// count.
#[test]
fn gpu_under_steady_batches_an_update_still_lands_and_the_sealed_one_cancels_regardless() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_under_steady_batches_an_update_still_lands_and_the_sealed_one_cancels_regardless") else { return };
    let hold = h.state().live_coast_hold();
    let step = |h: &mut Harness<'_, Editor>, at: &mut Pos2| {
        *at += egui::vec2(0.0, -12.0);
        h.event(Event::PointerMoved(*at));
        h.step();
    };
    hold.store(true, Ordering::SeqCst);
    let mut at = pen_down(&mut h, &[[0.0, -200.0], [3.0, -230.0]]);
    let first = h.state().live_counts();
    assert!(!first.started.is_empty(), "an update under way: {first:?}");
    // Batches until one no longer cancels the update running.
    let mut kept = None;
    for _ in 0..12 {
        let was = h.state().live_counts();
        step(&mut h, &mut at);
        let now = h.state().live_counts();
        if now.fed > was.fed && now.cancelled == was.cancelled {
            kept = now.started.last().copied();
            break;
        }
    }
    let kept = kept.expect("past a few cancelled in a row, a newer batch lets the update running finish");
    let c = h.state().live_counts();
    assert!(c.fed > kept && c.cancelled >= 1, "{c:?}");
    // Stop uploads, not computation: both the kept update and its successor finish
    // before either can be shown. No scheduler speed or machine load selects the order.
    let completed = h.state_mut().hold_live_uploads(true);
    hold.store(false, Ordering::SeqCst);
    let successor = c.fed;
    for _ in 0..30_000 {
        h.step();
        if completed.load(Ordering::SeqCst) >= successor {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(completed.load(Ordering::SeqCst) >= successor, "both workers finished");
    h.step();
    assert!(!h.state().live_counts().published.contains(&kept), "uploads are held");
    h.state_mut().hold_live_uploads(false);
    for _ in 0..30_000 {
        h.step();
        if h.state().live_counts().published.iter().any(|r| *r >= kept) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(h.state().live_counts().published.contains(&kept), "the update let finish lands: {:?}", h.state().live_counts());
    // Again until the count is spent, then the sealed batch.
    hold.store(true, Ordering::SeqCst);
    for _ in 0..12 {
        let was = h.state().live_counts();
        step(&mut h, &mut at);
        let now = h.state().live_counts();
        if now.fed > was.fed && now.cancelled == was.cancelled && now.started.last() < Some(&now.fed) {
            break;
        }
    }
    let was = h.state().live_counts();
    assert!(was.started.last() < Some(&was.fed), "an older update runs, the count spent: {was:?}");
    pen_up(&mut h, at);
    let now = h.state().live_counts();
    assert_eq!(now.cancelled, was.cancelled + 1, "the sealed batch cancels it: {now:?}");
    assert_eq!(now.started.last(), Some(&now.fed), "and starts its own: {now:?}");
    hold.store(false, Ordering::SeqCst);
    assert!(until_live(&mut h, &m), "the sealed set is shown: {:?}", h.state().live_counts());
    until_committed(&mut h);
}

/// Escape withdrawing a wet stroke leaves no cell drawn out, and the picture is the one before
/// the stroke within 1.
#[test]
fn gpu_escape_withdrawing_a_wet_stroke_leaves_no_live_cells() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_escape_withdrawing_a_wet_stroke_leaves_no_live_cells") else { return };
    let rest = h.state().canvas_picture().unwrap().unwrap();
    let end = pen_down(&mut h, &wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0));
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    assert!(!h.state().live_cells().is_empty());
    press(&mut h, Modifiers::NONE, Key::Escape);
    pen_up(&mut h, end);
    until_committed(&mut h);
    until_drawn(&mut h);
    h.run_steps(8);
    assert!(h.state().live_cells().is_empty(), "no cell drawn out after Escape");
    let p = h.state().canvas_picture().unwrap().unwrap();
    let off = p.pixels.rgba().chunks(4).zip(rest.pixels.rgba().chunks(4)).filter(|(a, b)| differs(a, b, 1)).count();
    assert_eq!(off, 0, "{off} pixels differ from the picture before the stroke");
}

/// A zoom mid-stroke draws the live coast again for the new grid: until the new grid's update
/// lands, no cell shows the old grid's sets; once it has, the cells drawn out are the new grid's
/// on screen.
#[test]
fn gpu_a_zoom_mid_stroke_redraws_the_live_coast_without_stale_cells() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_a_zoom_mid_stroke_redraws_the_live_coast_without_stale_cells") else { return };
    pen_down(&mut h, &wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0));
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    assert!(!h.state().live_cells().is_empty());
    let hold = h.state().live_coast_hold();
    hold.store(true, Ordering::SeqCst);
    let published = h.state().live_counts().published.len();
    press(&mut h, crate::CMD, Key::Minus);
    h.run_steps(8);
    assert!(h.state().live_cells().is_empty(), "no cell shows the old grid's sets: {:?}", h.state().live_cells());
    hold.store(false, Ordering::SeqCst);
    for _ in 0..30_000 {
        h.step();
        if h.state().live_counts().published.len() > published && !h.state().live_cells().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let cells = h.state().live_cells();
    assert!(!cells.is_empty(), "the new grid's update lands: {:?}", h.state().live_counts());
    let p = h.state().canvas_picture().unwrap().unwrap();
    let w = i64::from(p.pixels.width());
    let q = (p.area.max().x - p.area.min().x) / w;
    let side = i64::from(TILE);
    let (x0, y0) = ((p.area.min().x / q).div_euclid(side), (p.area.min().y / q).div_euclid(side));
    let (x1, y1) = (((p.area.max().x / q) - 1).div_euclid(side), ((p.area.max().y / q) - 1).div_euclid(side));
    assert!(cells.iter().all(|(x, y)| (x0..=x1).contains(x) && (y0..=y1).contains(y)), "{cells:?} on screen ({x0}, {y0})..({x1}, {y1})");
    let end = h.state().screen_of([10.0, -460.0]);
    pen_up(&mut h, end);
    until_committed(&mut h);
}

/// Past the memory left: under a budget whose cache allowance leaves the live coast less than a
/// set's and the stored coast's tile in every cell on screen, the canvas checks that before it
/// starts an update (its pre-check, counted), starts none, says so once in the live region and
/// keeps saying it in the status line; the frames go on, and the stroke dries as in 5a-ii. Before
/// the fix round the update started and its pixels were made before any check. The fixture's
/// premise is asserted from the canvas's own figures ([`MAX_SHARE`] of the allowance, less the
/// stored coast, against two tiles a cell over the fewest cells a 900 px canvas shows), so a
/// change to the share or the allowance fails here rather than leaving a test that checks nothing.
///
/// [`MAX_SHARE`]: fantasymapcraft_ui_egui::canvas::MAX_SHARE
#[test]
fn gpu_past_the_memory_left_no_live_update_starts_and_it_is_said_once() {
    let Some(device) = gpu("gpu_past_the_memory_left_no_live_update_starts_and_it_is_said_once") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 900.0);
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(72 << 20), history_cap: 1 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    press(&mut h, crate::CMD, Key::Equals);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_coast_bytes() > 0, "the triangle's treatment is kept");
    // The live coast's room, as the canvas reckons it, is less than a set and the stored coast's
    // tile in the fewest cells the canvas shows (whole tiles of TILE px at one pixel a point).
    use fantasymapcraft_ui_egui::canvas::{MAX_SHARE, TILE, TILE_BYTES};
    let room = (h.state().canvas_allowance() / MAX_SHARE).saturating_sub(h.state().canvas_coast_bytes());
    let size = h.state().canvas_rect().size();
    let cells = |points: f32| (points / TILE as f32).ceil() as u64;
    let fewest = cells(size.x) * cells(size.y);
    assert!(room < fewest * 2 * TILE_BYTES, "the fixture leaves less room than the update needs: {room} bytes, {fewest} cells");
    const NO_MEMORY: &str = "too little memory is left to redraw them under it";
    let path = wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0);
    let screen: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    press(&mut h, Modifiers::NONE, Key::B);
    h.event(Event::PointerMoved(screen[0]));
    h.step();
    h.event(Event::PointerButton { pos: screen[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    let mut announced = 0;
    for p in &screen[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
        announced += usize::from(h.state().said().unwrap_or_default().contains(NO_MEMORY));
    }
    h.run_steps(2);
    let c = h.state().live_counts();
    assert!(c.started.is_empty() && c.published.is_empty(), "no live update started: {c:?}");
    assert!(c.memory_refused >= 1, "refused by the check before an update starts: {c:?}");
    assert!(announced >= 1, "said in the live region: {:?}", h.state().said());
    assert_eq!(saying(&h, NO_MEMORY), (2, true), "said in the status line and the canvas's name while the stroke is drawn");
    let end = *screen.last().unwrap();
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!((h.state().canvas_wet_strokes(), h.state().live_cells().len()), (0, 0), "the stroke dried");
    // Said once: something else said since, and the refusal not said again.
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.run_steps(4);
    assert!(!h.state().said().unwrap_or_default().contains(NO_MEMORY), "announced once: {:?}", h.state().said());
}

/// Another map during the hand-off ends the live coast: a Land stroke lifted with the canvas's
/// coast treatment held back, so its run still draws, then New map; once the new map is open no
/// cell is drawn out and the canvas does not ask for frames (the stroke would otherwise wait for
/// a treatment of land the new map does not have).
#[test]
fn gpu_another_map_during_the_hand_off_ends_the_live_coast() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_another_map_during_the_hand_off_ends_the_live_coast") else { return };
    let path = wave([-40.0, -200.0], [10.0, -460.0], 14, 10.0);
    let end = pen_down(&mut h, &path);
    assert!(until_live(&mut h, &m), "the live coast was shown: {:?}", h.state().live_counts());
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    pen_up(&mut h, end);
    assert!(until_live(&mut h, &m), "the sealed stroke's set was shown: {:?}", h.state().live_counts());
    until_committed(&mut h);
    m.later.fetch_add(1_000_000, Ordering::SeqCst);
    until_settled(&mut h);
    // Saved, so New map asks nothing.
    m.answers.push("first.fmap");
    press(&mut h, crate::CMD, Key::S);
    crate::written(&mut h);
    assert!(!h.state().live_cells().is_empty(), "the hand-off waits for the treatment: the run still draws");
    let before = h.state().session().map().map(|m| m.meta().id);
    // The start screen covers the canvas (it is not drawn), and its picture needs the treatments.
    press(&mut h, crate::CMD, Key::N);
    hold.store(false, Ordering::SeqCst);
    crate::start_empty(&mut h);
    assert!(h.state().session().map().is_some_and(|m| Some(m.meta().id) != before), "another map is open");
    until_drawn(&mut h);
    for _ in 0..600 {
        if h.state().live_cells().is_empty() && !h.state().canvas_wants_frame() {
            break;
        }
        m.later.fetch_add(50_000, Ordering::SeqCst);
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.state().live_cells().is_empty(), "no cell is drawn out on the new map: {:?}", h.state().live_cells());
    assert!(!h.state().canvas_wants_frame(), "the canvas stops asking for frames");
}

/// #328 PR 3b1 (E10): with wet tails on (off in the editor; turned on here through the hook)
/// sealed land strokes get a final revision, and the tail lane takes it after pen-up with
/// the pen up (not only while a stroke is drawn): it is published and the stroke commits.
#[test]
fn gpu_pen_up_leads_to_a_tail_take() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_pen_up_leads_to_a_tail_take") else { return };
    h.state_mut().set_wet_tails_override(Some(true));
    h.step();
    assert!(h.state().session().wet_tails(), "wet tails are off");
    let at = pen_down(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0));
    let taken = h.state().engine_lane_counts().taken[0];
    pen_up(&mut h, at);
    until_committed(&mut h);
    let counts = h.state().engine_lane_counts();
    assert!(counts.taken[0] > taken, "no tail take after pen-up: {counts:?}");
    assert!(counts.finals_published >= 1, "the stroke's final was not published: {counts:?}");
}

/// #592: with wet tails on, the look of the land a stroke painted, missing when that stroke
/// commits, is derived with nothing else pending and while the next stroke's pen is down.
#[test]
fn gpu_the_painted_lands_look_is_derived_under_the_next_pen() {
    let mut m = Machine::new();
    let Some(mut h) = triangle(&mut m, "gpu_the_painted_lands_look_is_derived_under_the_next_pen") else { return };
    h.state_mut().set_wet_tails_override(Some(true));
    h.step();
    let at = pen_down(&mut h, &wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0));
    let bulk = h.state().engine_lane_counts().taken[1];
    pen_up(&mut h, at);
    for _ in 0..200 {
        if h.state().engine_lane_counts().taken[1] > bulk {
            break;
        }
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
    }
    assert!(h.state().engine_lane_counts().taken[1] > bulk, "the stroke's stored result was never taken");
    // Its stored result is being computed. No thread starts for the next bulk batches, its look's
    // while its commit is written and once it is: the stroke commits without it.
    h.state().engine_lane_spawn_fails().store(2, Ordering::SeqCst);
    for _ in 0..200 {
        if h.state().session().pending().next().is_none() {
            break;
        }
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
    }
    assert!(h.state().session().pending().next().is_none(), "the stroke did not commit");
    let land = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Painted { .. })).unwrap().id();
    assert_eq!(h.state().engine_lane_counts().unstarted, 2, "the look's batch started");
    assert!(h.state().session().look_state(land) != Some(LookState::Ready), "the look was derived before the commit");
    let warmed = h.state().engine_lane_counts().warm_looks;
    let at = pen_down(&mut h, &wave([-100.0, -250.0], [150.0, -400.0], 12, 20.0));
    for _ in 0..200 {
        if h.state().session().look_state(land) == Some(LookState::Ready) {
            break;
        }
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
    }
    assert!(h.state().session().pending().any(|(_, s)| s == TxState::Open), "the pen is up");
    let counts = h.state().engine_lane_counts();
    assert!(counts.warm_looks > warmed, "no look was taken under the pen: {counts:?}");
    assert_eq!(h.state().session().look_state(land), Some(LookState::Ready), "the look was not derived under the pen");
    pen_up(&mut h, at);
    until_committed(&mut h);
}
