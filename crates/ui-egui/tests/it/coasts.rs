//! Coast treatments on the canvas (R5 CO1b B2 step 5a-ii): worked out on a worker the frame
//! never waits for, drawn at rest as `render` draws the whole list, covered or erased under a wet
//! stroke, and said when they are left out (rule 15) or refused (rule 21).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, InOrder, LeaveOut, Lod, NoProgress, Output, Partition, Pixels, Target, View, Work, build_display_list,
    build_display_list_leaving_out,
};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::Scene;
use fantasymapcraft_ui_egui::canvas::brush::Brush;

use crate::{
    CMD, Machine, against_drawing, click, fill_triangle_by_clicks, gpu, new_world, open_sizes, paint_land, press, scene_of, set_up, tab, until_committed,
    until_drawn, until_settled, until_tiles_settled, wave, without_coast_table,
};

/// What the status line says while a new view's tiles are drawn without a treatment still being
/// worked out.
const STILL: &str = "Coast ripples are still being worked out";
/// What the status line and the canvas's name say of a refused treatment.
const LEFT_OUT: &str = "Coast ripples and shallows are left out around 1 land area";
/// What they say while a Land or Sea brush is in hand in a look with a coast table.
const AT_PEN_UP: &str = "ripples and shallows are redrawn when the pen lifts";
/// And where the canvas cannot take the old ones away under the stroke.
const SHOW_THROUGH: &str = "until then the old ones may show through the stroke";

/// Everything drawn but the coast treatments.
fn no_treatments() -> LeaveOut {
    let mut leave = LeaveOut::NOTHING;
    leave.coast_treatments = true;
    leave
}

/// Generated here, independent of user files: a detailed island whose grow reservation
/// is several times the steps its finished treatment is charged (#649: such land lost its
/// ripples when it was opened or after a River stroke cut its coast).
#[test]
fn a_detailed_coasts_ripples_survive_a_river_an_edit_zoom_and_reopen() {
    a_detailed_coasts_ripples_survive(false);
}

/// The same with the land drawn rough: its ripples then come from its rough edge, as the export's do.
#[test]
fn a_detailed_rough_coasts_ripples_survive_a_river_an_edit_zoom_and_reopen() {
    a_detailed_coasts_ripples_survive(true);
}

fn a_detailed_coasts_ripples_survive(rough: bool) {
    let m = Machine::new();
    let mut h = m.editor();
    let mut recipe = h.state().start_recipe(fantasymapcraft_doc::MapKind::World);
    recipe.half_extent_mu = 1024;
    recipe.map_seed = 17;
    if let fantasymapcraft_ui_egui::StartLand::Generated(g) = &mut recipe.land {
        g.detail = 10;
        g.land_seed = 31;
        g.landmasses = 8;
        g.roughness = 1.0;
        g.land_share = 0.6;
    }
    h.state_mut().start_map(recipe);
    until_committed(&mut h);
    set_up(&mut h);
    let save = |h: &mut Harness<'_, Editor>| {
        m.answers.push("coast.fmap");
        press(h, CMD | Modifiers::SHIFT, Key::S);
        crate::written(h);
        assert!(h.state_mut().request_quit());
    };
    save(&mut h);
    drop(h);
    let mut h = m.editor();
    h.state_mut().open_path("coast.fmap");
    crate::written(&mut h);
    h.state_mut().set_rough_canvas(rough);
    h.state_mut().keep_canvas_tile_copies(true);
    until_drawn(&mut h);
    let land = h.state().canvas_coast_state().1[0];
    let area = |h: &Harness<'_, Editor>| {
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = h.state().session().map().unwrap().object(land).unwrap().payload() else {
            panic!("the generated land")
        };
        painted.outline.to_region()
    };
    let before = area(&h);
    // Inspect an unchanged stretch of coast, away from the river mouth, in the actual CPU tiles.
    let far = before.rings().flat_map(|r| r.points()).min_by_key(|p| p.x).unwrap();
    let coast = [far.x as f64 / QUANTA_PER_MU as f64, far.y as f64 / QUANTA_PER_MU as f64];
    // The mouth: in the sea off the land's other end, whatever land the generator makes.
    let mouth = before.rings().flat_map(|r| r.points()).max_by_key(|p| p.x).unwrap();
    let [x, y] = [mouth.x as f64 / QUANTA_PER_MU as f64, mouth.y as f64 / QUANTA_PER_MU as f64];
    let check = |h: &mut Harness<'_, Editor>, when: &str| {
        until_committed(h);
        until_drawn(h);
        assert!(h.state().canvas_coast_state().1.contains(&land), "the current land's treatment is retained");
        assert!(h.state().canvas_coast_bytes() <= h.state().canvas_allowance() / 2, "the treatment keeps its memory share");
        assert_eq!(saying(h, LEFT_OUT).0, 0, "no treatment was refused");
        let (area, got) = h.state().canvas_tile_at(coast).expect("the coast's tile is drawn");
        let s = h.state().session();
        let (map, view) = s.view();
        let scene = scene_of(s, map.unwrap(), view);
        let [want, bare] = if rough {
            assert_eq!(h.state().canvas_edge_state(land), Some(true), "{when}: the land is drawn rough");
            let look = s.look().unwrap();
            let mut plain = look.clone();
            plain.styles.values_mut().for_each(|style| style.coast = None);
            [look, &plain].map(|look| crate::edges::drawn_in(h, look, area, [got.width(), got.height()], false))
        } else {
            [None, Some(no_treatments())].map(|leave| drawn_by_render_sized(scene, area, got.width(), got.height(), leave))
        };
        assert!(want.rgba() != bare.rgba(), "{when}: this tile contains coast treatment ink");
        let worst = got.rgba().iter().zip(want.rgba()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        let wrong =
            got.rgba().as_chunks::<4>().0.iter().zip(want.rgba().as_chunks::<4>().0).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1)).count();
        assert_eq!(wrong, 0, "{when}: the canvas draws every ripple as the reference does (worst {worst})");
    };
    check(&mut h, "opened");
    tab(&mut h, "Water");
    click(&mut h, "Paint river, tool");
    crate::drag(&mut h, &wave([x + 30.0, y], [x - 400.0, y], 40, 10.0), |_| false);
    until_committed(&mut h);
    assert!(area(&h).twice_area() < before.twice_area(), "the River stroke cut the land");
    check(&mut h, "river");
    h.state_mut().canvas_look_at(Some(([coast[0] + 30.0, coast[1] + 20.0], 1.0)));
    check(&mut h, "zoomed and panned");
    h.state_mut().undo();
    check(&mut h, "undo");
    assert_eq!(area(&h), before, "undo restores the land and its treatment");
    tab(&mut h, "Land");
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    crate::drag(&mut h, &wave([coast[0] - 60.0, coast[1]], [coast[0] + 60.0, coast[1]], 40, 5.0), |_| false);
    check(&mut h, "sea edit");
    assert!(area(&h).twice_area() < before.twice_area(), "painting sea changes the coast again");
    save(&mut h);
    drop(h);
    let mut h = m.editor();
    h.state_mut().open_path("coast.fmap");
    crate::written(&mut h);
    h.state_mut().set_rough_canvas(rough);
    h.state_mut().keep_canvas_tile_copies(true);
    h.state_mut().canvas_look_at(Some((coast, 1.0)));
    check(&mut h, "reopen");
}

/// The labels holding `text` but the live region's, and whether one is the canvas's name.
fn saying(h: &Harness<'_, Editor>, text: &str) -> (usize, bool) {
    let labels: Vec<String> = h
        .query_all_by_label_contains(text)
        .filter(|n| n.accesskit_node().live() != egui::accesskit::Live::Polite)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    (labels.len(), labels.iter().any(|l| l.starts_with("Map canvas")))
}

/// `render`'s drawing of `scene`'s `area` from the whole list (`None`) or what `leave` leaves of
/// it, every coast treatment worked out in the build (as an export does).
fn drawn_by_render(scene: Scene<'_>, area: GridRect, leave: Option<LeaveOut>) -> Pixels {
    use fantasymapcraft_ui_egui::canvas::TILE;
    drawn_by_render_sized(scene, area, TILE, TILE, leave)
}

/// [`drawn_by_render`] at `width` × `height` pixels, refitted for a screen (R5 CO2c) as the canvas is.
fn drawn_by_render_sized(scene: Scene<'_>, area: GridRect, width: u32, height: u32, leave: Option<LeaveOut>) -> Pixels {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: scene.view, map: scene.map, packs: scene.packs, fonts: scene.fonts, workers: &InOrder };
    let built = match leave {
        None => build_display_list(view, scene.look, Lod::FULL, area, &Partition::none(), &mut work),
        Some(leave) => build_display_list_leaving_out(view, scene.look, leave, Lod::FULL, area, &Partition::none(), &mut work),
    }
    .unwrap();
    let pixel = fantasymapcraft_base::Quanta((area.max().x - area.min().x) / i64::from(width));
    let list = fantasymapcraft_derive::refit_list(built.list, area, pixel, scene.map, &mut work).unwrap();
    match fantasymapcraft_render::CpuBackend.render(&list, Target::raster(area, width, height).unwrap(), &cancel, &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("a raster"),
    }
}

/// The GPU canvas at rest draws the coast treatments: its picture equals `render`'s drawing of the
/// whole list, ripples and shallows included, within 1 per channel, tile by tile; and the
/// treatment shows (the list without it differs). On main the canvas left them out.
#[test]
fn gpu_the_canvas_at_rest_equals_render_of_the_whole_list_ripples_included() {
    let Some(device) = gpu("gpu_the_canvas_at_rest_equals_render_of_the_whole_list_ripples_included") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_coast_bytes() > 0, "the triangle's treatment is kept");
    let p = h.state().canvas_picture().expect("the GPU canvas shows a picture").unwrap();
    assert!(p.warp.is_none() && p.complete, "shown texel for texel, whole");
    let (off, inked) = against_drawing(&h, &p, |scene, area| drawn_by_render(scene, area, None));
    assert!(inked > p.pixels.rgba().len() / 8, "the area shows the map ({inked} pixels inked)");
    assert_eq!(off, 0, "{off} pixels differ by more than 1 from render's drawing of the whole list");
    let (without, _) = against_drawing(&h, &p, |scene, area| drawn_by_render(scene, area, Some(no_treatments())));
    assert!(without > 500, "the treatment is drawn: {without} pixels differ from the list without it");
}

/// Under a wet Sea stroke cutting a bay across the coast, the coast's water line, ripples and
/// shallows are erased with the land (they go with the painted layer's items in the split, R5
/// CO1b B2 step 5a-ii): inside the stroke's coverage the pen-up frame is the sea as it is with no
/// land at all, within 3 per channel. On main the water line floated in the bay until pen-up.
#[test]
fn gpu_a_wet_sea_stroke_across_the_coast_leaves_no_water_line_ink_inside_its_coverage() {
    let Some(device) = gpu("gpu_a_wet_sea_stroke_across_the_coast_leaves_no_water_line_ink_inside_its_coverage") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert!(h.state().canvas_coast_bytes() > 0, "the triangle's treatment is drawn");
    let rest = h.state().canvas_picture().unwrap().unwrap();
    tab(&mut h, "Land");
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    assert_eq!(h.state().brush(), Some(Brush::Sea));
    let reach = h.state().brush_width().unwrap() / 4.0;
    h.state_mut().record_canvas_frames(true);
    // Recording starts the GPU canvas's tiles afresh; they are drawn off the frame, so wait for
    // them before the stroke, as the other recording tests do.
    until_drawn(&mut h);
    h.state_mut().check_canvas_frames(true);
    // Across the triangle's top edge (y = -300), from the sea into the land.
    let path = wave([-10.0, -440.0], [10.0, -200.0], 16, 6.0);
    let wet = paint_land(&mut h, &path, |_| {}).expect("the pen-up frame is composited");
    h.state_mut().check_canvas_frames(false);
    until_committed(&mut h);
    until_drawn(&mut h);
    // The sea with no land: the land layer hidden takes its water line and treatment with it.
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.land", "on": false }));
    until_committed(&mut h);
    let (w, ht, q) = (i64::from(wet.got.width()), i64::from(wet.got.height()), i64::from(wet.q));
    let [ox, oy] = wet.origin;
    assert_eq!(rest.area.min(), GridPoint::new(ox * q, oy * q), "the frame at rest and the wet one show the same view");
    let area = GridRect::new(GridPoint::new(ox * q, oy * q), GridPoint::new((ox + w) * q, (oy + ht) * q));
    let s = h.state().session();
    let (Some(map), view) = s.view() else { panic!("no map") };
    let (bare, _) = fantasymapcraft_ui_egui::canvas::draw(scene_of(s, map, view), h.state().rough_canvas(), area, wet.got.width(), wet.got.height()).unwrap();
    // A pixel's centre in map units, and the square of its distance to the stroke's path.
    let at = |x: i64, y: i64| [((ox + x) * q + q / 2) as f64 / QUANTA_PER_MU as f64, ((oy + y) * q + q / 2) as f64 / QUANTA_PER_MU as f64];
    let to_path = |p: [f64; 2]| {
        path.windows(2)
            .map(|s| {
                let (a, b) = (s[0], s[1]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
                ex * ex + ey * ey
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (mut core, mut changed, mut off, mut worst) = (0, 0, 0, 0);
    let rows = wet.got.rgba().chunks(4).zip(bare.rgba().chunks(4)).zip(rest.pixels.rgba().chunks(4));
    for (i, ((got, want), was)) in rows.enumerate() {
        let (x, y) = (i as i64 % w, i as i64 / w);
        if to_path(at(x, y)) > reach * reach {
            continue;
        }
        core += 1;
        changed += usize::from(was.iter().zip(want).any(|(a, b)| a.abs_diff(*b) > 3));
        let d = got.iter().zip(want).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        off += usize::from(d > 3);
        worst = worst.max(d);
    }
    assert!(core > 200 && changed > core / 4, "the stroke's coverage crosses the land and its coast ({changed} of {core} pixels were land or its ink)");
    assert_eq!(off, 0, "{off} of {core} pixels under the wet stroke keep the coast's ink (worst {worst})");
}

/// A frame never waits for a coast treatment: with the worker held, frames go on, and past the
/// wait a new view's tiles are drawn without the treatment and say so (the status line and the
/// canvas's name); released, the tiles are drawn again with it and the note goes. A frame that
/// waited would hold until the watchdog's deadline let the worker go.
#[test]
fn the_frame_does_not_wait_for_a_coast_treatment() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_drawn(&mut h);
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    let overran = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (hold, overran) = (Arc::clone(&hold), Arc::clone(&overran));
        std::thread::spawn(move || {
            for _ in 0..600 {
                if !hold.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            overran.store(true, Ordering::SeqCst);
            hold.store(false, Ordering::SeqCst);
        })
    };
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let builds = h.state().canvas_builds();
    // Past the wait on the host's clock (each frame reads it), then until the tiles, drawn off
    // the frame, are done.
    for _ in 0..40 {
        h.step();
    }
    until_tiles_settled(&mut h);
    assert_eq!(h.state().canvas_coast_bytes(), 0, "the treatment is still held");
    assert!(h.state().canvas_builds() > builds, "the new view's tiles are drawn without it");
    assert_eq!(saying(&h, STILL), (2, true), "the status line and the canvas's name say so");
    hold.store(false, Ordering::SeqCst);
    watchdog.join().unwrap();
    assert!(!overran.load(Ordering::SeqCst), "no frame waited for the treatment");
    let without = h.state().canvas_builds();
    until_drawn(&mut h);
    assert!(h.state().canvas_coast_bytes() > 0, "the treatment arrived");
    assert!(h.state().canvas_builds() > without, "the tiles drawn without it are drawn again");
    assert_eq!(saying(&h, STILL).0, 0, "and the note goes");
}

/// #673: while a land's treatment is worked out (its worker held), the working memory it is
/// allowed is in the session's ledger, with the canvas's caches, beside what it keeps; once the
/// worker has ended it is gone from it, and only the treatment kept stays.
#[test]
fn a_running_treatments_allowance_is_in_the_sessions_ledger_until_it_ends() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_drawn(&mut h);
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    for _ in 0..4 {
        h.step();
    }
    let working = h.state().canvas_coast_working();
    let caches = h.state().session().memory().caches;
    assert!(working > 0 && h.state().canvas_coast_bytes() == 0, "a worker is under way, nothing kept yet");
    assert!(caches >= working, "the ledger counts what it may hold: {caches} of {working}");
    hold.store(false, Ordering::SeqCst);
    until_drawn(&mut h);
    let caches = h.state().session().memory().caches;
    assert!(h.state().canvas_coast_working() == 0 && h.state().canvas_coast_bytes() > 0, "ended, its treatment kept");
    assert!(caches < working, "and its allowance gone from the ledger: {caches}, {working} while it ran");
}

/// A treatment refused (past the canvas's steps) is drawn without, said in the status line and
/// the canvas's name, and announced once through the live region: not again while the land
/// stays refused, through another view.
#[test]
fn a_refused_coast_treatment_is_said_and_announced_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().set_coast_steps(1_000);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(saying(&h, LEFT_OUT), (2, true), "the status line and the canvas's name say so");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with(LEFT_OUT) && said.contains("too large"), "announced: {said}");
    // Something else said, then another view of the same land: the refusal is not said again.
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(!h.state().said().unwrap_or_default().contains(LEFT_OUT), "announced once: {:?}", h.state().said());
    assert_eq!(saying(&h, LEFT_OUT).0, 2, "and still said where it is read");
}

/// Rule 15: while a Land or Sea brush is in hand in a look whose land has a coast table, the
/// status line and the canvas's name say the ripples are redrawn when the pen lifts (a wet stroke
/// covers or erases them); with another tool, or a look without a coast table, nothing is said.
#[test]
fn painting_land_says_the_ripples_are_redrawn_when_the_pen_lifts() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.run_steps(2);
    assert_eq!(saying(&h, AT_PEN_UP).0, 0, "nothing while selecting");
    press(&mut h, Modifiers::NONE, Key::B);
    assert_eq!(h.state().brush(), Some(Brush::Land));
    h.run_steps(2);
    assert_eq!(saying(&h, AT_PEN_UP), (2, true), "the status line and the canvas's name say so");
    assert_eq!(saying(&h, SHOW_THROUGH).0, 0, "one land layer: the old ripples are taken away under the pen");
    // Land in a second layer as opaque as the first is drawn with it, and nothing shows through. Where one is not, its water line and
    // ripples can lie between, and the canvas says the old ones may show through until the pen lifts (review, finding 6).
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300, -300], [300, -300], [0, 300]]] }));
    until_committed(&mut h);
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.land", "name": "More land" }));
    until_committed(&mut h);
    let core = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().clone();
    let empty = core.nodes.iter().find(|n| n.objects().is_empty() && matches!(n.kind, fantasymapcraft_doc::NodeKind::Layer { .. })).unwrap().id.0.raw();
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[400, -420], [600, -420], [600, -200], [400, -200]]], "layer": empty }));
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(saying(&h, SHOW_THROUGH).0, 0, "two opaque layers with land are drawn as one");
    h.state_mut().run("layer.set_opacity", serde_json::json!({ "layer": empty, "opacity": 50 }));
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(saying(&h, SHOW_THROUGH), (2, true), "one seen through: may show through, said in both");
    without_coast_table(&m, &mut h);
    assert_eq!(saying(&h, AT_PEN_UP).0, 0, "a look without a coast table says nothing");
    // A City map's look has no coast table for its land: nothing is said there either.
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "City");
    click(&mut h, "Start");
    set_up(&mut h);
    assert!(h.state().session().map().is_some_and(|m| m.kind() == fantasymapcraft_doc::MapKind::City), "a City map is open");
    press(&mut h, Modifiers::NONE, Key::B);
    h.run_steps(2);
    assert_eq!(saying(&h, AT_PEN_UP).0, 0, "a City map says nothing");
}

/// Review, finding 2: under a tight memory budget (6 MiB, as the GPU tests of land under one use)
/// a look with a coast table keeps its treatments within half the canvas's cache allowance: the
/// triangle's is refused for want of room and drawn without, said in the status line and the
/// canvas's name and announced once, and the tiles keep their room: as many are drawn as in the
/// look without the table, what they draw the map without the treatment where it lies.
#[test]
fn gpu_under_a_tight_budget_the_treatment_keeps_to_half_the_allowance_and_leaves_the_tiles_their_room() {
    let Some(device) = gpu("gpu_under_a_tight_budget_the_treatment_keeps_to_half_the_allowance_and_leaves_the_tiles_their_room") else { return };
    let editor = |m: &mut Machine| {
        m.gpu = Some(device.clone());
        m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(6 << 20), history_cap: 1 << 20, ..Default::default() };
    };
    let mut plain = Machine::new();
    editor(&mut plain);
    let mut h = plain.editor();
    new_world(&mut h);
    without_coast_table(&plain, &mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_settled(&mut h);
    let plain_tiles = h.state().canvas_tiles();
    drop(h);

    let mut m = Machine::new();
    editor(&mut m);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_settled(&mut h);
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    let (bytes, allowance) = (h.state().canvas_coast_bytes(), h.state().canvas_allowance());
    assert!(bytes <= allowance / 2, "the treatments keep to half the allowance: {bytes} of {allowance}");
    assert_eq!(saying(&h, LEFT_OUT), (2, true), "refused for room, said in the status line and the canvas's name ({bytes} of {allowance})");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with(LEFT_OUT) && said.contains("memory"), "announced: {said}");
    assert!(h.state().canvas_tiles() >= plain_tiles, "the tiles keep their room: {} tiles drawn, {plain_tiles} without the table", h.state().canvas_tiles());
    // Held to its tiles' own drawings (see `against_render`): the paper's translucent marks stack,
    // and a tile's edge can round them a step from a whole drawing's (#326).
    let p = h.state().canvas_picture().unwrap().unwrap();
    let want = super::tiled_drawing(&h, &p, |scene, area| {
        let side = fantasymapcraft_ui_egui::canvas::TILE;
        drawn_by_render_sized(scene, area, side, side, Some(no_treatments()))
    });
    let wrong = p.pixels.rgba().chunks(4).zip(want.chunks(4)).filter(|(a, b)| a[3] > 0 && a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1)).count();
    assert_eq!(wrong, 0, "what is drawn is the map without the treatment where it lies");
    // Another view of the same land: not announced again.
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.state_mut().run("layer.set_visible", serde_json::json!({ "core": "world.paper", "on": false }));
    until_committed(&mut h);
    until_settled(&mut h);
    assert!(!h.state().said().unwrap_or_default().contains(LEFT_OUT), "announced once: {:?}", h.state().said());
    assert!(h.state().canvas_coast_bytes() <= h.state().canvas_allowance() / 2);
    assert_eq!(saying(&h, LEFT_OUT).0, 2, "and still said where it is read");
}

/// Review, finding 3: edits, undo and redo of the land while its treatment is kept and while one
/// is being worked out (held) never leave the canvas showing a treatment of another outline: at
/// rest after each, the picture is `render`'s drawing of the whole list, ripples included.
#[test]
fn gpu_edits_undo_and_redo_while_a_treatment_is_kept_or_worked_out_end_with_the_lands_own() {
    let Some(device) = gpu("gpu_edits_undo_and_redo_while_a_treatment_is_kept_or_worked_out_end_with_the_lands_own") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = Vec2::new(900.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    let at_rest = |h: &mut Harness<'_, Editor>, when: &str| {
        until_committed(h);
        until_drawn(h);
        assert!(h.state().canvas_coast_bytes() > 0, "{when}: a treatment is kept");
        let p = h.state().canvas_picture().unwrap().unwrap();
        assert!(p.complete, "{when}: whole");
        let (off, _) = against_drawing(h, &p, |scene, area| drawn_by_render(scene, area, None));
        assert_eq!(off, 0, "{when}: {off} pixels differ from render's drawing of the whole list");
    };
    let grow = |h: &mut Harness<'_, Editor>| {
        h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[150, -420], [380, -420], [380, -200], [150, -200]]] }));
    };
    // While kept: an edit, its undo and its redo.
    grow(&mut h);
    at_rest(&mut h, "an edit");
    h.state_mut().undo();
    at_rest(&mut h, "undone");
    h.state_mut().redo();
    at_rest(&mut h, "redone");
    // While one is worked out: each edit lands while the worker is held on the previous one.
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(4);
    h.state_mut().redo();
    until_committed(&mut h);
    h.run_steps(4);
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(4);
    hold.store(false, Ordering::SeqCst);
    at_rest(&mut h, "undo, redo and undo while one was worked out");
}

/// Puts a land square in a new layer of the land core layer (each layer's land its own object)
/// at `x`, `y` (map units, `side` across), committed; its id.
fn land_in_new_layer(h: &mut Harness<'_, Editor>, name: &str, [x, y]: [f64; 2], side: f64) -> fantasymapcraft_base::ObjectId {
    let objects = |h: &Harness<'_, Editor>| -> Vec<fantasymapcraft_base::ObjectId> {
        let map = h.state().session().map().unwrap().clone();
        map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect()
    };
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.land", "name": name }));
    until_committed(h);
    let map = h.state().session().map().unwrap().clone();
    let core = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap();
    let layer = core.nodes.iter().find(|n| n.name == name).unwrap().id.0.raw();
    let before = objects(h);
    let ring = [[x, y], [x + side, y], [x + side, y + side], [x, y + side]];
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [ring], "layer": layer }));
    until_committed(h);
    objects(h).into_iter().find(|o| !before.contains(o)).expect("a new land object")
}

/// Review of 5a-ii, verify nit 1 (finding 5): treatments arriving for lands a view was drawn
/// without are drawn in one redraw. With the worker held between lands, the first arrival is not
/// redrawn before `COAST_WAIT_MS` on the host's clock while the second is still worked out, is
/// redrawn once it has passed, and the last arrival is redrawn at once.
#[test]
fn arrivals_are_redrawn_once_the_wait_passes_or_the_last_arrives() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_drawn(&mut h);
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    land_in_new_layer(&mut h, "West", [-400.0, -100.0], 200.0);
    land_in_new_layer(&mut h, "East", [200.0, -100.0], 200.0);
    // Past the wait: the view is drawn without both. The tile lane first ends the work under way
    // (an aged sheet's marks can outlast a few frames), so the frames past the wait send the
    // batch that leaves both out.
    assert!(h.state_mut().wait_for_canvas_tiles(Duration::from_secs(120)), "the tile lane ended its work");
    m.later.fetch_add(1_000_000, Ordering::SeqCst);
    h.run_steps(4);
    let (start, kept) = h.state().canvas_coast_state();
    assert!(kept.is_empty(), "both held");
    // The first arrives; the worker is held again before the second starts.
    hold.store(false, Ordering::SeqCst);
    assert!(h.state_mut().wait_for_coast_worker(Duration::from_secs(120)), "the first arrived");
    hold.store(true, Ordering::SeqCst);
    h.step();
    let (generation, kept) = h.state().canvas_coast_state();
    assert!(kept.len() == 1 && generation == start, "not redrawn before the wait passes ({generation}, from {start})");
    m.later.fetch_add((fantasymapcraft_ui_egui::canvas::COAST_WAIT_MS * 1000.0) as u64, Ordering::SeqCst);
    h.step();
    assert_eq!(h.state().canvas_coast_state().0, start + 1, "redrawn once the wait passed");
    // The last arrives: redrawn at once, the clock not moved on.
    hold.store(false, Ordering::SeqCst);
    assert!(h.state_mut().wait_for_coast_worker(Duration::from_secs(120)), "the last arrived");
    h.step();
    let (generation, kept) = h.state().canvas_coast_state();
    assert!(kept.len() == 2 && generation == start + 2, "redrawn at once on the last arrival ({generation}, from {start})");
}

/// Review of 5a-ii (finding 5): the worker takes a land whose treatment can draw on screen
/// before one first in drawing order that cannot. Zoomed in on one of two lands, with the
/// other's treatment held, a look whose coast table differs stops it; the next worked out is the
/// land on screen.
#[test]
fn the_land_on_screen_is_worked_out_first() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::naming_no_look(&m, &mut h);
    until_drawn(&mut h);
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    let west = land_in_new_layer(&mut h, "West", [-900.0, -100.0], 200.0);
    let east = land_in_new_layer(&mut h, "East", [500.0, -100.0], 200.0);
    let look = h.state().session().look().unwrap().clone();
    let first = fantasymapcraft_derive::coast_lands(h.state().session().map().unwrap(), &look)[0].id;
    let (off, on, at) = if first == west { (west, east, [600.0, 0.0]) } else { (east, west, [-800.0, 0.0]) };
    for _ in 0..6 {
        let s = h.state().screen_of(at);
        crate::wheel(&mut h, s, 1.0);
    }
    let mut other = look;
    for style in other.styles.values_mut() {
        if let Some(c) = style.coast.as_mut() {
            c.smoothing *= 0.5;
        }
    }
    h.state_mut().use_look(other);
    h.step();
    // The next one starts, held, once the one stopped has ended (#649).
    h.state_mut().wait_for_coast_worker(Duration::from_secs(1));
    h.step();
    hold.store(false, Ordering::SeqCst);
    assert!(h.state_mut().wait_for_coast_worker(Duration::from_secs(120)), "one arrived");
    assert_eq!(h.state().canvas_coast_state().1, vec![on], "the land on screen first ({off:?} comes first in drawing order)");
}

/// #660 review P2: the wait for a coast treatment is the stored view's, not each scale
/// candidate's: with the worker held past the wait, a symbol scale dragged on and on still has
/// its tiles drawn.
#[test]
fn a_scale_drag_is_drawn_while_a_coast_treatment_is_held() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    until_drawn(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    h.run_steps(2);
    let hold = h.state().coast_treatment_hold();
    hold.store(true, Ordering::SeqCst);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[150, -420], [380, -420], [380, -200], [150, -200]]] }));
    until_committed(&mut h);
    for _ in 0..40 {
        h.step();
    }
    until_tiles_settled(&mut h);
    let held = |h: &Harness<'_, Editor>| h.state().canvas_coast_state().1.len();
    let kept = held(&h);
    let builds = h.state().canvas_builds();
    // Pressed on the field, then moved back and forth: each change is a fresh candidate.
    open_sizes(&mut h);
    let from = h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Symbol scale").rect().center();
    h.event(egui::Event::PointerMoved(from));
    h.step();
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    let mut drawn = false;
    for i in 0..400 {
        let by = if i % 2 == 0 { -60.0 } else { -30.0 };
        h.event(egui::Event::PointerMoved(from + egui::vec2(by, 0.0)));
        h.step();
        if h.state().canvas_builds() > builds {
            drawn = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h.state().candidate_drawn(), "the drag's scale is drawn");
    assert!(drawn, "the dragged scale's tiles are drawn while the treatment is held");
    assert_eq!(held(&h), kept, "the treatment is still held");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    hold.store(false, Ordering::SeqCst);
    h.run_steps(2);
}
