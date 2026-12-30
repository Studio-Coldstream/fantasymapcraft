//! `world.dress` (N-W-24; HP-08 requirement 8; R5.7): what it draws is ordinary, where it belongs,
//! one undo step, the same for the same seed, and replaced only when asked.
use std::collections::BTreeSet;

use super::*;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{CoreKind, LineEnd, LineShape, Map, Payload, RouteClass};
use fantasymapcraft_geom::GridPoint;

/// A world with generated land and the packs the app and the CLI load.
fn world() -> Session {
    use fantasymapcraft_tools::packs::{host_look, host_packs};
    let mut s = Session::new()
        .with_look(host_look(fantasymapcraft_doc::MapKind::World).unwrap())
        .with_packs(host_packs().unwrap())
        .with_fonts(fantasymapcraft_tools::host_fonts());
    run(&mut s, "map.new", json!({"kind":"world"}));
    run(&mut s, "world.generate", json!({"landmasses":2,"detail":2,"seed":5}));
    s
}

fn run(s: &mut Session, name: &str, params: Value) -> Outcome {
    call(&fantasymapcraft_tools::registry().unwrap(), s, name, params).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn refused(s: &mut Session, params: Value, why: &str) {
    let before = hash(s);
    let refusal = call(&fantasymapcraft_tools::registry().unwrap(), s, "world.dress", params).unwrap_err();
    let said = format!("{refusal:?}");
    assert!(said.contains(why), "refused for another reason: {said}");
    assert_eq!(hash(s), before, "a refusal changes nothing");
}

fn ids(map: &Map) -> BTreeSet<ObjectId> {
    map.objects().iter().map(|o| o.id()).collect()
}

/// What the newest dressing recorded as its own.
fn recorded(map: &Map) -> BTreeSet<ObjectId> {
    let made: Vec<_> = map.records().iter().filter(|r| r.recipe.as_str() == "worldgen.dress").collect();
    assert_eq!(made.len(), 1, "one dressing is recorded");
    made[0].outputs.iter().copied().collect()
}

fn on_land(map: &Map, p: GridPoint) -> bool {
    let mut winding = 0;
    for &id in map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects()) {
        let Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { continue };
        for (a, b) in painted.outline.rings().flat_map(|r| r.edges()) {
            let side = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(p.x - a.x) * i128::from(b.y - a.y);
            winding += i32::from(a.y <= p.y && b.y > p.y && side > 0) - i32::from(a.y > p.y && b.y <= p.y && side < 0);
        }
    }
    winding != 0
}

/// #890's review: whether `line`'s centreline as drawn (its curve flattened as `derive` draws it)
/// lies on the land, exactly: its first point on it, and no piece meeting a coast of the land or
/// of water painted on it, touching included.
fn drawn_on_land(map: &Map, line: &fantasymapcraft_doc::Line) -> bool {
    let LineShape::Route { curve, .. } = &line.shape else { return false };
    let smooth = matches!(curve, Some(fantasymapcraft_doc::RouteCurve::Smooth));
    let budget = fantasymapcraft_derive::build::lines_budget();
    let centre: Vec<GridPoint> = fantasymapcraft_lines::route_spans(&line.steps, smooth, &map.meta().limits, &budget).unwrap().concat();
    let cross = |o: GridPoint, p: GridPoint, q: GridPoint| {
        (i128::from(p.x) - i128::from(o.x)) * (i128::from(q.y) - i128::from(o.y)) - (i128::from(p.y) - i128::from(o.y)) * (i128::from(q.x) - i128::from(o.x))
    };
    let between = |o: GridPoint, p: GridPoint, q: GridPoint| q.x >= o.x.min(p.x) && q.x <= o.x.max(p.x) && q.y >= o.y.min(p.y) && q.y <= o.y.max(p.y);
    let meet = |a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint| {
        let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
        (d1.signum() * d2.signum() < 0 && d3.signum() * d4.signum() < 0)
            || (d1 == 0 && between(c, d, a))
            || (d2 == 0 && between(c, d, b))
            || (d3 == 0 && between(a, b, c))
            || (d4 == 0 && between(a, b, d))
    };
    let coasts: Vec<(GridPoint, GridPoint)> = [CoreKind::WorldLand, CoreKind::WorldWater]
        .into_iter()
        .flat_map(|core| map.layer(core).unwrap().nodes.iter().flat_map(|n| n.objects()))
        .filter_map(|&id| match map.object(id).unwrap().payload() {
            Payload::Painted { painted, .. } => Some(painted.outline.rings().flat_map(|r| r.edges()).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    on_land(map, centre[0]) && centre.windows(2).all(|w| coasts.iter().all(|&(c, d)| !meet(w[0], w[1], c, d)))
}

#[test]
fn a_dressing_is_ordinary_rivers_and_fills_on_the_land_in_one_step() {
    let mut s = world();
    let bare = s.map().unwrap().clone();
    let made = run(&mut s, "world.dress", json!({"seed":3,"rivers":8})).value;
    let map = s.map().unwrap().clone();
    let outputs = recorded(&map);

    let (mut to_sea, mut tributaries, mut fills, mut symbols, mut towns, mut names, mut roads, mut junctions) = (0, 0, 0, 0, 0, 0, 0, 0);
    for o in map.objects().iter().filter(|o| bare.object(o.id()).is_none()) {
        match o.payload() {
            Payload::Line(line) if matches!(line.shape, LineShape::Route { .. }) => {
                assert!(outputs.contains(&o.id()) && drawn_on_land(&map, line), "a road, on land: its whole centreline as drawn");
                roads += 1;
            }
            Payload::Junction(_) => {
                assert!(outputs.contains(&o.id()), "a junction of the roads");
                junctions += 1;
            }
            Payload::Line(line) => {
                assert!(outputs.contains(&o.id()));
                match line.ends[0] {
                    LineEnd::Joins(stem) => {
                        assert!(outputs.contains(&stem) && matches!(map.object(stem).unwrap().payload(), Payload::Line(_)), "a tributary joins a river");
                        tributaries += 1;
                    }
                    _ => to_sea += 1,
                }
            }
            Payload::FillArea(f) => {
                assert!(outputs.contains(&o.id()) && f.adapts && f.keep_on_land, "a fill like any other");
                fills += 1;
            }
            Payload::Instance { xform, area: Some((fill, _)), .. } => {
                assert!(outputs.contains(fill) && on_land(&map, xform.point()), "a symbol of its fill, on land");
                symbols += 1;
            }
            Payload::Instance { xform, area: None, .. } => {
                assert!(outputs.contains(&o.id()) && on_land(&map, xform.point()), "a settlement, on land");
                towns += 1;
            }
            Payload::Label(_) => {
                assert!(outputs.contains(&o.id()), "a name");
                names += 1;
            }
            other => panic!("not asked for: {other:?}"),
        }
    }
    assert!(to_sea >= 2 && tributaries >= 1 && fills >= 3 && symbols > 50, "{to_sea} {tributaries} {fills} {symbols}");
    assert_eq!(made["placed"], json!(symbols));
    assert!(towns > 0 && names > towns, "settlements, and names for them and more: {towns} {names}");
    assert_eq!((made["towns"].as_array().unwrap().len(), made["names"].as_array().unwrap().len()), (towns, names));
    assert_eq!(made["rivers"].as_array().unwrap().len(), to_sea + tributaries);
    assert!(roads > 0 && junctions > 0, "roads, joined: {roads} {junctions}");
    assert_eq!((made["roads"].as_array().unwrap().len(), made["junctions"].as_array().unwrap().len()), (roads, junctions));

    let dressed = hash(&s);
    run(&mut s, "history.undo", json!({}));
    assert_eq!(hash(&s), bare.semantic_hash(), "one undo step, record included");
    run(&mut s, "history.redo", json!({}));
    assert_eq!(hash(&s), dressed);
    let mut again = world();
    run(&mut again, "world.dress", json!({"seed":3,"rivers":8}));
    assert_eq!(hash(&again), dressed, "the same seed draws the same");
}

#[test]
fn dressing_again_replaces_only_the_last_dressing() {
    let mut s = world();
    refused(&mut s, json!({"seed":3,"replace":true}), "no decoration to replace");
    run(&mut s, "world.dress", json!({"seed":3}));
    let first = recorded(s.map().unwrap());
    let before = ids(s.map().unwrap());
    run(&mut s, "river.draw", json!({"steps":[[0,0],[60,20],[120,0]],"seed":1}));
    let by_hand: Vec<ObjectId> = ids(s.map().unwrap()).difference(&before).copied().collect();
    let hand = s.map().unwrap().object(by_hand[0]).unwrap().clone();
    // One of its rivers is already gone: that does not stop it.
    let river = first
        .iter()
        .find(|&&o| matches!(s.map().unwrap().object(o).unwrap().payload(), Payload::Line(l) if matches!(l.shape, LineShape::River { .. })))
        .unwrap()
        .raw();
    run(&mut s, "object.delete", json!({"ids":[river]}));

    run(&mut s, "world.dress", json!({"seed":4,"replace":true}));
    let map = s.map().unwrap();
    let second = recorded(map);
    assert!(!second.is_empty() && second.is_disjoint(&first) && first.iter().all(|&o| map.object(o).is_none()), "the old dressing is gone");
    assert!(map.objects().iter().all(|o| !matches!(o.payload(), Payload::Instance { area: Some((fill, _)), .. } if first.contains(fill))), "with its symbols");
    assert_eq!(map.object(hand.id()).unwrap(), &hand, "a river drawn by hand stays");

    // A locked part of it refuses the whole, and nothing is lost.
    let kept = second.iter().next().unwrap().raw();
    run(&mut s, "object.set_locked", json!({"ids":[kept],"locked":true}));
    refused(&mut s, json!({"seed":5,"replace":true}), "locked");
}

/// What the editor shows on a copy of the map is what its Keep commits, or nothing.
#[test]
fn a_dressing_shown_on_a_copy_is_kept_as_shown_or_refused() {
    let mut s = world();
    let params = json!({"seed":3,"rivers":5});
    let stamp = |s: &Session| serde_json::to_value(fantasymapcraft_tools::dress::stamp_for(s.map().unwrap(), s.packs(), s.look(), &params).unwrap()).unwrap();
    let keep = |stamp: &Value| {
        let mut p = params.clone();
        p["stamp"] = stamp.clone();
        p
    };
    let held = stamp(&s);
    let other = run(&mut s, "river.draw", json!({"steps":[[0,0],[60,20],[120,0]],"seed":1}));
    assert!(other.value["ids"]["object"].is_u64());
    refused(&mut s, keep(&held), "BaseChanged");
    // Where it would go is part of what was shown.
    let held = stamp(&s);
    run(&mut s, "layer.add", json!({"core":"world.terrain","name":"Above"}));
    refused(&mut s, keep(&held), "BaseChanged");
    let mut other_params = keep(&stamp(&s));
    other_params["rivers"] = json!(6);
    refused(&mut s, other_params, "other parameters");

    let mut copy = Session::with_map(s.map().unwrap().clone(), s.look().cloned()).unwrap().with_packs(s.packs().iter().map(|p| p.as_ref().clone()));
    run(&mut copy, "world.dress", params.clone());
    let held = stamp(&s);
    run(&mut s, "world.dress", keep(&held));
    // In drawing order, all but the ids, which each session gives out on its own.
    let drawn = |s: &Session| -> Vec<String> {
        let map = s.map().unwrap();
        let ids = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
        ids.map(|&id| match map.object(id).unwrap().payload() {
            Payload::Line(l) => format!("{:?} {:?} {:?}", l.shape, l.steps, l.seed),
            Payload::FillArea(f) => format!("{:?} {:?} {:?}", f.shape, f.mix, f.seed),
            Payload::Instance { choice, xform, .. } => format!("{choice:?} {xform:?}"),
            _ => String::new(),
        })
        .collect()
    };
    assert_eq!(drawn(&s), drawn(&copy), "what was shown is what is kept");
}

/// Past what one deletion removes a dressing could never be replaced: its symbols are drawn larger
/// and farther apart until it fits, which it says, and it can be replaced.
#[test]
fn a_dressing_too_large_to_replace_is_drawn_larger_and_can_be_replaced() {
    use fantasymapcraft_tools::object::MAX_CLEARED;
    let mut s = world();
    let usual = run(&mut s, "world.dress", json!({"seed":3}));
    assert_eq!((&usual.value["enlarged"], &usual.value["spread"]), (&json!(1.0), &json!(1.0)), "a map whose symbols fit is dressed at their own size");
    run(&mut s, "history.undo", json!({}));
    run(&mut s, "map.set_content_scale", json!({"scale":10}));
    let asked = json!({"seed":3,"mountains":0.15,"hills":0.15,"forests":0.5});
    let made = run(&mut s, "world.dress", asked.clone());
    assert!(made.value["enlarged"].as_f64().unwrap() > 1.0, "{:?}", made.value);
    assert!(made.value["placed"].as_u64().unwrap() <= MAX_CLEARED as u64, "within what one deletion removes");
    assert!(made.notices.iter().any(|n| n.english().contains("times as large")), "and says so");
    let mut again = asked;
    again["replace"] = json!(true);
    run(&mut s, "world.dress", again);
}

/// #817's review: a large map's symbols are small beside it, and dressing it is not refused.
#[test]
fn a_large_map_is_dressed_within_what_one_deletion_removes() {
    use fantasymapcraft_tools::object::MAX_CLEARED;
    use fantasymapcraft_tools::packs::{host_look, host_packs};
    let mut widest: f64 = 1.0;
    for half in [20_000, 500_000] {
        let mut s = Session::new()
            .with_look(host_look(fantasymapcraft_doc::MapKind::World).unwrap())
            .with_packs(host_packs().unwrap())
            .with_fonts(fantasymapcraft_tools::host_fonts());
        run(&mut s, "map.new", json!({"kind":"world","half_extent_mu":half}));
        run(&mut s, "world.generate", json!({"landmasses":2,"detail":2,"seed":5}));
        let made = run(&mut s, "world.dress", json!({"seed":3}));
        let placed = made.value["placed"].as_u64().unwrap();
        assert!(placed > 50 && placed <= MAX_CLEARED as u64, "half extent {half}: {placed} symbols");
        assert!(!made.value["rivers"].as_array().unwrap().is_empty() && made.value["fills"].as_object().unwrap().len() >= 3, "{half}: {:?}", made.value);
        let (size, spread) = (made.value["enlarged"].as_f64().unwrap(), made.value["spread"].as_f64().unwrap());
        assert!(1.0 < size && size <= spread, "{half}: drawn larger, and farther apart at least as much");
        assert!(made.notices.iter().any(|n| n.english().contains("times as large")), "{half}: said");
        run(&mut s, "world.dress", json!({"seed":4,"replace":true}));
        widest = widest.max(spread / size);
    }
    assert!(widest > 1.0, "the largest map's symbols stand farther apart than their size grew");
}

#[test]
fn a_map_without_land_is_refused_and_what_found_no_room_is_said() {
    refused(&mut session(), json!({}), "no land to decorate");
    let mut s = session();
    square(&mut s);
    let made = run(&mut s, "world.dress", json!({"seed":1}));
    assert_eq!(made.value["made"], json!(0), "a ten unit islet holds nothing");
    assert!(s.map().unwrap().records().is_empty(), "so nothing is recorded");
    let said: Vec<String> = made.notices.iter().map(|n| n.english()).collect();
    for what in ["rivers", "mountains", "hills", "forests"] {
        assert!(said.iter().any(|n| n.contains(what)), "{what} are said to be missing: {said:?}");
    }
    // Nothing asked for is said too, not passed over as a dressing made.
    let mut s = world();
    let none = run(&mut s, "world.dress", json!({"seed":1,"rivers":0,"mountains":0,"hills":0,"forests":0,"towns":0,"names":false}));
    assert_eq!(none.value["made"], json!(0));
    assert!(none.notices.iter().any(|n| n.english().contains("Nothing was asked for")), "{:?}", none.notices);
}

/// Settlements stand on the land, none over another, as symbols in the Places layer; names are labels in the
/// Names layer, no two alike and none over another, which can be edited like any other.
#[test]
fn settlements_stand_apart_on_the_land_and_their_names_cover_no_other() {
    use super::label_arrange::{apart, boxes};
    let mut s = world();
    let made = run(&mut s, "world.dress", json!({"seed":3})).value;
    let ids_of = |key: &str| made[key].as_array().unwrap().iter().map(|v| ObjectId::from_raw(v.as_u64().unwrap()).unwrap()).collect::<Vec<_>>();
    let (towns, names) = (ids_of("towns"), ids_of("names"));
    let map = s.map().unwrap();
    let in_layer = |core: CoreKind, id: ObjectId| map.layer(core).unwrap().nodes.iter().any(|n| n.objects().contains(&id));
    assert!(towns.len() >= 8, "most of those asked for: {}", towns.len());
    let drawn = boxes(&s);
    for (n, &town) in towns.iter().enumerate() {
        let Payload::Instance { xform, area: None, .. } = map.object(town).unwrap().payload() else { panic!("a settlement is a placed symbol") };
        assert!(on_land(map, xform.point()) && in_layer(CoreKind::WorldPlaces, town), "settlement {n} is on the land, among the places");
        for &other in &towns[n + 1..] {
            assert!(apart(&drawn[&town.raw()], &drawn[&other.raw()]) > 0.0, "settlements {town:?} and {other:?} stand apart");
        }
    }
    let texts: BTreeSet<String> = names
        .iter()
        .map(|&id| match map.object(id).unwrap().payload() {
            Payload::Label(label) => label.text.clone(),
            other => panic!("a name is a label, not {other:?}"),
        })
        .collect();
    assert_eq!(texts.len(), names.len(), "no two names alike: {texts:?}");
    assert!(towns.iter().all(|&t| texts.contains(map.object(t).unwrap().name())), "each settlement is named, and called by its name");
    // Letter by letter, so a name along a river's bend is not taken for the box round it.
    let letters = letters(&s);
    let covers = |a: ObjectId, b: ObjectId| letters[&a.raw()].iter().any(|x| letters[&b.raw()].iter().any(|y| apart(x, y) == 0.0));
    for (n, &name) in names.iter().enumerate() {
        assert!(in_layer(CoreKind::WorldNames, name), "name {n} is among the names");
        for &other in &names[n + 1..] {
            assert!(!covers(name, other), "{name:?} and {other:?} cover each other");
        }
    }
    run(&mut s, "label.edit", json!({"id": names[0].raw(), "text": "Home"}));
}

/// The box of each letter each name draws.
fn letters(s: &Session) -> std::collections::BTreeMap<u64, Vec<fantasymapcraft_geom::GridRect>> {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let work = &mut Work::new(Budget::default(), &cancel, &NoProgress);
    let list = build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), work).unwrap().list;
    fn walk(items: &[Item], of: Option<ObjectId>, out: &mut std::collections::BTreeMap<u64, Vec<fantasymapcraft_geom::GridRect>>) {
        for item in items {
            match item {
                Item::Group { object, items, .. } => walk(items, object.or(of), out),
                Item::Glyphs { run } => {
                    if let Some(id) = of {
                        out.entry(id.raw()).or_default().extend(run.ink().polygons().iter().map(|p| p.outer().bounds()));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(list.items(), None, &mut out);
    out
}

/// Roads join every settlement to the network, on the land, joined where they meet, clear of the
/// mountains' symbols, and no mountain, hill or tree is drawn over a road (a tree's crown rising
/// over the road from below it included); none are laid when none are asked for, and a stretch is
/// a trunk road or a lane.
#[test]
fn roads_join_the_settlements_on_the_land_clear_of_the_mountains() {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, SymbolDef, View, Work, build_display_list};
    let mut s = world();
    let made = run(&mut s, "world.dress", json!({"seed":3,"towns":20,"mountains":0.2,"roads":"many"})).value;
    let ids_of = |key: &str| made[key].as_array().unwrap().iter().map(|v| ObjectId::from_raw(v.as_u64().unwrap()).unwrap()).collect::<Vec<_>>();
    let (roads, towns) = (ids_of("roads"), ids_of("towns"));
    let map = s.map().unwrap();
    let line = |id: ObjectId| match map.object(id).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        other => panic!("a road is a line, not {other:?}"),
    };
    let mut classes = BTreeSet::new();
    for &road in &roads {
        let l = line(road);
        let LineShape::Route { class, .. } = l.shape else { panic!("a road is a route") };
        classes.insert(format!("{class:?}"));
        assert!(map.layer(CoreKind::WorldPlaces).unwrap().nodes.iter().any(|n| n.objects().contains(&road)), "among the places");
        // Its ends are joined wherever another road's end meets them.
        for (side, end) in [(0, l.steps[0]), (l.steps.len() - 1, *l.steps.last().unwrap())] {
            let others = roads.iter().filter(|&&r| r != road && [line(r).steps[0], *line(r).steps.last().unwrap()].contains(&end)).count();
            assert_eq!(l.junctions.iter().any(|j| j.step as usize == side), others > 0, "road {road:?} is joined where it meets another");
        }
    }
    assert_eq!(classes, [RouteClass::Road, RouteClass::Trail].map(|c| format!("{c:?}")).into_iter().collect(), "trunk roads and lanes");
    for &town in &towns {
        let Payload::Instance { xform, .. } = map.object(town).unwrap().payload() else { panic!() };
        let ends = roads.iter().flat_map(|&r| [line(r).steps[0], *line(r).steps.last().unwrap()]);
        assert!(ends.into_iter().any(|e| e == xform.point()), "settlement {town:?} is reached by a road");
    }

    // Each mountain's footprint, where it is drawn, has no corner on a road as it is drawn, and no
    // dressed symbol's drawing has a point on one.
    let mountains = ObjectId::from_raw(made["fills"]["mountains"]["fill"].as_u64().unwrap()).unwrap();
    let fills: Vec<ObjectId> = made["fills"].as_object().unwrap().values().map(|f| ObjectId::from_raw(f["fill"].as_u64().unwrap()).unwrap()).collect();
    let mut drawings = Vec::new();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let list =
        build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress))
            .unwrap()
            .list;
    let (mut bands, mut feet) = (Vec::new(), Vec::new());
    fn walk(items: &[Item], of: Option<ObjectId>, found: &mut dyn FnMut(&Item, Option<ObjectId>)) {
        for item in items {
            match item {
                Item::Group { object, items, .. } => walk(items, object.or(of), found),
                other => found(other, of),
            }
        }
    }
    walk(list.items(), None, &mut |item, of| match (item, of) {
        (Item::Path { geom, .. }, Some(id)) if roads.contains(&id) => bands.push(geom.clone()),
        (Item::Instance { symbol, xform, .. }, Some(id)) => {
            let Payload::Instance { area: Some((fill, _)), .. } = map.object(id).unwrap().payload() else { return };
            let Some(SymbolDef::Art(art)) = list.defs().symbol(*symbol) else { return };
            if *fill == mountains {
                feet.push(art.footprint().outer().points().iter().map(|p| xform.apply(p.x as f64, p.y as f64)).collect::<Vec<_>>());
            }
            if fills.contains(fill) {
                let points = art.parts().iter().flat_map(|part| match &part.geometry {
                    fantasymapcraft_pack::Geometry::Fill(r) => r.rings().flat_map(|g| g.points().to_vec()).collect::<Vec<_>>(),
                    fantasymapcraft_pack::Geometry::Line(l) => l.points().to_vec(),
                });
                drawings.push(points.map(|p| xform.apply(p.x as f64, p.y as f64)).collect::<Vec<_>>());
            }
        }
        _ => {}
    });
    let inside = |band: &fantasymapcraft_geom::MultiPolygon, [x, y]: [f64; 2]| {
        band.rings()
            .filter(|r| {
                r.edges()
                    .filter(|(a, b)| (a.y as f64 > y) != (b.y as f64 > y) && x < a.x as f64 + (y - a.y as f64) * (b.x - a.x) as f64 / (b.y - a.y) as f64)
                    .count()
                    % 2
                    == 1
            })
            .count()
            % 2
            == 1
    };
    assert!(!bands.is_empty() && feet.len() > 20, "roads and mountains are drawn: {} {}", bands.len(), feet.len());
    for foot in &feet {
        assert!(!foot.iter().any(|&p| bands.iter().any(|b| inside(b, p))), "a mountain stands on a road");
    }
    assert!(drawings.len() > feet.len(), "trees and hills are drawn too");
    let over = drawings.iter().filter(|d| d.iter().any(|&p| bands.iter().any(|b| inside(b, p)))).count();
    assert_eq!(over, 0, "{over} of {} symbols are drawn over a road", drawings.len());

    let mut none = world();
    let bare = run(&mut none, "world.dress", json!({"seed":3,"towns":20,"mountains":0.2,"roads":"none"})).value;
    assert!(bare["roads"].as_array().unwrap().is_empty() && bare["junctions"].as_array().unwrap().is_empty(), "none asked, none laid");
}

/// #888's review: a dressing that asks for no settlements and no names does not touch their layers,
/// which may be locked; one that does is refused there, by name.
#[test]
fn a_dressing_without_settlements_or_names_leaves_their_locked_layers_alone() {
    let mut s = world();
    for core in ["world.places", "world.names"] {
        run(&mut s, "layer.set_locked", json!({"core":core,"on":true}));
    }
    let made = run(&mut s, "world.dress", json!({"seed":3,"towns":0,"names":false})).value;
    assert!(!made["rivers"].as_array().unwrap().is_empty() && made["towns"].as_array().unwrap().is_empty(), "{made:?}");
    refused(&mut s, json!({"seed":3,"replace":true}), "locked");
}

/// #888's review: a river's name runs along its river to where it covers nothing placed; where it
/// cannot, that is said.
#[test]
fn a_river_name_moves_along_its_river_off_what_blocks_it_or_says_it_cannot() {
    // The names along rivers, but those said to cover something.
    let river_names = |s: &Session, made: &Value| {
        let crowded = made["arranged"]["crowded"].as_array().unwrap();
        let map = s.map().unwrap();
        map.objects()
            .iter()
            .filter_map(|o| match o.payload() {
                Payload::Label(l) if matches!(l.anchor, fantasymapcraft_doc::LabelAnchor::Curve(_)) => Some((o.id(), l.text.clone())),
                _ => None,
            })
            .map(|(id, text)| (id, text, crowded.contains(&json!(id.raw()))))
            .collect::<Vec<_>>()
    };
    let mut s = world();
    let made = run(&mut s, "world.dress", json!({"seed":3})).value;
    let (first, text, _) = river_names(&s, &made).into_iter().find(|(_, _, crowded)| !crowded).expect("a river's name is clear");
    let drawn = letters(&s);
    let ink = drawn[&first.raw()].iter().copied().reduce(|a, b| a.union(b)).unwrap();
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let middle = |r: fantasymapcraft_geom::GridRect| ((r.min().x + r.max().x) as f64 / 2.0 / q, (r.min().y + r.max().y) as f64 / 2.0 / q);
    let (x, y) = middle(ink);
    // How much of a box a name's letters cover.
    let over = |letters: &[fantasymapcraft_geom::GridRect], b: &fantasymapcraft_geom::GridRect| {
        letters
            .iter()
            .map(|l| ((l.max().x.min(b.max().x) - l.min().x.max(b.min().x)).max(0) * (l.max().y.min(b.max().y) - l.min().y.max(b.min().y)).max(0)) as f64)
            .sum::<f64>()
    };
    for scale in [1.0, 64.0] {
        // A town placed by hand where the name was, before the dressing.
        let mut blocked = world();
        let placed = run(&mut blocked, "symbol.place", json!({"slot":"settlement.town","x":x,"y":y,"scale":scale,"core":"world.places"}));
        let town = ObjectId::from_raw(placed.value["ids"]["object"].as_u64().unwrap()).unwrap();
        let made = run(&mut blocked, "world.dress", json!({"seed":3}));
        let (name, _, crowded) = river_names(&blocked, &made.value).into_iter().find(|(_, again, _)| *again == text).expect("the same river is named the same");
        let town_box = inked(&blocked, town);
        let (before, after) = (over(&drawn[&first.raw()], &town_box), over(&letters(&blocked)[&name.raw()], &town_box));
        assert!(before > 0.0, "scale {scale}: the town stands where the name was");
        if scale == 1.0 {
            assert!(after < before, "scale {scale}: the name moves along its river off the town: {after} of {before}");
        } else {
            assert!(after > 0.0, "scale {scale}: a town this large is in the way wherever the name goes");
        }
        let said = made.notices.iter().any(|n| n.english().contains("still cover"));
        assert!(after <= 0.0 || (crowded && said), "scale {scale}: a name that still covers the town is listed and said: {:?}", made.notices);
    }
}

/// The box of the parts symbol `id` draws, where it is drawn.
fn inked(s: &Session, id: ObjectId) -> fantasymapcraft_geom::GridRect {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, SymbolDef, View, Work, build_display_list};
    use fantasymapcraft_pack::symbol::Geometry;
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let list =
        build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress))
            .unwrap()
            .list;
    fn find(items: &[Item], of: Option<ObjectId>, id: ObjectId) -> Option<&Item> {
        items.iter().find_map(|item| match item {
            Item::Group { object, items, .. } => find(items, object.or(of), id),
            Item::Instance { .. } if of == Some(id) => Some(item),
            _ => None,
        })
    }
    let Some(Item::Instance { symbol, xform, .. }) = find(list.items(), None, id) else { panic!("{id:?} is drawn") };
    let Some(SymbolDef::Art(art)) = list.defs().symbol(*symbol) else { panic!("{id:?} is art") };
    let mut points = Vec::new();
    for part in art.parts() {
        match &part.geometry {
            Geometry::Fill(region) => points.extend(region.rings().flat_map(|r| r.points().to_vec())),
            Geometry::Line(line) => points.extend(line.points().iter().copied()),
        }
    }
    fantasymapcraft_geom::GridRect::bounding(points.into_iter().map(|p| {
        let [x, y] = xform.apply(p.x as f64, p.y as f64);
        GridPoint::new(x as i64, y as i64)
    }))
    .unwrap()
}

/// Each placed symbol `map` draws, in drawing order: its object, the box of its parts where drawn,
/// and its anchor (its foot).
fn symbols_drawn(s: &Session) -> Vec<(ObjectId, fantasymapcraft_geom::GridRect, GridPoint)> {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, SymbolDef, View, Work, build_display_list};
    use fantasymapcraft_pack::symbol::Geometry;
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    let work = &mut Work::new(Budget::default(), &cancel, &NoProgress);
    let list = build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), work).unwrap().list;
    fn walk<'a>(items: &'a [Item], of: Option<ObjectId>, out: &mut Vec<(ObjectId, &'a Item)>) {
        for item in items {
            match item {
                Item::Group { object, items, .. } => walk(items, object.or(of), out),
                Item::Instance { .. } => out.extend(of.map(|id| (id, item))),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(list.items(), None, &mut found);
    found
        .into_iter()
        .filter_map(|(id, item)| {
            let Item::Instance { symbol, xform, .. } = item else { return None };
            let Some(SymbolDef::Art(art)) = list.defs().symbol(*symbol) else { return None };
            let points = art.parts().iter().flat_map(|part| match &part.geometry {
                Geometry::Fill(region) => region.rings().flat_map(|r| r.points().to_vec()).collect::<Vec<_>>(),
                Geometry::Line(line) => line.points().to_vec(),
            });
            let drawn = fantasymapcraft_geom::GridRect::bounding(points.map(|p| {
                let [x, y] = xform.apply(p.x as f64, p.y as f64);
                GridPoint::new(x as i64, y as i64)
            }))?;
            let Payload::Instance { xform: at, .. } = map.object(id)?.payload() else { return None };
            Some((id, drawn, GridPoint::new(at.x, at.y)))
        })
        .collect()
}

/// The index of the core layer `id` is in.
fn core_of(s: &Session, id: ObjectId) -> usize {
    s.map().unwrap().layers().iter().position(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).unwrap()
}

/// The owner's look at the dressed worlds (hills drawn over hills): where two standing symbols
/// overlap, the one whose foot is lower on the map is drawn over the other, whichever fill placed
/// them or when, a symbol placed by hand after the dressing included. Symbols drawn from above (a
/// town plan's) keep the order they were placed in.
#[test]
fn a_symbol_lower_on_the_map_is_never_covered_by_one_higher_up() {
    let mut s = world();
    run(&mut s, "world.dress", json!({"seed":3}));
    // By hand, after the dressing: a mountain, then a hill just above it, over it in the layer.
    let (x, y) = (0.0, 0.0);
    let mountain = run(&mut s, "symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y})).value["ids"]["object"].as_u64().unwrap();
    let hill = run(&mut s, "symbol.place", json!({"slot":"terrain.hill","x":x + 1.0,"y":y - 2.0})).value["ids"]["object"].as_u64().unwrap();
    let drawn = symbols_drawn(&s);
    let at = |id: u64| drawn.iter().position(|d| d.0.raw() == id).unwrap();
    assert!(at(hill) < at(mountain), "the hill above the mountain is drawn first");
    // And picked as drawn: where both are, the mountain is the topmost.
    let hits = run(&mut s, "object.at", json!({"x":x + 1.0,"y":y - 2.3,"tolerance_mu":0.5})).value["objects"].as_array().unwrap().clone();
    let hit = |id: u64| hits.iter().position(|o| o["id"].as_u64() == Some(id));
    assert!(matches!((hit(mountain), hit(hill)), (Some(m), Some(h)) if m < h), "{hits:?}");
    let mut overlapping = 0;
    for (i, (a, a_box, a_foot)) in drawn.iter().enumerate() {
        for (b, b_box, b_foot) in &drawn[i + 1..] {
            if a_box.intersects(b_box) {
                let (a_core, b_core) = (core_of(&s, *a), core_of(&s, *b));
                assert!(a_core <= b_core, "core layers are drawn in their order");
                if a_core != b_core {
                    // A settlement over a mountain: the Places layer is over the Terrain layer.
                    continue;
                }
                overlapping += 1;
                assert!(b_foot.y >= a_foot.y, "{b:?} (foot at {b_foot:?}) is drawn over {a:?} (foot at {a_foot:?}), which is lower on the map");
            }
        }
    }
    assert!(overlapping > 100, "the dressing's symbols overlap: {overlapping} pairs");

    // A town plan's house, then a tree over it a little higher up: drawn from above, the tree
    // stays over the house.
    use fantasymapcraft_tools::packs::{host_look, host_packs};
    let mut town = Session::new()
        .with_look(host_look(fantasymapcraft_doc::MapKind::City).unwrap())
        .with_packs(host_packs().unwrap())
        .with_fonts(fantasymapcraft_tools::host_fonts());
    run(&mut town, "map.new", json!({"kind":"city"}));
    let house = run(&mut town, "symbol.place", json!({"slot":"town.house.small","x":5.0,"y":5.0})).value["ids"]["object"].as_u64().unwrap();
    let tree = run(&mut town, "symbol.place", json!({"slot":"town.tree","x":5.0,"y":4.5})).value["ids"]["object"].as_u64().unwrap();
    let drawn = symbols_drawn(&town);
    let at = |id: u64| drawn.iter().position(|d| d.0.raw() == id).unwrap();
    assert!(at(house) < at(tree), "the tree is drawn over the house");
}

/// The list `s` draws over `region`.
fn list_over(s: &Session, region: fantasymapcraft_geom::GridRect) -> fantasymapcraft_derive::DisplayList {
    use fantasymapcraft_derive::{Budget, InOrder, Lod, Partition, View, Work, build_display_list};
    let map = s.map().unwrap();
    let cancel = CancelToken::new();
    let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
    build_display_list(view, s.look().unwrap(), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap().list
}

/// Every group the list draws for `id`, with its clip, depth first.
fn groups(list: &fantasymapcraft_derive::DisplayList, id: ObjectId) -> Vec<(&fantasymapcraft_derive::Item, Option<fantasymapcraft_geom::MultiPolygon>)> {
    use fantasymapcraft_derive::Item;
    let mut out = Vec::new();
    let mut stack: Vec<&Item> = list.items().iter().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { object, clip, items, .. } = item {
            if *object == Some(id) {
                out.push((item, clip.and_then(|c| list.defs().clip(c)).map(|c| fantasymapcraft_geom::MultiPolygon::clone(c))));
            }
            stack.extend(items.iter());
        }
    }
    out
}

/// The paths of a group: geometry, whether a fill.
fn group_paths(group: &fantasymapcraft_derive::Item) -> Vec<(fantasymapcraft_geom::MultiPolygon, bool)> {
    use fantasymapcraft_derive::{Item, PathStyle};
    let Item::Group { items, .. } = group else { return Vec::new() };
    items
        .iter()
        .filter_map(|i| match i {
            Item::Path { geom, style, .. } => Some((fantasymapcraft_geom::MultiPolygon::clone(geom), *style == PathStyle::Fill)),
            _ => None,
        })
        .collect()
}

/// The texts of the names a dressing laid.
fn laid_names(s: &Session, made: &Value) -> Vec<String> {
    let map = s.map().unwrap();
    made["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| match map.object(ObjectId::from_raw(v.as_u64().unwrap()).unwrap()).unwrap().payload() {
            Payload::Label(l) => l.text.clone(),
            other => panic!("a name is a label, not {other:?}"),
        })
        .collect()
}

/// What the list draws for the crossings of road `id`, its centreline sampled as `samples`: the
/// groups beyond its own band, as the areas they cover: a bridge's deck (the fill before its
/// planks and parapets) and a ford's gap (the clip its river is drawn in). The band's groups (its casing alone,
/// its fill with any dashes) cover most of the centreline; a crossing covers a little of it. Stones
/// are left out: each ford has one group of them.
fn crossings_drawn(list: &fantasymapcraft_derive::DisplayList, id: ObjectId, samples: &[([f64; 2], bool)]) -> Vec<fantasymapcraft_geom::MultiPolygon> {
    let mut out = Vec::new();
    for (group, clip) in groups(list, id) {
        let paths = group_paths(group);
        if let Some(gap) = clip {
            out.push(gap);
        } else if paths.len() >= 3 && paths.iter().all(|(_, fill)| *fill) {
            let deck = &paths[paths.len() - 3].0;
            if samples.iter().filter(|&&(p, _)| inside_area(deck, p)).count() * 2 < samples.len() {
                out.push(deck.clone());
            }
        }
    }
    out.sort_by_key(|a| a.bounds().map(|b| (b.min().y, b.min().x)));
    out
}

fn inside_area(area: &fantasymapcraft_geom::MultiPolygon, [x, y]: [f64; 2]) -> bool {
    let mut winding = 0;
    for (a, b) in area.rings().flat_map(|r| r.edges()) {
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
        winding += i32::from(ay <= y && by > y && side > 0.0) - i32::from(ay > y && by <= y && side < 0.0);
    }
    winding != 0
}

/// The drawn bodies of the map's rivers, from the list.
fn river_bodies(map: &Map, list: &fantasymapcraft_derive::DisplayList) -> Vec<fantasymapcraft_geom::MultiPolygon> {
    let rivers = map.layer(CoreKind::WorldWater).unwrap().nodes.iter().flat_map(|n| n.objects().iter().copied());
    let rivers: Vec<ObjectId> =
        rivers.filter(|&id| matches!(map.object(id).unwrap().payload(), Payload::Line(l) if matches!(l.shape, LineShape::River { .. }))).collect();
    rivers
        .into_iter()
        .flat_map(|id| groups(list, id).into_iter().filter_map(|(g, _)| group_paths(g).into_iter().find(|(_, fill)| *fill).map(|(m, _)| m)))
        .collect()
}

/// How far apart `a` and `b` are.
fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt()
}

/// Road `line`'s centreline as drawn, sampled every eighth of a map unit, each sample with whether
/// it lies in a river; and the road's widest band, in quanta.
fn wet_samples(map: &Map, line: &fantasymapcraft_doc::Line, rivers: &[fantasymapcraft_geom::MultiPolygon]) -> (Vec<([f64; 2], bool)>, f64) {
    let LineShape::Route { curve, style, .. } = &line.shape else { panic!("a road is a route") };
    let smooth = !matches!(curve, Some(fantasymapcraft_doc::RouteCurve::Straight));
    let budget = fantasymapcraft_derive::build::lines_budget();
    let centre: Vec<GridPoint> = fantasymapcraft_lines::route_spans(&line.steps, smooth, &map.meta().limits, &budget).unwrap().concat();
    let boxes: Vec<_> = rivers.iter().map(|r| r.bounds().unwrap()).collect();
    let step = fantasymapcraft_base::QUANTA_PER_MU as f64 / 8.0;
    let mut out = Vec::new();
    for w in centre.windows(2) {
        let (a, b) = ([w[0].x as f64, w[0].y as f64], [w[1].x as f64, w[1].y as f64]);
        let n = (dist(a, b) / step).ceil().max(1.0) as usize;
        for i in 0..n {
            let t = i as f64 / n as f64;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let near = |k: &usize| {
                let r = boxes[*k];
                p[0] >= r.min().x as f64 && p[0] <= r.max().x as f64 && p[1] >= r.min().y as f64 && p[1] <= r.max().y as f64
            };
            out.push((p, (0..rivers.len()).filter(near).any(|k| inside_area(&rivers[k], p))));
        }
    }
    let width = style.casing_mu.max(style.fill_mu).max(style.dash.map_or(0.0, |d| d.width_mu)) * fantasymapcraft_base::QUANTA_PER_MU as f64;
    (out, width)
}

/// The road's wet runs that go in and come out of a river (not at either end of the road), each as
/// its middle sample and its length in quanta.
fn runs(samples: &[([f64; 2], bool)]) -> Vec<([f64; 2], f64)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < samples.len() {
        if !samples[i].1 {
            i += 1;
            continue;
        }
        let start = i;
        while i < samples.len() && samples[i].1 {
            i += 1;
        }
        if start > 0 && i < samples.len() {
            let length = (start..i - 1).map(|k| dist(samples[k].0, samples[k + 1].0)).sum();
            out.push((samples[(start + i - 1) / 2].0, length));
        }
    }
    out
}

/// Road `id` on `s`'s map: every run of it across a river a quarter of its band long or more (a
/// shorter one may only brush the bank) is under a
/// drawn crossing, and every crossing drawn lies over the river where the road is in it. Returns how
/// many crossings it draws.
fn crossings_hold(s: &Session, list: &fantasymapcraft_derive::DisplayList, id: ObjectId) -> usize {
    let map = s.map().unwrap();
    let Payload::Line(line) = map.object(id).unwrap().payload() else { panic!("a road is a line") };
    let rivers = river_bodies(map, list);
    let (samples, width) = wet_samples(map, line, &rivers);
    let drawn = crossings_drawn(list, id, &samples);
    for (mid, length) in runs(&samples) {
        if length >= width / 4.0 {
            assert!(drawn.iter().any(|c| inside_area(c, mid)), "road {id:?} crosses a river at {mid:?} ({length} long) with nothing drawn");
        }
    }
    for c in &drawn {
        assert!(samples.iter().any(|&(p, wet)| wet && inside_area(c, p)), "road {id:?} draws a crossing where it is not in a river: {:?}", c.bounds());
    }
    drawn.len()
}

/// Where the dressed roads cross rivers: every crossing a road makes is drawn, as a bridge or a
/// ford, and nothing is drawn where it makes none; each tile of the map draws the crossings the
/// whole map does; a road drawn by hand across a river has its crossing, and keeps one where it
/// crosses when it is moved.
#[test]
fn every_river_a_road_crosses_has_a_crossing_drawn_the_same_in_every_tile() {
    let mut s = world();
    let made = run(&mut s, "world.dress", json!({"seed":3,"roads":"many"})).value;
    let roads: Vec<ObjectId> = made["roads"].as_array().unwrap().iter().map(|v| ObjectId::from_raw(v.as_u64().unwrap()).unwrap()).collect();
    let extent = s.map().unwrap().meta().extent;
    let whole = list_over(&s, extent);
    let count: usize = roads.iter().map(|&r| crossings_hold(&s, &whole, r)).sum();
    assert!(count > 0, "the dressed roads cross no river: the test sees nothing");

    // Four tiles, split through the middle: each draws only what the whole map draws, and together
    // all of it.
    let (lo, hi) = (extent.min(), extent.max());
    let mid = GridPoint::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2);
    let tiles = [
        fantasymapcraft_geom::GridRect::new(lo, mid),
        fantasymapcraft_geom::GridRect::new(GridPoint::new(mid.x + 1, lo.y), GridPoint::new(hi.x, mid.y)),
        fantasymapcraft_geom::GridRect::new(GridPoint::new(lo.x, mid.y + 1), GridPoint::new(mid.x, hi.y)),
        fantasymapcraft_geom::GridRect::new(GridPoint::new(mid.x + 1, mid.y + 1), hi),
    ];
    let lists: Vec<_> = tiles.iter().map(|&t| list_over(&s, t)).collect();
    let rivers = river_bodies(s.map().unwrap(), &whole);
    for &road in &roads {
        let Payload::Line(line) = s.map().unwrap().object(road).unwrap().payload() else { panic!("a road is a line") };
        let samples = wet_samples(s.map().unwrap(), line, &rivers).0;
        let all = crossings_drawn(&whole, road, &samples);
        let mut seen = Vec::new();
        for list in &lists {
            for c in crossings_drawn(list, road, &samples) {
                assert!(all.contains(&c), "a tile draws road {road:?}'s crossing otherwise than the whole map");
                seen.push(c);
            }
        }
        assert!(all.iter().all(|c| seen.contains(c)), "road {road:?}: a crossing the whole map draws is in no tile");
    }

    // A road drawn by hand across a river, square to it, near the river's middle: its crossing is
    // drawn, and moved along the river it still crosses, and has it.
    let map = s.map().unwrap().clone();
    let rivers: Vec<_> = map.layer(CoreKind::WorldWater).unwrap().nodes.iter().flat_map(|n| n.objects().iter().copied()).collect();
    let mu = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let mut drawn_by_hand = None;
    'find: for id in rivers {
        let Payload::Line(river) = map.object(id).unwrap().payload() else { continue };
        if !matches!(river.shape, LineShape::River { .. }) || river.steps.len() < 4 {
            continue;
        }
        for k in [river.steps.len() / 2, river.steps.len() / 3] {
            let (a, b) = (river.steps[k], river.steps[k + 1]);
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let len = dist([0.0, 0.0], [dx, dy]);
            if len < mu {
                continue;
            }
            let (nx, ny) = (-dy / len, dx / len);
            let at = |t: f64| [(a.x as f64 + dx / 2.0 + nx * t) / mu, (a.y as f64 + dy / 2.0 + ny * t) / mu];
            let steps = [at(-14.0 * mu), at(14.0 * mu)];
            if !steps.iter().all(|p| on_land(&map, GridPoint::new((p[0] * mu) as i64, (p[1] * mu) as i64))) {
                continue;
            }
            let road = run(&mut s, "route.draw", json!({"class":"road","steps":steps,"curve":"straight"})).value["ids"]["object"].as_u64().unwrap();
            let road = ObjectId::from_raw(road).unwrap();
            let list = list_over(&s, extent);
            if crossings_hold(&s, &list, road) > 0 {
                drawn_by_hand = Some((road, [dx / len, dy / len], list));
                break 'find;
            }
            run(&mut s, "history.undo", json!({}));
        }
    }
    let (road, along, before) = drawn_by_hand.expect("a road drawn by hand across a river has its crossing drawn");
    let samples = |s: &Session, list| {
        let Payload::Line(line) = s.map().unwrap().object(road).unwrap().payload() else { panic!("a road is a line") };
        wet_samples(s.map().unwrap(), line, &river_bodies(s.map().unwrap(), list)).0
    };
    let was = crossings_drawn(&before, road, &samples(&s, &before));
    run(&mut s, "object.move", json!({"ids":[road.raw()],"offset":[along[0] * 3.0, along[1] * 3.0]}));
    let list = list_over(&s, extent);
    assert!(crossings_hold(&s, &list, road) > 0, "the moved road keeps a crossing");
    assert_ne!(crossings_drawn(&list, road, &samples(&s, &list)), was, "the crossing moved with the road");
}

/// D267: the names' language is the look's when none is asked for (old English in pencil, plain
/// in parchment) and another when asked; their length and forms are the user's; the record keeps
/// all three.
#[test]
fn names_are_made_in_the_looks_language_or_the_one_asked_for() {
    use fantasymapcraft_tools::packs::{GRAPHITE_LOOK, world_pencil_pack};
    let dressed = |s: &mut Session, params: Value| {
        let made = run(s, "world.dress", params).value;
        let record = s.map().unwrap().records().iter().find(|r| r.recipe.as_str() == "worldgen.dress").unwrap().clone();
        let param = |name: &str| record.params.iter().find(|p| p.name.as_str() == name).map(|p| p.value);
        (laid_names(s, &made), [param("names"), param("name_length"), param("name_forms")])
    };
    let mut parchment = world();
    let (plain, kept) = dressed(&mut parchment, json!({"seed":3}));
    assert_eq!(kept, [Some(1.0), Some(1.0), Some(1.0)], "plain, medium, some");

    let pencil = world_pencil_pack().unwrap();
    let mut drawn = super::naming_no_look(&world(), pencil.look(&fantasymapcraft_pack::ItemId::new(GRAPHITE_LOOK).unwrap()).unwrap().clone());
    let (old, kept) = dressed(&mut drawn, json!({"seed":3}));
    assert_eq!(kept[0], Some(5.0), "the pencil look names in old English");
    assert!(old.iter().all(|n| !plain.contains(n)), "other names: {old:?}");

    let mut asked = world();
    let (northern, kept) = dressed(&mut asked, json!({"seed":3,"language":"northern","name_length":"long","name_forms":"many"}));
    assert_eq!(kept, [Some(2.0), Some(2.0), Some(2.0)]);
    assert!(northern.iter().all(|n| !plain.contains(n) && !old.contains(n)), "other names again: {northern:?}");
}

/// Codex on #892: a dressing shown on a copy drawn in one look is not kept on a map drawn in
/// another when the language is left out, since the look chose it: the same map and packs, two
/// stamps.
#[test]
fn a_dressing_shown_in_one_looks_language_is_not_kept_in_anothers() {
    use fantasymapcraft_tools::packs::{GRAPHITE_LOOK, world_pencil_pack};
    let params = json!({"seed":3,"rivers":2});
    let parchment = super::naming_no_look(&world(), fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
    let pencil = world_pencil_pack().unwrap();
    let mut drawn = super::naming_no_look(&world(), pencil.look(&fantasymapcraft_pack::ItemId::new(GRAPHITE_LOOK).unwrap()).unwrap().clone());
    let stamp = |s: &Session, params: &Value| {
        serde_json::to_value(fantasymapcraft_tools::dress::stamp_for(s.map().unwrap(), s.packs(), s.look(), params).unwrap()).unwrap()
    };
    assert_eq!(hash(&parchment), hash(&drawn), "the same map");
    assert_ne!(stamp(&parchment, &params), stamp(&drawn, &params), "the language the look chose is bound");
    let mut keep = params.clone();
    keep["stamp"] = stamp(&parchment, &params);
    refused(&mut drawn, keep, "other parameters");
    // Asked for, the language is the same in both looks.
    let asked = json!({"seed":3,"rivers":2,"language":"plain"});
    assert_eq!(stamp(&parchment, &asked), stamp(&drawn, &asked), "asked for, the look has no say");
}

/// Decoration already used close-packed forests: D362 must thicken those too, not widen
/// them to a hand-filled wood's default. Reuse its resolved areas to compare the old recipe.
#[test]
fn new_decoration_forests_are_denser_than_the_previous_recipe() {
    let mut s = world();
    let dressed = run(&mut s, "world.dress", json!({"seed":7,"mountains":0,"hills":0,"rivers":0,"towns":0,"names":false}));
    let mut checked = 0;
    for key in ["pines", "broadleaves"] {
        let fill = dressed.value["fills"][key]["fill"].as_u64().unwrap();
        let id = ObjectId::from_raw(fill).unwrap();
        let Payload::FillArea(area) = s.map().unwrap().object(id).unwrap().payload() else { panic!("forest fill") };
        let current = super::scatter::instances(&s, fill).len();
        let scaled = dressed.value["spread"].as_f64().unwrap();
        assert!(area.spacing_mu < 0.36 * scaled, "the former decoration spacing must tighten");
        assert!(area.density >= 0.97, "no thinner by leaving places empty");
        run(&mut s, "scatter.update", json!({"fill":fill,"spacing":0.36*scaled,"density":0.97}));
        assert!(current > super::scatter::instances(&s, fill).len(), "more trees in the same forest area");
        checked += 1;
    }
    assert!(checked > 1, "both kinds of forest checked");
}

/// A name that follows its river has a letter or two just off its line nearly always: nothing a person sees, so nothing is said of it.
#[test]
fn nothing_is_said_of_bends_in_river_names_that_nobody_sees() {
    use fantasymapcraft_derive::{Budget, InOrder, Lod, Partition, View, Work, build_display_list};
    for seed in [3, 7, 11] {
        let mut s = world();
        run(&mut s, "world.dress", json!({"seed":seed}));
        let map = s.map().unwrap();
        let cancel = CancelToken::new();
        let view = View { id: s.drawn_view().1, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder };
        let built = build_display_list(
            view,
            s.look().unwrap(),
            Lod::FULL,
            map.meta().extent,
            &Partition::none(),
            &mut Work::new(Budget::default(), &cancel, &NoProgress),
        )
        .unwrap();
        let sharp = built.notices.iter().filter(|n| format!("{n:?}").contains("Sharp")).collect::<Vec<_>>();
        assert!(sharp.is_empty(), "seed {seed}: {sharp:?}");
    }
}
