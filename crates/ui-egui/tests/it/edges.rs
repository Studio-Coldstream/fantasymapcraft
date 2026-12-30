//! Rough edges on the canvas (#328 PR 4a): worked out on the edge lane, never by a list; drawn at
//! rest as the export draws them; flat while worked out, never an older land's edge; a land past
//! the edge's budget flat and said; an edge arriving redraws only the tiles it meets.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{
    Backend, Brushes, Budget, CancelToken, InOrder, Lod, NoProgress, Output, Partition, Pixels, Target, View, Work, build_display_list, build_painted_list,
    pinned_packs, refit_list,
};
use fantasymapcraft_doc::{NodeKind, PaintedKind, Payload};
use fantasymapcraft_geom::{BooleanBudget, GridRect};
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, drag, new_world, tab, until_committed, until_drawn, until_tiles_settled, wave};

/// A World map drawn rough, its coast's ripples with it, with tile copies kept.
fn rough_canvas(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    h
}

/// A point of the map at `fx`, `fy` of its extent, in map units.
fn at(h: &Harness<'_, Editor>, fx: f64, fy: f64) -> [f64; 2] {
    let e = h.state().session().map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (e.min().to_mu(), e.max().to_mu());
    [x0.0 + (x1.0 - x0.0) * fx, y0.0 + (y1.0 - y0.0) * fy]
}

/// Paints a Land stroke from `a` to `b` (fractions of the map's extent), committed.
fn paint(h: &mut Harness<'_, Editor>, a: [f64; 2], b: [f64; 2]) {
    let (a, b) = (at(h, a[0], a[1]), at(h, b[0], b[1]));
    tab(h, "Land");
    h.get_by_label_contains("Land brush, tool").click();
    h.run_steps(2);
    drag(h, &wave(a, b, 24, 4.0), |_| false);
    until_committed(h);
}

/// The map's first land region and a point of its stored coast (its leftmost vertex).
fn land(h: &Harness<'_, Editor>) -> (ObjectId, [f64; 2]) {
    let map = h.state().session().map().unwrap();
    let ids = map.layers().iter().flat_map(|c| c.nodes.iter()).flat_map(|n| match &n.kind {
        NodeKind::Layer { objects } => objects.clone(),
        _ => Vec::new(),
    });
    for id in ids {
        if let Payload::Painted { kind: PaintedKind::Region, painted } = map.object(id).unwrap().payload() {
            let far = painted.outline.to_region().rings().flat_map(|r| r.points().to_vec()).min_by_key(|p| p.x).unwrap();
            return (id, [far.x as f64 / QUANTA_PER_MU as f64, far.y as f64 / QUANTA_PER_MU as f64]);
        }
    }
    panic!("no land region")
}

/// `area` of the session's map drawn `width` × `height` as the export draws it (the painted list,
/// every edge rough; `flat`: the flat list instead), refitted for a screen as the canvas is.
fn drawn(h: &Harness<'_, Editor>, area: GridRect, width: u32, height: u32, flat: bool) -> Pixels {
    drawn_in(h, h.state().session().look().unwrap(), area, [width, height], flat)
}

/// [`drawn`] in `look`.
pub(crate) fn drawn_in(h: &Harness<'_, Editor>, look: &fantasymapcraft_pack::Look, area: GridRect, [width, height]: [u32; 2], flat: bool) -> Pixels {
    let s = h.state().session();
    let (map, view) = s.view();
    let map = map.unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let v = View { id: view, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let pinned = pinned_packs(map);
    let brushes = Brushes { packs: s.packs(), pinned: &pinned, edge_lod: fantasymapcraft_region::Lod::FULL, compose: BooleanBudget::default() };
    let built = if flat {
        build_display_list(v, look, Lod::FULL, area, &Partition::none(), &mut work)
    } else {
        build_painted_list(v, look, &brushes, Lod::FULL, area, &Partition::none(), &mut work)
    }
    .unwrap();
    let pixel = Quanta((area.max().x - area.min().x) / i64::from(width));
    let list = refit_list(built.list, area, pixel, map, &mut work).unwrap();
    match fantasymapcraft_render::CpuBackend.render(&list, Target::raster(area, width, height).unwrap(), &cancel, &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("a raster"),
    }
}

/// Pixels of `got` and `want` that differ by more than 1 in a channel.
fn off(got: &Pixels, want: &Pixels) -> usize {
    got.rgba().as_chunks::<4>().0.iter().zip(want.rgba().as_chunks::<4>().0).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1)).count()
}

/// The canvas's tile at the coast at `p`, compared with the export's drawing and the flat list's
/// of its area: (pixels off the export, pixels off the flat list).
fn against(h: &Harness<'_, Editor>, p: [f64; 2]) -> (usize, usize) {
    let (area, got) = h.state().canvas_tile_at(p).expect("the coast's tile is drawn");
    (off(&got, &drawn(h, area, got.width(), got.height(), false)), off(&got, &drawn(h, area, got.width(), got.height(), true)))
}

/// The pixels of the canvas's tiles at the first land's west coast and at `places` that are not as the export draws them.
pub(crate) fn against_export(h: &Harness<'_, Editor>, places: &[[f64; 2]]) -> usize {
    std::iter::once(land(h).1).chain(places.iter().copied()).map(|p| against(h, p).0).sum()
}

/// At rest the canvas draws a rough land as the export does, its water line and ripples from its
/// rough edge, pixel for pixel within 1 a channel,
/// and the land there is rough (the flat list differs); no list the canvas built, on the frame or
/// the tile lane, worked an edge out itself (`derive::LandUse::derived`).
#[test]
fn a_settled_rough_land_equals_the_export_and_no_canvas_list_derives_an_edge() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    paint(&mut h, [0.3, 0.4], [0.7, 0.4]);
    until_drawn(&mut h);
    let (id, coast) = land(&h);
    assert_eq!(h.state().canvas_edge_state(id), Some(true), "the land's edge is drawn rough");
    let (export, flat) = against(&h, coast);
    assert!(flat > 0, "the land is rough at the coast: the flat list differs");
    assert_eq!(export, 0, "the canvas at rest draws the land as the export does");
    assert_eq!(fantasymapcraft_ui_egui::canvas::edges_derived(), 0, "no canvas list worked an edge out");
}

/// While its edge is worked out a land is drawn flat, then rough once it arrives; edited while
/// its new edge is worked out, it is drawn flat again (as it is now), never with the edge of the
/// land before.
#[test]
fn an_edit_while_the_edge_is_worked_out_never_shows_the_old_edge() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    paint(&mut h, [0.3, 0.4], [0.7, 0.4]);
    until_drawn(&mut h);
    let (id, _) = land(&h);
    assert_eq!(h.state().canvas_edge_state(id), Some(true), "rough before the edit");
    h.state_mut().hold_canvas_edges(true);
    paint(&mut h, [0.3, 0.45], [0.7, 0.45]);
    until_tiles_settled(&mut h);
    let (now, coast) = land(&h);
    assert_eq!(now, id, "the stroke painted the same land");
    assert_eq!(h.state().canvas_edge_state(id), None, "its new edge is being worked out");
    let (_, flat) = against(&h, coast);
    assert_eq!(flat, 0, "meanwhile the land is drawn flat as it is now, not with its old edge");
    h.state_mut().hold_canvas_edges(false);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_edge_state(id), Some(true));
    let (export, flat) = against(&h, coast);
    assert!(export == 0 && flat > 0, "then rough, as the export draws it ({export} off the export)");
}

/// An edge arriving redraws the tiles that meet its land and keeps the others: some tiles on
/// screen are uploaded again, not all.
#[test]
fn an_edge_arriving_redraws_only_the_tiles_that_meet_it() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    h.state_mut().hold_canvas_edges(true);
    paint(&mut h, [0.08, 0.1], [0.2, 0.1]);
    until_tiles_settled(&mut h);
    let (id, _) = land(&h);
    assert_eq!(h.state().canvas_edge_state(id), None, "the edge is held back");
    let on_screen = h.state().canvas_tiles_on_screen() as u64;
    let before = h.state().canvas_uploads().uploaded;
    h.state_mut().hold_canvas_edges(false);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_edge_state(id), Some(true));
    let redrawn = h.state().canvas_uploads().uploaded - before;
    assert!(redrawn > 0 && redrawn < on_screen, "{redrawn} of {on_screen} tiles on screen drawn again");
}

/// A river meeting the sea almost along the shore cuts the coast's lines far from itself. Turning
/// it, and undoing that, changes tiles it comes nowhere near, so an edit draws every tile
/// again, not those near what it edits (#512).
#[test]
fn moving_a_slanted_river_redraws_the_far_tiles_its_cut_reaches() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-200, -300], [0, -300], [0, 300], [-200, 300]]] }));
    h.state_mut().run(
        "river.draw",
        serde_json::json!({ "steps": [[-3.7, -240], [0.5, -200]], "preset": { "amplitude": 0, "wavelength": 12, "mouth_width": 3, "taper": 0.5, "jaggedness": 0 } }),
    );
    until_committed(&mut h);
    let river = newest(&h);
    // Where the cut's line has come as far out as the outer ripple, far down the coast.
    let far = [9.0, -104.0];
    h.state_mut().canvas_look_at(Some((far, 16.0)));
    until_drawn(&mut h);
    let shown = |h: &Harness<'_, Editor>, when: &str| {
        let (area, got) = h.state().canvas_tile_at(far).expect("the far tile is drawn");
        assert_eq!(off(&got, &drawn(h, area, got.width(), got.height(), false)), 0, "{when}: the tile is as the export draws it");
        got
    };
    let cut = shown(&h, "drawn");
    h.state_mut().run("river.edit", serde_json::json!({ "id": river.raw(), "steps": [{ "move": { "index": 0, "x": -60, "y": -200 } }] }));
    until_committed(&mut h);
    until_drawn(&mut h);
    let whole = shown(&h, "moved");
    assert!(off(&cut, &whole) > 0, "the cut reached the tile, and no longer does");
    h.state_mut().undo();
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(off(&cut, &shown(&h, "undone")), 0, "and does again");
}

/// The map's newest object.
fn newest(h: &Harness<'_, Editor>) -> ObjectId {
    let map = h.state().session().map().unwrap();
    map.layers().iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().to_vec()).max().expect("an object")
}

/// A land past the edge's budget is drawn flat for good and the canvas says why.
#[test]
fn a_land_past_the_edge_budget_stays_flat_and_says_why() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    h.state_mut().set_canvas_edge_budget(fantasymapcraft_region::EdgeBudget { max_samples: 1, ..fantasymapcraft_region::EdgeBudget::default() });
    paint(&mut h, [0.3, 0.4], [0.7, 0.4]);
    until_drawn(&mut h);
    let (id, coast) = land(&h);
    assert_eq!(h.state().canvas_edge_state(id), Some(false), "its edge is refused");
    let (_, flat) = against(&h, coast);
    assert_eq!(flat, 0, "the land is drawn flat");
    assert!(h.query_all_by_label_contains("rough edge could not be drawn").next().is_some(), "and the canvas says why");
}

/// At pen-up the new land's tiles wait for its rough edge: nothing is drawn of it smooth, and
/// nothing is said; past the wait it is drawn smooth and that is said, until the edge arrives.
#[test]
fn a_strokes_tiles_wait_for_its_rough_edge_but_not_for_long() {
    const STILL: &str = "Some coasts are drawn smooth while their rough edges are worked out";
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    paint(&mut h, [0.3, 0.4], [0.7, 0.4]);
    until_drawn(&mut h);
    let (id, _) = land(&h);
    h.state_mut().hold_canvas_edges(true);
    let (a, b) = (at(&h, 0.3, 0.45), at(&h, 0.7, 0.45));
    drag(&mut h, &wave(a, b, 24, 4.0), |_| false);
    // Until the canvas draws from a view with the stroke in it.
    for _ in 0..600 {
        if h.state().canvas_edge_state(id).is_none() {
            break;
        }
        assert!(h.state_mut().wait_for_engine(std::time::Duration::from_secs(120)));
        h.step();
    }
    assert_eq!(h.state().canvas_edge_state(id), None, "the stroke's land waits for its edge");
    let wait = std::time::Duration::from_secs(120);
    assert!(h.state_mut().wait_for_canvas_tiles(wait));
    let builds = h.state().canvas_builds();
    // As often as a tile asked for would need to be drawn and taken.
    for _ in 0..4 {
        h.step();
        assert!(h.state_mut().wait_for_canvas_tiles(wait));
    }
    assert_eq!(h.state().canvas_builds(), builds, "no tile of it is drawn yet");
    assert!(h.query_all_by_label_contains(STILL).next().is_none(), "nothing is drawn smooth");
    // An edit most of the wait later does not start it again.
    let most = (fantasymapcraft_ui_egui::canvas::EDGE_WAIT_MS * 1000.0) as u64 * 3 / 4;
    m.later.fetch_add(most, std::sync::atomic::Ordering::SeqCst);
    h.state_mut().run("map.set_distance", serde_json::json!({"unit": "miles", "per_mu": 2.0}));
    h.run_steps(2);
    m.later.fetch_add(most / 2, std::sync::atomic::Ordering::SeqCst);
    h.run_steps(2);
    assert!(h.query_all_by_label_contains(STILL).next().is_some(), "the wait is over");
    until_tiles_settled(&mut h);
    assert!(h.state().canvas_builds() > builds, "past the wait it is drawn without");
    assert!(h.query_all_by_label_contains(STILL).next().is_some(), "and that is said");
    h.state_mut().hold_canvas_edges(false);
    until_drawn(&mut h);
    assert_eq!(h.state().canvas_edge_state(id), Some(true), "then rough");
    assert!(h.query_all_by_label_contains(STILL).next().is_none(), "and the note goes");
}

/// At pen-up the land changes once: every picture shown from the pen-up frame on has the sealed
/// stroke's smooth shore whole, then every one the dry land's rough shore whole, each pixel within
/// the few levels two drawings of one shore differ by, and the two shores lie within a few pixels
/// of each other.
#[test]
fn gpu_a_strokes_shore_turns_rough_once_after_pen_up() {
    let mut m = Machine::new();
    let Some(device) = crate::gpu("gpu_a_strokes_shore_turns_rough_once_after_pen_up") else { return };
    (m.gpu, m.size) = (Some(device), egui::Vec2::new(900.0, 640.0));
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().record_canvas_frames(true);
    paint(&mut h, [0.3, 0.5], [0.7, 0.5]);
    until_drawn(&mut h);
    let fill = h.state().session().look().unwrap().styles.get(&fantasymapcraft_pack::StyleKey::new("world.land").unwrap()).and_then(|s| s.fill).unwrap().0;
    // The picture shown: its width and its pixels.
    let picture = |h: &Harness<'_, Editor>| {
        let p = h.state().canvas_picture().unwrap().unwrap().pixels;
        (p.width() as usize, p.rgba().chunks(4).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>())
    };
    let before = picture(&h).1;
    let (a, b) = (at(&h, 0.45, 0.45), at(&h, 0.6, 0.3));
    drag(&mut h, &wave(a, b, 24, 4.0), |_| false);
    let mut seen = vec![picture(&h).1];
    for _ in 0..600 {
        // The edge is never past its wait, however slow the machine.
        assert!(h.state_mut().wait_for_coasts(std::time::Duration::from_secs(120)) && h.state_mut().wait_for_engine(std::time::Duration::from_secs(120)));
        h.step();
        let now = picture(&h).1;
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if h.state().pending().is_empty() && h.state().canvas_wet_strokes() == 0 && h.state().canvas_drawn().is_ok() {
            break;
        }
    }
    until_drawn(&mut h);
    let (w, rough) = picture(&h);
    let smooth = seen[0].clone();
    // How far apart two pictures are at the pixel where they differ most: one shore drawn twice (the
    // wet stroke and the dry tiles) less than `SAME`, its smoothed edge aside; two shores more.
    const SAME: u8 = 20;
    let apart = |a: &[[u8; 3]], b: &[[u8; 3]]| a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(apart(&smooth, &before) > SAME && apart(&smooth, &rough) > SAME, "the stroke is painted smooth, then drawn rough");
    // Each picture is one shore or the other, whole: not some of each, nor a third.
    let turned: Vec<bool> = seen
        .iter()
        .enumerate()
        .map(|(k, picture)| {
            let (from_smooth, from_rough) = (apart(picture, &smooth), apart(picture, &rough));
            assert!(
                from_smooth.min(from_rough) <= SAME,
                "picture {k} of {} after pen-up is neither shore: {from_smooth} levels from the smooth, {from_rough} from the rough",
                seen.len()
            );
            from_rough < from_smooth
        })
        .collect();
    assert!(turned.is_sorted() && turned.last() == Some(&true), "the shore turns rough once and stays rough ({turned:?})");
    // Which pixels are the land's inside.
    let [smooth, rough] = [smooth, rough].map(|p| p.iter().map(|c| c.iter().zip(&fill).all(|(a, b)| a.abs_diff(*b) <= 2)).collect::<Vec<bool>>());
    let near = |i: usize, of: &[bool], is: bool| {
        (-4i64..=4).any(|dy| (-4i64..=4).any(|dx| usize::try_from(i as i64 + dy * w as i64 + dx).ok().and_then(|k| of.get(k)).is_some_and(|p| *p == is)))
    };
    assert!((0..smooth.len()).all(|i| near(i, &smooth, rough[i])), "the shore moves a few pixels at most");
}

/// The Shore choice (R5 CO2 a5), by the keyboard alone: F6 reaches it with the Land brush in hand,
/// an arrow moves it and says what it is, and each stroke, Land's or Sea's, names the brush of the
/// shore chosen when it was drawn; the canvas draws all of them as the export does.
#[test]
fn the_shore_choice_names_the_strokes_recipe() {
    let m = Machine::new();
    let mut h = rough_canvas(&m);
    paint(&mut h, [0.3, 0.4], [0.7, 0.4]);
    let to_shore = |h: &mut Harness<'_, Editor>, key: egui::Key, want: &str| {
        for _ in 0..5 {
            crate::press(h, egui::Modifiers::NONE, egui::Key::F6);
            if crate::focused_label(h).is_some_and(|l| l.ends_with(", shore")) {
                break;
            }
        }
        crate::press(h, egui::Modifiers::NONE, key);
        assert_eq!(crate::focused_label(h).as_deref(), Some(want), "F6 reaches the choice and the arrow moves it");
        let chosen = h.get_by_role_and_label(egui::accesskit::Role::RadioButton, want).accesskit_node().toggled();
        assert_eq!(chosen, Some(egui::accesskit::Toggled::True));
    };
    to_shore(&mut h, egui::Key::ArrowLeft, "Ragged, shore");
    assert!(h.query_all_by_label_contains("finely notched").next().is_some(), "what it is, is said");
    let slider = |h: &Harness<'_, Editor>| h.get_by_role_and_label(egui::accesskit::Role::Slider, "Roughness").accesskit_node().numeric_value().unwrap();
    h.get_by_role_and_label(egui::accesskit::Role::Slider, "Roughness").focus();
    h.run_steps(2);
    let own = slider(&h);
    for _ in 0..5 {
        crate::press(&mut h, egui::Modifiers::NONE, egui::Key::ArrowRight);
    }
    let rougher = slider(&h) / own;
    assert!(rougher > 1.0, "an arrow makes it rougher than the shore's own");
    assert!(h.query_all_by_label_contains(&format!("Roughness {:.0} %.", slider(&h))).next().is_some(), "how rough is said");
    // In a narrow window it has the same name and value, on a bar as high as any tool's.
    let percent = slider(&h);
    h.set_size(egui::Vec2::new(900.0, 640.0));
    h.run_steps(3);
    let number = h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Roughness").accesskit_node().numeric_value();
    assert_eq!(number, Some(percent));
    let top = h.get_by_role(egui::accesskit::Role::Canvas).rect().top();
    h.get_by_label_contains("Ground colour brush, tool").click();
    h.run_steps(3);
    assert_eq!(h.get_by_role(egui::accesskit::Role::Canvas).rect().top(), top);
    h.get_by_label_contains("Land brush, tool").click();
    h.run_steps(3);
    h.set_size(m.size);
    h.run_steps(3);
    let (a, b) = (at(&h, 0.4, 0.45), at(&h, 0.6, 0.55));
    drag(&mut h, &wave(a, b, 24, 4.0), |_| false);
    until_committed(&mut h);
    // The Eraser's bar has the same choice, the shore last chosen still in it, after what it rubs out.
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    let kept = h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "Ragged, shore").accesskit_node().toggled();
    assert_eq!(kept, Some(egui::accesskit::Toggled::True));
    h.get_by_role_and_label(egui::accesskit::Role::RadioButton, "Beach, shore").click();
    h.run_steps(2);
    let (a, b) = (at(&h, 0.2, 0.45), at(&h, 0.4, 0.35));
    drag(&mut h, &wave(a, b, 24, 4.0), |_| false);
    until_committed(&mut h);
    until_drawn(&mut h);
    let (id, coast) = land(&h);
    let map = h.state().session().map().unwrap();
    let Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { panic!("a painted land") };
    let brush = |e: &fantasymapcraft_brush_model::Entry| match &**e {
        fantasymapcraft_brush_model::EntryContent::Ribbon(r) => r.brush.id.as_str().to_owned(),
        fantasymapcraft_brush_model::EntryContent::Polygon(p) => p.brush.id.as_str().to_owned(),
    };
    let brushes: Vec<String> = painted.entries.iter().map(brush).collect();
    assert_eq!(brushes, ["land-rocky", "land-ragged", "land-beach"]);
    let rough = |e: &fantasymapcraft_brush_model::Entry| match &**e {
        fantasymapcraft_brush_model::EntryContent::Ribbon(r) => r.overrides.roughness,
        fantasymapcraft_brush_model::EntryContent::Polygon(_) => None,
    };
    let roughness: Vec<Option<f64>> = painted.entries.iter().map(rough).collect();
    assert_eq!(roughness, [None, Some(rougher), Some(rougher)], "each stroke keeps the roughness it was drawn with");
    let replayed: Vec<Option<f64>> = h.state().stroke_records().iter().map(|r| r.params()["roughness"].as_f64()).collect();
    assert_eq!(replayed, roughness, "a record replays with its roughness");
    let named: Vec<String> = h.state().stroke_records().iter().map(|r| r.params()["brush"]["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(named, brushes, "a record replays with its shore");
    assert_eq!(against(&h, coast).0, 0, "the canvas draws each shore as the export does");
}
