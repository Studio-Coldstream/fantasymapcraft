//! What marks an object the pointer is on or that is selected (`HitIndex::outlines_of`): the edge of what a person sees of it, once,
//! and nothing of what it is drawn with inside, or of what a clip hides.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use fantasymapcraft_base::{ObjectId, Quanta};
use fantasymapcraft_derive::{Budget, Work};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_tools::interact::overlay::{Geom, Style};
use fantasymapcraft_tools::interact::select::{HitIndex, Inputs};
use fantasymapcraft_tools::packs::{host_look, host_packs};

fn drawn(kind: MapKind) -> Session {
    let mut s = Session::new().with_look(host_look(kind).unwrap()).with_packs(host_packs().unwrap()).with_fonts(fantasymapcraft_tools::host_fonts());
    run(&mut s, "map.new", json!({ "kind": kind, "seed": 4 }));
    s
}

fn run(s: &mut Session, tool: &str, p: Value) -> Value {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {e:?}")).value
}

fn index(s: &Session) -> HitIndex {
    let extent = s.map().unwrap().meta().extent;
    HitIndex::build(&Inputs::of_session(s).unwrap(), extent, &mut Work::new(Budget::default(), &CancelToken::new(), &NoProgress)).unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// The three kinds of map, each with every kind of thing on it that is drawn with more than its edge or cut by something else.
fn maps() -> [Session; 3] {
    let mut world = drawn(MapKind::World);
    let s = &mut world;
    run(s, "land.fill_polygon", json!({"rings": [rect(-500.0, -300.0, 300.0, 300.0)]}));
    // Out over the coast, one river into another, and a realm and a biome half at sea.
    run(s, "river.draw", json!({"steps":[[-250, -150], [-150, 160], [-50, 400]],"seed":3}));
    run(s, "river.draw", json!({"steps":[[-400, 100], [-250, 50], [-158, 60]],"seed":3}));
    run(s, "realm.draw", json!({"name":"Eastmarch","colour":"realm_1","rings":[rect(150.0, -100.0, 400.0, 100.0)]}));
    let samples = json!([{ "t_ms": 0.0, "x": 200.0, "y": 200.0 }, { "t_ms": 100.0, "x": 400.0, "y": 200.0 }]);
    run(s, "biome.paint", json!({"colour":"biome_grass","softness":8.0,"radius":60.0,"device":"synthetic","default_scale":1.0,"samples":samples}));
    for class in ["road", "trail", "sea_route"] {
        run(s, "route.draw", json!({"class":class,"steps":[[-400, -200], [-100, -100], [50, -250]]}));
    }
    let mut town = drawn(MapKind::City);
    let s = &mut town;
    for (kind, x) in [("square", 0.0), ("garden", 100.0), ("field", 200.0), ("water", 300.0), ("quay", 400.0)] {
        run(s, "surface.draw", json!({"kind":kind,"outline":rect(x, 0.0, x + 80.0, 90.0)}));
    }
    run(s, "route.draw", json!({"class":"street","steps":[[-400, 40], [440, 40]]}));
    run(s, "river.draw", json!({"steps":[[-350, -350], [-350, 350]],"seed":3}));
    let mut battle = drawn(MapKind::Battle);
    let s = &mut battle;
    run(s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    run(s, "battle.room", json!({"corners":rect(256.0, 64.0, 512.0, 192.0),"material":"timber","floor":"grass"}));
    run(s, "battle.room", json!({"corners":[[-512, 64], [-256, 0], [-192, 192]],"material":"timber","floor":"planks"}));
    for (kind, x) in [("flagstone", -600.0), ("planks", -400.0), ("dirt", -200.0), ("grass", 0.0), ("water", 200.0), ("pit", 400.0)] {
        run(s, "surface.draw", json!({"kind":kind,"outline":rect(x, -400.0, x + 128.0, -300.0)}));
    }
    run(s, "battle.cave", json!({"outline":rect(0.0, 300.0, 256.0, 400.0),"seed":1}));
    [world, town, battle]
}

/// The corners of `m` and the middles between them.
fn along(m: &MultiPolygon) -> Vec<GridPoint> {
    m.rings().flat_map(|r| r.edges()).flat_map(|(a, b)| [a, GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2)]).collect()
}

/// What marks each thing.
fn marks(index: &HitIndex) -> BTreeMap<ObjectId, Vec<Arc<MultiPolygon>>> {
    let mut by: BTreeMap<ObjectId, Vec<Arc<MultiPolygon>>> = BTreeMap::new();
    for (id, o) in index.outlines_of(|_| Some(Style::Selected)) {
        let Geom::Region(r) = o.geom else { panic!("{id:?} is no symbol") };
        by.entry(id).or_default().push(r);
    }
    by
}

/// Stones and boards that go on past a wall, a pit's floor, a neighbour's water, a biome at sea: nothing is marked where the thing is
/// not seen, and nothing is marked twice.
#[test]
fn a_thing_is_marked_once_and_only_where_it_is_seen() {
    for s in maps() {
        let (index, map) = (index(&s), s.map().unwrap());
        let marks = marks(&index);
        assert!(marks.len() > 6, "{}", marks.len());
        for (id, areas) in &marks {
            let what = map.object(*id).unwrap().name().to_owned();
            let [area] = areas.as_slice() else { panic!("{what}: marked {} times", areas.len()) };
            // As far as the gaps between a trail's dashes are wide.
            let near = Quanta(8 * 1024);
            for p in along(area) {
                let hits = index.pick(p, near, None).unwrap().hits;
                assert!(hits.iter().any(|h| h.object == *id), "{what}: marked at {:?}, where it is not", p.to_mu());
            }
            // The box a menu or a tag keeps to is as large.
            let (mark, round) = (area.bounds().unwrap(), index.boxes_of(|o| o == *id)[id]);
            let past = |a: i64, b: i64| (a - b).abs() < 24 * 1024;
            assert!(past(mark.min().x, round.min().x) && past(mark.max().y, round.max().y), "{what}: {mark:?} in {round:?}");
        }
        // Asked again, the same.
        assert_eq!(marks, self::marks(&index));
    }
}

/// Rooms are marked by the outer edge of their walls and by their openings: no wall between two of them, and no floor.
#[test]
fn rooms_are_marked_by_their_outer_edge_and_their_openings() {
    let mut s = drawn(MapKind::Battle);
    run(&mut s, "battle.room", json!({"corners":rect(0.0, 0.0, 256.0, 256.0)}));
    run(&mut s, "battle.room", json!({"corners":rect(256.0, 0.0, 512.0, 256.0),"floor":"planks"}));
    let mark = |s: &Session| {
        let marks = marks(&index(s));
        Arc::clone(&marks.values().next().unwrap()[0])
    };
    let inside = |m: &MultiPolygon| along(m).into_iter().filter(|p| (32..480).contains(&(p.x / 1024)) && (32..224).contains(&(p.y / 1024))).count();
    let shut = mark(&s);
    assert_eq!((shut.rings().count(), inside(&shut)), (1, 0), "one line round both");
    let round = shut.bounds().unwrap();
    assert!(round.min().x < 0 && round.max().x > 512 * 1024, "at the walls' outer edge: {round:?}");

    let walls = crate::rooms::plan(&s).unwrap().walls;
    let shared = walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    let outer = walls.iter().find(|w| w.left.is_none() || w.right.is_none()).unwrap().id;
    run(&mut s, "battle.opening", json!({"wall":outer,"at":96.0,"kind":"door"}));
    let with_door = mark(&s);
    assert_eq!((with_door.rings().count(), inside(&with_door)), (1, 0), "a notch in the edge");
    assert!(along(&with_door).len() > along(&shut).len());
    run(&mut s, "battle.opening", json!({"wall":shared,"at":96.0,"kind":"arch"}));
    let both = mark(&s);
    assert_eq!(both.rings().count(), 2, "and one round the arch between them");
    assert!(inside(&both) > 0);

    // What is hidden is not marked: without the walls, the floors end at their middles.
    run(&mut s, "layer.set_visible", json!({"core":"battle.walls","on":false}));
    let floors = mark(&s);
    assert!(round.contains(floors.bounds().unwrap().min()) && floors.bounds() != Some(round), "{:?}", floors.bounds());
}

/// A prop fills a small part of its symbol's own box, which is the same for a barrel and a bookshelf: the mark is round the barrel.
#[test]
fn a_prop_is_marked_by_the_box_round_what_is_drawn_of_it() {
    let mut s = drawn(MapKind::Battle);
    let id = run(&mut s, "symbol.place", json!({"slot":"prop.barrel","x":10,"y":10,"rotation":30}))["ids"]["object"].as_u64().unwrap();
    let index = index(&s);
    let corners = index.outlines_of(|o| (o.raw() == id).then_some(Style::Selected)).into_iter().map(|(_, o)| o.geom).collect::<Vec<_>>();
    let [Geom::Box(corners)] = corners.as_slice() else { panic!("{corners:?}") };
    let mark = GridRect::bounding(*corners).unwrap();
    let whole = index.boxes_of(|o| o.raw() == id).into_values().next().unwrap();
    let wide = |r: GridRect| r.max().x - r.min().x;
    assert!(wide(mark) * 2 < wide(whole), "{mark:?} in {whole:?}");
    let step = wide(whole) / 60;
    let grid = (0..=60).flat_map(|i| (0..=60).map(move |k| GridPoint::new(whole.min().x + i * step, whole.min().y + k * step)));
    let seen: Vec<GridPoint> = grid.filter(|p| index.pick(*p, Quanta(0), None).unwrap().hits.iter().any(|h| h.drawn)).collect();
    assert!(!seen.is_empty() && seen.iter().all(|p| mark.contains(*p)), "all that is drawn is in it: {mark:?}");
}

/// Where a frame ends the map a mark ends too, whatever the thing is drawn with, and what lies wholly past it has none.
#[test]
fn a_mark_ends_with_the_map() {
    let mut s = drawn(MapKind::World);
    run(&mut s, "land.fill_polygon", json!({"rings": [rect(-1000.0, -900.0, 1000.0, 900.0)]}));
    let far = [[-1000, -700], [1000, 700]];
    run(&mut s, "river.draw", json!({"steps":far,"seed":3}));
    for class in ["road", "trail"] {
        run(&mut s, "route.draw", json!({"class":class,"steps":[[-1000, 300], [1000, 200]]}));
    }
    run(&mut s, "realm.draw", json!({"name":"Eastmarch","colour":"realm_1","rings":[rect(0.0, -100.0, 1000.0, 100.0)]}));
    let past = run(&mut s, "route.draw", json!({"class":"trail","steps":[[1010, -300], [1015, 300]]}))["ids"]["object"].as_u64().unwrap();
    let wide = |s: &Session| {
        let bounds = marks(&index(s)).into_iter().map(|(id, m)| (id.raw(), m.iter().filter_map(|a| a.bounds()).map(|b| b.max().x).max()));
        bounds.collect::<BTreeMap<u64, Option<i64>>>()
    };
    let before = wide(&s);
    assert!(before.contains_key(&past));
    run(&mut s, "finish.frame", json!({"outside":"paper"}));
    let frame = fantasymapcraft_derive::map_end(s.map().unwrap()).expect("the frame ends the map");
    let boxed: Vec<u64> =
        s.map().unwrap().objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Decoration(_))).map(|o| o.id().raw()).collect();
    let index = index(&s);
    let after: Vec<(u64, GridRect)> = index
        .outlines_of(|id| (!boxed.contains(&id.raw())).then_some(Style::Selected))
        .into_iter()
        .filter_map(|(id, o)| if let Geom::Region(r) = o.geom { Some((id.raw(), r.bounds()?)) } else { None })
        .collect();
    assert_eq!(after.len(), before.len() - 1, "all but the trail past it: {after:?}");
    for (id, b) in after {
        assert!(id != past && b.max().x <= frame.max().x && Some(b.max().x) < before[&id], "{id}: {b:?} in {frame:?}");
    }
}
