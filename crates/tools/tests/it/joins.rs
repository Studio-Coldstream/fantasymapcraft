//! Rivers let into what they join, and what follows the water they join (`tools`' `joins`); the bridges a road is told to make; the
//! room a fill leaves roads.

use super::adapt::points;
use super::*;
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Line, LineEnd, LineShape, Payload, RoadRoom};

fn r() -> Registry {
    fantasymapcraft_tools::registry().unwrap()
}

fn line(s: &Session, id: u64) -> Line {
    match s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        other => panic!("not a line: {other:?}"),
    }
}

fn made(s: &mut Session, name: &str, params: Value) -> u64 {
    call(&r(), s, name, params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

/// The last step of line `id`, in map units.
fn end(s: &Session, id: u64) -> [f64; 2] {
    let p = *line(s, id).steps.last().unwrap();
    [p.x as f64 / QUANTA_PER_MU as f64, p.y as f64 / QUANTA_PER_MU as f64]
}

/// A river 20 map units wide from west to east at `y`, without meanders.
fn wide(y: f64) -> Value {
    json!({"name":"Rand","steps":[[-300, y],[300, y]],"preset":{"width":20,"taper":-1,"amplitude":0,"jaggedness":0,"irregularity":0},"seed":1})
}

/// A beck 8 wide from the north to (0, `to`), its ends free unless told.
fn beck(to: f64) -> Value {
    json!({"name":"Beck","steps":[[0,-200],[0,-100],[0,to]],"preset":{"width":8,"taper":-1,"amplitude":0,"jaggedness":0,"irregularity":0},"seed":2,"ends":{"first":"free","last":"free"}})
}

/// Land, with the river at y = 0.
fn valley() -> (Session, u64) {
    let mut s = session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    let river = made(&mut s, "river.draw", wide(0.0));
    (s, river)
}

/// An end that joins a river lies on its middle wherever its steps left it: short of it, in it, and past its far bank, by an edit and
/// as it is drawn; the mouth is that end, and the outcome says where it is. One drawn into the river joins it by itself. It is one undo
/// step. One too far off is refused with how far it is, and nothing changes.
#[test]
fn an_end_that_joins_a_river_lies_on_its_middle() {
    for to in [-20.0, -8.0, 4.0, 14.0] {
        let (mut s, river) = valley();
        let id = made(&mut s, "river.draw", beck(to));
        let before = hash(&s);
        let done = call(&r(), &mut s, "river.edit", json!({"id": id, "ends": {"last": {"joins": river}}})).unwrap().value;
        let [x, y] = end(&s, id);
        assert!(x.abs() < 1.0 && y.abs() < 0.1, "from {to} to {x}, {y}");
        assert!(done["mouth"] == "last" && done["let_in"]["last"] == json!([x, y]) && done["let_in"]["first"].is_null(), "{done}");
        let now = hash(&s);
        // It is there already: asked again, it stays.
        let again = call(&r(), &mut s, "river.edit", json!({"id": id, "ends": {"last": {"joins": river}}})).unwrap().value;
        assert!(again["let_in"].is_null() && hash(&s) == now, "{again}");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before);
        let mut drawn = beck(to);
        drawn["ends"] = json!({"last": {"joins": river}});
        let id = made(&mut s, "river.draw", drawn);
        assert!(end(&s, id)[1].abs() < 0.1);
        // Without a word of it, only one drawn into the water joins it.
        let (mut s, river) = valley();
        let mut found = beck(to);
        found.as_object_mut().unwrap().remove("ends");
        let id = made(&mut s, "river.draw", found);
        assert_eq!(line(&s, id).ends[1] == LineEnd::Joins(ObjectId::from_raw(river).unwrap()), to.abs() < 10.0, "{to}");
    }
    let (mut s, river) = valley();
    let far = beck(-190.0 + 40.0);
    let far = json!({"steps": [[0, -390], [0, -200]], "preset": far["preset"], "ends": far["ends"]});
    let id = made(&mut s, "river.draw", far);
    let before = hash(&s);
    let why = call(&r(), &mut s, "river.edit", json!({"id": id, "ends": {"last": {"joins": river}}})).unwrap_err().to_string();
    assert!(why.contains("190 map units") && why.contains("Rand") && hash(&s) == before, "{why}");
}

/// An end that joins a lake lies in its water, not past its middle: from outside it, and one that ran through it stops halfway.
#[test]
fn an_end_that_joins_a_lake_lies_in_its_water() {
    for to in [-45.0, 70.0] {
        let (mut s, _) = valley();
        let square = json!([[-60, 40], [60, 40], [60, 140], [-60, 140]]);
        let lake = made(&mut s, "land.outline", json!({"lake": true, "sketch": square, "rockiness": 0, "detail": 1, "seed": 1}));
        let steps = if to < 0.0 { json!([[-200, 90], [-80, 90]]) } else { json!([[-200, 90], [0, 90], [75, 90]]) };
        let preset = json!({"width": 8, "taper": -1, "amplitude": 0});
        let id = made(&mut s, "river.draw", json!({"steps": steps, "preset": preset, "ends": {"first": "free", "last": {"joins": lake}}}));
        let [x, y] = end(&s, id);
        assert!((-59.0..=1.0).contains(&x) && (y - 90.0).abs() < 2.0, "{x}, {y}");
    }
}

/// What a river joins is followed in the same undo step: the river it joins edited or given another width of bend, it lies on its
/// middle again, and so does one that joins it in turn; a fill that keeps off them all is what deriving it anew gives. What is gone lets
/// the end go free, with a road's size for its bridge over it.
#[test]
fn an_end_follows_the_water_it_joins_and_is_free_when_that_is_gone() {
    let mut s = symbol_session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    let river = made(&mut s, "river.draw", wide(0.0));
    let mut first = beck(-5.0);
    first["ends"] = json!({"first": "free", "last": {"joins": river}});
    let side = made(&mut s, "river.draw", first);
    let preset = json!({"width": 4, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
    let small = made(&mut s, "river.draw", json!({"steps": [[-150, -100], [-3, -100]], "preset": preset, "ends": {"first": "free", "last": {"joins": side}}}));
    let road = made(&mut s, "route.draw", json!({"class": "road", "steps": [[100, -100], [100, 100]], "bridges": [{"river": river, "size": 2}]}));
    let ask = json!({"polygon": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]], "mix": [{"slot": "terrain.mountain"}], "spacing": 8, "seed": 3});
    let wood = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let before = hash(&s);

    let moved = json!({"id": river, "steps": [{"move": {"index": 0, "x": -300, "y": 40}}, {"move": {"index": 1, "x": 300, "y": 40}}]});
    let done = call(&r(), &mut s, "river.edit", moved).unwrap();
    assert!((end(&s, side)[1] - 40.0).abs() < 1.5, "{:?} {:?}", end(&s, side), done.notices);
    assert!((end(&s, small)[0]).abs() < 1.5, "{:?}", end(&s, small));
    assert!(done.value["adapted"].as_array().unwrap().iter().any(|a| a["line"] == side), "{}", done.value);
    let stands = points(&s, wood);
    call(&r(), &mut s, "scatter.rederive", json!({"fill": wood})).unwrap();
    assert_eq!(stands, points(&s, wood), "the wood keeps off the rivers as they now run");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step with what followed it");

    // Too far to follow: it stays, still joined, and that is said.
    let gone = json!({"id": river, "steps": [{"move": {"index": 0, "x": -300, "y": 390}}, {"move": {"index": 1, "x": 300, "y": 390}}]});
    let done = call(&r(), &mut s, "river.edit", gone).unwrap();
    assert!(end(&s, side)[1].abs() < 0.1 && done.notices.iter().any(|n| n.english().contains("Beck") && n.english().contains("no longer reaches")));
    call(&r(), &mut s, "history.undo", json!({})).unwrap();

    let steps = line(&s, side).steps;
    call(&r(), &mut s, "object.delete", json!({"ids": [river]})).unwrap();
    let left = line(&s, side);
    assert!(left.ends == [LineEnd::Free; 2] && left.steps == steps && line(&s, road).bridges.is_none(), "{left:?}");
    assert!(line(&s, small).ends[1] != LineEnd::Free, "what it joins is still there");
    call(&r(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    // A locked one is left as it is, and named.
    call(&r(), &mut s, "object.set_locked", json!({"ids": [side], "locked": true})).unwrap();
    let done = call(&r(), &mut s, "object.delete", json!({"ids": [river]})).unwrap();
    assert!(line(&s, side).ends[1] != LineEnd::Free && done.notices.iter().any(|n| n.english().contains("Beck") && n.english().contains("locked")));
}

/// A river's banks have a width by command, kept by other edits and taken back by name.
#[test]
fn a_rivers_banks_are_given_and_taken_back() {
    let (mut s, river) = valley();
    let bank = |s: &Session| if let LineShape::River { preset, .. } = line(s, river).shape { preset.bank_mu } else { None };
    let before = hash(&s);
    for (preset, want) in
        [(json!({"bank": 1.5}), Some(1.5)), (json!({"width": 30}), Some(1.5)), (json!({"bank": 0}), Some(0.0)), (json!({"bank": "look", "width": 20}), None)]
    {
        call(&r(), &mut s, "river.edit", json!({"id": river, "preset": preset})).unwrap();
        assert_eq!(bank(&s), want, "{preset}");
    }
    assert_eq!(hash(&s), before);
    for bad in [json!(-1), json!(0.001), json!("wide")] {
        assert!(call(&r(), &mut s, "river.edit", json!({"id": river, "preset": {"bank": bad}})).is_err(), "{bad}");
    }
}

/// A road's bridges are sized by command, all or over one river, in order; the usual again leaves the road as it was. A river it does not
/// cross is said, and what is no river or no road refused.
#[test]
fn a_roads_bridges_are_sized_all_or_over_one_river() {
    let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r(), &mut s, "map.new", json!({"kind": "world"})).unwrap();
    let river = made(&mut s, "river.draw", wide(0.0));
    let other = made(&mut s, "river.draw", wide(200.0));
    let road = made(&mut s, "route.draw", json!({"class": "road", "steps": [[0, -100], [0, 100]]}));
    let (before, sizes) = (hash(&s), |s: &Session| line(s, road).bridges.map(|b| (b.size, b.over.iter().map(|o| (o.river.raw(), o.size)).collect::<Vec<_>>())));
    for (changes, want) in [
        (json!([{"size": 2}]), Some((Some(2.0), vec![]))),
        (json!([{"river": river, "size": "none"}]), Some((Some(2.0), vec![(river, 0.0)]))),
        (json!([{"river": river, "size": "usual"}]), Some((Some(2.0), vec![]))),
        (json!([{"size": "none"}, {"river": river, "size": 1}]), Some((Some(0.0), vec![(river, 1.0)]))),
        (json!([{"size": "usual"}]), None),
    ] {
        let done = call(&r(), &mut s, "route.edit", json!({"id": road, "bridges": changes})).unwrap();
        assert!(sizes(&s) == want && !done.notices.iter().any(|n| n.english().contains("cross")), "{changes}: {:?} {:?}", sizes(&s), done.notices);
    }
    assert_eq!(hash(&s), before);
    let done = call(&r(), &mut s, "route.edit", json!({"id": road, "bridges": [{"river": other, "size": 2}]})).unwrap();
    assert!(done.notices.iter().any(|n| n.english().contains("does not cross")), "{:?}", done.notices);
    call(&r(), &mut s, "route.edit", json!({"id": road, "class": "sea_route"})).unwrap();
    assert!(line(&s, road).bridges.is_none(), "a sea route has none");
    for (id, bad) in [(road, json!([{"size": 2}])), (road, json!([{"size": 20}])), (road, json!([{"river": road, "size": 2}]))] {
        assert!(call(&r(), &mut s, "route.edit", json!({"id": id, "bridges": bad})).is_err(), "{bad}");
    }
}

/// A new fill keeps whole symbols off the roads it keeps off, one of dashes alone too; told so, only their feet, which leaves less of the
/// ground below a road bare; and a fill stored before it could be said is arranged again as it was.
#[test]
fn a_fill_keeps_its_symbols_or_only_their_feet_off_a_road() {
    let dashes = json!({"casing": 0, "fill": 0, "dash": {"width": 3, "on": 6, "off": 4}});
    for style in [Some(dashes), None] {
        let mut s = symbol_session();
        fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
        let mut road = json!({"class": "road", "steps": [[-300, 0], [300, 0]]});
        if let Some(style) = &style {
            road["style"] = style.clone();
        }
        made(&mut s, "route.draw", road);
        let ask = json!({"polygon": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]], "mix": [{"slot": "terrain.mountain"}], "spacing": 8, "seed": 3});
        let wood = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
        // How near the road the nearest tree below it stands, and above it.
        let near = |s: &Session| {
            let ys: Vec<f64> = points(s, wood).iter().map(|p| p[1]).collect();
            [ys.iter().copied().filter(|y| *y >= 0.0).fold(f64::INFINITY, f64::min), -ys.iter().copied().filter(|y| *y < 0.0).fold(f64::NEG_INFINITY, f64::max)]
        };
        let whole = near(&s);
        call(&r(), &mut s, "scatter.update", json!({"fill": wood, "roads": "feet"})).unwrap();
        let feet = near(&s);
        assert!(whole[0] > whole[1] && feet[0] < whole[0] && feet[1] > 1.5, "a tree rises above its foot: {whole:?} {feet:?}");
        // As it was stored before: nothing off a road of dashes, whole symbols off another.
        let id = ObjectId::from_raw(wood).unwrap();
        let mut content = s.map().unwrap().object(id).unwrap().content().clone();
        let Payload::FillArea(area) = &mut content.payload else { unreachable!() };
        assert_eq!(area.roads, Some(RoadRoom::Feet));
        area.roads = None;
        let map = s.map().unwrap().with_object(id, content, &mut Default::default()).unwrap();
        let mut old = Session::with_map(map, s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()));
        call(&r(), &mut old, "scatter.rederive", json!({"fill": wood})).unwrap();
        let [below, above] = near(&old);
        assert!(if style.is_some() { below.min(above) < 1.5 } else { [below, above] == whole }, "{below} {above} {whole:?}");
    }
}

/// And off rivers and lakes the same way: whole symbols in a new fill or spray, their feet where told so, and in a fill stored
/// before it could be said.
#[test]
fn a_fill_keeps_its_symbols_or_only_their_feet_off_water() {
    for lake in [false, true] {
        let mut s = symbol_session();
        fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
        if lake {
            call(&r(), &mut s, "land.outline", json!({ "sketch": [[-300, -20], [300, -20], [300, 20], [-300, 20]], "lake": true, "band": 6, "seed": 2 }))
                .unwrap();
        } else {
            let even = json!({ "mouth_width": 40, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0 });
            made(&mut s, "river.draw", json!({ "steps": [[-300, 0], [300, 0]], "preset": even }));
        }
        let mix = json!([{"slot": "terrain.mountain"}]);
        let ask = json!({"polygon": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]], "mix": mix, "spacing": 8, "seed": 3});
        let wood = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
        // How near the middle of the water the nearest peak below it stands.
        let below = |at: Vec<[f64; 2]>| at.iter().map(|p| p[1]).filter(|y| *y >= 0.0).fold(f64::INFINITY, f64::min);
        let whole = below(points(&s, wood));
        call(&r(), &mut s, "scatter.update", json!({"fill": wood, "water": "feet"})).unwrap();
        let feet = below(points(&s, wood));
        assert!(whole > feet + 1.0, "lake {lake}: a peak rises above its foot: {whole} {feet}");

        let id = ObjectId::from_raw(wood).unwrap();
        let mut content = s.map().unwrap().object(id).unwrap().content().clone();
        let Payload::FillArea(area) = &mut content.payload else { unreachable!() };
        assert_eq!(area.water, Some(RoadRoom::Feet));
        area.water = None;
        let map = s.map().unwrap().with_object(id, content, &mut Default::default()).unwrap();
        let mut old = Session::with_map(map, s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()));
        call(&r(), &mut old, "scatter.rederive", json!({"fill": wood})).unwrap();
        assert_eq!(below(points(&old, wood)), feet, "one stored before stays as it was arranged");

        let samples: Vec<Value> = (0..60).map(|i| json!({ "t_ms": i * 10, "x": -180 + 6 * i, "y": 30, "scale": 1 })).collect();
        let mut nearest = |water: &str| {
            let ask = json!({ "device": "mouse", "samples": samples, "mix": mix, "spacing": 6, "half_width": 60, "keep_on_land": true, "water": water, "avoid": [{"core": "world.water"}], "seed": 5 });
            let made = call(&r(), &mut s, "scatter.spray", ask).unwrap().value;
            let map = s.map().unwrap();
            let at = made["instances"].as_array().unwrap().iter().filter_map(|i| match map.object(ObjectId::from_raw(i.as_u64()?)?)?.payload() {
                Payload::Instance { xform, .. } => Some([xform.point().to_mu().0.0, xform.point().to_mu().1.0]),
                _ => None,
            });
            below(at.collect())
        };
        assert!(nearest("whole") > nearest("feet") + 1.0, "lake {lake}: by the brush too");
    }
}

/// Three rivers, drawn in the order `drawn` tells: the main one from west to east, a beck slanting into it, and one that leaves the main one
/// and ends in the beck. By name.
fn three(drawn: [&str; 3]) -> (Session, std::collections::BTreeMap<&str, u64>) {
    let mut s = session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    let even = |width: u32| json!({"width": width, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
    let mut ids = std::collections::BTreeMap::new();
    for name in drawn {
        let (steps, width) = match name {
            "main" => (json!([[-300, 0], [300, 0]]), 20),
            "beck" => (json!([[0, -200], [60, 0]]), 10),
            _ => (json!([[-150, 0], [-140, -90], [30, -100]]), 6),
        };
        let free = json!({"first": "free", "last": "free"});
        ids.insert(name, made(&mut s, "river.draw", json!({"name": name, "steps": steps, "preset": even(width), "seed": 1, "ends": free})));
    }
    call(&r(), &mut s, "river.edit", json!({"id": ids["beck"], "ends": {"last": {"joins": ids["main"]}}})).unwrap();
    call(&r(), &mut s, "river.edit", json!({"id": ids["side"], "ends": {"first": {"joins": ids["main"]}, "last": {"joins": ids["beck"]}}})).unwrap();
    (s, ids)
}

fn main_moved(main: u64) -> Value {
    json!({"id": main, "steps": [{"move": {"index": 0, "x": -300, "y": 40}}, {"move": {"index": 1, "x": 300, "y": 40}}]})
}

/// A river that joins two, one of which joins the other, follows the second as it lies once it has followed the first, whichever of them was
/// drawn first; all of it one undo step.
#[test]
fn a_river_follows_after_everything_it_joins_whatever_was_drawn_first() {
    let mut seen = Vec::new();
    for drawn in [["side", "main", "beck"], ["beck", "side", "main"], ["main", "beck", "side"]] {
        let (mut s, ids) = three(drawn);
        let (before, was) = (hash(&s), line(&s, ids["side"]).steps);
        call(&r(), &mut s, "river.edit", main_moved(ids["main"])).unwrap();
        let steps = [line(&s, ids["beck"]).steps, line(&s, ids["side"]).steps];
        assert!(steps[1].first() != was.first() && steps[1].last() != was.last(), "{drawn:?}: {:?} from {was:?}", steps[1]);
        // On the middle of the beck as it runs now: asked again, nothing moves.
        let again = call(&r(), &mut s, "river.edit", json!({"id": ids["side"], "ends": {"last": {"joins": ids["beck"]}}})).unwrap().value;
        assert!(again["let_in"].is_null(), "{drawn:?}: {again}");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "{drawn:?}: one undo step");
        seen.push(steps);
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "the same rivers whatever was drawn first: {seen:?}");
}

/// Rivers are not joined in a round, short or long, by command or by drawing one into another; a map that has one all the same is edited to the
/// same result whatever was drawn first: the ends that make the round stay, the others follow.
#[test]
fn rivers_do_not_go_round() {
    let (mut s, ids) = three(["main", "beck", "side"]);
    let before = hash(&s);
    for (river, to, way) in [("main", "beck", "beck"), ("main", "side", "side"), ("beck", "side", "side")] {
        let ask = json!({"id": ids[river], "ends": {"first": {"joins": ids[to]}}});
        let why = call(&r(), &mut s, "river.edit", ask).unwrap_err().to_string();
        assert!(why.contains("in a round") && why.contains(way) && hash(&s) == before, "{river} into {to}: {why}");
    }
    // Its end drawn into the beck, which flows into it: it joins nothing.
    let into = json!({"id": ids["main"], "steps": [{"move": {"index": 0, "x": 15, "y": -150}}]});
    call(&r(), &mut s, "river.edit", into).unwrap();
    assert_eq!(line(&s, ids["main"]).ends[0], LineEnd::Free);

    let mut seen = Vec::new();
    for drawn in [["main", "beck", "side"], ["side", "beck", "main"]] {
        let (s, ids) = three(drawn);
        // The beck and the side river flow into each other: no command makes that, a file may have it.
        let beck = ObjectId::from_raw(ids["beck"]).unwrap();
        let mut content = s.map().unwrap().object(beck).unwrap().content().clone();
        let Payload::Line(l) = &mut content.payload else { unreachable!() };
        l.ends[0] = LineEnd::Joins(ObjectId::from_raw(ids["side"]).unwrap());
        let map = s.map().unwrap().with_object(beck, content, &mut Default::default()).unwrap();
        let mut s = Session::with_map(map, None).unwrap();
        let (before, was) = (hash(&s), [line(&s, ids["beck"]).steps, line(&s, ids["side"]).steps]);
        call(&r(), &mut s, "river.edit", main_moved(ids["main"])).unwrap();
        let now = [line(&s, ids["beck"]).steps, line(&s, ids["side"]).steps];
        assert!(now[0].first() == was[0].first() && now[0].last() != was[0].last(), "{drawn:?}: the beck still follows the main river");
        assert!(now[1].last() == was[1].last() && now[1].first() != was[1].first(), "{drawn:?}: and so does the side river, not the beck");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "{drawn:?}: one undo step");
        seen.push(now);
    }
    assert_eq!(seen[0], seen[1]);
}

/// A river joins by itself only one that is seen: not one hidden, or at 0 %, with its layer. A command joins it to that one all the same, and a
/// locked one is joined like any, and stays as it is.
#[test]
fn a_river_joins_by_itself_only_one_that_is_seen() {
    let into = |s: &mut Session, layer: Option<u64>| {
        let mut p = beck(4.0);
        p.as_object_mut().unwrap().remove("ends");
        if let Some(layer) = layer {
            p["layer"] = json!(layer);
        }
        let id = made(s, "river.draw", p);
        (id, line(s, id).ends[1])
    };
    for hide in [None, Some(("layer.set_visible", json!({"on": false}))), Some(("layer.set_opacity", json!({"opacity": 0})))] {
        let (mut s, river) = valley();
        let main = LineEnd::Joins(ObjectId::from_raw(river).unwrap());
        // What is drawn next lies in a layer of its own, which stays seen.
        let layer = s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldWater).unwrap().insert_into.0.raw();
        let other = call(&r(), &mut s, "layer.add", json!({"core": "world.water", "name": "Becks"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
        let hidden = hide.is_some();
        if let Some((name, mut params)) = hide {
            params["layer"] = json!(layer);
            call(&r(), &mut s, name, params).unwrap();
        }
        let (id, end) = into(&mut s, Some(other));
        assert_eq!(end, if hidden { LineEnd::Free } else { main });
        call(&r(), &mut s, "river.edit", json!({"id": id, "ends": {"last": {"joins": river}}})).unwrap();
        assert_eq!(line(&s, id).ends[1], main, "asked for by name");
    }
    let (mut s, river) = valley();
    call(&r(), &mut s, "object.set_locked", json!({"ids": [river], "locked": true})).unwrap();
    let was = line(&s, river);
    assert_eq!(into(&mut s, None).1, LineEnd::Joins(ObjectId::from_raw(river).unwrap()));
    assert_eq!(line(&s, river), was);
}

/// An end that stops short of water joins it when it is given a reach (`snap`), and not without one, nor past it: the river or lake
/// nearest, each end by itself; the mouth is the end in the river, not the one in the lake it begins in. One undo takes back river and
/// join, and an end moved near a river joins it as one drawn there.
#[test]
fn an_end_short_of_water_joins_it_within_its_reach() {
    let joins = |id: u64| LineEnd::Joins(ObjectId::from_raw(id).unwrap());
    let near = json!({"snap": {"reach": 10}});
    let (mut s, river) = valley();
    // The river's bank is at -10.
    for (to, ends, joined) in [
        (-16.0, json!({"first": near, "last": near}), true),
        (-16.0, json!(null), false),
        (-30.0, json!({"last": near}), false),
        (-30.0, json!({"last": {"snap": {"reach": 25}}}), true),
        // With no reach of its own, half the river's width.
        (-13.0, json!({"last": {"snap": {}}}), true),
        (-16.0, json!({"last": {"snap": {}}}), false),
    ] {
        let before = hash(&s);
        let mut p = beck(to);
        p["ends"] = ends.clone();
        let done = call(&r(), &mut s, "river.draw", p).unwrap().value;
        let id = done["ids"]["object"].as_u64().unwrap();
        assert_eq!(line(&s, id).ends, [LineEnd::Free, if joined { joins(river) } else { LineEnd::Free }], "{to} {ends}");
        assert_eq!((done["mouth"] == "last", end(&s, id)[1].abs() < 0.1), (joined, joined), "{to} {ends}: {done}");
        if !joined {
            // Its end moved near the river.
            let edit = json!({"id": id, "steps": [{"move": {"index": 2, "x": 0, "y": -16}}], "ends": {"last": near}});
            let done = call(&r(), &mut s, "river.edit", edit).unwrap().value;
            assert!(line(&s, id).ends[1] == joins(river) && done["mouth"] == "last" && end(&s, id)[1].abs() < 0.1, "{to}: {done}");
            call(&r(), &mut s, "history.undo", json!({})).unwrap();
        }
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "one undo takes back river and join");
    }

    // From a lake, a hair short of it, to the river, a hair short of that: both.
    let square = json!([[-60, -200], [60, -200], [60, -120], [-60, -120]]);
    let lake = made(&mut s, "land.outline", json!({"lake": true, "sketch": square, "rockiness": 0, "detail": 1, "seed": 1}));
    // Its shore, drawn anew from the sketch, is a little inside it.
    for first in [-118.0, -140.0] {
        let steps = json!([[0, first], [0, -60], [0, -16]]);
        let p = json!({"steps": steps, "preset": beck(0.0)["preset"], "seed": 2, "ends": {"first": near, "last": near}});
        let done = call(&r(), &mut s, "river.draw", p).unwrap().value;
        let l = line(&s, done["ids"]["object"].as_u64().unwrap());
        assert_eq!((l.ends, &done["mouth"]), ([joins(lake), joins(river)], &json!("last")), "from {first}: {done}");
        assert!(l.steps[0].y as f64 / (QUANTA_PER_MU as f64) < -120.0, "it begins in the lake");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
    }
}

/// Two rivers that spring from one place do not join: an end by another's own tip is its own, however near; one beside its course joins.
#[test]
fn an_end_beside_another_rivers_tip_does_not_join_it() {
    let (mut s, river) = valley();
    for (x, y, joined) in [(-306.0, 0.0, false), (-303.0, -14.0, false), (-270.0, -14.0, true)] {
        let p = json!({"steps": [[x, y], [x, -100], [x, -200]], "preset": beck(0.0)["preset"], "seed": 2, "ends": {"first": {"snap": {"reach": 10}}}});
        let id = made(&mut s, "river.draw", p);
        assert_eq!(line(&s, id).ends[0] == LineEnd::Joins(ObjectId::from_raw(river).unwrap()), joined, "{x}, {y}");
    }
}

/// The river brush joins as the tool does: a stroke that ends in a river by itself, one that ends short of it with `snap`; its mouth is
/// there, and the land is not cut.
#[test]
fn a_brushed_river_joins_the_river_it_ends_in_or_near() {
    for (to, snap, joined) in [(-4.0, json!(null), true), (-16.0, json!(null), false), (-16.0, json!({"reach": 10}), true)] {
        let (mut s, river) = valley();
        let samples: Vec<Value> = (0..=20).map(|i| json!({"t_ms": f64::from(i) * 16.0, "x": 0, "y": -200.0 + (200.0 + to) * f64::from(i) / 20.0})).collect();
        let mut p = json!({"device": "synthetic", "samples": samples, "recipe": {"mouth_width": 8, "amplitude": 0}, "seed": 4});
        if !snap.is_null() {
            p["snap"] = snap.clone();
        }
        let done = call(&r(), &mut s, "river.brush", p).unwrap().value;
        let id = done["ids"]["object"].as_u64().unwrap();
        assert_eq!(line(&s, id).ends[1] == LineEnd::Joins(ObjectId::from_raw(river).unwrap()), joined, "{to} {snap}: {done}");
        assert_eq!((done["mouth"] == "last", &done["cut"]), (joined, &json!([])));
        if joined {
            assert!(end(&s, id)[1].abs() < 1.0, "it is let into it: {:?}", end(&s, id));
        }
    }
}

/// A river drawn in two waters and one whose end is moved there have the same mouth: at the sea before a river, in a river before a lake.
/// A mouth given wins, and an edit that brings no end into other water leaves it.
#[test]
fn a_river_dragged_into_other_water_has_the_mouth_of_one_drawn_there() {
    let near = json!({"snap": {"reach": 10}});
    let square = json!([[-60, -200], [60, -200], [60, -120], [-60, -120]]);
    let preset = beck(0.0)["preset"].clone();
    for (end, ends) in [([0, -16], json!({"last": near})), ([0, -4], json!(null)), ([500, -160], json!(null))] {
        let (mut s, _) = valley();
        made(&mut s, "land.outline", json!({"lake": true, "sketch": square, "rockiness": 0, "detail": 1, "seed": 1}));
        let drawn = call(&r(), &mut s, "river.draw", json!({"steps": [[0, -160], [0, -60], end], "preset": preset, "seed": 2, "ends": ends})).unwrap().value;
        assert_eq!(drawn["mouth"], "last", "{end:?}: {drawn}");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();

        let id = made(&mut s, "river.draw", json!({"steps": [[0, -160], [0, -60], [0, -40]], "preset": preset, "seed": 2}));
        assert_eq!(line(&s, id).ends[1], LineEnd::Free);
        let moved = json!({"id": id, "steps": [{"move": {"index": 2, "x": end[0], "y": end[1]}}], "ends": ends});
        let done = call(&r(), &mut s, "river.edit", moved.clone()).unwrap().value;
        assert_eq!((&done["mouth"], &done["ends"]), (&drawn["mouth"], &drawn["ends"]), "{end:?}");
        // Set by hand, it stays through an edit of its course.
        call(&r(), &mut s, "river.edit", json!({"id": id, "mouth": "first"})).unwrap();
        let done = call(&r(), &mut s, "river.edit", json!({"id": id, "steps": [{"move": {"index": 1, "x": 20, "y": -70}}]})).unwrap().value;
        assert_eq!(done["mouth"], "first", "{end:?}");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        let mut told = moved;
        told["mouth"] = json!("first");
        assert_eq!(call(&r(), &mut s, "river.edit", told).unwrap().value["mouth"], "first", "{end:?}: as told");
    }
}

/// A river between a lake and the sea, or a lake and a larger one, flows to the sea or the larger, whichever end is drawn first, by the
/// tool and by the brush, and the brush cuts that shore alone: a lake cut out of the land is a lake as a painted one is, though it is off the
/// land as the sea is. An end told to be at the coast is taken at its word. It is one undo step.
#[test]
fn a_river_out_of_a_lake_flows_to_the_sea_drawn_either_way() {
    let lake = [[-40, -40], [40, -40], [40, 40], [-40, 40]];
    let wide = [[-180, 100], [180, 100], [180, 380], [-180, 380]];
    let ground = |painted: bool| {
        let mut s = session();
        let land = [[-400, -400], [400, -400], [400, 400], [-400, 400]];
        let hole = |mut ring: [[i32; 2]; 4]| {
            ring.reverse();
            ring
        };
        fill(&mut s, if painted { json!([land, hole(wide)]) } else { json!([land, hole(lake), hole(wide)]) });
        if painted {
            made(&mut s, "land.outline", json!({"lake": true, "sketch": lake, "rockiness": 0, "detail": 1, "seed": 1}));
        }
        s
    };
    for painted in [false, true] {
        for (what, way) in [("the sea", [[0, 0], [150, -10], [300, 0], [450, 0]]), ("a larger lake", [[0, 0], [10, 50], [0, 80], [0, 140]])] {
            for back in [false, true] {
                let mut steps = way.to_vec();
                if back {
                    steps.reverse();
                }
                let name = format!("{what} {painted} {back}");
                let to = if back { "first" } else { "last" };
                let mut s = ground(painted);
                let before = hash(&s);
                let done = call(&r(), &mut s, "river.draw", json!({"steps": steps, "preset": {"mouth_width": 8}, "seed": 2})).unwrap().value;
                assert_eq!(done["mouth"], to, "{name}: {done}");
                call(&r(), &mut s, "history.undo", json!({})).unwrap();
                assert_eq!(hash(&s), before, "{name}");
                // Every few map units along it, as a hand draws.
                let along =
                    steps.windows(2).flat_map(|w| (0..20).map(|k| [0, 1].map(|i| f64::from(w[0][i]) + f64::from(w[1][i] - w[0][i]) * f64::from(k) / 20.0)));
                let samples: Vec<Value> = along.enumerate().map(|(k, [x, y])| json!({"t_ms": k as f64 * 16.0, "x": x, "y": y})).collect();
                let brushed = json!({"device": "synthetic", "samples": samples, "recipe": {"mouth_width": 8, "amplitude": 0}, "seed": 4});
                let done = call(&r(), &mut s, "river.brush", brushed).unwrap().value;
                assert!(done["mouth"] == to && done["at_sea"] == true && done["in_lake"] == (what != "the sea"), "{name}: {done}");
                let steps =
                    s.map().unwrap().objects().iter().find_map(|o| if let Payload::Line(l) = o.payload() { Some(l.steps.clone()) } else { None }).unwrap();
                let (one, other) = (*steps.first().unwrap(), *steps.last().unwrap());
                let (mouth, source) = if back { (one, other) } else { (other, one) };
                let far = |p: fantasymapcraft_geom::GridPoint| p.x.abs().max(p.y.abs()) as f64 / 1024.0;
                assert!(far(mouth) > 90.0 && far(source) < 45.0, "{name}: {mouth:?} {source:?}");
            }
        }
    }
    // Two painted lakes: into the larger too, but for ends given by name.
    let mut s = ground(true);
    let small = s.map().unwrap().objects().iter().map(|o| o.id()).max().unwrap().raw();
    let sketch = json!([[-200, -300], [200, -300], [200, -120], [-200, -120]]);
    let large = made(&mut s, "land.outline", json!({"lake": true, "sketch": sketch, "rockiness": 0, "detail": 1, "seed": 1}));
    for (steps, to) in [(json!([[0, 0], [10, -90], [0, -200]]), "last"), (json!([[0, -200], [10, -90], [0, 0]]), "first")] {
        let done = call(&r(), &mut s, "river.draw", json!({"steps": steps, "preset": {"mouth_width": 8}, "seed": 2})).unwrap().value;
        assert_eq!(done["mouth"], to, "{done}");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
    }
    let told = json!({"steps": [[0, 0], [10, -90], [0, -200]], "seed": 2, "ends": {"first": {"joins": small}, "last": {"joins": large}}});
    assert_eq!(call(&r(), &mut s, "river.draw", told).unwrap().value["mouth"], "first");
    let mut s = ground(false);
    let told = json!({"steps": [[0, 0], [150, -10], [450, 0]], "preset": {"mouth_width": 8}, "seed": 2, "ends": {"first": "coast", "last": "coast"}});
    assert_eq!(call(&r(), &mut s, "river.draw", told).unwrap().value["mouth"], "first");
}

/// A river that comes out of a lake, painted or cut out of the land, is no hairline where it leaves it, drawn by its steps or with the brush
/// and either way; one that starts at a spring is, and so is one that is told how thin it starts.
#[test]
fn a_river_out_of_a_lake_starts_with_width() {
    let ring = [[-60, -60], [60, -60], [60, 60], [-60, 60]];
    for cut in [true, false] {
        let mut s = session();
        let land = [[-400, -400], [400, -400], [400, 400], [-400, 400]];
        let hole = [ring[3], ring[2], ring[1], ring[0]];
        fill(&mut s, if cut { json!([land, hole]) } else { json!([land]) });
        if !cut {
            made(&mut s, "land.outline", json!({"lake": true, "sketch": ring, "rockiness": 0, "detail": 1, "seed": 1}));
        }
        // How wide the river from `from` to the sea is just outside the lake, 80 of its 450 map units along.
        let mut width = |from: i32, back: bool, brush: bool, taper: Option<f64>| {
            let mut steps: Vec<[i32; 2]> = (0..=30).map(|i| [from + (450 - from) * i / 30, 0]).collect();
            if back {
                steps.reverse();
            }
            let mut shape = json!({"mouth_width": 12, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
            if let Some(taper) = taper {
                shape["taper"] = json!(taper);
            }
            let (name, params) = if brush {
                let samples: Vec<Value> = steps.iter().enumerate().map(|(i, [x, y])| json!({"t_ms": i as f64 * 16.0, "x": x, "y": y})).collect();
                ("river.brush", json!({"device": "synthetic", "samples": samples, "recipe": shape, "seed": 4}))
            } else {
                ("river.draw", json!({"steps": steps, "preset": shape, "seed": 4}))
            };
            let id = made(&mut s, name, params);
            let river = super::line::river(&line(&s, id));
            let at = |p: &fantasymapcraft_geom::GridPoint| (p.x - i64::from(from + 80) * QUANTA_PER_MU).abs();
            let k = (0..river.centreline.len()).min_by_key(|&k| at(&river.centreline[k])).unwrap();
            let wide = (river.left[k].y - river.right[k].y).abs() as f64 / QUANTA_PER_MU as f64;
            call(&r(), &mut s, "history.undo", json!({})).unwrap();
            wide
        };
        for brush in [false, true] {
            for back in [false, true] {
                let (lake, told, spring) = (width(0, back, brush, None), width(0, back, brush, Some(0.6)), width(70, back, brush, None));
                assert!(lake > 4.0 && told < 2.0 && spring < 3.0, "cut {cut}, brush {brush}, back {back}: {lake} {told} {spring}");
            }
        }
    }
}

/// A river made as wide all along and back again starts as a new one there does: with width out of a lake, as a point from a spring.
#[test]
fn a_river_out_of_a_lake_has_its_width_back_when_it_is_no_longer_even() {
    let mut s = session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]], [[-60, 60], [60, 60], [60, -60], [-60, -60]]]));
    for from in [0, 70] {
        let id = made(&mut s, "river.draw", json!({"steps": [[from, 0], [250, 0], [450, 0]], "seed": 4}));
        let taper = |s: &Session| match &line(s, id).shape {
            LineShape::River { preset, .. } => preset.taper,
            _ => unreachable!(),
        };
        let new = taper(&s);
        call(&r(), &mut s, "route.restyle", json!({"ids": [id], "even": true})).unwrap();
        assert!(taper(&s) < new, "from {from}: as wide all along");
        call(&r(), &mut s, "route.restyle", json!({"ids": [id], "even": false})).unwrap();
        assert_eq!(taper(&s), new, "from {from}");
    }
}

/// A brush stroke asked to begin at water may begin in another river: a river that flows into it, widest there, and no land is cut.
#[test]
fn a_brushed_river_from_another_river_flows_into_it() {
    let (mut s, river) = valley();
    let samples: Vec<Value> = (0..=20).map(|i| json!({"t_ms": f64::from(i) * 16.0, "x": 0, "y": -10.0 * f64::from(i)})).collect();
    let p = json!({"device": "synthetic", "samples": samples, "recipe": {"mouth_width": 8}, "seed": 4, "from_water": true});
    let done = call(&r(), &mut s, "river.brush", p).unwrap().value;
    assert_eq!((&done["mouth"], &done["ends"][0], &done["cut"]), (&json!("first"), &json!({"joins": river}), &json!([])), "{done}");
}

/// What keeps off a river keeps off it as it is drawn, narrowed into the one it ends in: that one made wider, and with it the end of a river
/// no edit touched, a fill beside them stands as deriving it anew has it.
#[test]
fn a_fill_follows_a_rivers_end_as_the_river_it_ends_in_changes() {
    let mut s = symbol_session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    let thin = json!({"name":"Rand","steps":[[-300, 0],[300, 0]],"preset":{"width":6,"taper":-1,"amplitude":0,"jaggedness":0,"irregularity":0},"seed":1});
    let river = made(&mut s, "river.draw", thin);
    let preset = json!({"width": 60, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
    let ends = json!({"first": "free", "last": {"joins": river}});
    let side = made(&mut s, "river.draw", json!({"steps": [[0, -250], [0, 0]], "preset": preset, "seed": 2, "ends": ends}));
    let ask = json!({"polygon": [[[-90, -200], [90, -200], [90, 60], [-90, 60]]], "mix": [{"slot": "terrain.mountain"}], "spacing": 8, "seed": 3});
    let wood = call(&r(), &mut s, "scatter.fill", ask).unwrap().value["fill"].as_u64().unwrap();
    let (before, was) = (line(&s, side), points(&s, wood));
    call(&r(), &mut s, "river.edit", json!({"id": river, "preset": {"width": 50}})).unwrap();
    assert_eq!(line(&s, side), before, "its own settings and steps stay");
    let stands = points(&s, wood);
    assert_ne!(stands, was);
    call(&r(), &mut s, "scatter.rederive", json!({"fill": wood})).unwrap();
    assert_eq!(stands, points(&s, wood));
}

/// A preview beside a river is of the rivers it is drawn by too: the one it ends in, or the next on from that, made wider, a Keep of the
/// preview is refused, though nothing else it names changed. What none of them read changes nothing.
#[test]
fn a_preview_beside_a_river_is_stale_once_a_river_on_from_it_changes() {
    let preset = |width: u32| json!({"width": width, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
    for (changed, stale) in [(0, true), (1, true), (2, false)] {
        let mut s = symbol_session();
        fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
        let last = made(&mut s, "river.draw", json!({"steps": [[-300, 0], [300, 0]], "preset": preset(6), "seed": 1}));
        let next = made(&mut s, "river.draw", json!({"steps": [[-200, -200], [0, 0]], "preset": preset(16), "seed": 2, "ends": {"last": {"joins": last}}}));
        let other = made(&mut s, "river.draw", json!({"steps": [[-300, 300], [300, 300]], "preset": preset(6), "seed": 1}));
        let side = made(&mut s, "river.draw", json!({"steps": [[-20, -250], [-15, -15]], "preset": preset(50), "seed": 2, "ends": {"last": {"joins": next}}}));
        let mut ask = json!({"polygon": [[[-90, -200], [90, -200], [90, 60], [-90, 60]]], "mix": [{"slot": "terrain.mountain"}], "spacing": 8,
            "keep_on_land": false, "avoid": [{"object": side}]});
        let shown = call(&r(), &mut s, "scatter.preview", json!({"fill": ask})).unwrap().value;
        ask["stamp"] = shown["stamp"].clone();
        let id = [last, next, other][changed];
        call(&r(), &mut s, "river.edit", json!({"id": id, "preset": {"width": 40}})).unwrap();
        let kept = call(&r(), &mut s, "scatter.fill", ask);
        assert_eq!(kept.is_err(), stale, "{changed}: {:?}", kept.map(|k| k.value["fill"].clone()));
        if let Err(e) = kept {
            assert_eq!(e.to_string(), fantasymapcraft_engine::ToolError::BaseChanged.to_string());
        }
    }
}

/// A stroke of mountains along a river, kept on land, gives about as many as one that is not, on the stroke's bank; one with no room for
/// any says so, and changes nothing.
#[test]
fn a_stroke_beside_a_river_gives_mountains_beside_it() {
    let mut s = symbol_session();
    fill(&mut s, json!([[[-400, -400], [400, -400], [400, 400], [-400, 400]]]));
    made(&mut s, "river.draw", json!({"steps": [[-300, 0], [300, 0]], "preset": {"width": 8, "amplitude": 0, "taper": -1}, "seed": 1}));
    let samples = |from: [f64; 2], to: [f64; 2]| {
        (0..=20)
            .map(|i| json!({"t_ms": 10 * i, "x": from[0] + (to[0] - from[0]) * f64::from(i) / 20.0, "y": from[1] + (to[1] - from[1]) * f64::from(i) / 20.0}))
            .collect::<Vec<_>>()
    };
    let spray = |s: &mut Session, y: f64, land: bool| {
        let mut p = json!({"device": "mouse", "samples": samples([-200.0, y], [200.0, y]), "mix": [{"slot": "terrain.mountain"}], "seed": 3, "half_width": 6, "size": [4, 4]});
        if land {
            p["keep_on_land"] = json!(true);
            p["avoid"] = json!([{"core": "world.places"}, {"core": "world.water"}]);
        }
        let shown = call(&r(), s, "scatter.preview", json!({"spray": p, "instances": true})).unwrap();
        shown.value["instances"].as_array().unwrap().iter().map(|i| i["y"].as_f64().unwrap()).collect::<Vec<_>>()
    };
    for side in [-6.0f64, 6.0] {
        let (free, kept) = (spray(&mut s, side, false), spray(&mut s, side, true));
        assert!(free.len() > 2 && kept.len() * 2 >= free.len(), "{} beside {}", kept.len(), free.len());
        assert!(kept.iter().all(|y| y * side > 0.0), "across the river: {kept:?}");
    }
    // An island too small for any.
    let mut s = symbol_session();
    fill(&mut s, json!([[[-3, -3], [3, -3], [3, 3], [-3, 3]]]));
    let none = json!({"device": "mouse", "samples": samples([-2.0, 0.0], [2.0, 0.0]), "mix": [{"slot": "terrain.mountain"}], "seed": 3, "size": [4, 4], "keep_on_land": true});
    let shown = call(&r(), &mut s, "scatter.preview", json!({"spray": none, "instances": true})).unwrap();
    assert_eq!(shown.value["placed"], 0);
    assert!(shown.notices.iter().any(|n| n.english().contains("no room for symbols of this size")), "{:?}", shown.notices);
}

/// Where an edit's work does not suffice to follow every river that joins the one it changes, it is said of those that no longer meet it
/// and of no other: not when that river is only made wider, nor when it is moved where none joins it.
#[test]
fn what_could_not_be_followed_is_said_only_where_it_no_longer_meets() {
    let (mut s, _) = valley();
    // One of so many steps that following two rivers into it is more than an edit does.
    let steps: Vec<Value> = (0..600).map(|i| json!([f64::from(i) - 300.0, 60.0])).collect();
    let mut long = wide(60.0);
    long["steps"] = json!(steps);
    let main = made(&mut s, "river.draw", long);
    let becks: Vec<u64> = (0..4)
        .map(|k| {
            let mut b = beck(60.0);
            let x = -120.0 + f64::from(k) * 80.0;
            b["steps"] = json!([[x, 20.0], [x, 60.0]]);
            b["ends"] = json!({"last": {"joins": main}});
            made(&mut s, "river.draw", b)
        })
        .collect();
    let told = |s: &mut Session, params: Value| -> Vec<String> {
        let out = call(&r(), s, "river.edit", params).unwrap();
        out.notices.iter().map(|n| n.english()).filter(|n| n.contains("does not fit")).collect()
    };
    let wider = told(&mut s, json!({"id":main,"preset":{"width":26}}));
    assert!(wider.is_empty(), "{wider:?}");
    let far = told(&mut s, json!({"id":main,"steps":[{"move":{"index":599,"x":299,"y":75}}]}));
    assert!(far.is_empty(), "{far:?}");
    assert!(becks.iter().all(|&b| end(&s, b)[1] == 60.0));
    let moves: Vec<Value> = (0..600).map(|i| json!({"move":{"index":i,"x":i - 300,"y":90}})).collect();
    let away = told(&mut s, json!({"id":main,"steps":moves}));
    assert!(away.len() == 1 && away[0].contains("no longer meet"), "{away:?}");
}

/// A world in the look `look` of `pack`, its land crossed by a river that leaves the width of its banks to the look.
fn in_look(look: &str, pack: &str) -> (Session, u64) {
    let host = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
    let mut s = Session::new().with_look(host).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    call(&r(), &mut s, "map.new", json!({"kind": "world", "seed": 4})).unwrap();
    call(&r(), &mut s, "look.apply", json!({"look": look, "pack": pack})).unwrap();
    fill(&mut s, json!([[[-900, -400], [900, -400], [900, 400], [-900, 400]]]));
    let river = json!({"steps": [[-800, 0], [800, 0]], "preset": {"width": 8, "amplitude": 0, "taper": -1, "jaggedness": 0, "irregularity": 0}, "seed": 1});
    let id = made(&mut s, "river.draw", river);
    if look == "parchment" {
        // A new river there has banks of its own.
        let fantasymapcraft_doc::Payload::Line(l) = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() else {
            panic!("a river")
        };
        assert!(matches!(&l.shape, fantasymapcraft_doc::LineShape::River { preset, .. } if preset.bank_mu.is_some()));
    }
    (s, id)
}

/// How near the river of [`in_look`] a tree north of it stands, and how many trees there are.
fn nearest(s: &Session) -> (f64, usize) {
    let trees = s.map().unwrap().objects().iter().filter_map(|o| match o.payload() {
        fantasymapcraft_doc::Payload::Instance { xform, .. } => Some(xform.y as f64 / -1024.0 - 4.0),
        _ => None,
    });
    let trees: Vec<f64> = trees.filter(|gap| *gap > 0.0).collect();
    (trees.iter().copied().fold(f64::INFINITY, f64::min), trees.len())
}

/// A stroke beside a river that leaves its banks to the look stays off their line as the look draws it now: farther off where that is wide.
/// Another look moves none of it, and a preview made in one look is not kept in another.
#[test]
fn a_stroke_stays_off_the_line_of_a_bank_as_the_look_draws_it() {
    let bank = |s: &Session| fantasymapcraft_derive::build::river_bank_mu(s.look().unwrap());
    let samples: Vec<Value> = (0..=40).map(|i| json!({"t_ms": 10 * i, "x": -600 + 30 * i, "y": -5})).collect();
    let ask = json!({"device": "mouse", "samples": samples, "mix": [{"slot": "tree.conifer"}], "seed": 3, "half_width": 4, "size": [0.1, 0.1],
        "keep_on_land": true, "avoid": [{"core": "world.water"}]});
    let gap = |s: &Session| nearest(s).0;
    let mut gaps = Vec::new();
    for (look, pack) in [("graphite", "world-pencil"), ("black", "world-marker")] {
        let (mut s, _) = in_look(look, pack);
        call(&r(), &mut s, "scatter.spray", ask.clone()).unwrap();
        let (drawn, stands) = (bank(&s), gap(&s));
        assert!(drawn > fantasymapcraft_derive::build::BANK_MU, "{look}");
        assert!(stands.is_finite() && stands >= drawn / 2.0, "{look}: {stands} from the water, its line {drawn} wide");
        gaps.push((drawn, stands));
        let shown = call(&r(), &mut s, "scatter.preview", json!({"spray": ask})).unwrap().value;
        call(&r(), &mut s, "look.apply", json!({"look": "parchment", "pack": "world-parchment"})).unwrap();
        assert_eq!(gap(&s), stands, "another look moves nothing");
        let mut keep = ask.clone();
        keep["stamp"] = shown["stamp"].clone();
        let kept = call(&r(), &mut s, "scatter.spray", keep).unwrap_err();
        assert_eq!(kept.to_string(), fantasymapcraft_engine::ToolError::BaseChanged.to_string());
    }
    assert!(gaps[1].0 > gaps[0].0 && gaps[1].1 > gaps[0].1, "a wider line keeps them farther off: {gaps:?}");
}

/// A new fill keeps off the banks of a river that leaves them to the look as wide as that draws them then, and says so where that is not what
/// a fill that says nothing means. It keeps that width in another look, re-arranged or given another seed, and none of it moves for the
/// look.
#[test]
fn a_fill_keeps_the_width_of_the_banks_it_was_made_beside() {
    let area = |s: &Session, id: u64| match s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() {
        fantasymapcraft_doc::Payload::FillArea(a) => a.clone(),
        _ => panic!("a fill"),
    };
    let ask = json!({"polygon": [[[-300, -60], [300, -60], [300, 60], [-300, 60]]], "mix": [{"slot": "tree.conifer"}], "size": [0.1, 0.1], "seed": 3});
    let mut stood = Vec::new();
    for (look, pack, wide) in [("parchment", "world-parchment", None), ("graphite", "world-pencil", Some(0.8)), ("black", "world-marker", Some(4.0))] {
        let (mut s, river) = in_look(look, pack);
        let id = call(&r(), &mut s, "scatter.fill", ask.clone()).unwrap().value["fill"].as_u64().unwrap();
        assert_eq!(area(&s, id).bank_mu, wide, "{look}");
        let written = serde_json::to_value(area(&s, id)).unwrap();
        assert_eq!(written.get("bank_mu").is_some(), wide.is_some(), "{look}: written only where it says something");
        let (gap, trees) = nearest(&s);
        assert!(trees > 100 && gap >= wide.unwrap_or(0.0) / 2.0, "{look}: {gap} from the water");
        stood.push(gap);
        let Some(wide) = wide else { continue };

        let places = |s: &Session| {
            let all = s.map().unwrap().objects().iter().filter_map(|o| match o.payload() {
                fantasymapcraft_doc::Payload::Instance { xform, .. } => Some((o.id(), *xform)),
                _ => None,
            });
            all.collect::<Vec<_>>()
        };
        let before = places(&s);
        call(&r(), &mut s, "look.apply", json!({"look": "parchment", "pack": "world-parchment"})).unwrap();
        assert_eq!(places(&s), before, "{look}: another look moves nothing");
        let whole = |s: &mut Session| call(&r(), s, "scatter.preview", json!({"rederive": {"fill": id}})).unwrap().value;
        let same = |v: &Value| v["updated"] == json!(0) && v["created"] == json!(0) && v["removed"] == json!([]);
        assert!(same(&whole(&mut s)), "{look}: nor does working it out again");
        // The river moved a little: arranged about it, still as far from its line, and as the whole fill would be.
        call(&r(), &mut s, "river.edit", json!({"id": river, "steps": [{"insert": {"at": 1, "x": 0, "y": 6}}]})).unwrap();
        assert_ne!(places(&s), before);
        assert!(same(&whole(&mut s)), "{look}: a window of it is the whole");
        call(&r(), &mut s, "history.undo", json!({})).unwrap();
        call(&r(), &mut s, "scatter.update", json!({"fill": id, "seed": 8})).unwrap();
        assert!(nearest(&s).0 >= wide / 2.0, "{look}: with another seed too");
        assert_eq!(area(&s, id).bank_mu, Some(wide));
    }
    assert!(stood[1] < stood[2], "a wider line keeps them farther off: {stood:?}");
}
