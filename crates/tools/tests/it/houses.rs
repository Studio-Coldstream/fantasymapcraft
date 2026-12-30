//! Rows of houses along streets (R6 C4): what the commands build, and that the houses follow every
//! edit of what they stand by, in its own undo step, keeping what was done by hand.

use std::collections::BTreeMap;

use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::{LineShape, Payload, PlacementOverrides, SurfaceKind, Xform};

use crate::facing::town;

/// A town under test.
struct T {
    r: Registry,
    s: Session,
}

#[derive(Clone, Debug, PartialEq)]
struct House {
    street: u64,
    x: f64,
    y: f64,
    xform: Xform,
    by_hand: PlacementOverrides,
}

impl T {
    fn new() -> T {
        T { r: fantasymapcraft_tools::registry().unwrap(), s: town() }
    }

    fn run(&mut self, tool: &str, p: Value) -> Outcome {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
    }

    fn street(&mut self, class: &str, steps: Value) -> u64 {
        self.run("route.draw", json!({"class":class,"curve":"straight","steps":steps})).value["ids"]["object"].as_u64().unwrap()
    }

    /// The houses of rows that stand, by id.
    fn houses(&self) -> BTreeMap<u64, House> {
        let map = self.s.map().unwrap();
        let house = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, area: Some((street, _)), placement, .. } if !placement.tombstone => {
                let at = xform.point().to_mu();
                Some((o.id().raw(), House { street: street.raw(), x: at.0.0, y: at.1.0, xform: *xform, by_hand: *placement }))
            }
            _ => None,
        };
        map.objects().iter().filter_map(|o| house(o)).collect()
    }

    fn exists(&self, id: u64) -> Option<&Payload> {
        self.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).map(|o| o.payload())
    }
}

/// How many of `was` still stand just as they did.
fn same(was: &BTreeMap<u64, House>, now: &BTreeMap<u64, House>) -> usize {
    was.iter().filter(|(id, h)| now.get(id) == Some(h)).count()
}

#[test]
fn a_row_lines_its_street_on_the_sides_and_the_part_asked_for_as_one_undo_step() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [-100, 0], [100, 0], [300, 0]]));
    let empty = hash(&t.s);
    t.run("houses.row", json!({"street":street,"seed":7}));
    let both = t.houses();
    assert!(both.values().filter(|h| h.y < -7.0).count() > 10 && both.values().filter(|h| h.y > 7.0).count() > 10, "both sides: {}", both.len());
    assert!(both.values().all(|h| h.y.abs() > 7.0), "none in the street");
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&t.s), empty, "one undo takes the row and its houses away");

    t.run("houses.row", json!({"street":street,"seed":7,"side":"left","between":[[-90, 5], [90, -5]]}));
    let part = t.houses();
    assert!(!part.is_empty() && part.values().all(|h| h.y < 0.0 && h.x.abs() < 110.0), "one side of one part: {part:?}");
    assert!(part.values().all(|h| both.values().any(|b| b.xform == h.xform)), "as they stand when the whole street has a row");

    // A setting alone: fewer houses, each one of those that stood.
    t.run("houses.row", json!({"street":street,"side":"left","between":[[-90, 5], [90, -5]],"density":0.5}));
    let fewer = t.houses();
    assert!(!fewer.is_empty() && fewer.len() < part.len() && same(&fewer, &part) == fewer.len());

    t.run("houses.row", json!({"street":street,"seed":7}));
    t.run("houses.clear", json!({"street":street,"between":[[-300, 0], [-100, 0]]}));
    let rest = t.houses();
    assert!(rest.values().any(|h| h.x > 100.0) && rest.values().all(|h| h.x > -105.0), "cleared in one part only");
    t.run("houses.clear", json!({"street":street}));
    assert!(t.houses().is_empty());
    assert!(call(&t.r, &mut t.s, "houses.clear", json!({"street":street})).is_err(), "nothing left to clear");
}

/// A part asked for exactly begins and ends at its two points, on straight streets and on smooth ones, as the picture of it says: the
/// street gets a step there, goes on where it went, and the houses beside the part stay as they were. At a step it ends at that.
#[test]
fn an_exact_part_ends_where_it_is_told() {
    use fantasymapcraft_doc::LineShape;
    for curve in ["straight", "smooth"] {
        let mut t = T::new();
        let bent = json!([[-300, 0], [0, if curve == "smooth" { 60 } else { 0 }], [300, 0]]);
        let out = t.run("route.draw", json!({ "class": "street", "curve": curve, "steps": bent }));
        let street = out.value["ids"]["object"].as_u64().unwrap();
        let line = |t: &T| match t.s.map().unwrap().object(ObjectId::from_raw(street).unwrap()).unwrap().payload() {
            Payload::Line(l) => l.clone(),
            other => panic!("{other:?}"),
        };
        assert!(matches!(line(&t).shape, LineShape::Route { .. }));
        let (from, to) = ([-200.0, 30.0], [-60.0, 30.0]);
        let seen = fantasymapcraft_tools::houses::reach(t.s.map().unwrap(), from, Some(to), false, 60.0, true).unwrap();
        for edge in &seen.edges {
            let ends = [edge[0][0], edge[edge.len() - 1][0]];
            assert!((ends[0] - from[0]).abs() < 25.0 && (ends[1] - to[0]).abs() < 25.0, "{curve}: shown from {ends:?}");
        }
        t.run("houses.row", json!({ "street": street, "seed": 7, "between": [from, to], "exact": true }));
        let part = t.houses();
        assert!(part.len() > 5 && part.values().all(|h| (-215.0..-40.0).contains(&h.x)), "{curve}: {part:?}");
        assert!(part.values().any(|h| h.x < -170.0) && part.values().any(|h| h.x > -90.0), "{curve}: it is filled");
        assert_eq!(line(&t).steps.len(), 5, "{curve}: a step at either end");
        // Another part that meets it: no step is added where one is, and the first houses stand, but for one beside the meeting.
        t.run("houses.row", json!({ "street": street, "between": [to, [300.0, 0.0]], "exact": true }));
        assert_eq!(line(&t).steps.len(), 5, "{curve}: both ends are at steps");
        let moved = part.iter().filter(|(id, h)| t.houses().get(id) != Some(h)).map(|(_, h)| h.x).collect::<Vec<_>>();
        assert!(moved.iter().all(|x| *x > -90.0), "{curve}: {moved:?}");
        // Taken off the middle of the street.
        t.run("houses.clear", json!({ "street": street, "between": [[-100.0, 30.0], [100.0, 30.0]], "exact": true }));
        assert!(t.houses().values().all(|h| h.x < -80.0 || h.x > 80.0), "{curve}: cleared from point to point");
    }
}

/// Part of a street's houses taken away, built again or lined on the other side moves no house elsewhere on the street, however long its
/// stretches are: a part ends at its two points where that is so, else at a step, and says it; with no such place it is refused.
#[test]
fn a_part_moves_no_house_elsewhere_on_its_street() {
    let refused = |t: &mut T, tool: &str, p: Value| call(&t.r, &mut t.s, tool, p).unwrap_err().message().english();
    let steps = |t: &T, street: u64| match t.exists(street) {
        Some(Payload::Line(l)) => l.steps.len(),
        _ => 0,
    };
    let beside = |all: &BTreeMap<u64, House>, [lo, hi]: [f64; 2]| -> BTreeMap<u64, House> {
        all.iter().filter(|(_, h)| h.x < lo || h.x > hi).map(|(id, h)| (*id, h.clone())).collect()
    };
    for curve in ["straight", "smooth"] {
        let mut t = T::new();
        let bend = if curve == "smooth" { 40 } else { 0 };
        let drawn = t.run("route.draw", json!({"class": "street", "curve": curve, "steps": [[-300, 0], [-20, bend], [300, 0]]}));
        let street = drawn.value["ids"]["object"].as_u64().unwrap();
        t.run("houses.row", json!({"street": street, "seed": 7}));
        let whole = t.houses();
        let part = json!({"street": street, "between": [[-200.0, 30.0], [-150.0, 30.0]], "exact": true});
        t.run("houses.clear", part.clone());
        let left = t.houses();
        let outside = beside(&whole, [-215.0, -135.0]);
        assert_eq!(beside(&left, [-215.0, -135.0]), outside, "{curve}");
        assert!(outside.len() > 10 && !left.values().any(|h| (-190.0..-160.0).contains(&h.x)), "{curve}: taken from point to point");
        assert_eq!(steps(&t, street), 3, "{curve}: the street is as it was");
        // Another edit, and another street, leave the gap.
        t.street("street", json!([[250, -300], [250, 300]]));
        assert!(!t.houses().values().any(|h| (-190.0..-160.0).contains(&h.x)), "{curve}");
        call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
        // Built again there, each is what it was.
        let mut again = part.clone();
        again["rebuild"] = json!(true);
        t.run("houses.row", again);
        let places = |all: BTreeMap<u64, House>| all.into_values().map(|h| (h.xform.point(), h.xform)).collect::<BTreeMap<_, _>>();
        assert_eq!(places(t.houses()), places(whole.clone()), "{curve}");

        // Of another kind they cannot be there: nothing is done, and why is said.
        let before = hash(&t.s);
        let mut denser = part.clone();
        denser["density"] = json!(0.2);
        assert!(refused(&mut t, "houses.row", denser).contains("other houses"), "{curve}");
        assert_eq!(hash(&t.s), before);
        // Over more than one stretch, the whole one in between changes and its neighbours don't.
        let mut wide = json!({"street": street, "between": [[-200.0, 30.0], [300.0, 0.0]], "exact": true, "density": 0.2});
        let said = t.run("houses.row", wide.clone());
        assert!(said.notices.iter().any(|n| n.english().contains("not just where you asked")), "{curve}: {:?}", said.notices);
        assert_eq!(same(&beside(&whole, [-50.0, 400.0]), &t.houses()), beside(&whole, [-50.0, 400.0]).len(), "{curve}");
        assert!(t.houses().len() < whole.len(), "{curve}: fewer in the other stretch");
        // The other side: the houses there stand, so the row goes on to the steps, and says so.
        t.run("houses.clear", json!({"street": street}));
        t.run("houses.row", json!({"street": street, "seed": 7, "side": "left"}));
        let one = t.houses();
        wide = json!({"street": street, "between": [[-200.0, 30.0], [-150.0, 30.0]], "exact": true, "side": "right"});
        let said = t.run("houses.row", wide);
        assert!(said.notices.iter().any(|n| n.english().contains("not just where you asked")));
        assert_eq!(same(&one, &t.houses()), one.len(), "{curve}: the first side stands");
        assert!(t.houses().values().filter(|h| !one.values().any(|o| o.xform == h.xform)).all(|h| h.x < 20.0), "{curve}: no farther than the step");
    }
    // Part after part along a street without steps between: each ends where it is told and leaves the last as it was.
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street": street, "seed": 7, "between": [[-200, 0], [-60, 0]], "exact": true}));
    let first = t.houses();
    let said = t.run("houses.row", json!({"street": street, "between": [[-100, 0], [100, 0]], "exact": true}));
    let now = t.houses();
    assert!(!said.notices.iter().any(|n| n.english().contains("not just where you asked")), "{:?}", said.notices);
    // But for a house right beside the new ones, which may give them room.
    let moved = first.iter().filter(|(id, h)| now.get(id) != Some(h)).map(|(_, h)| h.x).collect::<Vec<_>>();
    assert!(moved.len() < 3 && moved.iter().all(|x| *x > -80.0), "{moved:?}");
    assert!(now.values().any(|h| h.x > 70.0) && now.values().all(|h| h.x < 115.0));
    // Where the last house was taken the row is gone, so houses of any kind may come, from point to point.
    for part in [[-205, -100], [-100, 105]] {
        t.run("houses.clear", json!({"street": street, "between": [[part[0], 0], [part[1], 0]], "exact": true}));
    }
    assert!(t.houses().is_empty());
    t.run("houses.row", json!({"street": street, "between": [[-40, 0], [40, 0]], "exact": true, "density": 1.0}));
    assert!(t.houses().values().all(|h| h.x.abs() < 55.0) && t.houses().len() > 4);
}

#[test]
fn houses_follow_their_street_and_those_farther_off_stay_as_they_were() {
    let mut t = T::new();
    let street = t.street("street", json!([[-600, 0], [-200, 0], [200, 0], [600, 0]]));
    t.run("houses.row", json!({"street":street,"seed":3}));
    let was = t.houses();

    // A new lane that meets it: the houses in its way make room, the rest keep their place.
    t.run("route.draw", json!({"class":"alley","curve":"straight","steps":[[400, 200], [400, 0]],"ends":{"last":{"snap":{}}}}));
    let met = t.houses();
    let far = |h: &House| h.x < 100.0;
    let before: BTreeMap<_, _> = was.iter().filter(|(_, h)| far(h)).map(|(i, h)| (*i, h.clone())).collect();
    assert!(before.len() > 20 && same(&before, &met) == before.len(), "{} of {} far houses as they were", same(&before, &met), before.len());
    assert!(met.values().all(|h| h.y < 0.0 || (h.x - 400.0).abs() > 5.0), "none stands in the lane");
    let Some(Payload::Line(l)) = t.exists(street) else { panic!() };
    assert_eq!(l.steps.len(), 5, "the lane put a step into the street");
    let kept = was.keys().filter(|id| met.contains_key(id)).count();
    assert!(kept * 10 >= was.len() * 8, "most beside the new step are still the same houses: {kept} of {}", was.len());

    // One end moved: the houses of that stretch turn with it.
    t.run("route.edit", json!({"id":street,"steps":[{"move":{"index":0,"x":-600,"y":150}}]}));
    let moved = t.houses();
    assert!(moved.iter().filter(|(_, h)| h.x < -260.0).all(|(_, h)| h.xform.rotation % 16384 != 0), "turned to the street as it runs now");
    assert_eq!(same(&met, &moved), met.iter().filter(|(id, h)| moved.get(id) == Some(h)).count());
    let before: BTreeMap<_, _> = met.iter().filter(|(_, h)| h.x > -100.0).map(|(i, h)| (*i, h.clone())).collect();
    assert_eq!(same(&before, &moved), before.len(), "beyond the stretch nothing moved");

    // Undone, all is as it was.
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(t.houses(), met);
}

#[test]
fn houses_keep_off_a_square_water_and_a_building_placed_by_hand() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":5,"density":1}));
    let full = t.houses();
    let within = |h: &House, [l, t, r, b]: [f64; 4]| h.x > l && h.x < r && h.y > t && h.y < b;
    let square = [-200.0, 7.5, -120.0, 90.0];
    assert!(full.values().any(|h| within(h, square)));
    let outline = json!([[square[0], square[1]], [square[2], square[1]], [square[2], square[3]], [square[0], square[3]]]);
    let id = t.run("surface.draw", json!({"kind":"square","outline":outline})).value["ids"]["object"].as_u64().unwrap();
    assert!(matches!(t.exists(id), Some(Payload::Surface(s)) if s.kind == SurfaceKind::Square));
    assert!(!t.houses().values().any(|h| within(h, square)), "the square is open");
    t.run("object.delete", json!({"ids":[id]}));
    assert_eq!(t.houses().len(), full.len(), "and built up again without it");

    let church = t.run("symbol.place", json!({"slot":"town.church","x":100,"y":-22,"seed":1})).value["ids"]["object"].as_u64().unwrap();
    let after = t.houses();
    assert!(after.len() < full.len(), "houses made way for the church");
    t.run("object.move", json!({"ids":[church],"offset":[0, -300]}));
    assert_eq!(t.houses().len(), full.len());
}

#[test]
fn what_was_done_to_a_house_by_hand_stays() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [0, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":11}));
    let was = t.houses();
    let near =
        |x: f64, y: f64| *was.iter().min_by(|a, b| ((a.1.x - x).abs() + (a.1.y - y).abs()).total_cmp(&((b.1.x - x).abs() + (b.1.y - y).abs()))).unwrap().0;
    let (gone, moved) = (near(-150.0, -20.0), near(150.0, 20.0));
    t.run("object.delete", json!({"ids":[gone]}));
    t.run("object.move", json!({"ids":[moved],"offset":[0, 60]}));
    let hand = t.houses();
    assert!(!hand.contains_key(&gone) && hand[&moved].by_hand.moved);
    let hole = was[&gone].clone();
    let empty = |h: &BTreeMap<u64, House>| !h.values().any(|h| (h.x - hole.x).abs() < 3.0 && (h.y - hole.y).abs() < 6.0);
    assert!(empty(&hand), "no other house takes its place");

    t.run("route.edit", json!({"id":street,"steps":[{"insert":{"at":3,"x":500,"y":0}}]}));
    let longer = t.houses();
    assert!(longer.len() > hand.len() && empty(&longer), "longer street, the gap still there");
    assert_eq!(longer[&moved].xform, hand[&moved].xform, "the moved house where it was put");

    // With the street gone, only the house changed by hand is left, an ordinary building.
    let out = t.run("object.delete", json!({"ids":[street]}));
    assert!(t.houses().is_empty() && t.exists(gone).is_none());
    assert!(matches!(t.exists(moved), Some(Payload::Instance { area: None, xform, .. }) if *xform == hand[&moved].xform));
    assert!(out.notices.iter().any(|n| n.english().contains("ordinary building")), "{:?}", out.value);
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(t.houses(), longer);
}

#[test]
fn a_locked_buildings_layer_keeps_its_houses_and_says_so() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":2}));
    let was = t.houses();
    let layer = t.s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::CityBuildings).unwrap().insert_into.0.raw();
    t.run("layer.set_locked", json!({"layer":layer,"on":true}));
    let out = t.run("route.edit", json!({"id":street,"steps":[{"move":{"index":1,"x":300,"y":80}}]}));
    assert!(out.notices.iter().any(|n| n.english().contains("locked")), "{:?}", out.value);
    assert_eq!(t.houses(), was);
    let before = hash(&t.s);
    for tool in ["houses.row", "houses.clear"] {
        assert!(call(&t.r, &mut t.s, tool, json!({"street":street})).unwrap_err().message().english().contains("locked"), "{tool}");
    }
    assert_eq!(hash(&t.s), before);
    t.run("layer.set_locked", json!({"layer":layer,"on":false}));
    t.run("route.edit", json!({"id":street,"steps":[{"move":{"index":1,"x":300,"y":90}}]}));
    assert_ne!(t.houses(), was, "the next edit brings them up to date");

    // A street deleted under the lock goes; the houses it left are cleared by the next edit.
    let other = t.street("street", json!([[-300, 400], [300, 400]]));
    t.run("houses.row", json!({"street":other,"seed":2}));
    let was = t.houses();
    t.run("layer.set_locked", json!({"layer":layer,"on":true}));
    let out = t.run("object.delete", json!({"ids":[street]}));
    assert_eq!(out.notices.iter().filter(|n| n.english().contains("locked")).count(), 1, "{:?}", out.value);
    assert_eq!(t.houses(), was);
    t.run("layer.set_locked", json!({"layer":layer,"on":false}));
    t.run("route.edit", json!({"id":other,"steps":[{"move":{"index":1,"x":300,"y":420}}]}));
    let now = t.houses();
    assert!(!now.is_empty() && now.values().all(|h| h.street == other));
}

/// A house locked by hand is never in the way of an edit of its street, nor changed by it.
#[test]
fn a_locked_house_stays_whatever_becomes_of_its_street() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":2}));
    let (kept, was) = t.houses().into_iter().find(|(_, h)| h.x > 100.0).unwrap();
    t.run("object.set_locked", json!({"ids":[kept],"locked":true}));
    t.run("route.edit", json!({"id":street,"steps":[{"move":{"index":1,"x":-100,"y":0}}]}));
    assert_eq!(t.houses().get(&kept), Some(&was));
    t.run("object.delete", json!({"ids":[street]}));
    assert_eq!(t.houses(), BTreeMap::from([(kept, was)]));
}

/// However many streets one edit deletes, no house is left to a street that is gone.
#[test]
fn many_streets_deleted_at_once_take_all_their_houses() {
    let mut t = T::new();
    let mut streets = Vec::new();
    for i in 0..90 {
        let y = -980 + i * 22;
        let street = t.street("alley", json!([[-900, y], [900, y]]));
        t.run("houses.row", json!({"street":street,"seed":i,"yards":0.0}));
        streets.push(street);
    }
    assert!(t.houses().len() > 3000, "{}", t.houses().len());
    t.run("object.delete", json!({"ids":streets}));
    assert_eq!(t.houses().len(), 0);
}

/// A street made too thin to draw loses its houses, which is said.
#[test]
fn a_street_no_longer_drawn_says_that_its_houses_went() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":2}));
    let out = t.run("route.edit", json!({"id":street,"style":{"casing":0,"fill":0}}));
    assert!(t.houses().is_empty());
    assert!(out.notices.iter().any(|n| n.english().contains("too thin")), "{:?}", out.value);
}

/// Buildings drawn larger need more room: the rows are laid again in the same step.
#[test]
fn houses_are_laid_again_when_they_are_drawn_at_another_size() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":2}));
    let was = t.houses();
    let layer = t.s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::CityBuildings).unwrap().insert_into.0.raw();
    t.run("layer.set_size_multiplier", json!({"layer":layer,"multiplier":2.0}));
    let large = t.houses();
    assert!(!large.is_empty() && large.len() < was.len(), "{} then {}", was.len(), large.len());
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(t.houses(), was);
}

#[test]
fn what_is_no_street_or_no_house_is_refused_by_name() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    let trail = t.street("trail", json!([[-300, 100], [300, 100]]));
    let river = t.run("river.draw", json!({"steps":[[-300, 200], [300, 200]]})).value["ids"]["object"].as_u64().unwrap();
    let before = hash(&t.s);
    for bad in [
        json!({"street":river}),
        json!({"street":999}),
        json!({"street":street,"mix":[{"slot":"town.palace"}]}),
        json!({"street":street,"mix":[]}),
        json!({"street":street,"density":1.5}),
        json!({"street":street,"gap":[5, 1]}),
    ] {
        assert!(call(&t.r, &mut t.s, "houses.row", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(hash(&t.s), before);
    let Some(Payload::Line(l)) = t.exists(trail) else { panic!() };
    assert!(matches!(l.shape, LineShape::Route { .. }));
}

/// A new town stands on grass and a new world does not; `map.set_ground` bares the paper in one
/// undo step, which changes no house, and is for towns only.
#[test]
fn a_new_town_stands_on_grass_until_its_ground_is_bared() {
    let grass = |s: &Session| s.map().unwrap().settings().ground.is_some();
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":5}));
    let (green, houses) = (hash(&t.s), t.houses());
    assert!(grass(&t.s));
    t.run("map.set_ground", json!({"cover":"bare"}));
    assert!(!grass(&t.s) && hash(&t.s) != green && t.houses() == houses);
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&t.s), green);
    let mut world = session();
    assert!(!grass(&world) && call(&t.r, &mut world, "map.set_ground", json!({"cover":"grass"})).is_err());
}

/// Streets every 200 units either way, in a town of 2 by 2 blocks: the four blocks' corners are at -200, 0 and 200.
/// The streets' ids, those along x first.
fn blocks(t: &mut T) -> Vec<u64> {
    let mut ids = Vec::new();
    for at in [-200, 0, 200] {
        ids.push(t.street("street", json!([[-200, at], [0, at], [200, at]])));
    }
    for at in [-200, 0, 200] {
        ids.push(t.street("street", json!([[at, -200], [at, 0], [at, 200]])));
    }
    ids
}

/// What stands in quarter `id`: its houses and back buildings, and its trees.
fn filling(t: &T, id: u64) -> (BTreeMap<u64, House>, BTreeMap<u64, House>) {
    let tree = |raw: &u64| matches!(t.exists(*raw), Some(Payload::Instance { choice: fantasymapcraft_doc::SymbolChoice::Slot { slot, .. }, .. }) if slot.as_str() == "town.tree");
    let (trees, houses) = t.houses().into_iter().filter(|(_, h)| h.street == id).partition(|(raw, _)| tree(raw));
    (houses, trees)
}

fn quarter(t: &mut T, p: Value) -> u64 {
    t.run("houses.quarter", p).value["quarter"].as_u64().unwrap()
}

/// The west half of [`blocks`], of more ground than its streets go round.
const WEST: fn() -> Value = || json!([[-230, -230], [0, -230], [0, 230], [-230, 230]]);

#[test]
fn a_quarter_fills_the_blocks_it_is_drawn_over_as_one_undo_step() {
    let mut t = T::new();
    blocks(&mut t);
    let empty = hash(&t.s);
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":3,"backs":1,"trees":1,"name":"Old Town"}));
    let (houses, trees) = filling(&t, id);
    assert!(houses.len() > 40 && trees.len() > 10, "{} houses, {} trees", houses.len(), trees.len());
    let deep = |h: &House| [h.x, h.y].iter().all(|v| ((v + 200.0).rem_euclid(200.0) - 100.0).abs() < 65.0);
    assert!(houses.values().any(deep), "some stand in the yards behind the others");
    assert!(houses.values().chain(trees.values()).all(|h| h.x < 0.0 && h.x > -200.0 && h.y.abs() < 200.0), "none outside the quarter or the blocks");
    assert!(matches!(t.exists(id), Some(Payload::Quarter(_))));
    let full = hash(&t.s);
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&t.s), empty, "one undo takes all of it away");
    call(&t.r, &mut t.s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&t.s), full);

    // A setting alone: what is not told stays, and less of each is some of what stood.
    t.run("houses.quarter", json!({"quarter":id,"density":0.6,"trees":0.3}));
    let Some(Payload::Quarter(q)) = t.exists(id) else { panic!() };
    assert!((q.style.density, q.trees.share, q.backs.full, q.style.seed.0) == (0.6, 0.3, 1.0, 3));
    let (fewer, _) = filling(&t, id);
    assert!(!fewer.is_empty() && fewer.len() < houses.len());
    let out = t.run("houses.quarter", json!({"quarter":id,"density":0.6}));
    assert_eq!(out.value["changed"], json!(false), "told what it is already");

    t.run("object.move", json!({"ids":[id],"offset":[230, 0]}));
    let (moved, _) = filling(&t, id);
    assert!(!moved.is_empty() && moved.values().all(|h| h.x > 0.0), "moved, it fills the other blocks");
    t.run("object.delete", json!({"ids":[id]}));
    assert!(t.houses().is_empty(), "and takes its houses and trees with it");
    // Drawn far past its town, it fills only the town's blocks, and that at once.
    let far = quarter(&mut t, json!({"outline":[[-80000, -80000], [80000, -80000], [80000, 80000], [-80000, 80000]],"seed":3,"trees":1}));
    assert!(filling(&t, far).0.len() > houses.len());
}

/// D262: a new quarter at least half inside a closed town wall, the town's core, is terraced unless told otherwise; one
/// outside it, or in a town with no closed wall, is not; a quarter there already keeps what it has when the wall comes.
#[test]
fn a_quarter_in_the_walled_core_is_terraced_unless_told_otherwise() {
    let mut t = T::new();
    blocks(&mut t);
    let terraced = |t: &T, id: u64| match t.exists(id) {
        Some(Payload::Quarter(q)) => q.style.terraced,
        other => panic!("{other:?}"),
    };
    let round_west = json!([[-240, -240], [10, -240], [10, 240], [-240, 240]]);
    let before = quarter(&mut t, json!({"outline":WEST(),"seed":3}));
    t.run("walls.draw", json!({"steps":round_west,"closed":false}));
    let by_an_open_wall = quarter(&mut t, json!({"outline":WEST(),"seed":4}));
    assert!(!terraced(&t, before) && !terraced(&t, by_an_open_wall), "no closed wall, no core");

    t.run("walls.draw", json!({"steps":round_west,"closed":true}));
    let core = quarter(&mut t, json!({"outline":WEST(),"seed":5}));
    let told = quarter(&mut t, json!({"outline":WEST(),"seed":6,"terraced":false}));
    // Two thirds outside the wall.
    let mostly_out = quarter(&mut t, json!({"outline":[[-60, -230], [200, -230], [200, 230], [-60, 230]],"seed":7}));
    assert!(terraced(&t, core), "inside the wall: terraced");
    assert!(!terraced(&t, told), "told otherwise: not");
    assert!(!terraced(&t, mostly_out), "mostly outside: not");
    t.run("houses.quarter", json!({"quarter":before,"density":0.5}));
    assert!(!terraced(&t, before), "a quarter there already keeps its own");
}

/// Codex on #898: a new quarter whose `terraced` is left out reads the town's walls, so when a wall
/// pending beneath it is withdrawn it is worked out again, as if the wall had never been drawn.
#[test]
fn a_quarter_over_a_pending_wall_that_is_withdrawn_is_worked_out_without_it() {
    use fantasymapcraft_engine::{Admission, Call};
    let mut t = T::new();
    blocks(&mut t);
    let terraced = |s: &Session| {
        let map = s.view().0.unwrap();
        let mut quarters = map.objects().iter().filter_map(|o| match o.payload() {
            Payload::Quarter(q) => Some(q.style.terraced),
            _ => None,
        });
        let first = quarters.next().expect("a quarter");
        assert!(quarters.next().is_none());
        first
    };
    let wall = json!({"steps":[[-240, -240], [10, -240], [10, 240], [-240, 240]],"closed":true});
    let new = json!({"outline":WEST(),"seed":5});
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    let admit = |s: &mut Session, name: &str, params: Value| match t
        .r
        .admit(s, name, params, &Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress })
        .unwrap()
    {
        Admission::Pending { admitted, .. } => admitted.tx,
        Admission::Done(_) => panic!("{name} is an edit"),
    };
    let mut s = t.s.clone();
    let w = admit(&mut s, "walls.draw", wall.clone());
    admit(&mut s, "houses.quarter", new.clone());
    assert!(terraced(&s), "staged inside the pending wall: terraced");
    s.withdraw(w).unwrap();
    s.settle();
    let mut alone = t.s.clone();
    call(&t.r, &mut alone, "houses.quarter", new.clone()).unwrap();
    assert!(!terraced(&alone));
    assert_eq!(terraced(&s), terraced(&alone), "worked out again without the wall");
    // Kept, the wall makes it terraced as the two one after the other do.
    let mut both = t.s.clone();
    admit(&mut both, "walls.draw", wall.clone());
    admit(&mut both, "houses.quarter", new.clone());
    both.settle();
    let mut after = t.s.clone();
    call(&t.r, &mut after, "walls.draw", wall).unwrap();
    call(&t.r, &mut after, "houses.quarter", new).unwrap();
    assert!(terraced(&after));
    assert_eq!(terraced(&both), terraced(&after));
}

#[test]
fn a_quarters_houses_follow_the_streets_and_those_farther_off_stay() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":3}));
    let was = filling(&t, id);
    // A lane through the upper block: houses along it, and the lower block as it was.
    let lane = t.street("alley", json!([[-200, -100], [0, -100]]));
    let met = filling(&t, id);
    let lower = |m: &BTreeMap<u64, House>| -> BTreeMap<u64, House> { m.iter().filter(|(_, h)| h.y > 30.0).map(|(i, h)| (*i, h.clone())).collect() };
    for (was, met) in [(&was.0, &met.0), (&was.1, &met.1)] {
        let before = lower(was);
        assert!(!before.is_empty() && same(&before, met) == before.len());
    }
    let by_lane = |m: &BTreeMap<u64, House>| m.values().filter(|h| (h.y + 100.0).abs() < 25.0 && h.x > -160.0 && h.x < -40.0).count();
    assert!(by_lane(&met.0) > by_lane(&was.0), "the lane is lined too");
    assert!(met.0.values().chain(met.1.values()).all(|h| (h.y + 100.0).abs() > 1.0), "nothing in the lane");

    // With the lane gone the block closes again; with the street that shuts the blocks gone, they are open ground.
    t.run("object.delete", json!({"ids":[lane]}));
    assert!(same(&lower(&was.0), &filling(&t, id).0) == lower(&was.0).len());
    t.run("object.delete", json!({"ids":[streets[3]]}));
    let (open, trees) = filling(&t, id);
    assert!(open.is_empty() && trees.is_empty(), "{} {}", open.len(), trees.len());
}

#[test]
fn what_was_done_by_hand_in_a_quarter_stays() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":3,"trees":1}));
    let (houses, trees) = filling(&t, id);
    let near = |m: &BTreeMap<u64, House>, x: f64, y: f64| {
        *m.iter().min_by(|a, b| ((a.1.x - x).abs() + (a.1.y - y).abs()).total_cmp(&((b.1.x - x).abs() + (b.1.y - y).abs()))).unwrap().0
    };
    let (gone, tree, red, kept) = (near(&houses, -100.0, 185.0), near(&trees, -100.0, 100.0), near(&houses, -60.0, 185.0), near(&houses, -185.0, -100.0));
    t.run("object.delete", json!({"ids":[gone, tree]}));
    t.run("object.restyle", json!({"ids":[red],"role":"roof_tile","colour":"#102030"}));
    t.run("object.set_locked", json!({"ids":[kept],"locked":true}));
    let hand = t.houses();
    let colours = |t: &T, id: u64| t.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().content().style.clone();
    let painted = colours(&t, red);

    t.run("houses.quarter", json!({"quarter":id,"roof":"#a05040"}));
    t.run("route.edit", json!({"id":streets[0],"steps":[{"move":{"index":1,"x":0,"y":-215}}]}));
    let now = t.houses();
    for (id, was) in [(gone, &houses[&gone]), (tree, &trees[&tree])] {
        assert!(!now.contains_key(&id) && !now.values().any(|h| (h.x - was.x).abs() + (h.y - was.y).abs() < 2.0), "deleted, its place stays empty");
    }
    assert_eq!(colours(&t, red), painted, "one recoloured by hand keeps its colour");
    assert_eq!(now.get(&kept), hand.get(&kept), "a locked one is not touched");
    assert!(colours(&t, kept).is_empty());
    let roof = colours(&t, id);
    assert!(houses.keys().filter(|h| ![gone, red, kept].contains(h)).all(|&h| colours(&t, h) == roof), "the others wear the new colour");
    // Its colours reset, it takes the quarter's again.
    t.run("object.restyle", json!({"ids":[red],"reset":true}));
    assert_eq!(colours(&t, red), roof);
    t.run("object.restyle", json!({"ids":[red],"role":"roof_tile","colour":"#102030"}));

    // The quarter gone, only what was changed by hand is left.
    t.run("object.delete", json!({"ids":[id]}));
    assert!(matches!(t.exists(red), Some(Payload::Instance { area: None, .. })) && t.exists(gone).is_none() && t.exists(tree).is_none());
    assert_eq!(t.houses().into_keys().collect::<Vec<_>>(), [kept]);
}

#[test]
fn a_quarter_gives_its_roofs_their_colour_and_leaves_the_streets_own_rows_alone() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    t.run("houses.row", json!({"street":streets[0],"side":"right","seed":1}));
    let own = t.houses();
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":3,"roof":"#a05040"}));
    let all = t.houses();
    assert_eq!(same(&own, &all), own.len(), "the row's houses are as they were");
    let (houses, trees) = filling(&t, id);
    let style = |t: &T, id: u64| t.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).unwrap().content().style.clone();
    let red = style(&t, id);
    assert!(!red.is_empty() && houses.keys().all(|&h| style(&t, h) == red), "every building of the quarter has its colour");
    assert!(trees.keys().chain(own.keys()).all(|&h| style(&t, h).is_empty()), "and nothing else");
    t.run("houses.quarter", json!({"quarter":id,"roof":"look"}));
    assert!(filling(&t, id).0.keys().all(|&h| style(&t, h).is_empty()));

    // The street's own row taken off, the quarter lines that side as well.
    t.run("houses.clear", json!({"street":streets[0]}));
    let (after, _) = filling(&t, id);
    assert!(after.len() > houses.len() && t.houses().values().all(|h| h.street == id));
    assert!(call(&t.r, &mut t.s, "houses.clear", json!({"street":streets[1]})).is_err(), "a street only a quarter lines has no row to clear");
}

/// What a quarter says when nothing of its own stands in it.
const EMPTY: &str = "no houses of its own";

#[test]
fn a_quarter_that_cannot_be_filled_says_so() {
    let mut t = T::new();
    let english = |o: &Outcome| o.notices.iter().map(|n| n.english().to_owned()).collect::<Vec<_>>().join(" ");
    let out = t.run("houses.quarter", json!({"outline":WEST()}));
    assert!(t.houses().is_empty() && english(&out).contains(EMPTY), "{}", english(&out));
    let id = out.value["quarter"].as_u64().unwrap();
    let elsewhere = t.run("route.draw", json!({"class":"street","curve":"straight","steps":[[300, 300], [400, 300]]}));
    assert!(!english(&elsewhere).contains(EMPTY), "only an edit of the quarter says so");
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    // The houses of a street's own row on its ground are not the quarter's.
    let through = t.run("route.draw", json!({"class":"street","curve":"straight","steps":[[-300, 0], [0, 0]]})).value["ids"]["object"].clone();
    t.run("houses.row", json!({"street":through,"seed":1}));
    let again = t.run("houses.quarter", json!({"quarter":id,"density":0.7}));
    assert!(!t.houses().is_empty() && filling(&t, id).0.is_empty() && english(&again).contains(EMPTY), "{}", english(&again));
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    let streets = blocks(&mut t);
    let was = t.houses();
    assert!(!was.is_empty(), "the blocks fill as their streets are drawn");
    let before = hash(&t.s);
    for bad in [
        json!({}),
        json!({"quarter":streets[0]}),
        json!({"quarter":999}),
        json!({"quarter":id,"mix":[{"slot":"town.palace"}]}),
        json!({"quarter":id,"back_mix":[{"slot":"town.palace"}]}),
        json!({"quarter":id,"trees":1.5}),
        json!({"quarter":id,"backs":-1}),
        json!({"quarter":id,"back_yard":[4, 1]}),
        json!({"quarter":id,"roof":"red"}),
        json!({"outline":[[0, 0], [10, 0]]}),
    ] {
        assert!(call(&t.r, &mut t.s, "houses.quarter", bad.clone()).is_err(), "{bad}");
    }
    let layer = t.s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::CityBuildings).unwrap().insert_into.0.raw();
    assert_eq!(hash(&t.s), before);
    t.run("object.set_locked", json!({"ids":[id],"locked":true}));
    assert!(call(&t.r, &mut t.s, "houses.quarter", json!({"quarter":id,"density":0.5})).unwrap_err().message().english().contains("locked"));
    t.run("object.set_locked", json!({"ids":[id],"locked":false}));
    t.run("layer.set_locked", json!({"layer":layer,"on":true}));
    for p in [json!({"quarter":id,"density":0.5}), json!({"outline":WEST()})] {
        assert!(call(&t.r, &mut t.s, "houses.quarter", p).unwrap_err().message().english().contains("locked"));
    }
    let out = t.run("object.delete", json!({"ids":[streets[3]]}));
    assert!(english(&out).contains("locked") && t.houses() == was, "{}", english(&out));
    t.run("layer.set_locked", json!({"layer":layer,"on":false}));
    t.street("street", json!([[-200, -200], [-200, 200]]));
    assert!(!t.houses().is_empty());
}

/// A street keeps the numbers of its steps while a quarter lines it (and while the map has any quarter), so most of the
/// quarter's houses and trees keep their ids when it gets a step; those by the new step are laid anew.
#[test]
fn most_of_a_quarters_houses_keep_their_ids_when_a_street_they_stand_by_gets_a_step() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":3,"trees":1}));
    let was = filling(&t, id);
    t.run("route.edit", json!({"id":streets[1],"steps":[{"insert":{"at":1,"x":-100,"y":0}}]}));
    let now = filling(&t, id);
    for (was, now, what) in [(&was.0, &now.0, "houses"), (&was.1, &now.1, "trees")] {
        let kept = was.keys().filter(|i| now.contains_key(i)).count();
        assert!(!was.is_empty() && kept * 10 >= was.len() * 6, "{what}: {kept} of {}", was.len());
    }
    let keyed = |t: &T| streets.iter().filter(|&&s| matches!(t.exists(s), Some(Payload::Line(l)) if l.houses.is_some())).count();
    assert!(keyed(&t) > 0);
}

/// A locked street is not changed when a quarter lines it: it keeps no step keys, and the edit says so, whether the quarter
/// is drawn over it or moved onto it.
#[test]
fn a_locked_street_is_lined_by_a_quarter_without_being_changed() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    t.run("object.set_locked", json!({"ids":[streets[1]],"locked":true}));
    let street = |t: &T| t.exists(streets[1]).cloned();
    let before = street(&t);
    let said = |o: &Outcome| o.notices.iter().any(|n| n.english().contains("is locked, so it keeps no numbers"));
    let out = t.run("houses.quarter", json!({"outline":WEST(),"seed":3}));
    let id = out.value["quarter"].as_u64().unwrap();
    let by = |t: &T| filling(t, id).0.values().filter(|h| h.y.abs() < 40.0).count();
    assert!(said(&out) && by(&t) > 4 && street(&t) == before, "{:?}", out.value);
    // An edit elsewhere leaves its houses as they are.
    let lined = filling(&t, id).0;
    t.street("alley", json!([[-200, -100], [0, -100]]));
    let after = filling(&t, id).0;
    assert!(lined.iter().filter(|(_, h)| h.y.abs() < 40.0).all(|(i, h)| after.get(i) == Some(h)));
    // Unlocked, the next edit gives it keys of its own, and its houses stand on.
    t.run("object.set_locked", json!({"ids":[streets[1]],"locked":false}));
    t.street("alley", json!([[-200, 100], [0, 100]]));
    assert!(matches!(t.exists(streets[1]), Some(Payload::Line(l)) if l.houses.is_some()) && by(&t) > 4);

    let mut t = T::new();
    let streets = blocks(&mut t);
    let id = quarter(&mut t, json!({"outline":[[-230, 500], [0, 500], [0, 960], [-230, 960]],"seed":3}));
    t.run("object.set_locked", json!({"ids":[streets[1]],"locked":true}));
    let before = t.exists(streets[1]).cloned();
    let out = t.run("object.move", json!({"ids":[id],"offset":[0, -730]}));
    assert!(said(&out) && !filling(&t, id).0.is_empty() && t.exists(streets[1]).cloned() == before, "{:?}", out.value);
}

/// Recolouring a row's house keeps it as one changed by hand, and resetting its colours makes it one of the row again.
#[test]
fn a_row_house_recoloured_is_kept_until_its_colours_are_reset() {
    let mut t = T::new();
    let street = t.street("street", json!([[-300, 0], [300, 0]]));
    t.run("houses.row", json!({"street":street,"seed":2}));
    let red = *t.houses().keys().next().unwrap();
    let placement = |t: &T| match t.exists(red) {
        Some(Payload::Instance { placement, .. }) => *placement,
        _ => panic!("a house"),
    };
    let was = placement(&t);
    t.run("object.restyle", json!({"ids":[red],"role":"ink","colour":"#102030"}));
    assert_eq!(placement(&t), was, "a colour marks nothing else");
    t.run("houses.clear", json!({"street":street}));
    assert!(matches!(t.exists(red), Some(Payload::Instance { area: None, .. })), "an ordinary building once its row is gone");
    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    t.run("object.restyle", json!({"ids":[red],"reset":true}));
    t.run("houses.clear", json!({"street":street}));
    assert!(t.exists(red).is_none(), "reset, it goes with its row");
}

/// HP-09 §5 test 2, through the commands: in a town of 25 blocks filled by a quarter, 50 houses locked (the commands' pin), 50
/// deleted and 20 given another variant; then 30 seeded edits (steps moved, the quarter's outline drawn again every fifth), the
/// map saved and reopened after the fifteenth, and the fifteen since undone and redone. After every one, each locked house
/// stands where and as it stood, each deleted one stands nowhere, and each one given a variant still shows it, in a row or as
/// an ordinary building it was let go as (and then said in the outcome): nothing done by hand is lost unsaid.
#[test]
fn what_was_done_by_hand_to_houses_survives_thirty_edits_a_reopening_and_undo() {
    let mut t = T::new();
    let line = |at: i64| -> Vec<[i64; 2]> { (0..6).map(|k| [-300 + k * 120, at]).collect() };
    let mut streets = Vec::new();
    for i in 0..6 {
        let at = -300 + i * 120;
        streets.push(t.street("street", json!(line(at))));
        let down: Vec<[i64; 2]> = line(at).iter().map(|&[x, y]| [y, x]).collect();
        streets.push(t.street("street", json!(down)));
    }
    let outline = |grow: i64| json!([[-320 - grow, -320], [320, -320 - grow], [320 + grow, 320], [-320, 320 + grow]]);
    let ward = quarter(&mut t, json!({"outline":outline(0),"trees":0,"seed":5}));
    let houses: Vec<u64> = filling(&t, ward).0.into_keys().collect();
    assert!(houses.len() > 200, "{} houses", houses.len());
    let pick = |k: usize| houses[(k * 7919) % houses.len()];
    let mut chosen: Vec<u64> = Vec::new();
    for k in 0.. {
        if chosen.len() == 120 {
            break;
        }
        if !chosen.contains(&pick(k)) {
            chosen.push(pick(k));
        }
    }
    let (locked, rest) = chosen.split_at(50);
    let (deleted, swapped) = rest.split_at(50);
    t.run("object.set_locked", json!({"ids":locked,"locked":true}));
    t.run("object.delete", json!({"ids":deleted}));
    t.run("symbol.swap", json!({"ids":swapped,"seed":99}));
    let instance = |t: &T, id: u64| match t.exists(id) {
        Some(Payload::Instance { choice, xform, placement, .. }) => Some((choice.clone(), *xform, *placement)),
        _ => None,
    };
    let was_locked: Vec<_> = locked.iter().map(|&id| instance(&t, id).unwrap()).collect();
    let shows: Vec<_> = swapped.iter().map(|&id| instance(&t, id).unwrap().0).collect();
    let mut let_go: Vec<u64> = Vec::new();
    let check = |t: &T, when: &str, let_go: &[u64]| {
        for (id, was) in locked.iter().zip(&was_locked) {
            let now = instance(t, *id).unwrap_or_else(|| panic!("{when}: locked house {id} gone"));
            assert_eq!((&now.0, now.1), (&was.0, was.1), "{when}: locked house {id} changed");
        }
        for id in deleted {
            assert!(instance(t, *id).is_none_or(|(_, _, p)| p.tombstone), "{when}: deleted house {id} stands again");
        }
        for (id, choice) in swapped.iter().zip(&shows) {
            let now = instance(t, *id).unwrap_or_else(|| panic!("{when}: house {id} given a variant is gone"));
            assert_eq!(&now.0, choice, "{when}: house {id} lost its variant");
            let in_town = t.houses().contains_key(id);
            assert!(in_town || let_go.contains(id), "{when}: house {id} given a variant was let go unsaid");
        }
    };
    check(&t, "by hand", &let_go);
    let mut seed = 0x51ed_u64;
    let mut below = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for edit in 0..30 {
        let out = if edit % 5 == 4 {
            t.run("houses.quarter", json!({"quarter":ward,"outline":outline(below(200) as i64 - 180)}))
        } else {
            let id = streets[below(streets.len() as u64) as usize];
            let index = 1 + below(4) as usize;
            let points = t.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).map(|o| o.payload().clone());
            let Some(Payload::Line(l)) = points else { panic!("street {id}") };
            let p = l.steps[index].to_mu();
            let (x, y) = (p.0.0 + below(60) as f64 - 30.0, p.1.0 + below(60) as f64 - 30.0);
            t.run("route.edit", json!({"id":id,"steps":[{"move":{"index":index,"x":x,"y":y}}]}))
        };
        for a in out.value["adapted"].as_array().into_iter().flatten() {
            let_go.extend(a["orphaned"].as_array().into_iter().flatten().filter_map(Value::as_u64));
        }
        check(&t, &format!("edit {edit}"), &let_go);
        if edit == 14 {
            use fantasymapcraft_base::io::Authority as _;
            let files = crate::reference::Folder::with(&[]);
            let target = files.replace_target(&fantasymapcraft_base::io::PathRequest::new("town.fmap").unwrap()).unwrap();
            t.s.save_to(&target, &fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap()).unwrap();
            let bytes = files.read("town.fmap");
            let look = t.s.look().cloned();
            let packs: Vec<_> = t.s.packs().iter().map(|p| p.as_ref().clone()).collect();
            let before = hash(&t.s);
            t.s = Session::from_bundle(&bytes, look, &fantasymapcraft_format::BundleLimits::default()).unwrap().with_packs(packs);
            assert_eq!(hash(&t.s), before, "reopened as saved");
            check(&t, "reopened", &let_go);
        }
    }
    for step in 0..15 {
        t.run("history.undo", json!({}));
        check(&t, &format!("undo {step}"), &let_go);
    }
    for step in 0..15 {
        t.run("history.redo", json!({}));
        check(&t, &format!("redo {step}"), &let_go);
    }
}

/// A City pack of two houses, at version 1, or at version 2 with a ledger that records that each is the drawing `was` had.
pub(super) fn two_houses(was: Option<&fantasymapcraft_pack::Pack>) -> fantasymapcraft_pack::Pack {
    use fantasymapcraft_pack::{Pack, PackLimits, Sha256};
    let version = if was.is_some() { 2 } else { 1 };
    let manifest = format!("format = 1\nid = \"test-town\"\nversion = {version}\nname = \"Two houses\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n");
    let mut files: Vec<(&str, &[u8])> = vec![
        ("pack.toml", manifest.as_bytes()),
        ("symbols/house-medium.2.toml", include_bytes!("../../../../packs/city-market-town/symbols/house-medium.2.toml")),
        ("symbols/house-small.1.toml", include_bytes!("../../../../packs/city-market-town/symbols/house-small.1.toml")),
    ];
    let mut ledger = String::new();
    if let Some(was) = was {
        ledger += &format!("[[earlier]]\nversion = 1\ncontent_hash = \"{}\"\n", Sha256(was.content_hash()));
        for (path, bytes) in &files {
            let since = if path.starts_with("symbols/") { "since = 1\n" } else { "" };
            ledger += &format!(
                "\n[[entry]]\npath = \"{path}\"\nsha256 = \"{}\"\nlicence = \"CC0-1.0\"\nauthors = [\"FantasyMapCraft contributors\"]\nkind = \"authored\"\nrevision = 1\n{since}receipt = {{ id = 1, on = \"2026-12-22\" }}\nmethod = \"Written for this test\"\n",
                Sha256::of(bytes)
            );
        }
        files.push(("ledger.toml", ledger.as_bytes()));
    }
    Pack::load(&files, &PackLimits::default()).unwrap()
}

/// `symbol.renew` changes how a town's own mix of houses is named and nothing else, whether the town may be laid out or not: not a
/// house, and not the mark of a town left undone, which a locked Buildings layer would clear and a new layout would set.
#[test]
fn renewing_the_names_of_a_streets_houses_leaves_the_town_as_it_stands() {
    use fantasymapcraft_doc::SymbolChoice;
    for locked in [true, false] {
        for unsettled in [false, true] {
            let mut t = T::new();
            let host = || fantasymapcraft_tools::packs::host_packs().unwrap();
            let look = || fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap();
            let (id, first) = ("test-town", two_houses(None));
            t.s = Session::with_map(t.s.map().unwrap().clone(), None)
                .unwrap()
                .with_look(look())
                .with_packs(host().into_iter().chain([std::sync::Arc::new(first.clone())]));
            let street = t.street("street", json!([[-300, 0], [0, 0], [300, 0]]));
            t.run("houses.row", json!({"street":street,"seed":7,"mix":[{"item":"house-small.1","pack":id},{"item":"house-medium.2","pack":id}]}));
            let layer = t.s.map().unwrap().layer(fantasymapcraft_doc::CoreKind::CityBuildings).unwrap().insert_into.0.raw();
            if unsettled {
                // An edit the houses cannot follow leaves the town undone.
                t.run("layer.set_locked", json!({"layer":layer,"on":true}));
                t.run("route.draw", json!({"class":"alley","curve":"straight","steps":[[100, 200], [100, 20]]}));
                t.run("layer.set_locked", json!({"layer":layer,"on":false}));
            }
            t.run("layer.set_locked", json!({"layer":layer,"on":locked}));
            let map = t.s.map().unwrap().clone();
            assert_eq!(map.settings().houses_settled.is_none(), unsettled);

            // Opened by a program that has the next version of the pack alone.
            let packs = host().into_iter().chain([std::sync::Arc::new(two_houses(Some(&first)))]);
            let mut later = Session::with_map(map, None).unwrap().with_look(look()).with_packs(packs);
            let text = |s: &Session, named: &str| {
                let mut v = serde_json::to_value(s.map().unwrap()).unwrap();
                fn same_name(v: &mut Value, named: &str) {
                    match v {
                        Value::Object(o) if o.contains_key("content_hash") && o.get("id") == Some(&json!(named)) => *v = json!(named),
                        Value::Object(o) => o.values_mut().for_each(|v| same_name(v, named)),
                        Value::Array(a) => a.iter_mut().for_each(|v| same_name(v, named)),
                        _ => {}
                    }
                }
                same_name(&mut v, named);
                v
            };
            let before = text(&later, id);
            let out = call(&t.r, &mut later, "symbol.renew", json!({})).unwrap();
            assert!(
                out.value["renamed"].as_u64().unwrap() >= 2 && out.value.get("adapted").is_none() && out.value.get("not_adapted").is_none(),
                "{}",
                out.value
            );
            let map = later.map().unwrap();
            let Some(Payload::Line(l)) = map.object(ObjectId::from_raw(street).unwrap()).map(|o| o.payload()) else { panic!("a street") };
            let mix = &l.houses.as_ref().unwrap().rows[0].style.mix;
            assert!(mix.iter().all(|m| matches!(&m.symbol, SymbolChoice::Pinned { pack, .. } if pack.version == 2)), "{mix:?}");
            assert_eq!(text(&later, id), before, "locked {locked}, left undone {unsettled}: nothing but the names");
        }
    }
}

/// Two rivers that join, moved together over a quarter in a town without rows: the river that follows the other is no reason to leave the
/// houses as they were, whichever of the two is first.
#[test]
fn a_quarter_follows_rivers_that_join_when_both_move() {
    for beck_first in [true, false] {
        let mut t = T::new();
        blocks(&mut t);
        let preset = json!({"width": 30, "taper": -1, "amplitude": 0, "jaggedness": 0, "irregularity": 0});
        let ends = json!({"first": "free", "last": "free"});
        let beck = json!({"steps": [[600, -300], [600, -100]], "preset": preset, "ends": ends, "seed": 1});
        let main = json!({"steps": [[300, 0], [900, 0]], "preset": preset, "ends": ends, "seed": 2});
        let mut draw = |p: &Value| t.run("river.draw", p.clone()).value["ids"]["object"].as_u64().unwrap();
        let (beck, main) = if beck_first {
            let beck = draw(&beck);
            (beck, draw(&main))
        } else {
            let main = draw(&main);
            (draw(&beck), main)
        };
        t.run("river.edit", json!({"id": beck, "ends": {"last": {"joins": main}}}));
        quarter(&mut t, json!({"outline": WEST(), "seed": 3}));
        let before = t.houses();
        let out = t.run("object.move", json!({"ids": [beck, main], "dx": -700}));
        let laid = out.value["adapted"].as_array().is_some_and(|a| a.iter().any(|a| !a["houses"].is_null()));
        assert!(laid && t.houses().len() < before.len(), "beck first: {beck_first}: {} of {}, {}", t.houses().len(), before.len(), out.value["adapted"]);
    }
}

/// A town opened without one of its packs loses nothing (D328): its rows are not laid out again from the drawings that are left, though
/// some of their kinds have one; it says so, and with the pack here again the next edit brings it to what it would have been.
/// What stands by hand with a drawing of that pack is built round again by it too, however far off the edit is.
#[test]
fn a_town_whose_pack_is_not_here_waits_for_it() {
    let opened = |s: Session, here: bool| {
        s.with_packs(fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain(here.then(|| std::sync::Arc::new(two_houses(None)))))
    };
    let alley = |t: &mut T, x: i32| t.run("route.draw", json!({"class":"alley","curve":"straight","steps":[[x, 200], [x, -200]]}));
    // Everything a house is, but its id.
    let standing = |t: &T| {
        let map = t.s.map().unwrap();
        let content = |id: &u64| format!("{:?}", map.object(ObjectId::from_raw(*id).unwrap()).unwrap().content());
        let mut all: Vec<_> = t.houses().keys().map(content).collect();
        all.sort_unstable();
        all
    };
    let reopened = |t: &T| {
        use fantasymapcraft_base::io::Authority as _;
        let files = crate::reference::Folder::with(&[]);
        let target = files.replace_target(&fantasymapcraft_base::io::PathRequest::new("town.fmap").unwrap()).unwrap();
        t.s.clone().save_to(&target, &fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap()).unwrap();
        Session::from_bundle(&files.read("town.fmap"), t.s.look().cloned(), &fantasymapcraft_format::BundleLimits::default()).unwrap()
    };
    let theirs = json!([{"item":"house-small.1","pack":"test-town"},{"slot":"town.house.small"}]);
    let ours = json!([{"slot":"town.house.small"}]);
    // With a mix that is partly theirs; and with one of ours beside a house of theirs, set by hand.
    for (mix, by_hand) in [(theirs, false), (ours, true)] {
        let mut t = T::new();
        t.s = opened(t.s, true);
        let street = t.street("street", json!([[-400, 60], [0, 0], [400, 30]]));
        t.run("houses.row", json!({"street":street,"seed":7,"mix":mix}));
        if by_hand {
            let h = t.houses().into_values().filter(|h| h.y > 0.0).min_by(|a, b| a.x.abs().total_cmp(&b.x.abs())).unwrap();
            t.run("symbol.place", json!({"item":"house-medium.2","pack":"test-town","x":h.x,"y":h.y}));
        }
        // Two of them turned and recoloured by hand, away from the alleys.
        let ends: Vec<u64> = t.houses().into_iter().filter(|(_, h)| h.x < -200.0).map(|(id, _)| id).take(2).collect();
        t.run("object.transform", json!({"ids":[ends[0]],"rotate_by":7}));
        t.run("object.restyle", json!({"ids":[ends[1]],"role":"roof_tile","colour":"#336699"}));
        let was = standing(&t);
        // The same edits where the pack was here all the time.
        let mut always = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() };
        alley(&mut always, 60);
        alley(&mut always, 350);

        t.s = opened(reopened(&t), false);
        let out = alley(&mut t, 60);
        if by_hand {
            assert_ne!(standing(&t), was, "a street makes room: {}", out.value);
        } else {
            assert_eq!(standing(&t), was, "no other house comes in the place of theirs");
            assert_eq!(out.value["not_adapted"].as_array().map(Vec::len), Some(1), "{}", out.value);
            assert!(out.notices.iter().any(|n| n.english().contains("house-small.1")), "{:?}", out.notices);
        }
        if !by_hand {
            // Said once, though every outcome lists it; again when the edit asks for houses.
            let said = |out: &Outcome| out.notices.iter().filter(|n| n.english().contains("house-small.1")).count();
            assert_eq!(said(&out), 1);
            let mut on = T { r: fantasymapcraft_tools::registry().unwrap(), s: t.s.clone() };
            let next = alley(&mut on, 100);
            assert!(said(&next) == 0 && next.value["not_adapted"][0]["reason"] == json!("pack"), "{:?} {}", next.notices, next.value);
            let ward = on.run("houses.quarter", json!({"outline":[[-300, 60], [300, 60], [300, 300], [-300, 300]],"seed":5}));
            assert_eq!(said(&ward), 1, "houses were asked for: {:?}", ward.notices);
            let street = on.run("route.draw", json!({"class":"street","curve":"straight","steps":[[-200, 100], [200, 100]]}));
            assert_eq!(said(&street), 1, "a street in a quarter asks for houses: {:?}", street.notices);
        }

        t.s = opened(reopened(&t), true);
        alley(&mut t, 350);
        assert_eq!(standing(&t), standing(&always), "by hand {by_hand}");
        assert!(t.s.map().unwrap().settings().houses_settled.is_some());
    }
}

/// A street's rows by side, a quarter and a wall are told as the commands that change them take them: sent back as they are, no house
/// moves; and `houses.row` answers with the seed the row has, for each side where they differ.
#[test]
fn rows_quarters_and_walls_are_told_as_the_commands_that_change_them_take_them() {
    let mut t = T::new();
    let streets = blocks(&mut t);
    let made = t.run("houses.row", json!({"street":streets[0],"side":"left","density":0.6,"seed":3})).value;
    assert_eq!(made["seed"], 3);
    let kept = t.run("houses.row", json!({"street":streets[0],"side":"left","yards":0.5})).value;
    assert!(kept["seed"] == 3 && kept.get("seeds").is_none(), "a row that goes on keeps its seed, and says so: {kept}");
    t.run("houses.row", json!({"street":streets[0],"side":"right","between":[[-200, -200], [0, -200]],"seed":8}));
    let both = t.run("houses.row", json!({"street":streets[0],"between":[[-200, -200], [0, -200]],"variety":0.5})).value;
    assert_eq!(both["seeds"], json!([{"side":"left","seed":3}, {"side":"right","seed":8}]), "{both}");
    assert!(both.get("seed").is_none(), "neither is the seed of both: {both}");

    let told = |t: &mut T, id: u64| t.run("object.describe", json!({"id":id})).value;
    let rows = told(&mut t, streets[0])["houses"].as_array().unwrap().clone();
    assert!(rows.iter().any(|r| r["side"] == "left" && r["seed"] == 3) && rows.iter().any(|r| r["side"] == "right" && r["seed"] == 8), "{rows:?}");
    let id = quarter(&mut t, json!({"outline":WEST(),"seed":4,"roof":"#a05040","backs":0.4,"trees":0.6,"name":"Old Town"}));
    let wall = t.run("walls.draw", json!({"steps":[[-260, -260], [260, -260], [260, 260], [-260, 260]],"closed":true})).value["wall"].as_u64().unwrap();
    let stood = t.houses();
    for row in rows {
        // `exact` is how `between` is read, `rebuild` what is done to houses deleted: nothing of the row.
        tells_all("houses.row", &row, &["between", "exact", "rebuild"]);
        t.run("houses.row", row);
        assert_eq!(t.houses(), stood);
    }
    let quarter = told(&mut t, id)["settings"].clone();
    tells_all("houses.quarter", &quarter, &["curve"]);
    assert!(quarter["roof"] == "#a05040" && quarter["trees"] == 0.6 && quarter["name"] == "Old Town", "{quarter}");
    t.run("houses.quarter", quarter);
    assert_eq!(t.houses(), stood);
    let all = told(&mut t, wall);
    tells_all("walls.edit", &all["settings"], &["steps"]);
    assert_eq!(all["steps"].as_array().unwrap().len(), 4);
    assert_eq!(t.run("walls.edit", all["settings"].clone()).value["changed"], false);
    assert_eq!(t.houses(), stood);
}
