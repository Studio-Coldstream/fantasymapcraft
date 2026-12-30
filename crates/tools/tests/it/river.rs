//! The river brush (`river.brush`, D55, R5 LI4): a freehand crack that cuts the coast from the sea.
use super::*;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Line, LineEnd, Map, Payload};
use fantasymapcraft_geom::GridPoint;

/// A world map with a land square from (0, 0) to (100, 100), the sea all round it.
fn island() -> (Session, ObjectId) {
    let mut s = session();
    let land = fill(&mut s, json!([[[0, 0], [100, 0], [100, 100], [0, 100]]]));
    (s, ObjectId::from_raw(land).unwrap())
}

/// `river.brush`'s parameters for a stroke through `points`, sampled every map unit along each
/// segment, as an agent sends it.
fn stroke(points: &[[f64; 2]], seed: u64) -> Value {
    let mut samples = Vec::new();
    for w in points.windows(2) {
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let n = (dx * dx + dy * dy).sqrt().ceil().max(1.0) as usize;
        for i in 0..n {
            let t = i as f64 / n as f64;
            samples.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
        }
    }
    samples.extend(points.last());
    let samples: Vec<Value> = samples.iter().enumerate().map(|(i, p)| json!({"t_ms": i as f64 * 8.0, "x": p[0], "y": p[1], "scale": 0.5})).collect();
    json!({"device":"synthetic","samples":samples,"seed":seed})
}

/// From the sea west of the island, in across its west coast.
const FROM_SEA: [[f64; 2]; 3] = [[-30.0, 52.0], [20.0, 48.0], [75.0, 55.0]];
/// Inside the island from end to end.
const INLAND: [[f64; 2]; 3] = [[20.0, 20.0], [45.0, 40.0], [80.0, 70.0]];

fn on_land(map: &Map, land: ObjectId, [x, y]: [f64; 2]) -> bool {
    let Payload::Painted { painted, .. } = map.object(land).unwrap().payload() else { panic!("not land") };
    let p = GridPoint::new((x * QUANTA_PER_MU as f64) as i64, (y * QUANTA_PER_MU as f64) as i64);
    painted.outline.to_region().polygons().iter().any(|poly| {
        let inside = |r: &fantasymapcraft_geom::Ring| {
            let pts = r.points();
            let mut c = false;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.y > p.y) != (b.y > p.y) && (p.x as f64) < (b.x - a.x) as f64 * (p.y - a.y) as f64 / (b.y - a.y) as f64 + a.x as f64 {
                    c = !c;
                }
            }
            c
        };
        inside(poly.outer()) && !poly.holes().iter().any(inside)
    })
}

fn land_area(map: &Map, land: ObjectId) -> i128 {
    let Payload::Painted { painted, .. } = map.object(land).unwrap().payload() else { panic!("not land") };
    painted.outline.to_region().twice_area()
}

fn rivers(map: &Map) -> Vec<Line> {
    let water = map.layer(CoreKind::WorldWater).unwrap();
    water
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|id| match map.object(*id).unwrap().payload() {
            Payload::Line(l) => Some(l.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_river_brush_from_the_sea_cuts_the_coast_in_one_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, land) = island();
    let before = hash(&s);
    let area = land_area(s.map().unwrap(), land);
    // Just inside the coast where the crack crosses it, and far from the crack.
    let (mouth, far) = ([2.0, 50.0], [50.0, 10.0]);
    assert!(on_land(s.map().unwrap(), land, mouth));
    let done = call(&r, &mut s, "river.brush", stroke(&FROM_SEA, 7)).unwrap();
    let map = s.map().unwrap();
    // Two objects: a new river, its mouth at the sea, and the land it cut.
    let made = rivers(map);
    assert_eq!(made.len(), 1, "one river");
    assert!(made[0].ends.contains(&LineEnd::Coast), "its mouth is at the sea: {:?}", made[0].ends);
    assert_eq!(done.value["cut"], json!([land.raw()]), "{}", done.value);
    // The coast follows the mouth in: where the crack crosses it is sea now, the rest is land.
    assert!(!on_land(map, land, mouth), "the coast at the mouth was not cut");
    assert!(on_land(map, land, far), "land away from the crack was cut");
    assert!(land_area(map, land) < area);
    // One gesture, one undo step: undo takes both back.
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
}

#[test]
fn an_inland_crack_draws_a_river_and_leaves_the_coast_unchanged() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, land) = island();
    let coast = s.map().unwrap().object(land).unwrap().content().clone();
    let done = call(&r, &mut s, "river.brush", stroke(&INLAND, 7)).unwrap();
    let map = s.map().unwrap();
    assert_eq!(done.value["cut"], json!([]));
    assert_eq!(rivers(map).len(), 1);
    assert_eq!(map.object(land).unwrap().content(), &coast, "an inland crack changed the land");
}

#[test]
fn undo_and_redo_of_a_river_brush_take_back_and_restore_both_objects() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, land) = island();
    let coast = s.map().unwrap().object(land).unwrap().content().clone();
    call(&r, &mut s, "river.brush", stroke(&FROM_SEA, 3)).unwrap();
    let (after, cut) = (hash(&s), s.map().unwrap().object(land).unwrap().content().clone());
    assert_ne!(cut, coast, "the crack cut nothing");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert!(rivers(s.map().unwrap()).is_empty(), "the river stayed");
    assert_eq!(s.map().unwrap().object(land).unwrap().content(), &coast, "the cut stayed");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(rivers(s.map().unwrap()).len(), 1);
    assert_eq!(s.map().unwrap().object(land).unwrap().content(), &cut);
    assert_eq!(hash(&s), after);
}

#[test]
fn a_locked_land_layer_or_object_refuses_a_crack_from_the_sea_with_no_change() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (s, land) = island();
    let map = s.map().unwrap();
    let mut content = map.object(land).unwrap().content().clone();
    content.locked = true;
    let locked_object = map.with_object(land, content, &mut Bookkeeping::default()).unwrap();
    let node = map.layer(CoreKind::WorldLand).unwrap().insert_into;
    let locked_layer = map.with_locked(LayerTarget::Node(node), true).unwrap();
    let locked_core = map.with_locked(LayerTarget::Core(CoreKind::WorldLand), true).unwrap();
    for locked in [locked_object, locked_layer, locked_core] {
        let mut s = Session::with_map(locked, None).unwrap();
        let before = hash(&s);
        let refusal = call(&r, &mut s, "river.brush", stroke(&FROM_SEA, 7)).unwrap_err();
        assert!(refusal.error.message().english().contains("locked"), "{:?}", refusal.error);
        assert_eq!(hash(&s), before);
        // The land is not written inland, so its lock does not stand in the way.
        call(&r, &mut s, "river.brush", stroke(&INLAND, 7)).unwrap();
    }
}

#[test]
fn the_same_stroke_and_seed_give_the_same_crack() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let crack = |seed: u64| {
        let (mut s, _) = island();
        call(&r, &mut s, "river.brush", stroke(&FROM_SEA, seed)).unwrap();
        hash(&s)
    };
    assert_eq!(crack(11), crack(11));
    assert_ne!(crack(11), crack(12), "the seed shapes the crack");
}

#[test]
fn a_river_brush_refuses_what_it_cannot_draw_with_nothing_changed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (s, _) = island();
    let mut from_water = stroke(&INLAND, 1);
    from_water["from_water"] = json!(true);
    for (params, says) in [
        (stroke(&[[20.0, 20.0], [24.0, 20.0]], 1), "too short"),
        (from_water, "touches no water"),
        (stroke(&[[-60.0, 10.0], [-20.0, 60.0], [-50.0, 120.0]], 1), "does not reach land"),
    ] {
        let mut s = s.clone();
        let before = hash(&s);
        let refusal = call(&r, &mut s, "river.brush", params).unwrap_err();
        let text = refusal.error.message().english();
        assert!(text.contains(says), "{text}");
        assert_eq!(hash(&s), before);
    }
}

/// The land regions of the land layer, in layer order.
fn land_ids(map: &Map) -> Vec<ObjectId> {
    let land = map.layer(CoreKind::WorldLand).unwrap();
    land.nodes.iter().flat_map(|n| n.objects().iter()).copied().filter(|id| matches!(map.object(*id).unwrap().payload(), Payload::Painted { .. })).collect()
}

/// Review of #468: two samples, far out at sea and well inland, with no meanders; the step that
/// crosses the coast is longer than the cut may reach from the mouth, and the coast is still cut.
#[test]
fn a_sparse_stroke_from_far_out_at_sea_still_cuts_the_coast() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, land) = island();
    let area = land_area(s.map().unwrap(), land);
    let samples = json!([{"t_ms": 0.0, "x": -100.0, "y": 50.0, "scale": 0.5}, {"t_ms": 200.0, "x": 75.0, "y": 50.0, "scale": 0.5}]);
    let params = json!({"device": "synthetic", "samples": samples, "seed": 5, "recipe": {"amplitude": 0.0, "jaggedness": 0.0, "irregularity": 0.0}});
    let done = call(&r, &mut s, "river.brush", params).unwrap();
    assert_eq!(done.value["cut"], json!([land.raw()]), "{}", done.value);
    assert_eq!(done.value["at_sea"], json!(true));
    let map = s.map().unwrap();
    assert!(!on_land(map, land, [2.0, 50.0]), "the coast at the mouth was not cut");
    assert!(land_area(map, land) < area);
}

/// A cut across two land regions writes an entry into each, in one undo step; a lock on either
/// refuses the whole crack with nothing changed.
#[test]
fn a_cut_across_two_land_regions_cuts_both_or_neither() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _) = island();
    fill(&mut s, json!([[[-10, 40], [30, 40], [30, 60], [-10, 60]]]));
    let ids = land_ids(s.map().unwrap());
    assert_eq!(ids.len(), 2);
    let before = hash(&s);
    let contents: Vec<_> = ids.iter().map(|id| s.map().unwrap().object(*id).unwrap().content().clone()).collect();

    let mut locked = s.clone();
    let map = locked.map().unwrap();
    let mut content = map.object(ids[1]).unwrap().content().clone();
    content.locked = true;
    let with_lock = map.with_object(ids[1], content, &mut Bookkeeping::default()).unwrap();
    locked = Session::with_map(with_lock, None).unwrap();
    let held = hash(&locked);
    let refusal = call(&r, &mut locked, "river.brush", stroke(&FROM_SEA, 7)).unwrap_err();
    assert!(refusal.error.message().english().contains("locked"), "{:?}", refusal.error);
    assert_eq!(hash(&locked), held);

    let done = call(&r, &mut s, "river.brush", stroke(&FROM_SEA, 7)).unwrap();
    let mut cut: Vec<u64> = serde_json::from_value(done.value["cut"].clone()).unwrap();
    cut.sort_unstable();
    let mut want: Vec<u64> = ids.iter().map(|id| id.raw()).collect();
    want.sort_unstable();
    assert_eq!(cut, want, "both regions are cut");
    for (id, content) in ids.iter().zip(&contents) {
        assert_ne!(s.map().unwrap().object(*id).unwrap().content(), content, "a region was left uncut");
        assert!(!on_land(s.map().unwrap(), *id, [2.0, 50.0]));
    }
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo takes back the river and both cuts");
}

/// A new river in a look that draws its banks as a hairline has banks that are seen; as the look has them it is on asking, and in a
/// look with a pen of its own for them; a river that is there keeps its own through an edit.
#[test]
fn a_new_river_has_banks_that_are_seen() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    for (pack, look, given) in [("world-parchment", "parchment", true), ("world-pencil", "graphite", false), ("world-marker", "black", false)] {
        let mut s = Session::new().with_packs(packs.clone());
        call(&r, &mut s, "map.new", json!({ "kind": "world", "title": "Vale", "seed": 3 })).unwrap();
        call(&r, &mut s, "look.apply", json!({ "pack": pack, "look": look })).unwrap();
        fill(&mut s, json!([[[-900, -700], [900, -700], [900, 700], [-900, 700]]]));
        let bank = |s: &Session, id: u64| match s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() {
            fantasymapcraft_doc::Payload::Line(l) => match l.shape {
                fantasymapcraft_doc::LineShape::River { preset, .. } => preset.bank_mu,
                _ => panic!("not a river"),
            },
            _ => panic!("not a line"),
        };
        let mut draw = |tool: &str, p: Value| call(&r, &mut s, tool, p).unwrap().value["ids"]["object"].as_u64().unwrap();
        let steps = json!([[-300, 0], [0, 40], [300, 0]]);
        let by_points = draw("river.draw", json!({ "steps": steps }));
        let by_brush = draw(
            "river.brush",
            json!({ "device": "synthetic", "samples": [{"t_ms":0,"x":-300,"y":200,"scale":1},{"t_ms":50,"x":0,"y":230,"scale":1},{"t_ms":100,"x":300,"y":200,"scale":1}] }),
        );
        let as_the_look = draw("river.draw", json!({ "steps": [[-300, 400], [300, 400]], "preset": { "bank": "look" } }));
        assert_eq!([bank(&s, by_points).is_some(), bank(&s, by_brush).is_some()], [given; 2], "{look}");
        assert_eq!(bank(&s, as_the_look), None, "{look}");
        call(&r, &mut s, "river.edit", json!({ "id": as_the_look, "preset": { "taper": 0.2 } })).unwrap();
        assert_eq!(bank(&s, as_the_look), None, "{look}: an edit leaves them");
    }
}

/// A stream whose mouth joins a river with colours of its own has them too, drawn by hand, by points or moved there, and that is said; not one that
/// was given its own, nor one that joins a river of the look's colours.
#[test]
fn a_stream_has_the_colours_of_the_river_it_joins() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = vale();
    let draw = |s: &mut Session, steps: Value, more: Value| {
        let mut p = json!({ "steps": steps, "seed": 1, "preset": { "amplitude": 0, "mouth_width": 20 } });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let out = call(&r, s, "river.draw", p).unwrap();
        (out.value["ids"]["object"].as_u64().unwrap(), out.notices.iter().filter(|n| n.english().contains("colours")).count())
    };
    let style = |s: &Session, id: u64| s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().content().style.clone();
    let (rand, _) = draw(&mut s, json!([[-300, 0], [300, 0]]), json!({}));
    let (plain, said) = draw(&mut s, json!([[-150, -250], [-150, 0]]), json!({}));
    assert!(style(&s, plain).is_empty() && said == 0);
    call(&r, &mut s, "object.restyle", json!({ "ids": [rand], "role": "sea", "colour": "#7a90a0" })).unwrap();
    let own = style(&s, rand);
    let (stream, said) = draw(&mut s, json!([[0, -250], [0, 0]]), json!({}));
    assert!(!own.is_empty() && style(&s, stream) == own && said == 1);
    let (given, said) = draw(&mut s, json!([[150, -250], [150, 0]]), json!({ "colours": { "sea": "#102030" } }));
    assert!(style(&s, given) != own && !style(&s, given).is_empty() && said == 0);
    let brushed = call(&r, &mut s, "river.brush", stroke(&[[75.0, 250.0], [75.0, 125.0], [75.0, 0.0]], 1)).unwrap();
    assert!(style(&s, brushed.value["ids"]["object"].as_u64().unwrap()) == own && brushed.notices.iter().any(|n| n.english().contains("colours")));
    // One already there takes them as its end is brought there, and keeps what it has when it is moved again.
    let (far, _) = draw(&mut s, json!([[-250, 250], [-250, 150]]), json!({}));
    assert!(style(&s, far).is_empty());
    call(&r, &mut s, "river.edit", json!({ "id": far, "steps": [{ "move": { "index": 1, "x": -250, "y": 0 } }] })).unwrap();
    assert_eq!(style(&s, far), own);
}

/// A World map in Parchment with land all about its middle.
pub(crate) fn vale() -> Session {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r, &mut s, "map.new", json!({ "kind": "world", "title": "Vale", "seed": 3 })).unwrap();
    call(&r, &mut s, "look.apply", json!({ "pack": "world-parchment", "look": "parchment" })).unwrap();
    fill(&mut s, json!([[[-900, -700], [900, -700], [900, 700], [-900, 700]]]));
    s
}
