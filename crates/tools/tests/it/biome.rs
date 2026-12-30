//! `biome.paint` (R5 BI1): what a stroke adds, cuts and leaves alone.
use super::*;
use fantasymapcraft_base::{Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Biome, CoreKind, Payload};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};

/// Every biome of the map in drawing order.
fn biomes(s: &Session) -> Vec<(ObjectId, Biome)> {
    let map = s.map().unwrap();
    let ids = map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect::<Vec<_>>();
    ids.into_iter()
        .filter_map(|id| match map.object(id).unwrap().payload() {
            Payload::Biome(b) => Some((id, b.clone())),
            _ => None,
        })
        .collect()
}

/// A stroke along `y` from `x0` to `x1`.
fn across(y: f64, x0: f64, x1: f64) -> Value {
    json!([{ "t_ms": 0.0, "x": x0, "y": y }, { "t_ms": 100.0, "x": x1, "y": y }])
}

fn paint(r: &Registry, s: &mut Session, colour: &str, softness: f64, samples: Value) -> Value {
    let params = json!({ "colour": colour, "softness": softness, "radius": 20.0, "device": "synthetic", "default_scale": 1.0, "samples": samples });
    call(r, s, "biome.paint", params).unwrap().value
}

fn at(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * QUANTA_PER_MU as f64) as i64, (y * QUANTA_PER_MU as f64) as i64)
}

/// Whether `area` holds a small square about (`x`, `y`).
fn holds(area: &MultiPolygon, x: f64, y: f64) -> bool {
    let limits = Limits::default();
    let ring = [at(x - 0.1, y - 0.1), at(x + 0.1, y - 0.1), at(x + 0.1, y + 0.1), at(x - 0.1, y + 0.1)];
    let probe = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
    boolean(&probe, area, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap().is_empty()
}

#[test]
fn strokes_of_one_colour_and_softness_are_one_biome_and_a_new_softness_leaves_it_alone() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    paint(&r, &mut s, "biome_grass", 10.0, across(0.0, 0.0, 100.0));
    paint(&r, &mut s, "biome_grass", 10.0, across(30.0, 0.0, 100.0));
    let first = biomes(&s);
    assert_eq!(first.len(), 1);
    assert!(holds(&first[0].1.area, 50.0, 0.0) && holds(&first[0].1.area, 50.0, 30.0));
    // Half strength on the stroke's edge: the core ends inside it, the fade outside.
    assert!(!holds(&first[0].1.area, 50.0, -19.0) && holds(&first[0].1.area, 50.0, -14.0));

    paint(&r, &mut s, "biome_grass", 4.0, across(0.0, 50.0, 150.0));
    let both = biomes(&s);
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], first[0]);
}

#[test]
fn painting_a_biome_under_another_replaces_it_with_no_bare_ground_between() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    paint(&r, &mut s, "biome_grass", 4.0, across(-200.0, 0.0, 100.0));
    for y in [-30.0, 0.0, 30.0] {
        paint(&r, &mut s, "biome_desert", 12.0, across(y, 0.0, 200.0));
    }
    let (grass, desert) = (biomes(&s)[0].clone(), biomes(&s)[1].clone());
    assert!(!holds(&grass.1.area, 100.0, 0.0));

    // Grass is drawn first, so the desert over it makes way.
    let report = paint(&r, &mut s, "biome_grass", 4.0, across(0.0, 50.0, 150.0));
    assert_eq!(report["cut"], json!(1));
    let after = biomes(&s);
    assert_eq!((after[0].0, after[1].0, after.len()), (grass.0, desert.0, 2));
    let (grass, desert) = (&after[0].1.area, &after[1].1.area);
    assert!(holds(grass, 100.0, 0.0));
    // The desert's fade, 12 wide from its core, is over before the stroke's middle.
    assert!(!holds(desert, 100.0, 0.0) && !holds(desert, 100.0, 13.0));
    // Wherever the desert fades, and where it ends, the grass under it is full.
    let both = boolean(grass, desert, BoolOp::Union, &Limits::default(), &BooleanBudget::default()).unwrap();
    for dy in 0..40 {
        let y = f64::from(dy);
        assert!(holds(&both, 100.0, y), "bare ground {y} from the stroke's middle");
    }
    assert!(holds(desert, 100.0, 30.0), "past the stroke the desert is as it was");
}

#[test]
fn erasing_cuts_every_biome_there_deletes_an_emptied_one_and_leaves_a_locked_one() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    paint(&r, &mut s, "biome_grass", 4.0, across(0.0, 0.0, 10.0));
    paint(&r, &mut s, "biome_desert", 4.0, across(0.0, 0.0, 300.0));
    paint(&r, &mut s, "biome_marsh", 4.0, across(0.0, 0.0, 10.0));
    let [_, desert, marsh] = <[_; 3]>::try_from(biomes(&s)).unwrap();
    call(&r, &mut s, "object.set_locked", json!({ "ids": [marsh.0.raw()], "locked": true })).unwrap();
    let before = hash(&s);

    let erase = json!({ "erase": true, "radius": 40.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 0.0, 10.0) });
    let out = call(&r, &mut s, "biome.paint", erase).unwrap();
    assert_eq!((&out.value["cut"], &out.value["removed"], &out.value["locked"]), (&json!(2), &json!(1), &json!(1)));
    assert!(out.notices.iter().any(|n| n.key().contains("locked biome")), "{:?}", out.notices);
    let after = biomes(&s);
    assert_eq!(after.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [desert.0, marsh.0]);
    assert!(!holds(&after[0].1.area, 5.0, 0.0) && holds(&after[0].1.area, 200.0, 0.0));
    assert_eq!(after[1].1, marsh.1);

    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step");
}

#[test]
fn a_stroke_that_cannot_be_painted_changes_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let before = hash(&s);
    let base = json!({ "radius": 10.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 0.0, 10.0) });
    let with = |changes: Value| {
        let mut p = base.clone();
        p.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        p
    };
    for (what, params) in [
        ("neither a colour nor erase", with(json!({}))),
        ("both", with(json!({ "colour": "biome_grass", "erase": true }))),
        ("a colour that is no biome's", with(json!({ "colour": "realm_1" }))),
        ("no width", with(json!({ "colour": "biome_grass", "radius": 0.0 }))),
        ("past the map's limits", with(json!({ "colour": "biome_grass", "samples": across(0.0, 0.0, 999_995.0) }))),
    ] {
        assert!(call(&r, &mut s, "biome.paint", params).is_err(), "{what}");
    }
    // Erasing where there is nothing is no edit, and says so.
    let out = call(&r, &mut s, "biome.paint", with(json!({ "erase": true }))).unwrap();
    assert!(out.notices.iter().any(|n| n.key().starts_with("Nothing changed")), "{:?}", out.notices);
    assert_eq!(hash(&s), before);
}

#[test]
fn scribbling_over_one_place_is_painted_whole() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    // Back and forth 600 times, a little further down each time.
    let samples: Vec<Value> = (0..600).map(|i| json!({ "t_ms": f64::from(i), "x": f64::from(i % 2) * 60.0, "y": f64::from(i) * 0.05 })).collect();
    paint(&r, &mut s, "biome_grass", 10.0, json!(samples));
    let found = biomes(&s);
    assert_eq!(found.len(), 1);
    assert!(holds(&found[0].1.area, 30.0, 15.0));
    assert!(found[0].1.area.rings().map(|r| r.points().len()).sum::<usize>() < 2000, "its outline alone is kept");
}

#[test]
fn a_hidden_layer_is_not_painted_into_and_a_far_biome_costs_a_stroke_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    paint(&r, &mut s, "biome_desert", 64.0, across(0.0, 0.0, 10.0));
    let lower = s.map().unwrap().layer(CoreKind::WorldLand).unwrap().insert_into.0.raw();
    call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "Upper" })).unwrap();
    call(&r, &mut s, "layer.set_visible", json!({ "layer": lower, "on": false })).unwrap();
    let before = hash(&s);
    let params =
        json!({ "colour": "biome_grass", "radius": 5.0, "layer": lower, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 0.0, 10.0) });
    assert!(call(&r, &mut s, "biome.paint", params).is_err());
    assert_eq!(hash(&s), before);

    call(&r, &mut s, "layer.set_visible", json!({ "layer": lower, "on": true })).unwrap();
    // The desert's cut, 64 wide, would reach past the limits from here; its own stroke does not.
    let edge = json!({ "erase": true, "radius": 1.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 999_990.0, 999_995.0) });
    call(&r, &mut s, "biome.paint", edge).unwrap();
    // Nor does one beside the limits that it does cut.
    let corner = |erase: bool| {
        let mut ask = json!({ "radius": 5.0, "device": "synthetic", "default_scale": 1.0, "samples": across(999_000.0, 999_980.0, 999_990.0) });
        if erase {
            ask["erase"] = json!(true);
        } else {
            (ask["colour"], ask["softness"], ask["radius"]) = (json!("biome_marsh"), json!(64), json!(200));
            ask["samples"] = across(999_000.0, 999_700.0, 999_750.0);
        }
        ask
    };
    let marsh = call(&r, &mut s, "biome.paint", corner(false)).unwrap().value["object"].clone();
    assert!(marsh.is_u64());
    assert_eq!(call(&r, &mut s, "biome.paint", corner(true)).unwrap().value["cut"], json!(1));
}

/// How long the outline of `area` is, in map units.
fn outline(area: &MultiPolygon) -> f64 {
    let far = |(a, b): (GridPoint, GridPoint)| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        (dx * dx + dy * dy).sqrt()
    };
    area.rings().flat_map(|r| r.edges()).map(far).sum::<f64>() / QUANTA_PER_MU as f64
}

#[test]
fn a_rough_edge_wanders_about_the_round_brushs_and_is_the_same_again() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let stroke = |more: Value| {
        let mut s = session();
        let mut p = json!({ "colour": "biome_grass", "softness": 4.0, "radius": 20.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 0.0, 200.0) });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let before = hash(&s);
        call(&r, &mut s, "biome.paint", p.clone()).unwrap();
        let area = biomes(&s)[0].1.area.clone();
        // The same stroke again finds itself painted already.
        let again = call(&r, &mut s, "biome.paint", p).unwrap();
        assert!(again.notices.iter().any(|n| n.key().starts_with("Nothing changed")), "{more}: {:?}", again.notices);
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "one undo step");
        area
    };
    let round = stroke(json!({}));
    assert_eq!(stroke(json!({ "roughness": 0.0, "seed": 5 })), round, "off unless asked for");
    let (some, most) = (stroke(json!({ "roughness": 0.4 })), stroke(json!({ "roughness": 1.0 })));
    assert!(outline(&round) < outline(&some) && outline(&some) < outline(&most));
    assert_ne!(stroke(json!({ "roughness": 1.0, "seed": 5 })), most, "another seed, another edge");
    let left = |a: &MultiPolygon, b: &MultiPolygon| boolean(a, b, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
    assert!(!left(&round, &most).is_empty() && !left(&most, &round).is_empty(), "both ways");
    // Never past half the radius out, nor through the stroke's middle.
    let (b, reach) = (most.bounds().unwrap(), 18.0 + 10.0 + 0.1);
    assert!(b.min().y >= at(0.0, -reach).y && b.max().y <= at(0.0, reach).y);
    assert!((0..=20).all(|k| holds(&most, f64::from(k) * 10.0, 0.0)));
}

#[test]
fn a_rough_stroke_leaves_no_bare_ground_in_what_it_replaces_and_an_eraser_can_be_rough() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    paint(&r, &mut s, "biome_grass", 4.0, across(-300.0, 0.0, 100.0));
    for y in [-40.0, -10.0, 20.0, 50.0] {
        paint(&r, &mut s, "biome_desert", 12.0, across(y, 0.0, 200.0));
    }
    let desert = biomes(&s)[1].1.area.clone();
    let rough = json!({ "roughness": 1.0, "radius": 20.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 50.0, 150.0) });
    let with = |more: Value| {
        let mut p = rough.clone();
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    call(&r, &mut s, "biome.paint", with(json!({ "colour": "biome_grass", "softness": 4.0 }))).unwrap();
    let after = biomes(&s);
    let run = |a: &MultiPolygon, b: &MultiPolygon, op| boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap();
    let both = run(&after[0].1.area, &after[1].1.area, BoolOp::Union);
    assert!(run(&desert, &both, BoolOp::Difference).is_empty(), "all that was desert is desert or grass");
    assert!(!holds(&after[1].1.area, 100.0, 0.0) && holds(&after[0].1.area, 100.0, 0.0));

    let cut = |s: &mut Session, more: Value| {
        call(&r, s, "biome.paint", with(more)).unwrap();
        let gone = run(&desert, &biomes(s).last().unwrap().1.area, BoolOp::Difference);
        call(&r, s, "history.undo", json!({})).unwrap();
        outline(&gone)
    };
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(cut(&mut s, json!({ "erase": true })) > cut(&mut s, json!({ "erase": true, "roughness": 0.0 })));
    for bad in [json!(1.5), json!(-0.1)] {
        assert!(call(&r, &mut s, "biome.paint", with(json!({ "erase": true, "roughness": bad }))).is_err());
    }
}

/// A path given by command needs no times: painted, sprayed and drawn as with times at one pace. Times left out of some samples
/// only, or of a hand's path, are refused.
#[test]
fn a_synthetic_path_needs_no_times() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let bare = json!([{ "x": 0.0, "y": 0.0 }, { "x": 60.0, "y": 0.0 }, { "x": 100.0, "y": 30.0 }]);
    let area = |samples: Value| {
        let mut s = session();
        paint(&r, &mut s, "biome_grass", 4.0, samples);
        biomes(&s)[0].1.area.clone()
    };
    assert_eq!(
        area(bare.clone()),
        area(json!([{ "t_ms": 0.0, "x": 0.0, "y": 0.0 }, { "t_ms": 60.0, "x": 60.0, "y": 0.0 }, { "t_ms": 110.0, "x": 100.0, "y": 30.0 }]))
    );

    let mut s = session();
    let brush = json!({
        "new": { "kind": "region", "core": "world.land" }, "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "default_scale": 1.0,
        "input": { "device": "synthetic", "samples": bare }
    });
    let spray =
        json!({ "half_width": 20, "mix": [{ "slot": "terrain.hill" }], "spacing": 1, "seed": 1, "device": "synthetic", "default_scale": 1.0, "samples": bare });
    let biome = json!({ "colour": "biome_grass", "softness": 4.0, "radius": 20.0, "device": "synthetic", "default_scale": 1.0, "samples": bare });
    for (tool, params, at) in [("biome.paint", biome, ""), ("scatter.spray", spray, ""), ("brush.stroke", brush, "/input")] {
        if tool == "scatter.spray" {
            s = super::symbol_session();
        }
        call(&r, &mut s, tool, params.clone()).unwrap_or_else(|e| panic!("{tool}: {:?}", e.error));
        let mut some = params.clone();
        some.pointer_mut(at).unwrap()["samples"][1]["t_ms"] = json!(5.0);
        assert!(call(&r, &mut s, tool, some).is_err(), "{tool}: some without");
        let mut pen = params.clone();
        pen.pointer_mut(at).unwrap()["device"] = json!("pen");
        assert!(call(&r, &mut s, tool, pen).is_err(), "{tool}: a hand's path");
    }
}

/// Erasing in one user layer leaves what lies in the others, and refuses a locked one.
#[test]
fn erasing_keeps_to_the_layer_named() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let own = call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "Own" })).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let ask = |more: Value| {
        let mut p = json!({ "radius": 40.0, "device": "synthetic", "default_scale": 1.0, "samples": across(0.0, 0.0, 10.0) });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    call(&r, &mut s, "biome.paint", ask(json!({ "colour": "biome_grass" }))).unwrap();
    call(&r, &mut s, "biome.paint", ask(json!({ "colour": "biome_desert", "layer": own }))).unwrap();
    assert_eq!(biomes(&s).len(), 2);
    call(&r, &mut s, "biome.paint", ask(json!({ "erase": true, "layer": own }))).unwrap();
    assert!(matches!(&biomes(&s)[..], [(_, b)] if b.colour.as_str() == "biome_grass"));
    call(&r, &mut s, "layer.set_locked", json!({ "layer": own, "on": true })).unwrap();
    assert!(call(&r, &mut s, "biome.paint", ask(json!({ "erase": true, "layer": own }))).is_err());
}
