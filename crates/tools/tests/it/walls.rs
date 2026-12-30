//! Town walls (R6 C5): what `walls.draw` and `walls.edit` store, and that the towers, the gates and the wall's body
//! follow every edit of the wall, the streets and the water in the same undo step, keeping what was done by hand,
//! while houses keep off them.

use std::collections::BTreeMap;

use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_city::PartKey;
use fantasymapcraft_doc::{CoreKind, Payload, PlacementOverrides, TownWall, Xform};

use crate::facing::town;

struct T {
    r: Registry,
    s: Session,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    key: PartKey,
    xform: Xform,
    by_hand: PlacementOverrides,
}

impl Part {
    fn at(&self) -> (f64, f64) {
        let (x, y) = self.xform.point().to_mu();
        (x.0, y.0)
    }
}

impl T {
    fn new() -> T {
        T { r: fantasymapcraft_tools::registry().unwrap(), s: town() }
    }

    fn run(&mut self, tool: &str, p: Value) -> Outcome {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
    }

    fn refused(&mut self, tool: &str, p: Value) -> String {
        let before = hash(&self.s);
        let e = call(&self.r, &mut self.s, tool, p.clone()).err().unwrap_or_else(|| panic!("{tool} {p} is refused"));
        assert_eq!(hash(&self.s), before, "{tool} {p} changed nothing");
        e.message().english().to_owned()
    }

    fn street(&mut self, steps: Value) -> u64 {
        self.run("route.draw", json!({"class":"street","curve":"straight","steps":steps})).value["ids"]["object"].as_u64().unwrap()
    }

    /// The towers and gates of `wall` that stand, by id.
    fn parts(&self, wall: u64) -> BTreeMap<u64, Part> {
        let map = self.s.map().unwrap();
        let part = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, area: Some((owner, slot)), placement, .. } if owner.raw() == wall && !placement.tombstone => {
                Some((o.id().raw(), Part { key: PartKey::from_slot(*slot)?, xform: *xform, by_hand: *placement }))
            }
            _ => None,
        };
        map.objects().iter().filter_map(|o| part(o)).collect()
    }

    fn wall(&self, id: u64) -> TownWall {
        match self.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).map(|o| o.payload()) {
            Some(Payload::Wall(w)) => w.clone(),
            other => panic!("{id} is not a wall: {other:?}"),
        }
    }

    fn exists(&self, id: u64) -> Option<&Payload> {
        self.s.map().unwrap().object(ObjectId::from_raw(id).unwrap()).map(|o| o.payload())
    }

    /// The houses of rows that stand: where each one's anchor is.
    fn houses(&self) -> Vec<(f64, f64)> {
        let map = self.s.map().unwrap();
        let buildings = map.layer(CoreKind::CityBuildings).unwrap();
        let ids: Vec<ObjectId> = buildings.nodes.iter().flat_map(|n| n.objects().iter().copied()).collect();
        ids.iter()
            .filter_map(|&id| match map.object(id).map(|o| o.payload()) {
                Some(Payload::Instance { xform, area: Some(_), placement, .. }) if !placement.tombstone => {
                    let (x, y) = xform.point().to_mu();
                    Some((x.0, y.0))
                }
                _ => None,
            })
            .collect()
    }
}

fn gates(parts: &BTreeMap<u64, Part>, street: u64) -> Vec<&Part> {
    parts.values().filter(|p| matches!(p.key, PartKey::Gate { street: s, .. } if s.raw() == street)).collect()
}

/// How far apart two points are, squared.
fn apart(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)
}

/// How many of `was` stand just as they did.
fn same(was: &BTreeMap<u64, Part>, now: &BTreeMap<u64, Part>) -> usize {
    was.iter().filter(|(id, p)| now.get(id) == Some(p)).count()
}

/// Whether `p` lies inside the wall's body (even-odd over its rings).
fn inside(body: &fantasymapcraft_geom::MultiPolygon, (x, y): (f64, f64)) -> bool {
    let (px, py) = (x * 1024.0, y * 1024.0);
    let mut odd = false;
    for (a, b) in body.rings().flat_map(|r| r.edges()) {
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        if (ay <= py) != (by <= py) && px < ax + (bx - ax) * (py - ay) / (by - ay) {
            odd = !odd;
        }
    }
    odd
}

/// What the map draws of object `id`, a placed symbol: its drawing, and where its box goes on the map.
fn drawn(t: &T, id: u64) -> (std::sync::Arc<fantasymapcraft_pack::Symbol>, fantasymapcraft_derive::Xform) {
    use fantasymapcraft_derive::{Budget, DisplayList, InOrder, Item, Lod, Partition, SymbolDef, View, Work, build_display_list};
    let map = t.s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: t.s.drawn_view().1, map, packs: t.s.packs(), fonts: t.s.fonts().unwrap(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let list = build_display_list(view, t.s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap().list;
    fn find(
        list: &DisplayList,
        items: &[Item],
        id: u64,
        within: bool,
    ) -> Option<(std::sync::Arc<fantasymapcraft_pack::Symbol>, fantasymapcraft_derive::Xform)> {
        items.iter().find_map(|item| match item {
            Item::Group { object, items, .. } => find(list, items, id, within || object.is_some_and(|o| o.raw() == id)),
            Item::Instance { symbol, xform, .. } if within => match list.defs().symbol(*symbol)? {
                SymbolDef::Art(art) => Some((art.clone(), *xform)),
                _ => None,
            },
            _ => None,
        })
    }
    find(&list, list.items(), id, false).unwrap_or_else(|| panic!("{id} is drawn"))
}

/// The box round the parts of `symbol` that `of` picks, in its own quanta.
fn box_of(symbol: &fantasymapcraft_pack::Symbol, of: impl Fn(&fantasymapcraft_pack::SymbolPart) -> bool) -> Option<fantasymapcraft_geom::GridRect> {
    let regions = symbol.parts().iter().filter(|p| of(p)).filter_map(|p| match &p.geometry {
        fantasymapcraft_pack::Geometry::Fill(region) => region.bounds(),
        fantasymapcraft_pack::Geometry::Line(_) => None,
    });
    regions.reduce(|a, b| a.union(b))
}

/// Whichever of Market Town's gates a wall has, and at whatever angle its street comes: the way through it lies on the street's middle
/// line, its gatehouse covers the street and is not twice as wide, and no road of the drawing's own lies beside the street, neither its
/// ground nor the lines round it. One placed by hand on open ground keeps its road.
#[test]
fn a_gate_stands_on_its_street_only_as_large_as_that_needs_and_draws_no_road_of_its_own() {
    use fantasymapcraft_pack::{PartKind, Role};
    for gate in ["gate.1", "gate.2", "gate.3", "gate.4"] {
        let mut t = T::new();
        // Across the wall squarely, and leaning by a quarter of the way it goes.
        for (steps, lean) in [(json!([[100, -600], [100, 600]]), 0.0), (json!([[-250, -600], [50, 600]]), 0.25)] {
            let street = t.street(steps);
            let Some(Payload::Line(line)) = t.exists(street) else { panic!("a street") };
            let fantasymapcraft_doc::LineShape::Route { style, .. } = &line.shape else { panic!("a street") };
            let wide = style.casing_mu.max(style.fill_mu);
            let crosses = if lean == 0.0 { 100.0 } else { -100.0 };
            let wall = t.run("walls.draw", json!({"steps":[[-400, 0], [400, 0]],"gate":{"item":gate}})).value["wall"].as_u64().unwrap();
            let parts = t.parts(wall);
            let (id, _) = parts.iter().find(|(_, p)| matches!(p.key, PartKey::Gate { street: s, .. } if s.raw() == street)).unwrap();
            let by_hand = t.run("symbol.place", json!({"item":gate,"x":0,"y":300,"rotation":0})).value["ids"]["object"].as_u64().unwrap();

            let (own, _) = drawn(&t, by_hand);
            let (symbol, at) = drawn(&t, *id);
            let road = box_of(&own, |p| p.role == Role::Street).expect("the drawing has a road of its own");
            let house = box_of(&own, |p| p.role == Role::Landmark).unwrap();
            let on_map = |x: f64, y: f64| at.apply(x, y).map(|v| v / 1024.0);
            let middle = (road.min().x + road.max().x) as f64 / 2.0;
            let [x, y] = on_map(middle, own.anchor().y as f64);
            assert!((x - crosses).abs() < wide / 20.0 && y.abs() < wide / 20.0, "{gate}: its way is at {x}, {y}, its street crosses at {crosses}");
            let ([a, _], [b, _]) = (on_map(house.min().x as f64, 0.0), on_map(house.max().x as f64, 0.0));
            assert!((a - b).abs() > wide && (a - b).abs() < 2.0 * wide, "{gate}: a gatehouse {} wide on a street of {wide}", (a - b).abs());

            assert!(box_of(&symbol, |p| p.role == Role::Street).is_none(), "{gate}: no road of its own");
            let ink = |s: &fantasymapcraft_pack::Symbol| box_of(s, |p| p.role == Role::Ink && p.kind == PartKind::Ink).unwrap();
            let beyond = |r: fantasymapcraft_geom::GridRect| (house.min().y - r.min().y).max(r.max().y - house.max().y);
            assert!(beyond(ink(&own)) > beyond(road) / 2 && beyond(ink(&symbol)) < beyond(road) / 2, "{gate}: nor the lines round it");
            t.run("object.delete", json!({"ids":[wall, street, by_hand]}));
        }
    }
}

const RING: [[f64; 2]; 4] = [[-400.0, -300.0], [400.0, -300.0], [400.0, 300.0], [-400.0, 300.0]];

#[test]
fn a_wall_round_a_town_has_towers_and_a_gate_where_each_street_crosses_as_one_undo_step() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [0, 0], [600, 0]]));
    let lane = t.street(json!([[100, -600], [100, 600]]));
    let empty = hash(&t.s);
    // Drawn the other way round: kept clockwise, so the towers' fronts look into the town.
    let ccw: Vec<[f64; 2]> = RING.iter().rev().copied().collect();
    let out = t.run("walls.draw", json!({"steps":ccw,"closed":true}));
    let wall = out.value["wall"].as_u64().unwrap();
    let w = t.wall(wall);
    assert_eq!(w.steps.first().map(|p| p.to_mu().0.0), Some(-400.0));
    assert!(w.steps[1].x > w.steps[0].x, "turned clockwise: {:?}", w.steps);
    assert!(!w.body.is_empty(), "the body is worked out in the same step");

    let parts = t.parts(wall);
    let towers = parts.values().filter(|p| !matches!(p.key, PartKey::Gate { .. })).count();
    assert!(towers >= 8, "a tower at each corner and between them: {towers}");
    for street in [high, lane] {
        assert_eq!(gates(&parts, street).len(), 2, "{street} crosses twice: {parts:?}");
    }
    // Each gate stands where its street crosses the wall, nearer than the street is wide (its drawing's anchor is
    // not quite its middle), and the wall is open there.
    let street = 14.4;
    for g in gates(&parts, high) {
        let (x, y) = g.at();
        assert!(y.abs() < street && (x.abs() - 400.0).abs() < street, "{x}, {y}");
    }
    for g in gates(&parts, lane) {
        let (x, y) = g.at();
        assert!((x - 100.0).abs() < street && (y.abs() - 300.0).abs() < street, "{x}, {y}");
    }
    assert!(!inside(&w.body, (400.0, 0.0)) && !inside(&w.body, (100.0, 300.0)), "open at the gates");
    assert!(inside(&w.body, (400.0, 100.0)) && inside(&w.body, (-200.0, -300.0)), "closed elsewhere");

    call(&t.r, &mut t.s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&t.s), empty, "one undo takes the wall, its towers and its gates away");
}

#[test]
fn towers_and_gates_follow_the_wall_and_the_streets_and_the_rest_stay() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [0, 0], [600, 0]]));
    let lane = t.street(json!([[100, -600], [100, 600]]));
    let wall = t.run("walls.draw", json!({"steps":RING,"closed":true})).value["wall"].as_u64().unwrap();
    let was = t.parts(wall);

    // The lane moved east: its gates go with it, and what stands away from it stays.
    t.run("route.edit", json!({"id":lane,"steps":[{"move":{"index":0,"x":200,"y":-600}},{"move":{"index":1,"x":200,"y":600}}]}));
    let moved = t.parts(wall);
    assert!(gates(&moved, lane).iter().all(|g| (g.at().0 - 200.0).abs() < 14.4), "{:?}", gates(&moved, lane));
    let away: BTreeMap<u64, Part> = was.iter().filter(|(_, p)| p.at().0 < -100.0).map(|(i, p)| (*i, p.clone())).collect();
    assert!(away.len() > 3 && same(&away, &moved) == away.len(), "west of the lane nothing changed");
    assert_eq!(gates(&moved, high), gates(&was, high), "the high street's gates are the same");

    // A wall step moved out: its corner tower with it, the far side as it was.
    let corner = |p: &BTreeMap<u64, Part>| p.iter().find(|(_, p)| matches!(p.key, PartKey::Corner(_)) && p.at().0 > 350.0 && p.at().1 > 250.0).map(|(i, _)| *i);
    let id = corner(&moved).unwrap();
    t.run("walls.edit", json!({"wall":wall,"steps":[{"move":{"index":2,"x":450,"y":350}}]}));
    let stepped = t.parts(wall);
    let (x, y) = stepped[&id].at();
    assert!(apart((x, y), (450.0, 350.0)) < 64.0, "the corner tower keeps its id and moves with its step: {x}, {y}");
    // The stretches on both sides of the step are spaced anew; the west and north ones are not.
    let far: BTreeMap<u64, Part> = moved.iter().filter(|(_, p)| p.at().0 < -100.0 && p.at().1 < 250.0).map(|(i, p)| (*i, p.clone())).collect();
    assert!(far.len() > 2 && same(&far, &stepped) == far.len(), "{} of {}", same(&far, &stepped), far.len());

    // A street taken away takes its gates; a new one crossing gets its own.
    t.run("object.delete", json!({"ids":[lane]}));
    assert!(gates(&t.parts(wall), lane).is_empty());
    let cross = t.street(json!([[-200, -600], [-200, 600]]));
    assert_eq!(gates(&t.parts(wall), cross).len(), 2);
}

#[test]
fn what_was_done_to_towers_and_gates_by_hand_stays() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [600, 0]]));
    let wall = t.run("walls.draw", json!({"steps":RING,"closed":true})).value["wall"].as_u64().unwrap();
    let was = t.parts(wall);
    let between = |x: f64| {
        *was.iter()
            .filter(|(_, p)| matches!(p.key, PartKey::Between { .. }))
            .min_by(|a, b| (a.1.at().0 - x).abs().total_cmp(&(b.1.at().0 - x).abs()))
            .unwrap()
            .0
    };
    let (gone, red, moved) = (between(-300.0), between(0.0), between(300.0));
    t.run("object.delete", json!({"ids":[gone]}));
    t.run("object.restyle", json!({"ids":[red],"role":"ink","colour":"#802010"}));
    t.run("object.move", json!({"ids":[moved],"offset":[0, -20]}));
    let hand = t.parts(wall);
    assert!(!hand.contains_key(&gone) && hand[&moved].by_hand.moved);

    // An edit elsewhere: the deleted tower stays deleted, the others as they were put.
    t.run("route.edit", json!({"id":high,"steps":[{"move":{"index":0,"x":-600,"y":40}}]}));
    let after = t.parts(wall);
    assert!(!after.contains_key(&gone), "no tower comes back where one was deleted");
    assert!(!after.values().any(|p| (p.at().0 - was[&gone].at().0).abs() < 1.0 && (p.at().1 - was[&gone].at().1).abs() < 1.0));
    assert_eq!(after[&moved], hand[&moved]);
    assert!(matches!(t.exists(red), Some(Payload::Instance { area: Some(_), .. })));

    // The wall deleted: what was changed by hand is left as ordinary symbols, the rest goes with it.
    let out = t.run("object.delete", json!({"ids":[wall]}));
    assert!(t.parts(wall).is_empty() && t.exists(gone).is_none());
    for id in [red, moved] {
        assert!(matches!(t.exists(id), Some(Payload::Instance { area: None, .. })), "{id}");
    }
    assert!(out.notices.iter().any(|n| n.english().contains("ordinary symbol")), "{:?}", out.value);
    let others = was.keys().filter(|id| ![red, moved].contains(id)).filter(|&&id| t.exists(id).is_some()).count();
    assert_eq!(others, 0, "the others went");
}

#[test]
fn houses_keep_off_the_wall_and_its_towers() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [0, 0], [600, 0]]));
    t.run("houses.row", json!({"street":high,"seed":3}));
    let open = t.houses();
    let wall = t.run("walls.draw", json!({"steps":[[300, -300], [300, 300]]})).value["wall"].as_u64().unwrap();
    let w = t.wall(wall);
    let walled = t.houses();
    let towers = t.parts(wall);
    assert!(walled.len() < open.len(), "the houses where the wall stands made way");
    assert!(walled.iter().all(|&h| !inside(&w.body, h)), "no house on the wall");
    let clear = |h: &(f64, f64)| towers.values().all(|p| apart(*h, p.at()) > 4.0);
    assert!(walled.iter().all(clear), "nor on a tower or gate");
    let far = |h: &&(f64, f64)| h.0 < 100.0;
    assert_eq!(open.iter().filter(far).count(), walled.iter().filter(far).count(), "away from it the row is as it was");
}

/// Market Town's gates and towers, their masonry and ink drawn as shaded sides (`kind = "shade"`) in their own roles, as
/// a pack may draw a side in shade, with two thin arms of masonry (lines) across each gate's footprint, in a pack
/// of their own, `shaded-masonry`, with Market Town's palette: what stands is what is not in City's `shade`, whatever
/// the kind (#880 review).
fn shaded_masonry() -> fantasymapcraft_pack::Pack {
    // Two thin arms from corner to corner of the gates' footprints (near enough each Market Town gate's).
    let arm = |from: [i64; 2], to: [i64; 2]| {
        format!("\n[[parts]]\nrole = \"landmark\"\nkind = \"shade\"\n\n[parts.line]\npoints = [[{}, {}], [{}, {}]]\n", from[0], from[1], to[0], to[1])
    };
    let arms = arm([5600, 3200], [15600, 9100]) + &arm([5600, 9100], [15600, 3200]);
    let shaded = |text: &str, gate: bool| {
        let text = text.replace("role = \"landmark\"\nkind = \"fill\"", "role = \"landmark\"\nkind = \"shade\"");
        let text = text.replace("role = \"ink\"\nkind = \"fill\"", "role = \"ink\"\nkind = \"shade\"");
        let text = text.replace("role = \"ink\"\nkind = \"ink\"", "role = \"ink\"\nkind = \"shade\"");
        if gate { text + &arms } else { text }
    };
    let symbols: Vec<(String, String)> = [
        ("gate.1", include_str!("../../../../packs/city-market-town/symbols/gate.1.toml")),
        ("gate.2", include_str!("../../../../packs/city-market-town/symbols/gate.2.toml")),
        ("gate.3", include_str!("../../../../packs/city-market-town/symbols/gate.3.toml")),
        ("gate.4", include_str!("../../../../packs/city-market-town/symbols/gate.4.toml")),
        ("tower.1", include_str!("../../../../packs/city-market-town/symbols/tower.1.toml")),
        ("tower.2", include_str!("../../../../packs/city-market-town/symbols/tower.2.toml")),
        ("tower.3", include_str!("../../../../packs/city-market-town/symbols/tower.3.toml")),
        ("tower.4", include_str!("../../../../packs/city-market-town/symbols/tower.4.toml")),
    ]
    .into_iter()
    .map(|(id, text)| (format!("symbols/{id}.toml"), shaded(text, id.starts_with("gate"))))
    .collect();
    assert!(symbols.iter().all(|(_, t)| !t.contains("role = \"landmark\"\nkind = \"fill\"")), "every piece of masonry in shade");
    let manifest = "format = 1\nid = \"shaded-masonry\"\nversion = 1\nname = \"Shaded masonry\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n";
    let look = "id = \"shaded\"\nname = \"Shaded\"\nmode = \"city\"\npalette = \"market-town\"\n";
    let mut files: Vec<(&str, &[u8])> = vec![
        ("looks/shaded.toml", look.as_bytes()),
        ("pack.toml", manifest.as_bytes()),
        ("palettes/market-town.toml", include_bytes!("../../../../packs/city-market-town/palettes/market-town.toml")),
    ];
    files.extend(symbols.iter().map(|(p, t)| (p.as_str(), t.as_bytes())));
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// What of the instance `id` (a symbol of layer `kind`) stands on the map, by the contract of its parts (City's `shade`
/// lies over what it falls on; every other part stands, whatever its kind): each fill's outline and each line's stroke,
/// half the line width either side and a square of it at each point, on the grid; and the box its footprint spans.
fn standing(t: &T, id: ObjectId, kind: CoreKind) -> (fantasymapcraft_geom::MultiPolygon, fantasymapcraft_geom::MultiPolygon) {
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_base::canon::canon_sin_cos;
    use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon, Ring};
    use fantasymapcraft_pack::{Geometry, Role};
    let map = t.s.map().unwrap();
    let packs = t.s.packs();
    let mut resolver = fantasymapcraft_derive::Resolver::of(Some(map), packs, t.s.look().unwrap());
    let cancel = CancelToken::new();
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &NoProgress);
    let Some(Payload::Instance { choice, xform: x, .. }) = map.object(id).map(|o| o.payload()) else { panic!("{id:?} is a symbol") };
    let fantasymapcraft_derive::Resolved::Art { symbol, .. } = resolver.resolve(packs, fantasymapcraft_pack::Mode::City, choice, &mut work).unwrap() else {
        panic!("a pack draws {id:?}")
    };
    let scale = map.effective_scale(map.layer(kind).unwrap().insert_into, false);
    let k = symbol.info().default_size as f64 / symbol.size().x as f64 * scale * f64::from(x.scale) / f64::from(SCALE_ONE);
    let (sin, cos) = canon_sin_cos(f64::from(x.rotation) / f64::from(ROTATION_STEPS));
    let a = symbol.anchor();
    // A point of the drawing's box (quanta, as fractions) on the map's grid.
    let on_map = |px: f64, py: f64| {
        let (dx, dy) = ((px - a.x as f64) * k * if x.flip { -1.0 } else { 1.0 }, (py - a.y as f64) * k);
        GridPoint::new(x.x + (dx * cos - dy * sin).round() as i64, x.y + (dx * sin + dy * cos).round() as i64)
    };
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    let half = fantasymapcraft_derive::build::symbol_line_width(symbol.size()) as f64 / 2.0;
    for part in symbol.parts().iter().filter(|p| p.role != Role::Shade) {
        match &part.geometry {
            Geometry::Fill(region) => {
                loops.extend(region.polygons().iter().map(|p| p.outer().points().iter().map(|q| on_map(q.x as f64, q.y as f64)).collect()));
            }
            Geometry::Line(line) => {
                let ps = line.points();
                let closing = line.closed().then(|| (ps[ps.len() - 1], ps[0]));
                for (p, q) in ps.windows(2).map(|w| (w[0], w[1])).chain(closing) {
                    let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                    let n = (dx * dx + dy * dy).sqrt().max(1.0);
                    let (nx, ny) = (-dy / n * half, dx / n * half);
                    let (px, py, qx, qy) = (p.x as f64, p.y as f64, q.x as f64, q.y as f64);
                    loops.push(vec![on_map(px + nx, py + ny), on_map(qx + nx, qy + ny), on_map(qx - nx, qy - ny), on_map(px - nx, py - ny)]);
                }
                for p in ps {
                    let (px, py) = (p.x as f64, p.y as f64);
                    loops.push(vec![on_map(px - half, py - half), on_map(px + half, py - half), on_map(px + half, py + half), on_map(px - half, py + half)]);
                }
            }
        }
    }
    // Every loop adds: each is turned to one winding first, so overlapping pieces (a stroke's
    // segment and its end square, a flipped drawing) never cancel under the nonzero rule.
    let region = |loops: &[Vec<GridPoint>]| {
        let wound = |l: &Vec<GridPoint>| {
            let twice: i128 = l.iter().zip(l.iter().cycle().skip(1)).map(|(p, q)| i128::from(p.x) * i128::from(q.y) - i128::from(q.x) * i128::from(p.y)).sum();
            if twice < 0 { l.iter().rev().copied().collect() } else { l.clone() }
        };
        let rings: Vec<Ring> = loops.iter().map(wound).filter_map(|l| Ring::new(l, &Limits::default()).ok()).collect();
        MultiPolygon::from_loops(&rings, &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    let footprint: Vec<GridPoint> = symbol.footprint().rings().flat_map(|r| r.points()).map(|q| on_map(q.x as f64, q.y as f64)).collect();
    (region(&loops), region(&[footprint]))
}

/// How much `a` and `b` overlap, in square map units: zero where they only touch.
fn overlap(a: &fantasymapcraft_geom::MultiPolygon, b: &fantasymapcraft_geom::MultiPolygon) -> f64 {
    use fantasymapcraft_geom::{BoolOp, BooleanBudget, boolean};
    let both = boolean(a, b, BoolOp::Intersection, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap();
    both.twice_area() as f64 / 2.0 / (1024.0 * 1024.0)
}

/// Every house of a row or quarter against every tower and gate of `wall`: none overlaps what stands of one (its
/// outline, not only its points: a narrow arm crossing a house is seen); for each, by its key, how many houses overlap
/// its footprint's box.
fn houses_against(t: &T, wall: u64) -> BTreeMap<PartKey, usize> {
    let map = t.s.map().unwrap();
    let parts: Vec<_> = t.parts(wall).iter().map(|(&id, p)| (id, p.key, standing(t, ObjectId::from_raw(id).unwrap(), CoreKind::CityWalls))).collect();
    assert!(!parts.is_empty(), "the wall has towers or gates");
    let buildings = map.layer(CoreKind::CityBuildings).unwrap();
    let ids: Vec<ObjectId> = buildings.nodes.iter().flat_map(|n| n.objects().iter().copied()).collect();
    let mut in_box: BTreeMap<PartKey, usize> = parts.iter().map(|(_, key, _)| (*key, 0)).collect();
    for id in ids.into_iter().filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Instance { area: Some(_), .. }))) {
        let (house, _) = standing(t, id, CoreKind::CityBuildings);
        for (part, key, (stands, footprint)) in &parts {
            let on = overlap(&house, stands);
            assert!(on == 0.0, "house {id:?} stands {on} square map units on {key:?} ({part})");
            *in_box.entry(*key).or_default() += usize::from(overlap(&house, footprint) > 0.0);
        }
    }
    in_box
}

/// How many houses overlap the boxes of `wall`'s gates ([`houses_against`]).
fn by_gates(boxes: &BTreeMap<PartKey, usize>) -> usize {
    boxes.iter().filter(|(k, _)| matches!(k, PartKey::Gate { .. })).map(|(_, n)| n).sum()
}

/// A main street through the town, lined with a row of houses on both sides.
fn row(t: &mut T) {
    let high = t.street(json!([[-600, 0], [0, 0], [600, 0]]));
    t.run("houses.row", json!({"street":high,"seed":3,"density":1.0}));
}

/// Houses keep off a gate's or tower's masonry and its way through, not off the box its drawing spans with its shadow
/// (#876): along a street through a gate, some house stands inside that box, beside the way through, and none on what
/// stands of a gate or tower, outline against outline (#880 review): through a gate across the street, an oblique one,
/// a corner tower, at a larger symbol scale, and with masonry drawn as shaded sides, a thin arm of it among the houses.
#[test]
fn houses_stand_by_a_gate_but_off_its_masonry() {
    let mut t = T::new();
    row(&mut t);
    let wall = t.run("walls.draw", json!({"steps":[[300, -300], [300, 300]]})).value["wall"].as_u64().unwrap();
    assert!(by_gates(&houses_against(&t, wall)) > 0, "a house stands inside the box a gate's drawing spans");

    // An oblique wall, its gate turned across the street.
    let mut t = T::new();
    row(&mut t);
    let wall = t.run("walls.draw", json!({"steps":[[150, -300], [350, 120], [-350, 160]]})).value["wall"].as_u64().unwrap();
    assert!(
        t.parts(wall)
            .values()
            .any(|p| matches!(p.key, PartKey::Gate { .. }) && u32::from(p.xform.rotation) % (fantasymapcraft_doc::object::ROTATION_STEPS / 4) != 0),
        "an oblique gate"
    );
    assert!(by_gates(&houses_against(&t, wall)) > 0, "a house stands inside the box the oblique gate's drawing spans");
    // Larger: every drawing at half as large again.
    let was = t.run("map.describe", json!({})).value["symbol_scale"].as_f64().unwrap();
    t.run("map.set_scale", json!({"symbol_scale":was * 1.5}));
    assert!(by_gates(&houses_against(&t, wall)) > 0, "and at a larger scale");

    // A tower where the wall turns a corner by the row.
    let mut t = T::new();
    row(&mut t);
    let wall = t.run("walls.draw", json!({"steps":[[-300, 300], [-300, 40], [250, 40]]})).value["wall"].as_u64().unwrap();
    let corner = PartKey::Corner(fantasymapcraft_city::StepKey(t.wall(wall).keys[1]));
    assert!(houses_against(&t, wall).get(&corner).is_some_and(|&n| n > 0), "a house stands inside the box the corner tower's drawing spans");

    // Masonry drawn as shaded sides stands as masonry.
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().chain([std::sync::Arc::new(shaded_masonry())]);
    let s = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::City).unwrap()).with_packs(packs);
    let mut t = T { r: fantasymapcraft_tools::registry().unwrap(), s };
    t.run("map.new", json!({"kind":"city","seed":4}));
    t.run("look.apply", json!({"pack":"shaded-masonry","look":"shaded"}));
    row(&mut t);
    let wall = t.run("walls.draw", json!({"steps":[[300, -300], [300, 300]]})).value["wall"].as_u64().unwrap();
    houses_against(&t, wall);
}

#[test]
fn walls_are_refused_by_name_and_a_locked_one_says_why_it_stays() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [600, 0]]));
    assert!(t.refused("walls.draw", json!({"steps":[[0, 0], [10, 0]],"closed":true})).contains("3 points"));
    assert!(t.refused("walls.draw", json!({"steps":[[0, 0], [10, 0]],"width":0})).contains("width"));
    assert!(t.refused("walls.draw", json!({"steps":[[0, 0], [10, 0]],"tower":{"slot":"town.nothing"}})).contains("town.nothing"));
    assert!(t.refused("walls.edit", json!({"wall":high})).contains("not a town wall"));
    let shut: Vec<_> = RING.iter().chain(RING.first()).collect();
    assert!(t.refused("walls.draw", json!({"steps":shut,"closed":true})).contains("closes itself"), "a last step on the first is refused");
    // An open wall closed the other way round is turned so its towers face out, and that is said.
    let turned: Vec<bool> = [RING.to_vec(), RING.iter().rev().copied().collect()]
        .into_iter()
        .map(|steps| {
            let open = t.run("walls.draw", json!({"steps":steps})).value["wall"].as_u64().unwrap();
            let out = t.run("walls.edit", json!({"wall":open,"closed":true}));
            let said = out.notices.iter().any(|n| n.english().contains("other way round"));
            t.run("object.delete", json!({"ids":[open]}));
            assert_eq!(said, out.value["turned"] == json!(true), "{:?}", out.value);
            said
        })
        .collect();
    assert_eq!(turned.iter().filter(|&&b| b).count(), 1, "one of the two windings is turned: {turned:?}");
    let wall = t.run("walls.draw", json!({"steps":RING,"closed":true})).value["wall"].as_u64().unwrap();
    assert!(t.refused("walls.edit", json!({"wall":wall,"steps":[{"delete":{"index":9}}]})).contains("step 9"));
    assert!(t.refused("walls.edit", json!({"wall":wall,"steps":[{"delete":{"index":0}},{"delete":{"index":0}}]})).contains("3 steps"));

    let was = t.parts(wall);
    let layer = t.s.map().unwrap().layer(CoreKind::CityWalls).unwrap().insert_into.0.raw();
    t.run("layer.set_locked", json!({"layer":layer,"on":true}));
    assert!(t.refused("walls.edit", json!({"wall":wall,"width":9})).contains("locked"));
    let out = t.run("route.edit", json!({"id":high,"steps":[{"move":{"index":0,"x":-600,"y":100}}]}));
    assert!(out.notices.iter().any(|n| n.english().contains("towers and gates stayed")), "{:?}", out.value);
    assert_eq!(t.parts(wall), was);
    t.run("layer.set_locked", json!({"layer":layer,"on":false}));
    t.run("route.edit", json!({"id":high,"steps":[{"move":{"index":0,"x":-600,"y":110}}]}));
    assert_ne!(t.parts(wall), was, "the next edit brings them up to date");
}

/// In a town whose houses stand only in quarters, a wall is planned once in its step, and says what it could not do
/// once: the houses' own step never takes the wall for theirs.
#[test]
fn a_wall_is_planned_once_beside_a_quarter() {
    let mut t = T::new();
    t.street(json!([[-600, 0], [600, 0]]));
    t.street(json!([[-600, 60], [600, 60]]));
    t.run("houses.quarter", json!({"outline":[[-300, -200], [300, -200], [300, 200], [-300, 200]],"seed":2}));
    let out = t.run("walls.draw", json!({"steps":RING,"closed":true}));
    let walls = out.value["adapted"].as_array().unwrap().iter().filter(|a| a.get("wall").is_some()).count();
    assert_eq!(walls, 1, "{}", out.value);
    let said: Vec<_> = out.notices.iter().map(|n| n.english().to_owned()).collect();
    let mut once = said.clone();
    once.dedup();
    assert_eq!(said, once, "nothing said twice");
    assert!(out.value["adapted"].as_array().unwrap().iter().any(|a| a.get("houses").is_some()), "the quarter made way: {}", out.value);
}

/// A wall's problems are said by the edits it reads, not by a row of houses along a street, which it does not
/// read (#872): the row leaves the wall alone, and the next edit of the street says them again.
#[test]
fn a_row_of_houses_leaves_the_wall_alone_and_does_not_say_its_problems_again() {
    let mut t = T::new();
    let high = t.street(json!([[-600, 0], [600, 0]]));
    // A lane that ends at the wall: the wall stands in it.
    t.street(json!([[-600, 100], [-400, 100]]));
    let shut = |o: &Outcome| o.notices.iter().filter(|n| n.english().contains("stands in")).count();
    let drawn = t.run("walls.draw", json!({"steps":RING,"closed":true}));
    assert!(shut(&drawn) > 0, "{:?}", drawn.value);
    let wall = |o: &Outcome| o.value["adapted"].as_array().is_some_and(|a| a.iter().any(|a| a.get("wall").is_some()));
    let row = t.run("houses.row", json!({"street":high,"seed":3}));
    assert!(!wall(&row) && shut(&row) == 0, "{:?}", row.value);
    let edit = t.run("route.edit", json!({"id":high,"steps":[{"move":{"index":0,"x":-600,"y":-4}}]}));
    assert!(shut(&edit) > 0, "still there, and said by an edit the wall reads: {:?}", edit.value);
}
