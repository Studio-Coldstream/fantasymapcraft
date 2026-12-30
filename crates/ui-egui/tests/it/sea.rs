//! The land layer's Eraser (the Sea brush) on a map with several pieces of land: it takes away from each it crosses.
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{CoreKind, Payload};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

use crate::{Machine, gpu, new_world, paint_land, paperless, press, until_committed, until_drawn, wave};

/// The pieces of land on the map, by id, each with its outline.
fn lands(h: &Harness<'_, Editor>) -> Vec<(ObjectId, MultiPolygon)> {
    let map = h.state().session().map().unwrap();
    let objects = map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects());
    let mut out: Vec<_> = objects
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Painted { painted, .. } => Some((id, painted.outline.to_region())),
            _ => None,
        })
        .collect();
    out.sort_by_key(|l| l.0);
    out
}

fn run(h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value) {
    h.state_mut().run(tool, params);
    until_committed(h);
}

fn square(x: f64) -> serde_json::Value {
    json!({ "rings": [[[x, -200.0], [x + 200.0, -200.0], [x + 200.0, 200.0], [x, 200.0]]] })
}

/// Land filled in a new layer of the land layer, above the others.
fn in_its_own_layer(h: &mut Harness<'_, Editor>, x: f64) {
    let layers = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.layer(CoreKind::WorldLand).unwrap().nodes.iter().map(|n| n.id.0.raw()).collect::<Vec<_>>()
    };
    let before = layers(h);
    run(h, "layer.add", json!({ "core": "world.land", "name": "Isles" }));
    let new = layers(h).into_iter().find(|id| !before.contains(id)).unwrap();
    let mut p = square(x);
    p["layer"] = json!(new);
    run(h, "land.fill_polygon", p);
}

fn sea(h: &mut Harness<'_, Editor>, path: &[[f64; 2]]) {
    if h.state().brush() != Some(Brush::Sea) {
        h.get_by_label_contains("Eraser, tool").click();
        h.run_steps(2);
    }
    paint_land(h, path, |_| ());
    until_committed(h);
}

/// Generated land, land filled over it since and a third piece in a layer of its own: a stroke across them cuts each, and the undo is
/// one. With the sheet's edges rolled it is the same.
#[test]
fn the_sea_brush_takes_away_from_every_piece_of_land_it_crosses() {
    for rolled in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        if rolled {
            run(&mut h, "paper.roll", json!({ "edges": ["top", "bottom"], "turns": 1.2 }));
        }
        run(&mut h, "world.generate", json!({ "seed": 5, "land_share": 0.5 }));
        run(&mut h, "land.fill_polygon", square(500.0));
        in_its_own_layer(&mut h, -900.0);
        until_drawn(&mut h);
        let before = lands(&h);
        assert_eq!(before.len(), 3, "{:?}", h.state().said());
        let steps = h.state().session().history().undo_steps().count();

        sea(&mut h, &wave([-880.0, 0.0], [680.0, 20.0], 40, 12.0));
        let after = lands(&h);
        for ((id, was), (_, is)) in before.iter().zip(&after).take(2) {
            assert!(is.twice_area() < was.twice_area(), "rolled {rolled}: {id:?} is cut: {:?}", h.state().said());
        }
        assert!(after[2] == before[2], "what lies in another layer than the one worked in stays");
        assert_eq!(h.state().session().history().undo_steps().count(), steps + 1, "one step");
        h.state_mut().undo();
        until_committed(&mut h);
        assert!(lands(&h) == before);

        // One is locked: the other is cut, it stays, and that is said.
        run(&mut h, "object.set_locked", json!({ "ids": [before[1].0.raw()], "locked": true }));
        sea(&mut h, &wave([-880.0, 0.0], [680.0, 20.0], 40, 12.0));
        let after = lands(&h);
        assert!(after[0].1 != before[0].1 && after[1].1 == before[1].1 && after[2].1 == before[2].1);
        let said = h.state().said().unwrap_or_default().to_owned();
        assert!(said.contains("1 piece of land under the stroke is locked or hidden"), "{said}");
    }
}

/// What is seen while the pen is down is what stays: over land in two layers the wet cut is the dry one, inside the land of the layer worked in
/// and the cut, and the other layer's land stays in sight.
#[test]
fn gpu_the_sea_brush_is_wet_over_every_land_layer_as_it_dries() {
    let Some(device) = gpu("gpu_the_sea_brush_is_wet_over_every_land_layer_as_it_dries") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    m.size = egui::Vec2::new(900.0, 640.0);
    let mut h = m.editor();
    new_world(&mut h);
    paperless(&mut h);
    run(&mut h, "land.fill_polygon", square(-300.0));
    run(&mut h, "land.fill_polygon", square(-100.0));
    in_its_own_layer(&mut h, 100.0);
    h.get_by_label_contains("Eraser, tool").click();
    h.run_steps(2);
    h.state_mut().record_canvas_frames(true);
    until_drawn(&mut h);
    let land = h.state().canvas_picture().unwrap().unwrap();
    h.state_mut().check_canvas_frames(true);
    let wet = paint_land(&mut h, &wave([-280.0, 0.0], [280.0, 10.0], 40, 8.0), |_| {}).expect("the pen-up frame is composited");
    h.state_mut().check_canvas_frames(false);
    until_committed(&mut h);
    until_drawn(&mut h);
    let dry = h.state().canvas_picture().unwrap().unwrap();
    // Where the other layer's land lies, but for its own edge.
    let canvas = h.get_by_role(egui::accesskit::Role::Canvas).rect();
    let other = [[100.0, -200.0], [300.0, 200.0]].map(|p| h.state().screen_of(p) - canvas.min);
    let other = egui::Rect::from_two_pos(other[0].to_pos2(), other[1].to_pos2()).shrink(3.0);
    let across = land.pixels.width() as usize;
    let scale = across as f32 / canvas.width();
    let (mut cut, mut off, mut stays, mut gone) = (0, 0, 0, 0);
    for (i, ((a, b), was)) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)).zip(land.pixels.rgba().chunks(4)).enumerate() {
        let at = egui::pos2((i % across) as f32 / scale, (i / across) as f32 / scale);
        if other.contains(at) {
            stays += 1;
            gone += usize::from(a[3] != 255 || b[3] != 255 || was[3] != 255);
        } else if was[3] == 255 && b[3] == 0 {
            cut += 1;
            off += usize::from(a[3] != 0);
        }
    }
    assert!(cut > 1000 && off * 20 < cut, "{off} of {cut} pixels taken away were still land while the stroke was wet");
    assert!(stays > 1000 && gone * 100 < stays, "{gone} of {stays} pixels of the other layer's land were not seen whole all the while");
}

/// A locked piece is seen under the pen as it stays, whichever lies over the other and whether it is locked itself or its layer is.
#[test]
fn gpu_locked_land_stays_in_sight_under_the_wet_sea_brush() {
    let Some(device) = gpu("gpu_locked_land_stays_in_sight_under_the_wet_sea_brush") else { return };
    for (newest, layered) in [(true, false), (false, false), (true, true)] {
        let mut m = Machine::new();
        m.gpu = Some(device.clone());
        m.size = egui::Vec2::new(900.0, 640.0);
        let mut h = m.editor();
        new_world(&mut h);
        paperless(&mut h);
        run(&mut h, "land.fill_polygon", square(-300.0));
        // They overlap.
        if layered {
            in_its_own_layer(&mut h, -180.0)
        } else {
            run(&mut h, "land.fill_polygon", square(-180.0))
        }
        let kept = lands(&h)[usize::from(newest)].0;
        if layered {
            let map = h.state().session().map().unwrap();
            let layer = map.layer(CoreKind::WorldLand).unwrap().nodes.iter().find(|n| n.objects().contains(&kept)).unwrap().id.0.raw();
            run(&mut h, "layer.set_locked", json!({ "layer": layer, "on": true }));
        } else {
            run(&mut h, "object.set_locked", json!({ "ids": [kept.raw()], "locked": true }));
        }
        h.get_by_label_contains("Eraser, tool").click();
        h.run_steps(2);
        h.state_mut().record_canvas_frames(true);
        until_drawn(&mut h);
        let land = h.state().canvas_picture().unwrap().unwrap();
        h.state_mut().check_canvas_frames(true);
        let wet = paint_land(&mut h, &wave([-280.0, 0.0], [280.0, 10.0], 40, 8.0), |_| {}).expect("the pen-up frame is composited");
        h.state_mut().check_canvas_frames(false);
        until_committed(&mut h);
        until_drawn(&mut h);
        let dry = h.state().canvas_picture().unwrap().unwrap();
        let (mut stays, mut gone, mut cut, mut still) = (0, 0, 0, 0);
        for ((a, b), was) in wet.got.rgba().chunks(4).zip(dry.pixels.rgba().chunks(4)).zip(land.pixels.rgba().chunks(4)) {
            if was[3] == 255 && b[3] == 255 {
                stays += 1;
                gone += usize::from(a[3] != 255);
            } else if was[3] == 255 && b[3] == 0 {
                cut += 1;
                still += usize::from(a[3] != 0);
            }
        }
        let case = format!("newest {newest}, its layer {layered}");
        assert!(cut > 500 && still * 20 < cut, "{case}: {still} of {cut} pixels taken away were still land while the stroke was wet");
        assert!(stays > 1000 && gone * 20 < stays, "{case}: {gone} of {stays} pixels that stay were gone while the stroke was wet");
    }
}

/// Where all land is hidden or locked nothing is painted that would be gone at pen-up.
#[test]
fn hidden_land_is_not_painted_on() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "land.fill_polygon", square(-300.0));
    run(&mut h, "layer.set_visible", json!({ "core": "world.land", "on": false }));
    let before = lands(&h);
    sea(&mut h, &wave([-280.0, 0.0], [280.0, 10.0], 40, 8.0));
    assert!(lands(&h) == before);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("hidden or locked"), "{said}");
}

/// In the Land tab X takes the Eraser that takes land away, with a shore and a size of its own, and gives the brush before it back; that
/// of the symbols keeps its own size too. The brushes there are three, and none is called the Sea brush.
#[test]
fn the_eraser_of_the_land_tab_takes_land_away() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "land.fill_polygon", square(-300.0));
    run(&mut h, "land.fill_polygon", square(100.0));
    until_drawn(&mut h);
    assert_eq!(h.state().tray_brushes(), [Brush::Land, Brush::Biome, Brush::Sea]);
    press(&mut h, Modifiers::NONE, Key::B);
    let land_width = h.state().brush_width().unwrap();
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush(), Some(Brush::Sea));
    assert!(h.state().said().is_some_and(|s| s.contains("lakes")), "{:?}", h.state().said());
    h.get_by_label("Beach, shore").click();
    h.run_steps(2);
    for _ in 0..4 {
        press(&mut h, Modifiers::NONE, Key::CloseBracket);
    }
    let width = h.state().brush_width().unwrap();
    assert!(width > land_width);
    let before = lands(&h);
    paint_land(&mut h, &wave([-280.0, 0.0], [280.0, 0.0], 40, 8.0), |_| ());
    until_committed(&mut h);
    assert!(lands(&h).iter().zip(&before).all(|(is, was)| is.1.twice_area() < was.1.twice_area()));
    let record = h.state().stroke_records().pop().unwrap().params();
    assert_eq!((record["brush"]["id"].as_str(), record["mode"].as_str()), (Some("land-beach"), Some("remove")));

    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!((h.state().brush(), h.state().brush_width()), (Some(Brush::Land), Some(land_width)));
    crate::tab(&mut h, "Terrain");
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush(), Some(Brush::Eraser));
    assert!(h.state().brush_width() != Some(width) && h.query_by_label("Beach, shore").is_none());
    crate::tab(&mut h, "Land");
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!((h.state().brush(), h.state().brush_width()), (Some(Brush::Sea), Some(width)));
}

/// Taken from the Biome brush it rubs out the ground's colours, as wide as it is on land, and the land stays.
#[test]
fn the_eraser_rubs_out_ground_colour_and_leaves_the_land() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "land.fill_polygon", square(-100.0));
    let across: Vec<_> = (0..20).map(|i| json!({ "x": -90.0 + 9.0 * f64::from(i), "y": 0.0 })).collect();
    run(
        &mut h,
        "biome.paint",
        json!({ "colour": "biome_grass", "device": "synthetic", "default_scale": 1.0, "samples": across, "radius": 60.0, "softness": 2.0 }),
    );
    until_drawn(&mut h);
    let coloured = |h: &Harness<'_, Editor>| -> i128 {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter_map(|o| if let Payload::Biome(b) = o.payload() { Some(b.area.twice_area()) } else { None }).sum()
    };
    let (land, colour) = (lands(&h), coloured(&h));
    assert!(colour > 0, "{:?}", h.state().said());
    h.get_by_label_contains("Ground colour brush, tool").click();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(h.state().said().is_some_and(|s| s.contains("Ground colour")) && h.query_by_label("Beach, shore").is_none(), "{:?}", h.state().said());
    let width = h.state().brush_width().unwrap();
    // A stroke of no length: its circle and nothing else goes.
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let gone = (colour - coloured(&h)) as f64 / 2.0 / q / q;
    let circle = std::f64::consts::PI * width * width / 4.0;
    assert!((0.7..1.3).contains(&(gone / circle)) && lands(&h) == land, "{gone} of {circle}: {:?}", h.state().said());

    h.get_by_label("Land, rubbed out").click();
    h.run_steps(2);
    paint_land(&mut h, &wave([-80.0, 0.0], [0.0, 0.0], 20, 4.0), |_| ());
    until_committed(&mut h);
    assert!(lands(&h) != land, "{:?}", h.state().said());
}

/// Who looks for sea or a lake, or for the brush by the name it had, finds what makes them.
#[test]
fn search_finds_the_eraser_by_what_it_makes() {
    use egui::accesskit::Role;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for word in ["sea", "sea brush", "lake", "water", "bay"] {
        press(&mut h, crate::CMD, Key::K);
        h.event(egui::Event::Text(word.to_owned()));
        h.run_steps(3);
        let found = h.query_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).any(|l| l.starts_with("Eraser: sea"));
        assert!(found, "{word}");
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
}

/// Taken with another layer's Eraser in hand, by Search or after a tab, a layer's key or the menu, the Eraser is that layer's, set up as
/// it is, and X goes back to the tool there was before either.
#[test]
fn an_eraser_taken_in_another_layer_is_that_layers() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "land.fill_polygon", square(-300.0));
    let land = |h: &Harness<'_, Editor>| {
        assert_eq!(h.state().brush(), Some(Brush::Sea), "{:?}", h.state().said());
        let chosen = h.get_by_label("Land, rubbed out").accesskit_node().toggled();
        assert_eq!(chosen, Some(egui::accesskit::Toggled::True));
        assert!(h.query_by_label("Beach, shore").is_some() && h.query_by_label("Hills, rubbed out").is_none());
    };
    let search = |h: &mut Harness<'_, Editor>, word: &str| {
        press(h, crate::CMD, Key::K);
        h.event(egui::Event::Text(word.to_owned()));
        h.run_steps(3);
        press(h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
    };
    let hills = |h: &mut Harness<'_, Editor>| {
        crate::tab(h, "Terrain");
        h.get_by_label("Hills brush, tool").click();
        h.run_steps(3);
        press(h, Modifiers::NONE, Key::X);
        assert_eq!(h.state().brush(), Some(Brush::Eraser));
    };
    hills(&mut h);
    search(&mut h, "sea brush");
    land(&h);
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush(), Some(Brush::Hills), "the tool before both");
    // From the brush itself too, whose layer is left.
    search(&mut h, "sea brush");
    land(&h);
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush(), Some(Brush::Hills));

    hills(&mut h);
    crate::tab(&mut h, "Land");
    assert_eq!(h.state().brush(), None, "a tab puts the tool away");
    press(&mut h, Modifiers::NONE, Key::X);
    land(&h);
    hills(&mut h);
    press(&mut h, Modifiers::ALT, Key::Num2);
    h.run_steps(2);
    crate::click(&mut h, "Edit");
    h.query_all_by_label("Eraser").next().unwrap().click();
    h.run_steps(3);
    land(&h);
}

/// On the ground's colours the Eraser is no wider and no narrower than it says: past what the Biome brush can be it says that, and one
/// step takes it from there. On land it has its size back.
#[test]
fn the_eraser_on_ground_colour_is_as_wide_as_it_says() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "land.fill_polygon", square(-300.0));
    until_drawn(&mut h);
    h.get_by_label("Ground colour brush, tool").click();
    h.run_steps(2);
    let (narrow, wide) = h.state().brush_width_limits().unwrap();
    for (key, back) in [(Key::CloseBracket, Key::OpenBracket), (Key::OpenBracket, Key::CloseBracket)] {
        h.get_by_label("Eraser, tool").click();
        h.run_steps(2);
        h.get_by_label("Land, rubbed out").click();
        h.run_steps(2);
        let past = |w: f64| if key == Key::CloseBracket { w > wide * 1.2 } else { w < narrow / 1.2 };
        for _ in 0..80 {
            if past(h.state().brush_width().unwrap()) {
                break;
            }
            press(&mut h, Modifiers::NONE, key);
        }
        let land = h.state().brush_width().unwrap();
        assert!(past(land), "{land} past {narrow} to {wide}");
        h.get_by_label("Ground colour, rubbed out").click();
        h.run_steps(2);
        let end = if key == Key::CloseBracket { wide } else { narrow };
        assert!((h.state().brush_width().unwrap() / end - 1.0).abs() < 1e-6);
        assert_eq!(h.state().brush_width_limits().map(|l| (l.0 / narrow * 1e6).round()), Some(1e6));
        h.get_by_label("Land, rubbed out").click();
        h.run_steps(2);
        assert_eq!(h.state().brush_width(), Some(land), "on land as it was");
        h.get_by_label("Ground colour, rubbed out").click();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, back);
        let stepped = h.state().brush_width().unwrap();
        assert!(stepped > narrow * 1.1 && stepped < wide / 1.1, "a step is seen: {stepped}");
        press(&mut h, Modifiers::NONE, Key::V);
    }
}
