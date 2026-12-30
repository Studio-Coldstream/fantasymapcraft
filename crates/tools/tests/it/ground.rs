//! `surface.paint` (D338): what a stroke of the Ground brush joins, cuts and leaves alone.
use super::*;
use crate::rooms::battle_map;
use fantasymapcraft_base::{Limits, Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Payload, Surface, SurfaceKind as K};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};

/// Every area of ground of the map in drawing order.
fn lying(s: &Session) -> Vec<(ObjectId, Surface)> {
    let map = s.map().unwrap();
    let ids = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects().to_vec()).collect::<Vec<_>>();
    ids.into_iter().filter_map(|id| if let Payload::Surface(b) = map.object(id)?.payload() { Some((id, b.clone())) } else { None }).collect()
}

fn kinds(s: &Session) -> Vec<K> {
    lying(s).iter().map(|(_, s)| s.kind).collect()
}

/// The area of `kind`, which there is one of.
fn of(s: &Session, kind: K) -> Surface {
    let all: Vec<Surface> = lying(s).into_iter().filter(|(_, s)| s.kind == kind).map(|(_, s)| s).collect();
    <[_; 1]>::try_from(all).unwrap_or_else(|all| panic!("{} of {kind:?}", all.len()))[0].clone()
}

/// A stroke 40 wide along `y` from `x0` to `x1`, `with` more.
fn stroke(with: Value, y: f64, x0: f64, x1: f64) -> Value {
    let samples = json!([{ "t_ms": 0.0, "x": x0, "y": y }, { "t_ms": 100.0, "x": x1, "y": y }]);
    let mut p = json!({ "radius": 20.0, "device": "synthetic", "default_scale": 1.0, "samples": samples });
    p.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
    p
}

fn paint(s: &mut Session, p: Value) -> Outcome {
    call(&fantasymapcraft_tools::registry().unwrap(), s, "surface.paint", p.clone()).unwrap_or_else(|e| panic!("{p}: {e:?}"))
}

fn lay(s: &mut Session, kind: &str, y: f64) -> Value {
    paint(s, stroke(json!({ "kind": kind }), y, 0.0, 200.0)).value
}

/// Whether `area` holds a small square about (`x`, `y`).
fn holds(area: &MultiPolygon, x: f64, y: f64) -> bool {
    let at = |x: f64, y: f64| GridPoint::new((x * QUANTA_PER_MU as f64) as i64, (y * QUANTA_PER_MU as f64) as i64);
    let ring = [at(x - 0.1, y - 0.1), at(x + 0.1, y - 0.1), at(x + 0.1, y + 0.1), at(x - 0.1, y + 0.1)];
    let probe = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap();
    boolean(&probe, area, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty()
}

/// Strokes of a kind that meet are one area, whatever lies between them in the list; another kind painted over it takes its place, whichever
/// came first; and nothing bare is left between two soft ones.
#[test]
fn the_same_kind_joins_and_what_is_painted_later_wins() {
    let mut s = battle_map();
    lay(&mut s, "bog", 0.0);
    lay(&mut s, "stone", 30.0);
    lay(&mut s, "stone", 60.0);
    lay(&mut s, "bog", -30.0);
    assert_eq!(kinds(&s), [K::Bog, K::Stone]);
    let bog = of(&s, K::Bog);
    assert!(bog.softness > 0 && holds(&bog.area, 100.0, 0.0) && holds(&bog.area, 100.0, -30.0));

    let out = lay(&mut s, "bog", 30.0);
    assert_eq!((&out["object"], &out["cut"]), (&json!(lying(&s)[0].0.raw()), &json!(1)));
    let (bog, stone) = (of(&s, K::Bog).area, of(&s, K::Stone).area);
    assert!(holds(&bog, 100.0, 30.0) && !holds(&stone, 100.0, 30.0));
    let both = boolean(&bog, &stone, BoolOp::Union, &Limits::default(), &BooleanBudget::default()).unwrap();
    // The stroke's middle to where the stone is whole again.
    assert!(holds(&stone, 100.0, 60.0) && (30..60).all(|y| holds(&both, 100.0, f64::from(y))), "bare ground between the two");
}

/// Water and rock keep the edge they are painted with. Water lies on the ground, so a stream leaves the bog under it whole, as a bog painted
/// over it leaves the stream. Ground drawn by its outline is cut like any other.
#[test]
fn a_hard_edge_is_the_brushes_own() {
    let mut s = battle_map();
    lay(&mut s, "water", 0.0);
    let stream = of(&s, K::Water);
    lay(&mut s, "bog", 0.0);
    assert_eq!((kinds(&s), of(&s, K::Water)), (vec![K::Bog, K::Water], stream));
    let bog = of(&s, K::Bog);
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, 180.0, 230.0));
    let water = of(&s, K::Water);
    assert_eq!((water.softness, of(&s, K::Bog)), (0, bog));
    assert!(holds(&water.area, 100.0, 19.0) && !holds(&water.area, 100.0, 21.0));

    let r = fantasymapcraft_tools::registry().unwrap();
    call(&r, &mut s, "surface.draw", json!({ "kind": "flagstone", "outline": [[-50, -60], [250, -60], [250, 60], [-50, 60]] })).unwrap();
    lay(&mut s, "rock", 0.0);
    assert_eq!(kinds(&s).last(), Some(&K::Rock));
    lay(&mut s, "bog", 0.0);
    let yard = of(&s, K::Flagstone).area;
    assert!(!holds(&yard, 100.0, 0.0) && holds(&yard, 100.0, 40.0), "the bog below the yard shows through it");
}

/// Deep water has water round it wherever it is painted, joined to the water there; water painted over it takes its depth alone, and ground and
/// rock take nothing.
#[test]
fn deep_water_lies_in_water() {
    let mut s = battle_map();
    lay(&mut s, "water", -30.0);
    lay(&mut s, "deep_water", 0.0);
    assert_eq!(kinds(&s), [K::Water, K::DeepWater], "one water");
    let (water, deep) = (of(&s, K::Water).area, of(&s, K::DeepWater));
    assert!(holds(&water, 100.0, 0.0) && holds(&water, 100.0, 19.0) && holds(&deep.area, 100.0, 0.0));
    let fades = f64::from(deep.softness) / QUANTA_PER_MU as f64;
    assert!(fades > 1.0 && !holds(&deep.area, 100.0, 20.5 - fades), "its fade ends within the water");
    lay(&mut s, "deep_water", 10.0);
    assert_eq!(kinds(&s), [K::Water, K::DeepWater], "and one deep part");

    paint(&mut s, stroke(json!({ "kind": "water" }), 5.0, 100.0, 100.0));
    assert!(!holds(&of(&s, K::DeepWater).area, 100.0, 5.0) && holds(&of(&s, K::Water).area, 100.0, 5.0), "a ford");
    let before = [K::Water, K::DeepWater].map(|k| of(&s, k));
    paint(&mut s, stroke(json!({ "kind": "dirt", "softness": 0, "radius": 60.0 }), 0.0, 20.0, 20.0));
    assert!(holds(&of(&s, K::Dirt).area, 75.0, -10.0));
    paint(&mut s, stroke(json!({ "kind": "rock", "radius": 30.0 }), 0.0, 150.0, 150.0));
    assert!(holds(&of(&s, K::Rock).area, 150.0, 5.0));
    assert_eq!([K::Water, K::DeepWater].map(|k| of(&s, k)), before);
}

/// Rock that an older map has in Ground is joined there, below the water, which runs on over it.
#[test]
fn rock_that_lies_in_ground_stays_under_the_water() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let old = json!({ "kind": "rock", "outline": [[15, -3], [25, -3], [25, 3], [15, 3]], "core": "battle.ground" });
    call(&r, &mut s, "surface.draw", old).unwrap();
    lay(&mut s, "water", -30.0);
    lay(&mut s, "deep_water", 0.0);
    assert_eq!(kinds(&s), [K::Rock, K::Water, K::DeepWater]);
    let before = [K::Water, K::DeepWater].map(|k| of(&s, k));
    let out = paint(&mut s, stroke(json!({ "kind": "rock", "radius": 60.0 }), 0.0, 20.0, 20.0));
    assert_eq!((kinds(&s), &out.value["water_runs_on"]), (vec![K::Rock, K::Water, K::DeepWater], &json!(true)));
    assert!(holds(&of(&s, K::Rock).area, 75.0, -10.0) && [K::Water, K::DeepWater].map(|k| of(&s, k)) == before);
    assert_eq!([seen(&s, 40, 0), seen(&s, 40, 55)], [Some(K::DeepWater), Some(K::Rock)]);
}

/// The rock of `s` as a map from before there was rock that water runs through has it.
fn from_before(s: &Session) -> Session {
    let map = s.map().unwrap();
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let old = lying(s).into_iter().filter(|(_, l)| l.kind == K::Rock).fold(map.clone(), |map, (id, l)| {
        let content = fantasymapcraft_doc::ObjectContent {
            payload: Payload::Surface(Surface { water_through: false, ..l }),
            ..map.object(id).unwrap().content().clone()
        };
        map.with_object(id, content, &mut bk).unwrap()
    });
    Session::with_map(old, None).unwrap().with_packs(s.packs().to_vec())
}

/// Water is seen over ground and through rock, whichever was painted first, and takes nothing from either: erased, they are whole again. A stroke
/// that it runs through says so; one that meets none does not, and rock that has met none is as it always was.
#[test]
fn water_runs_on_over_ground_and_through_rock() {
    for kind in ["dirt", "bog", "rock"] {
        let across = || stroke(json!({ "kind": kind, "radius": 60.0 }), 0.0, 0.0, 300.0);
        let river = || stroke(json!({ "kind": "water" }), 0.0, 100.0, 100.0);
        let mut alone = battle_map();
        let out = paint(&mut alone, across());
        assert!(out.value.get("water_runs_on").is_none());
        let whole = lying(&alone)[0].1.clone();
        assert!(!whole.water_through);
        for water_first in [true, false] {
            let mut s = battle_map();
            let [first, second] = if water_first { [river(), across()] } else { [across(), river()] };
            paint(&mut s, first);
            let out = paint(&mut s, second);
            assert_eq!(out.value.get("water_runs_on"), water_first.then_some(&json!(true)), "{kind}");
            assert_eq!([seen(&s, 100, 0), seen(&s, 200, 0)], [Some(K::Water), Some(whole.kind)], "{kind}, water first: {water_first}");
            assert_eq!(lying(&s).iter().filter(|(_, l)| l.water_through).count(), usize::from(kind == "rock"));
            paint(&mut s, stroke(json!({ "erase": true, "core": "battle.water", "radius": 60.0 }), 0.0, 100.0, 100.0));
            assert_eq!((seen(&s, 100, 0), kinds(&s)), (Some(whole.kind), vec![whole.kind]), "{kind}");
            assert_eq!(of(&s, whole.kind).area, whole.area, "{kind}: whole again");
        }
    }
}

/// A new Battle map has height on its rocks, and keeps saying so through undo and the recovery journal. A map of before goes on without,
/// whatever is painted on it or pasted into it from a new one, so no program that opens it now comes to refuse it; and a rock of before
/// pasted into a new map is as the rocks there are.
#[test]
fn height_on_rocks_goes_with_the_map() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let raised = |s: &Session| s.map().unwrap().settings().raised_rocks;
    // Only a draft's programs lack it: the first release of the final version has it.
    let needed = |s: &Session| fantasymapcraft_format::needed(s.map().unwrap()).is_some();
    let told = |has: bool| has && fantasymapcraft_format::bundle::DRAFT;
    for (kind, has) in [("world", false), ("city", false), ("battle", true)] {
        let mut s = Session::new();
        call(&r, &mut s, "map.new", json!({ "kind": kind })).unwrap();
        assert_eq!((raised(&s), needed(&s)), (has, told(has)), "{kind}");
    }

    let rock = |y: f64| stroke(json!({ "kind": "rock", "radius": 90.0 }), y, 0.0, 0.0);
    let fs = std::sync::Arc::new(MemFs::new());
    let mut new = Session::new();
    new.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
    call(&r, &mut new, "map.new", json!({ "kind": "battle" })).unwrap();
    paint(&mut new, rock(0.0));
    let with_rock = hash(&new);
    call(&r, &mut new, "history.undo", json!({})).unwrap();
    assert!(raised(&new) && lying(&new).is_empty());
    call(&r, &mut new, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&new), with_rock);
    let copy = |s: &mut Session| {
        let id = lying(s)[0].0.raw();
        call(&r, s, "object.copy", json!({ "ids": [id] })).unwrap().value["arrangement"].clone()
    };
    let from_new = copy(&mut new);
    drop(new);
    fs.reboot();
    let (mut new, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
    assert!(raised(&new) && hash(&new) == with_rock);

    let before = battle_map();
    let map = before.map().unwrap();
    let map = map.with_settings(fantasymapcraft_doc::MapSettings { raised_rocks: false, ..map.settings().clone() }).unwrap();
    let mut old = Session::with_map(map, None).unwrap();
    paint(&mut old, rock(0.0));
    let from_old = copy(&mut old);
    for (s, arrangement, has) in [(&mut old, from_new, false), (&mut new, from_old, true)] {
        call(&r, s, "object.paste", json!({ "arrangement": arrangement, "at": [600, 400] })).unwrap();
        paint(s, rock(-500.0));
        assert_eq!((raised(s), needed(s)), (has, told(has)));
        assert!(lying(s).iter().map(|(_, l)| l.area.polygons().len()).sum::<usize>() == 3, "{:?}", kinds(s));
    }
}

/// On a map from before, a cliff painted over a stream covers it still, and goes on doing so as it is painted on; water painted over it is seen,
/// taking its place out of the rock as it did. A cliff there that covers no water is as one of now.
#[test]
fn a_cliff_of_before_covers_the_water_it_covered() {
    let mut s = battle_map();
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, 0.0, 200.0));
    paint(&mut s, stroke(json!({ "kind": "rock", "radius": 40.0 }), 0.0, 100.0, 100.0));
    assert_eq!(seen(&s, 100, 0), Some(K::Water));
    let mut s = from_before(&s);
    assert_eq!([seen(&s, 100, 0), seen(&s, 20, 0)], [Some(K::Rock), Some(K::Water)]);
    let out = paint(&mut s, stroke(json!({ "kind": "rock", "radius": 40.0 }), 0.0, 130.0, 130.0));
    assert_eq!((seen(&s, 130, 0), &out.value["covers_water"]), (Some(K::Rock), &json!(true)));
    paint(&mut s, stroke(json!({ "kind": "water", "radius": 10.0 }), 0.0, 100.0, 100.0));
    assert_eq!([seen(&s, 100, 0), seen(&s, 130, 0)], [Some(K::Water), Some(K::Rock)]);
    assert!(!holds(&of(&s, K::Rock).area, 100.0, 0.0));

    let mut s = battle_map();
    paint(&mut s, stroke(json!({ "kind": "rock" }), 0.0, 100.0, 100.0));
    let whole = of(&s, K::Rock).area;
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, 0.0, 200.0));
    assert_eq!((seen(&s, 100, 0), of(&s, K::Rock).area), (Some(K::Water), whole));
}

/// Moved or copied onto one another, water runs through the rock too; a locked cliff is left as it is.
#[test]
fn water_moved_onto_rock_runs_through_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    paint(&mut s, stroke(json!({ "kind": "rock", "radius": 60.0 }), 0.0, 0.0, 200.0));
    paint(&mut s, stroke(json!({ "kind": "water" }), 300.0, 100.0, 100.0));
    let id = |s: &Session, kind| lying(s).iter().find(|(_, l)| l.kind == kind).unwrap().0.raw();
    let (rock, water) = (id(&s, K::Rock), id(&s, K::Water));
    let there = (hash(&s), seen(&s, 100, 0));
    assert_eq!(there.1, Some(K::Rock));
    for (tool, params) in [
        ("object.move", json!({ "ids": [water], "offset": [0, -300] })),
        ("object.transform", json!({ "ids": [water], "move_by": [0, -300] })),
        ("object.move", json!({ "ids": [rock], "offset": [0, 300] })),
        ("object.duplicate", json!({ "ids": [water], "offset": [0, -300] })),
    ] {
        call(&r, &mut s, tool, params.clone()).unwrap();
        let y = if params["ids"] == json!([rock]) { 300 } else { 0 };
        assert_eq!([seen(&s, 100, y), seen(&s, 200, y)], [Some(K::Water), Some(K::Rock)], "{tool} {params}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), there.0, "one step");
    }
    call(&r, &mut s, "object.set_locked", json!({ "ids": [rock], "locked": true })).unwrap();
    call(&r, &mut s, "object.move", json!({ "ids": [water], "offset": [0, -300] })).unwrap();
    assert_eq!(seen(&s, 100, 0), Some(K::Rock));
}

/// On a map from before, a cliff that covers water covers it in its copy too, alone over the same water or with it elsewhere, duplicated or
/// pasted, on another map as well; and so does one moved. The one copied that met no water has it run through it, as any of now, and a cliff of
/// now is copied as it is.
#[test]
fn a_copied_cliff_looks_as_the_one_it_is_a_copy_of() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut now = battle_map();
    paint(&mut now, stroke(json!({ "kind": "water" }), 0.0, 0.0, 200.0));
    paint(&mut now, stroke(json!({ "kind": "rock", "radius": 40.0 }), 0.0, 100.0, 100.0));
    for (mut s, seen_there) in [(from_before(&now), K::Rock), (now, K::Water)] {
        let both: Vec<u64> = lying(&s).iter().map(|(id, _)| id.raw()).collect();
        let rock = lying(&s).iter().find(|(_, l)| l.kind == K::Rock).unwrap().0.raw();
        let there = hash(&s);
        assert_eq!(seen(&s, 100, 0), Some(seen_there));
        for (tool, params, at) in [
            ("object.duplicate", json!({ "ids": both, "offset": [0, 300] }), [100, 300]),
            ("object.duplicate", json!({ "ids": [rock], "offset": [60, 0] }), [180, 0]),
            ("object.move", json!({ "ids": both, "offset": [0, 300] }), [100, 300]),
        ] {
            call(&r, &mut s, tool, params.clone()).unwrap();
            assert_eq!(seen(&s, at[0], at[1]), Some(seen_there), "{tool} {params}");
            call(&r, &mut s, "history.undo", json!({})).unwrap();
            assert_eq!(hash(&s), there, "one step");
        }
        let held = call(&r, &mut s, "object.copy", json!({ "ids": both })).unwrap().value["arrangement"].clone();
        let mut other = battle_map();
        paint(&mut other, stroke(json!({ "kind": "grass" }), 300.0, 0.0, 200.0));
        for s in [&mut s, &mut other] {
            let before = lying(s).len();
            call(&r, s, "object.paste", json!({ "arrangement": held, "at": [128, 320] })).unwrap();
            assert_eq!((lying(s).len(), seen(s, 128, 320)), (before + 2, Some(seen_there)), "pasted");
        }
    }
    let mut s = battle_map();
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, 0.0, 200.0));
    paint(&mut s, stroke(json!({ "kind": "rock", "radius": 40.0 }), 300.0, 100.0, 100.0));
    let rock = lying(&s).iter().find(|(_, l)| l.kind == K::Rock).unwrap().0.raw();
    call(&r, &mut s, "object.duplicate", json!({ "ids": [rock], "offset": [0, -300] })).unwrap();
    assert_eq!([seen(&s, 100, 0), seen(&s, 100, 30)], [Some(K::Water), Some(K::Rock)]);
}

/// Every deep part of the map lies in water below it in its own user layer, as far inside as it fades: hidden, faded or erased, a layer has
/// both. How many there are.
fn held(s: &Session, what: &str) -> usize {
    let (map, limits, b) = (s.map().unwrap(), Limits::default(), BooleanBudget::default());
    let mut found = 0;
    for node in map.layers().iter().flat_map(|c| &c.nodes) {
        let mut water = MultiPolygon::empty();
        for id in node.objects() {
            let Payload::Surface(area) = map.object(*id).unwrap().payload() else { continue };
            if area.kind == K::Water {
                water = boolean(&water, &area.area, BoolOp::Union, &limits, &b).unwrap();
            } else if area.kind == K::DeepWater {
                let faded = fantasymapcraft_geom::grow(&area.area, Mu(f64::from(area.softness) / QUANTA_PER_MU as f64), Mu(0.05), &limits, &b).unwrap();
                assert!(boolean(&faded, &water, BoolOp::Difference, &limits, &b).unwrap().is_empty(), "{what}: deep water out of its water");
                found += 1;
            }
        }
    }
    found
}

/// What is seen of the ground at a place.
fn seen(s: &Session, x: i64, y: i64) -> Option<K> {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    use fantasymapcraft_tools::interact::select::{HitIndex, Inputs};
    let extent = s.map().unwrap().meta().extent;
    let index = HitIndex::build(&Inputs::of_session(s).unwrap(), extent, &mut Work::new(Budget::default(), &CancelToken::new(), &NoProgress)).unwrap();
    let hits = index.pick(GridPoint::new(x * QUANTA_PER_MU, y * QUANTA_PER_MU), Quanta(0), None).unwrap().hits;
    let top = hits.first()?.object;
    lying(s).into_iter().find(|(id, _)| *id == top).map(|(_, l)| l.kind)
}

/// Codex on #1061: a stroke of deep water over a pond in Ground, one in the layer of water, or both, has its deep part directly above its
/// water, so it is seen along the whole stroke; and erasing in any one layer leaves no deep water on dry ground.
#[test]
fn deep_water_lies_with_the_water_that_holds_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let pond = |x: f64| json!({ "kind": "water", "outline": [[x, -40.0], [x + 120.0, -40.0], [x + 120.0, 40.0], [x, 40.0]], "core": "battle.ground" });
    let deep = |x0: f64, x1: f64| stroke(json!({ "kind": "deep_water" }), 0.0, x0, x1);
    let mut s = battle_map();
    call(&r, &mut s, "surface.draw", pond(0.0)).unwrap();
    paint(&mut s, deep(30.0, 90.0));
    assert_eq!((held(&s, "in Ground"), later(&s)), (1, vec![]));
    // Water in its own layer beside the pond, then deep water through both, over the old deep part.
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, 170.0, 260.0));
    paint(&mut s, deep(40.0, 240.0));
    assert_eq!(held(&s, "through both"), 2);
    for x in [45, 80, 130, 180, 235] {
        assert_eq!(seen(&s, x, 0), Some(K::DeepWater), "at {x}");
    }
    // Drawn by its outline it lies with the water there as well.
    call(&r, &mut s, "surface.draw", pond(-300.0)).unwrap();
    call(&r, &mut s, "surface.draw", json!({ "kind": "deep_water", "outline": [[-270, -15], [-210, -15], [-210, 15], [-270, 15]] })).unwrap();
    assert_eq!(held(&s, "drawn"), 3);

    let all = |core: &str| stroke(json!({ "erase": true, "core": core, "radius": 60.0 }), 0.0, -300.0, 300.0);
    let whole = |s: &Session| lying(s).len();
    for (core, left) in [("battle.ground", 1), ("battle.water", 2)] {
        let before = whole(&s);
        paint(&mut s, all(core));
        assert_eq!(held(&s, core), left);
        assert!(lying(&s).iter().all(|(_, l)| !l.area.is_empty()) && whole(&s) < before, "{core}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
    // Only part of it, too, and with other ground.
    paint(&mut s, stroke(json!({ "erase": true, "core": "battle.ground" }), 25.0, -280.0, 100.0));
    held(&s, "along its side");
    paint(&mut s, stroke(json!({ "kind": "grass" }), -30.0, -300.0, 300.0));
    held(&s, "with grass over it");
}

/// With a roughness, a pool drawn by its outline is laid as the brush lays water: joined to the stream it meets, deep water inside its bank, its
/// edge uneven but near the outline. Named, it is a thing of its own. In a room it keeps its outline, and what it is not for is refused.
#[test]
fn a_pool_is_poured_as_the_brush_lays_water() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    paint(&mut s, stroke(json!({ "kind": "water" }), 0.0, -200.0, 0.0));
    let before = hash(&s);
    let square = json!([[-20, -100], [180, -100], [180, 100], [-20, 100]]);
    let pool = |more: Value| {
        let mut p = json!({ "kind": "deep_water", "outline": square, "roughness": 0.4 });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let out = call(&r, &mut s, "surface.draw", pool(json!({}))).unwrap();
    assert_eq!((kinds(&s), held(&s, "a pool")), (vec![K::Water, K::DeepWater], 1));
    assert!(out.value["object"].is_u64() && out.value.get("covers_water").is_none(), "{}", out.value);
    let water = of(&s, K::Water).area;
    assert!(holds(&water, -150.0, 0.0) && holds(&water, 100.0, 60.0) && !holds(&water, 230.0, 0.0));
    let edge = water.rings().flat_map(|r| r.points().to_vec()).filter(|p| p.x > 150 * QUANTA_PER_MU).map(|p| p.x).collect::<std::collections::BTreeSet<_>>();
    assert!(edge.len() > 8, "no straight side: {edge:?}");
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one step");

    call(&r, &mut s, "surface.draw", pool(json!({ "kind": "water", "name": "Mirror pool" }))).unwrap();
    assert_eq!(kinds(&s), [K::Water, K::Water]);
    for bad in [json!({ "core": "battle.water" }), json!({ "cuts": false }), json!({ "roughness": 1.5 })] {
        assert!(call(&r, &mut s, "surface.draw", pool(bad.clone())).is_err(), "{bad}");
    }
    // A pool too small for a rim of water has no deep part, but is there.
    call(&r, &mut s, "surface.draw", pool(json!({ "outline": [[400, 400], [404, 400], [404, 404]] }))).unwrap();
    held(&s, "a puddle");
}

/// The rock a dab of the brush meets, whose bounds its preview goes by: where the brush reaches it or stands in it, not where only its box does.
#[test]
fn the_rock_near_a_dab_is_what_it_reaches() {
    use fantasymapcraft_tools::surface::rock_near;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    call(&r, &mut s, "surface.draw", json!({ "kind": "rock", "outline": [[0, 0], [400, 0], [0, 400]] })).unwrap();
    let near = |x: f64, y: f64| rock_near(s.map().unwrap(), [x, y], 20.0);
    assert_eq!(near(100.0, 100.0), Some([[0.0, 0.0], [400.0, 400.0]]));
    assert!(near(-15.0, 100.0).is_some() && near(-25.0, 100.0).is_none() && near(300.0, 300.0).is_none() && near(210.0, 210.0).is_some());
}

/// Drawn by its outline, ground outdoors does what painting the same shape does : the rock over it gives way, and one undo brings it
/// back; water runs on over it, which is said (a person saw nothing happen: the grass lay under the pool). What is locked stays, said. With its
/// layer named it lies where it was asked to, and what hides it there is said.
#[test]
fn ground_drawn_over_rock_is_seen_and_water_runs_on() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    lay(&mut s, "deep_water", 0.0);
    paint(&mut s, stroke(json!({ "kind": "rock" }), 45.0, 110.0, 110.0));
    let before = (hash(&s), lying(&s));
    let grass = |more: Value| {
        let mut p = json!({ "kind": "grass", "outline": [[60, -60], [160, -60], [160, 60], [60, 60]] });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    assert_eq!([seen(&s, 100, 0), seen(&s, 110, 45)], [Some(K::DeepWater), Some(K::Rock)]);
    let out = call(&r, &mut s, "surface.draw", grass(json!({ "name": "Isle" }))).unwrap();
    assert_eq!([seen(&s, 100, 0), seen(&s, 110, 45), seen(&s, 110, 63)], [Some(K::DeepWater), Some(K::Grass), Some(K::Rock)]);
    assert_eq!((&out.value["cut"], &out.value["locked"], &out.value["water_runs_on"]), (&json!(1), &json!(0), &json!(true)));
    assert_eq!(held(&s, "grass drawn"), 1);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((hash(&s), lying(&s)), before, "one step");

    let named = call(&r, &mut s, "surface.draw", grass(json!({ "core": "battle.ground" }))).unwrap();
    assert!(named.notices.iter().any(|n| n.english().starts_with("It lies under 3 areas of water or rock")), "{:?}", named.notices);
    assert_eq!(seen(&s, 100, 0), Some(K::DeepWater));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    // Asked to, it cuts there too, and not where asked not to.
    for (more, top) in [(json!({ "core": "battle.ground", "cuts": true }), K::Grass), (json!({ "cuts": false }), K::Rock)] {
        call(&r, &mut s, "surface.draw", grass(more)).unwrap();
        assert_eq!(seen(&s, 110, 45), Some(top));
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }

    let rock = lying(&s).iter().find(|(_, l)| l.kind == K::Rock).unwrap().0.raw();
    call(&r, &mut s, "object.set_locked", json!({ "ids": [rock], "locked": true })).unwrap();
    let out = call(&r, &mut s, "surface.draw", grass(json!({}))).unwrap();
    assert!(out.value["locked"] == json!(1) && out.notices.iter().any(|n| n.key().contains("locked area")), "{:?}", out.notices);
    assert!(seen(&s, 110, 45) == Some(K::Rock) && holds(&of(&s, K::Rock).area, 110.0, 45.0));
}

/// Water in which a locked deep part lies is left with it, and counted: the lock keeps the pair.
#[test]
fn a_locked_deep_part_keeps_its_water() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    lay(&mut s, "deep_water", 0.0);
    let id = lying(&s).last().unwrap().0.raw();
    call(&r, &mut s, "object.set_locked", json!({ "ids": [id], "locked": true })).unwrap();
    let before = lying(&s);
    let out = paint(&mut s, stroke(json!({ "erase": true }), 0.0, 0.0, 100.0));
    assert_eq!((lying(&s), &out.value["locked"]), (before, &json!(2)));
    assert_eq!(held(&s, "erased over a lock"), 1);
}

/// The layers of the map that every map does not have, and what lies in each.
fn later(s: &Session) -> Vec<(&'static str, Vec<K>)> {
    let map = s.map().unwrap();
    let kind = |id: &ObjectId| if let Payload::Surface(s) = map.object(*id).unwrap().payload() { s.kind } else { panic!("an area") };
    let of = |c: &fantasymapcraft_doc::CoreLayer| c.nodes.iter().flat_map(|n| n.objects()).map(kind).collect();
    map.layers().iter().filter(|c| c.kind.is_later()).map(|c| (c.kind.id(), of(c))).collect()
}

/// D338: water and rock have layers of their own, which a map gets with the first of them, drawn or painted, and is as it was before once
/// that is undone. The rest stays in Ground.
#[test]
fn water_and_rock_bring_their_layers() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let square = [[0, 0], [200, 0], [200, 90], [0, 90]];
    let paint_of = |kind: &str| ("surface.paint", stroke(json!({ "kind": kind }), 0.0, 0.0, 200.0));
    let draw_of = |kind: &str| ("surface.draw", json!({ "kind": kind, "outline": square }));
    for ((tool, params), has) in [
        (paint_of("grass"), vec![]),
        (draw_of("bog"), vec![]),
        (paint_of("water"), vec![("battle.water", vec![K::Water])]),
        (draw_of("water"), vec![("battle.water", vec![K::Water])]),
        (paint_of("deep_water"), vec![("battle.water", vec![K::Water, K::DeepWater])]),
        (draw_of("deep_water"), vec![("battle.water", vec![K::DeepWater])]),
        (paint_of("rock"), vec![("battle.terrain", vec![K::Rock])]),
        (draw_of("rock"), vec![("battle.terrain", vec![K::Rock])]),
    ] {
        let mut s = battle_map();
        let before = (hash(&s), s.map().unwrap().layers().len());
        call(&r, &mut s, tool, params.clone()).unwrap();
        assert_eq!(later(&s), has, "{tool} {params}");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!((hash(&s), s.map().unwrap().layers().len()), before, "{tool} {params}: one step");
    }
    // A pool inside a room is on its floor, as before.
    let mut s = battle_map();
    call(&r, &mut s, "battle.room", json!({ "corners": [[-64, -64], [320, -64], [320, 192], [-64, 192]] })).unwrap();
    assert_eq!(call(&r, &mut s, "surface.draw", draw_of("water").1).unwrap().value["core"], json!("battle.floors"));
    assert!(call(&r, &mut s, "surface.draw", json!({ "kind": "grass", "outline": square, "core": "battle.water" })).is_err());
}

/// A map from before there was a layer for water has it in Ground, and keeps it there: painted on, it is one water still, with its deep part
/// there above it, and grass painted over them takes both.
#[test]
fn water_that_lies_in_ground_stays_and_is_joined_there() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    lay(&mut s, "grass", 0.0);
    let pond = json!({ "kind": "water", "outline": [[0, -40], [120, -40], [120, 40], [0, 40]], "core": "battle.ground" });
    call(&r, &mut s, "surface.draw", pond).unwrap();
    lay(&mut s, "water", 0.0);
    assert_eq!((kinds(&s), later(&s)), (vec![K::Grass, K::Water], vec![]));
    lay(&mut s, "deep_water", 0.0);
    assert_eq!((kinds(&s), later(&s)), (vec![K::Grass, K::Water, K::DeepWater], vec![]));
    // Away from it, water is in its own layer.
    lay(&mut s, "water", 300.0);
    assert_eq!(later(&s), [("battle.water", vec![K::Water])]);
    lay(&mut s, "grass", 0.0);
    for kind in [K::Water, K::DeepWater] {
        assert!(lying(&s).iter().filter(|(_, l)| l.kind == kind).all(|(_, l)| !holds(&l.area, 100.0, 0.0)), "{kind:?}");
    }
}

/// What lies over what, whatever came first: the ground, rock on it, water through both with its deep part, boards across a stream.
#[test]
fn water_runs_through_rock_and_boards_cross_it() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let across = |kind: &str, x: f64| json!({ "kind": kind, "outline": [[x, -60.0], [x + 30.0, -60.0], [x + 30.0, 60.0], [x, 60.0]] });
    let steps: [(&str, Value); 5] = [
        ("surface.draw", {
            let mut p = across("planks", 150.0);
            p["core"] = json!("battle.floors");
            p
        }),
        ("surface.draw", across("rock", 20.0)),
        ("surface.paint", stroke(json!({ "kind": "deep_water", "softness": 5 }), 0.0, 0.0, 200.0)),
        ("surface.draw", across("rock", 90.0)),
        // With its layer named it takes nothing away.
        ("surface.draw", json!({ "kind": "bog", "core": "battle.ground", "outline": [[-100, -100], [300, -100], [300, 100], [-100, 100]] })),
    ];
    let mut s = battle_map();
    for (tool, params) in steps {
        call(&r, &mut s, tool, params).unwrap();
    }
    let top = |x: i64, y: i64| seen(&s, x, y).unwrap();
    assert_eq!([top(165, 0), top(105, 0), top(70, 0), top(70, 17), top(70, 50)], [K::Planks, K::DeepWater, K::DeepWater, K::Water, K::Bog]);
    assert_eq!([top(35, 0), top(105, 40), top(35, 40)], [K::DeepWater, K::Rock, K::Rock]);
}

/// The eraser takes every kind away, in one step to undo; a cave keeps its shape, and so does what is locked, said.
#[test]
fn erasing_leaves_the_cover_caves_and_what_is_locked() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    for kind in ["grass", "rock", "deep_water"] {
        lay(&mut s, kind, 0.0);
    }
    call(&r, &mut s, "battle.cave", json!({ "outline": [[60, -10], [140, -10], [140, 10], [60, 10]], "seed": 1 })).unwrap();
    let cave = of(&s, K::Cave);
    lay(&mut s, "stone", 0.0);
    let on_the_cave = |s: &Session| {
        let all = lying(s);
        let cave = all.iter().position(|(_, l)| l.kind == K::Cave).unwrap();
        all.get(cave + 1).filter(|(_, l)| l.kind == K::Stone).map(|(id, _)| *id)
    };
    assert!(on_the_cave(&s).is_some(), "in a cave it lies on the cave's floor");
    lay(&mut s, "stone", 0.0);
    let locked = on_the_cave(&s).unwrap();
    call(&r, &mut s, "object.set_locked", json!({ "ids": [locked.raw()], "locked": true })).unwrap();
    let before = hash(&s);
    let out = paint(&mut s, stroke(json!({ "erase": true, "radius": 60.0 }), 0.0, 0.0, 200.0));
    assert_eq!(kinds(&s), [K::Cave, K::Stone]);
    assert_eq!((of(&s, K::Cave), &out.value["locked"]), (cave, &json!(1)));
    assert!(out.notices.iter().any(|n| n.key().contains("locked area")), "{:?}", out.notices);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo step");
}

/// With a layer named the eraser takes what lies in that alone: the grass under a stream is still there, whole, and so is the rock on it. A
/// layer the map has not is empty, and erasing does not bring it.
#[test]
fn the_eraser_in_one_layer_leaves_what_is_beneath_and_above() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let erase = |core: &str| stroke(json!({ "erase": true, "core": core, "radius": 60.0 }), 0.0, 0.0, 200.0);
    lay(&mut s, "grass", 0.0);
    let before = hash(&s);
    for core in ["battle.water", "battle.terrain"] {
        assert_eq!(paint(&mut s, erase(core)).value["cut"], json!(0));
        assert_eq!(hash(&s), before, "{core}");
    }
    lay(&mut s, "deep_water", 0.0);
    paint(&mut s, stroke(json!({ "kind": "rock" }), 0.0, 0.0, 20.0));
    let (grass, rock) = (of(&s, K::Grass), of(&s, K::Rock));
    let out = paint(&mut s, erase("battle.water")).value;
    assert_eq!((&out["cut"], &out["removed"], kinds(&s)), (&json!(2), &json!(2), vec![K::Grass, K::Rock]));
    assert_eq!((of(&s, K::Grass), of(&s, K::Rock)), (grass, rock));
    paint(&mut s, erase("battle.ground"));
    assert_eq!(kinds(&s), [K::Rock]);

    // A locked one in it is left and counted, as without a layer.
    let id = lying(&s)[0].0.raw();
    call(&r, &mut s, "object.set_locked", json!({ "ids": [id], "locked": true })).unwrap();
    assert_eq!(paint(&mut s, erase("battle.terrain")).value["locked"], json!(1));
    assert_eq!(kinds(&s), [K::Rock]);

    for bad in [erase("battle.floors"), erase("world.water"), stroke(json!({ "kind": "bog", "core": "battle.ground" }), 0.0, 0.0, 10.0)] {
        assert!(call(&r, &mut s, "surface.paint", bad.clone()).is_err(), "{bad}");
    }
    assert!(call(&r, &mut session(), "surface.paint", erase("battle.water")).is_err(), "a World map");
}

/// Of two user layers under Water the eraser takes what lies in the one named, water and deep part, and says which; the other's shows still.
#[test]
fn the_eraser_in_one_user_layer_leaves_the_others() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    lay(&mut s, "grass", 0.0);
    lay(&mut s, "deep_water", 0.0);
    let made = call(&r, &mut s, "layer.add", json!({ "core": "battle.water", "name": "Flood" })).unwrap();
    let flood = made.value["ids"]["layer"].as_u64().unwrap();
    paint(&mut s, stroke(json!({ "kind": "deep_water", "layer": flood }), 0.0, 0.0, 200.0));
    let before = (hash(&s), lying(&s));
    assert_eq!(held(&s, "two"), 2);
    let erase = |more: Value| {
        let mut with = json!({ "erase": true, "radius": 60.0 });
        with.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        stroke(with, 0.0, -20.0, 220.0)
    };
    for with in [json!({ "layer": flood }), json!({ "layer": flood, "core": "battle.water" })] {
        let out = paint(&mut s, erase(with));
        assert_eq!((&out.value["removed"], &out.value["layer"], kinds(&s)), (&json!(2), &json!(flood), vec![K::Grass, K::Water, K::DeepWater]));
        assert!(out.notices.iter().any(|n| n.english().contains("“Flood”")), "{:?}", out.notices);
        // What is left is what the first layer had, and it is seen.
        assert!(lying(&s).iter().all(|l| before.1.contains(l)) && seen(&s, 100, 0) == Some(K::DeepWater));
        let again = paint(&mut s, erase(json!({ "layer": flood })));
        assert!(again.notices.iter().any(|n| n.english().starts_with("Nothing changed") && n.english().contains("“Flood”")), "{:?}", again.notices);
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!((hash(&s), lying(&s)), before);
    }
    for bad in [json!({ "layer": flood, "core": "battle.ground" }), json!({ "layer": 1u64 << 40 })] {
        assert!(call(&r, &mut s, "surface.paint", erase(bad.clone())).is_err(), "{bad}");
    }
}

/// Ground painted where a cave was dug since shows: it is not hidden under the cave with the rest of its kind.
#[test]
fn what_is_painted_in_a_cave_shows() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    lay(&mut s, "bog", 0.0);
    call(&r, &mut s, "battle.cave", json!({ "outline": [[60, -10], [140, -10], [140, 10], [60, 10]], "seed": 1 })).unwrap();
    lay(&mut s, "bog", 0.0);
    assert_eq!(kinds(&s), [K::Bog, K::Cave, K::Bog]);
}

#[test]
fn a_stroke_that_cannot_be_painted_changes_nothing() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle_map();
    let before = hash(&s);
    for (what, with) in [
        ("neither a kind nor erase", json!({})),
        ("both", json!({ "kind": "bog", "erase": true })),
        ("a kind the brush has not", json!({ "kind": "flagstone" })),
        ("soft water", json!({ "kind": "water", "softness": 4 })),
        ("no width", json!({ "kind": "bog", "radius": 0 })),
        ("a soft eraser", json!({ "erase": true, "softness": 4 })),
    ] {
        assert!(call(&r, &mut s, "surface.paint", stroke(with, 0.0, 0.0, 10.0)).is_err(), "{what}");
    }
    assert!(call(&r, &mut session(), "surface.paint", stroke(json!({ "kind": "bog" }), 0.0, 0.0, 10.0)).is_err(), "a World map");
    assert_eq!(hash(&s), before);
}

/// Codex on #1056: whatever its fade and however rough its edge, deep water ends as far inside its water as it fades and a little more, and
/// so it does where other ground or the eraser has taken some of the water.
#[test]
fn deep_waters_colour_never_reaches_the_edge_of_its_water() {
    let within = |s: &Session, what: &str| {
        let (water, deep) = (of(s, K::Water).area, of(s, K::DeepWater));
        let fades = f64::from(deep.softness) / QUANTA_PER_MU as f64;
        let limits = Limits::default();
        let faded = fantasymapcraft_geom::grow(&deep.area, Mu(fades + 1.0), Mu(0.05), &limits, &BooleanBudget::default()).unwrap();
        let out = boolean(&faded, &water, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
        assert!(!deep.area.is_empty() && out.is_empty(), "{what}: the deep part, fading over {fades}, reaches out of the water");
    };
    for (what, with) in [
        ("no fade", json!({ "softness": 0 })),
        ("a fade as wide as the brush", json!({ "softness": 20 })),
        ("a rough edge", json!({ "roughness": 1 })),
        ("a rough edge and no fade", json!({ "roughness": 1, "softness": 0 })),
    ] {
        let mut s = battle_map();
        let mut deep = json!({ "kind": "deep_water" });
        deep.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
        paint(&mut s, stroke(deep.clone(), 0.0, 0.0, 200.0));
        paint(&mut s, stroke(deep, 25.0, 40.0, 260.0));
        within(&s, what);
        for (over, x) in [
            (json!({ "kind": "bog", "roughness": 0.6 }), 20.0),
            (json!({ "kind": "dirt", "softness": 0 }), 90.0),
            (json!({ "kind": "rock", "roughness": 0.6 }), 140.0),
            (json!({ "erase": true, "roughness": 1 }), 190.0),
        ] {
            paint(&mut s, stroke(over.clone(), -12.0, x, x + 20.0));
            within(&s, &format!("{what}, then {over}"));
        }
    }
}

/// Codex on #1056: a soft edge is only drawn. Beside a bog, in its fade, there is no bog to click, and a lasso round the bog itself has it,
/// whether or not its fade is inside; a World map's biome the same.
#[test]
fn a_fade_is_neither_clicked_nor_in_the_way_of_a_lasso() {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    use fantasymapcraft_tools::interact::select::{HitIndex, Inputs};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut world = session();
    call(&r, &mut world, "land.fill_polygon", json!({ "rings": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]] })).unwrap();
    // The land under it is no part of the question.
    let land = world.map().unwrap().objects().iter().map(|o| o.id().raw()).collect::<Vec<_>>();
    call(&r, &mut world, "object.set_locked", json!({ "ids": land, "locked": true })).unwrap();
    for (mut s, tool, with) in [
        (battle_map(), "surface.paint", json!({ "kind": "bog", "radius": 40.0, "softness": 32.0 })),
        (world, "biome.paint", json!({ "colour": "biome_marsh", "radius": 40.0, "softness": 32.0 })),
    ] {
        let id = call(&r, &mut s, tool, stroke(with, 0.0, 0.0, 100.0)).unwrap().value["object"].as_u64().unwrap();
        // Whole as far as 24 from the stroke, faded to nothing at 56.
        let extent = s.map().unwrap().meta().extent;
        let index = HitIndex::build(&Inputs::of_session(&s).unwrap(), extent, &mut Work::new(Budget::default(), &CancelToken::new(), &NoProgress)).unwrap();
        let hit = |y: f64| {
            let at = GridPoint::new(50 * QUANTA_PER_MU, (y * QUANTA_PER_MU as f64) as i64);
            index.pick(at, Quanta(0), None).unwrap().hits.iter().any(|h| h.object.raw() == id)
        };
        assert!(hit(20.0) && !hit(30.0) && !hit(50.0), "{tool}");
        let ring = [[-35, -30], [135, -30], [135, 30], [-35, 30]];
        let inside = call(&r, &mut s, "object.within", json!({ "ring": ring })).unwrap().value;
        assert!(inside["objects"].as_array().unwrap().iter().any(|o| o["id"] == json!(id)), "{tool}: {inside}");
    }
}

#[test]
fn cutting_future_drawings_retains_them_and_plain_strokes_do_not_absorb_them() {
    use fantasymapcraft_doc::{Bookkeeping, PackItemRef};
    let mut s = battle_map();
    lay(&mut s, "dirt", 0.0);
    let (id, mut surface) = lying(&s).remove(0);
    let pack = fantasymapcraft_doc::PackRef { id: fantasymapcraft_doc::RefId::new("tests.drawings").unwrap(), version: 1, content_hash: [9; 32], name: None };
    let map = s.map().unwrap().with_look(Default::default(), vec![pack]).unwrap();
    let drawing = PackItemRef { pack: map.packs()[0].id.clone(), id: fantasymapcraft_doc::RefId::new("ground.later").unwrap() };
    surface.drawn_as = Some(drawing.clone());
    let content = fantasymapcraft_doc::ObjectContent { payload: Payload::Surface(surface), ..map.object(id).unwrap().content().clone() };
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut s = Session::with_map(map, None).unwrap();
    paint(&mut s, stroke(json!({"erase":true}), 0.0, 80.0, 100.0));
    assert_eq!(lying(&s).iter().find(|(i, _)| *i == id).unwrap().1.drawn_as.as_ref(), Some(&drawing));
    paint(&mut s, stroke(json!({"kind":"dirt"}), 0.0, 220.0, 260.0));
    let surfaces = lying(&s);
    assert_eq!(surfaces.iter().find(|(i, _)| *i == id).unwrap().1.drawn_as.as_ref(), Some(&drawing));
    assert!(surfaces.iter().any(|(i, s)| *i != id && s.drawn_as.is_none()));
}

/// A ground of a pack is copied with its pack: into a map that does not list it where the program has it, and as the kind it is where it has not,
/// which is said. A ground chosen for the whole map takes the place of a pack's, though it is of the kind that stood beside it.
#[test]
fn a_packs_ground_brings_its_pack_along_and_a_chosen_one_takes_its_place() {
    use fantasymapcraft_doc::{Bookkeeping, ObjectContent, PackItemRef, RefId};
    use fantasymapcraft_testkit::test_pack;
    let package = std::sync::Arc::new(test_pack::file(2).unwrap().1);
    let mut s = battle_map();
    lay(&mut s, "dirt", 0.0);
    let (id, mut surface) = lying(&s).remove(0);
    let listed = fantasymapcraft_tools::symbol::listed_ref(&package).unwrap();
    let drawing = PackItemRef { pack: listed.id.clone(), id: RefId::new("ground.later").unwrap() };
    let map = s.map().unwrap();
    let mut packs = map.packs().to_vec();
    packs.push(listed.clone());
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    let map = map.with_look(map.look().clone(), packs).unwrap();
    surface.drawn_as = Some(drawing.clone());
    let content = ObjectContent { payload: Payload::Surface(surface), ..map.object(id).unwrap().content().clone() };
    let map = map.with_object(id, content, &mut Bookkeeping::default()).unwrap();
    let mut settings = map.settings().clone();
    settings.ground_drawn_as = Some(drawing.clone());
    let mut from = Session::with_map(map.with_settings(settings).unwrap(), None).unwrap();
    let copied =
        call(&fantasymapcraft_tools::registry().unwrap(), &mut from, "object.copy", json!({ "ids": [id.raw()] })).unwrap().value["arrangement"].clone();

    for here in [true, false] {
        let mut to = battle_map();
        let mut loaded = to.packs().to_vec();
        loaded.extend(here.then(|| std::sync::Arc::clone(&package)));
        to.set_packs(loaded).unwrap();
        let before = to.map().unwrap().semantic_hash();
        let out = call(&fantasymapcraft_tools::registry().unwrap(), &mut to, "object.paste", json!({ "arrangement": copied })).unwrap();
        let [(_, pasted)] = &lying(&to)[..] else { panic!("one ground") };
        assert_eq!(pasted.drawn_as.as_ref(), here.then_some(&drawing));
        assert_eq!(to.map().unwrap().packs().contains(&listed), here);
        assert_eq!(out.notices.iter().any(|n| n.english().contains("not here")), !here);
        call(&fantasymapcraft_tools::registry().unwrap(), &mut to, "history.undo", json!({})).unwrap();
        assert_eq!(to.map().unwrap().semantic_hash(), before, "one step");
    }

    let kind = from.map().unwrap().settings().ground;
    call(&fantasymapcraft_tools::registry().unwrap(), &mut from, "map.set_ground", json!({ "cover": "stone" })).unwrap();
    let settings = from.map().unwrap().settings();
    assert!(settings.ground_drawn_as.is_none() && settings.ground == kind);
}
