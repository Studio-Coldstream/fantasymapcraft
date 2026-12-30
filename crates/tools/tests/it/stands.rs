//! Fills keep off the symbols placed alone (#840): a town in a wood, houses in a park, a bed among rubble. After every edit the
//! fill is what deriving it whole gives, and only the edits near it re-arrange it.
use super::*;
use fantasymapcraft_base::{Explain, ObjectId};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{CoreKind, MapKind, Payload};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::Mode;
use fantasymapcraft_tools::packs::{host_look, host_packs};

struct T {
    r: Registry,
    s: Session,
}

impl T {
    fn new(kind: MapKind) -> T {
        let mut t =
            T { r: fantasymapcraft_tools::registry().unwrap(), s: Session::new().with_look(host_look(kind).unwrap()).with_packs(host_packs().unwrap()) };
        t.run("map.new", json!({"kind":kind,"seed":4}));
        t
    }

    fn run(&mut self, tool: &str, p: Value) -> Value {
        call(&self.r, &mut self.s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english())).value
    }

    fn object(&mut self, tool: &str, p: Value) -> u64 {
        self.run(tool, p)["ids"]["object"].as_u64().unwrap()
    }

    fn fill(&mut self, p: Value) -> u64 {
        self.run("scatter.fill", p)["fill"].as_u64().unwrap()
    }

    /// The fill is what deriving it whole gives now.
    fn settled(&self, fill: u64, what: &str) {
        let out = call(&self.r, &mut self.s.clone(), "scatter.preview", json!({"rederive":{"fill":fill}})).unwrap().value;
        assert!(out["updated"] == json!(0) && out["created"] == json!(0) && out["removed"] == json!([]), "{what}: {out}");
    }

    /// Where the fill's symbols stand, in map units.
    fn points(&self, fill: u64) -> Vec<[f64; 2]> {
        let of = ObjectId::from_raw(fill).unwrap();
        let stands = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, area: Some((f, _)), .. } if *f == of => Some(mu(xform.point())),
            _ => None,
        };
        let mut out: Vec<_> = self.s.map().unwrap().objects().iter().filter_map(|o| stands(o)).collect();
        out.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
        out
    }

    /// The ground symbol `id` stands on as it is drawn, in map units: its footprint's outer ring.
    fn ground(&self, id: u64) -> Vec<[f64; 2]> {
        use fantasymapcraft_derive::{Budget, Work, build};
        let map = self.s.map().unwrap();
        let id = ObjectId::from_raw(id).unwrap();
        let Payload::Instance { choice, xform, .. } = map.object(id).unwrap().payload() else { panic!("a symbol") };
        let mut resolver = build::Resolver::of(Some(map), self.s.packs(), build::map_look(map, self.s.packs()));
        let mode = match map.kind() {
            MapKind::World => Mode::World,
            MapKind::City => Mode::City,
            MapKind::Battle => Mode::Battle,
        };
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let build::Resolved::Art { symbol, .. } = resolver.resolve(self.s.packs(), mode, choice, &mut work).unwrap() else { panic!("a drawing") };
        let layer = map.layers().iter().flat_map(|c| &c.nodes).find(|n| n.objects().contains(&id)).unwrap().id;
        let k = symbol.info().default_size as f64 / symbol.size().x as f64 * map.effective_scale(layer, false) * f64::from(xform.scale) / f64::from(SCALE_ONE);
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(xform.rotation) / f64::from(ROTATION_STEPS));
        let (at, anchor) = (mu(xform.point()), mu(symbol.anchor()));
        let place = |p: &GridPoint| {
            let p = mu(*p);
            let (x, y) = ((p[0] - anchor[0]) * if xform.flip { -k } else { k }, (p[1] - anchor[1]) * k);
            [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]
        };
        symbol.footprint().outer().points().iter().map(place).collect()
    }
}

fn mu(p: GridPoint) -> [f64; 2] {
    let (x, y) = p.to_mu();
    [x.0, y.0]
}

/// How many of `points` lie in the closed `ring`.
fn count(points: &[[f64; 2]], ring: &[[f64; 2]]) -> usize {
    let inside = |p: &&[f64; 2]| {
        let edges = ring.iter().zip(ring.iter().cycle().skip(1));
        edges.filter(|(a, b)| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])).count() % 2 == 1
    };
    points.iter().filter(inside).count()
}

fn square(l: f64, t: f64, r: f64, b: f64) -> Value {
    json!([[l, t], [r, t], [r, b], [l, b]])
}

/// How the last edit re-arranged the only fill: `local`, `whole`, or not at all.
fn arranged(out: &Value) -> Option<&str> {
    out["adapted"][0]["window"].as_str()
}

#[test]
fn a_wood_makes_way_for_the_town_in_it_and_follows_it() {
    let mut t = T::new(MapKind::World);
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -600.0, 900.0, 600.0)]}));
    let wood = t.fill(json!({"polygon":[square(-400.0, -300.0, 400.0, 300.0)],"mix":[{"slot":"tree.broadleaf"}],"spacing":0.3,"seed":3}));
    let open = t.points(wood);
    let town = t.object("symbol.place", json!({"slot":"settlement.town","core":"world.places","x":0,"y":0,"seed":1}));
    // Its ground is a strip along its foot. A tree that stands there, or just in front, where its crown reaches up into the
    // town, is in it; one behind is not.
    let within = |t: &T| -> usize {
        let (trees, ground) = (t.points(wood), t.ground(town));
        [0.0, 4.0, 8.0].iter().map(|d| count(&trees, &ground.iter().map(|p| [p[0], p[1] + d]).collect::<Vec<_>>())).sum()
    };
    assert!(count(&open, &t.ground(town)) > 0, "trees stood there");
    let clear = |t: &mut T, what: &str| {
        assert_eq!(within(t), 0, "{what}: no tree in the town");
        t.settled(wood, what);
    };
    clear(&mut t, "placed");
    for (what, tool, p) in [
        ("moved", "object.move", json!({"ids":[town],"offset":[90, 40]})),
        ("turned and larger", "object.transform", json!({"ids":[town],"rotate_by":30,"scale_by":1.5})),
    ] {
        let out = t.run(tool, p);
        assert_eq!(arranged(&out), Some("local"), "{what}: {out}");
        clear(&mut t, what);
    }
    // What changes no ground it keeps clear moves no tree.
    let stood = t.points(wood);
    let far = t.object("symbol.place", json!({"slot":"settlement.village","core":"world.places","x":800,"y":500,"seed":1}));
    for (tool, p) in [("object.move", json!({"ids":[far],"offset":[-20, 0]})), ("object.rename", json!({"id":town,"name":"Hollin"}))] {
        let out = t.run(tool, p);
        assert!(out["adapted"].is_null(), "{tool}: {out}");
    }
    assert_eq!(t.points(wood), stood);

    // Drawn larger with its whole layer, though no object changes.
    let layer = t.s.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().insert_into.0.raw();
    t.run("layer.set_size_multiplier", json!({"layer":layer,"multiplier":2.0}));
    clear(&mut t, "its layer larger");
    assert_ne!(t.points(wood), stood);
    t.run("object.delete", json!({"ids":[town]}));
    t.settled(wood, "deleted");
    assert_eq!(t.points(wood), open, "the wood closes over where it stood");
    t.run("history.undo", json!({}));
    clear(&mut t, "back again");
}

/// The box of all that is drawn of object `id`, in map units.
fn drawn(t: &mut T, id: u64) -> [f64; 4] {
    let b = t.run("object.describe", json!({"id":id}))["bounds"].clone();
    ["x0", "y0", "x1", "y1"].map(|of| b[of].as_f64().unwrap_or_else(|| panic!("{b}")))
}

/// How many of `ids` are drawn over the middle four fifths of the box `on`.
fn over(t: &mut T, ids: &[u64], on: [f64; 4]) -> usize {
    let (dx, dy) = ((on[2] - on[0]) / 10.0, (on[3] - on[1]) / 10.0);
    let on = [on[0] + dx, on[1] + dy, on[2] - dx, on[3] - dy];
    let boxes: Vec<[f64; 4]> = ids.iter().map(|&id| drawn(t, id)).collect();
    boxes.iter().filter(|b| b[0] < on[2] && b[2] > on[0] && b[1] < on[3] && b[3] > on[1]).count()
}

/// The symbols of the fill `fill`.
fn symbols_of(t: &T, fill: u64) -> Vec<u64> {
    let of = ObjectId::from_raw(fill).unwrap();
    let ours = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { area: Some((f, _)), .. } if *f == of);
    t.s.map().unwrap().objects().iter().filter(|o| ours(o)).map(|o| o.id().raw()).collect()
}

/// A stroke and a fill of trees or of mountains stand clear of a town, of a landmark put among the hills, and of names, straight and along a
/// curve: nothing of a symbol is drawn over one. What stood there stays exactly where it was. Told not to, they cover the names.
#[test]
fn trees_and_mountains_stand_clear_of_places_and_names() {
    let mut t = T::new(MapKind::World);
    t.s = t.s.with_fonts(super::label::test_fonts());
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -600.0, 900.0, 600.0)]}));
    let there = [
        t.object("symbol.place", json!({"slot":"settlement.town","core":"world.places","x":-250,"y":20,"seed":1})),
        t.object("symbol.place", json!({"slot":"landmark.windmill","x":-120,"y":10,"seed":2})),
        t.object("label.add", json!({"text":"Birdscove","anchor":{"point":[20, 0]}})),
        t.object("label.add", json!({"text":"The long low downs","anchor":{"curve":[[130, 30], [200, 0], [280, -5], [350, 25]]}})),
    ];
    let before = t.s.map().unwrap().clone();
    // The box round a name along a curve has room in its corners: small ones on its letters instead.
    let mut on: Vec<(usize, [f64; 4])> = (0..3).map(|i| (i, drawn(&mut t, there[i]))).collect();
    on.extend([[170.0, 13.0], [200.0, 0.0], [240.0, -2.5], [280.0, -5.0], [310.0, 8.0]].map(|[x, y]| (3, [x - 8.0, y - 8.0, x + 8.0, y + 8.0])));
    let covered = |t: &mut T, ids: &[u64]| {
        let mut n = [0; 4];
        on.iter().for_each(|&(i, on)| n[i] += over(t, ids, on));
        n
    };
    let samples: Vec<Value> = (0..=80).map(|i| json!({"x": -340.0 + 9.0 * f64::from(i), "y": 0})).collect();
    for slot in ["tree.broadleaf", "tree.conifer.slender", "terrain.mountain"] {
        for places in [true, false] {
            let stroke = json!({"device":"synthetic","samples":samples,"mix":[{"slot":slot}],"half_width":60,"keep_on_land":true,"places":places,"seed":7});
            let sprayed: Vec<u64> = t.run("scatter.spray", stroke)["instances"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect();
            let under = covered(&mut t, &sprayed);
            assert!(!sprayed.is_empty() && (if places { under == [0; 4] } else { under[2] > 0 && under[3] > 0 }), "a stroke of {slot}, {places}: {under:?}");
            t.run("history.undo", json!({}));
            let mut ask = json!({"polygon":[square(-340.0, -120.0, 380.0, 120.0)],"mix":[{"slot":slot}],"seed":7});
            if !places {
                ask["places"] = json!(false);
            }
            let wood = t.fill(ask);
            let trees = symbols_of(&t, wood);
            let under = covered(&mut t, &trees);
            assert!(!trees.is_empty() && (if places { under == [0; 4] } else { under[2] > 0 && under[3] > 0 }), "a fill of {slot}, {places}: {under:?}");
            for id in there {
                let id = ObjectId::from_raw(id).unwrap();
                assert_eq!(t.s.map().unwrap().object(id), before.object(id), "it stays as it was");
            }
            t.run("history.undo", json!({}));
        }
    }
}

/// The points of the letters of the name `id` as they are drawn, in map units.
fn letters(t: &T, id: u64) -> Vec<[f64; 2]> {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    let (map, cancel) = (t.s.map().unwrap(), CancelToken::new());
    let view = View { id: t.s.view().1, map, packs: t.s.packs(), fonts: t.s.fonts().unwrap(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(view, t.s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap();
    let id = ObjectId::from_raw(id);
    let mut open: Vec<(&Item, bool)> = built.list.items().iter().map(|i| (i, false)).collect();
    let mut out = Vec::new();
    while let Some((item, own)) = open.pop() {
        match item {
            Item::Group { items, object, .. } => open.extend(items.iter().map(|i| (i, own || *object == id))),
            Item::Glyphs { run } if own => out.extend(run.ink().rings().flat_map(|r| r.points()).map(|p| mu(*p))),
            _ => {}
        }
    }
    out
}

/// No tree is drawn over any of a name, however wide its letters are in the face of its look, or its marks high, and where it goes on past the
/// ends of a curve too short for it, set off that curve or not.
#[test]
fn a_wood_stands_clear_of_all_of_a_name_however_wide_it_is() {
    for look in [("world-parchment", "parchment"), ("world-marker", "black"), ("world-pencil", "graphite")] {
        let mut t = T::new(MapKind::World);
        t.s = t.s.with_fonts(fantasymapcraft_tools::host_fonts());
        t.run("look.apply", json!({"pack": look.0, "look": look.1}));
        t.run("land.fill_polygon", json!({"rings":[square(-900.0, -600.0, 900.0, 600.0)]}));
        let short = json!({"curve": [[-12, 0], [12, 0]]});
        for (text, anchor, more) in [
            ("WWWWWWWW", json!({"point": [0, 0]}), json!({})),
            ("mmMMwwQQ", json!({"point": [0, 0]}), json!({"halo": 0.3})),
            ("\u{152}\u{153}\u{c6}\u{e6}\u{c5}\u{da}q\u{df}", json!({"point": [0, 0]}), json!({})),
            ("Two lines\nof MAMMOTH", json!({"point": [0, 0]}), json!({})),
            ("The Long Way Down", short.clone(), json!({})),
            ("The Long Way Down", short.clone(), json!({"offset_mu": 14})),
            ("The Long Way Down", json!({"curve": [[-30, 6], [0, -6], [30, 6]]}), json!({"offset_mu": -9})),
        ] {
            let name = t.object("label.add", json!({"text": text, "anchor": anchor, "size": 18, "overrides": more}));
            let wood = t.fill(json!({"polygon":[square(-220.0, -90.0, 220.0, 90.0)],"mix":[{"slot":"tree.conifer.slender"}],"seed":3,"size":[0.65, 0.65]}));
            let (ink, trees) = (letters(&t, name), symbols_of(&t, wood));
            let boxes: Vec<[f64; 4]> = trees.iter().map(|&id| drawn(&mut t, id)).collect();
            let under = boxes.iter().filter(|b| ink.iter().any(|p| p[0] > b[0] && p[0] < b[2] && p[1] > b[1] && p[1] < b[3])).count();
            assert!(ink.len() > 50 && boxes.len() > 100 && under == 0, "{look:?} {text:?} {more}: {under} of {}", boxes.len());
            t.run("object.delete", json!({"ids":[wood, name]}));
        }
    }
}

/// A wood makes room for a name as it does for a town: written in it, moved, made larger and taken away, in one step each, the wood is
/// what deriving it whole gives. One that is not told to keep clear of them stays as it is.
#[test]
fn a_wood_makes_way_for_a_name_and_follows_it() {
    let mut t = T::new(MapKind::World);
    t.s = t.s.with_fonts(super::label::test_fonts());
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -600.0, 900.0, 600.0)]}));
    let mut ask = json!({"polygon":[square(-400.0, -300.0, -10.0, 300.0)],"mix":[{"slot":"tree.broadleaf"}],"seed":3});
    let wood = t.fill(ask.clone());
    ask["polygon"] = json!([square(10.0, -300.0, 400.0, 300.0)]);
    ask["places"] = json!(false);
    let other = t.fill(ask);
    let (open, still) = (t.points(wood), t.points(other));
    let name = t.object("label.add", json!({"text":"Lookridge","anchor":{"point":[0, 0]}}));
    for (what, tool, p) in [
        ("written", "object.rename", json!({"id":name,"name":"Ridge"})),
        ("moved", "object.move", json!({"ids":[name],"offset":[-60, 90]})),
        ("larger", "label.edit", json!({"id":name,"size":60})),
    ] {
        t.run(tool, p);
        let on = drawn(&mut t, name);
        let trees = symbols_of(&t, wood);
        assert_eq!(over(&mut t, &trees, on), 0, "{what}");
        assert!(t.points(wood) != open && t.points(other) == still, "{what}");
        t.settled(wood, what);
    }
    t.run("object.delete", json!({"ids":[name]}));
    assert_eq!(t.points(wood), open, "it closes over where the name was");
}

/// Houses come with their street or quarter in the step that draws it, and the trees of a park make way in the same step:
/// for houses the edit itself never names.
#[test]
fn a_park_makes_way_for_the_houses_that_come_in_the_same_step() {
    let owned = |t: &T, owner: u64| -> Vec<u64> {
        let of = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { area: Some((s, _)), .. } if s.raw() == owner);
        t.s.map().unwrap().objects().iter().filter(|o| of(o)).map(|o| o.id().raw()).collect()
    };
    let clear = |t: &T, park: u64, owner: u64, what: &str| {
        let (trees, houses) = (t.points(park), owned(t, owner));
        assert!(houses.len() > 10 && !trees.is_empty(), "{what}: {} houses, {} trees", houses.len(), trees.len());
        for id in houses {
            assert_eq!(count(&trees, &t.ground(id)), 0, "{what}: no tree in house {id}");
        }
        t.settled(park, what);
    };
    for core in ["city.ground", "city.buildings"] {
        let mut t = T::new(MapKind::City);
        let park = t.fill(json!({"polygon":[square(-200.0, 20.0, 200.0, 120.0)],"mix":[{"slot":"town.tree"}],"seed":3,"core":core}));
        let open = t.points(park);
        let street = t.object("route.draw", json!({"class":"street","curve":"straight","steps":[[-300, -60],[300, -60]]}));
        t.run("houses.row", json!({"street":street,"seed":5,"density":1}));
        assert_eq!(t.points(park), open, "they stand beside it");
        // The street itself stays clear of the park; its houses do not.
        t.run("route.edit", json!({"id":street,"steps":[{"move":{"index":0,"x":-300,"y":0}},{"move":{"index":1,"x":300,"y":0}}]}));
        assert!(t.points(park).len() < open.len(), "{core}: they came into it");
        clear(&t, park, street, core);
        t.run("history.undo", json!({}));
        assert_eq!(t.points(park), open, "{core}: one step, undone as one");
    }
    let mut t = T::new(MapKind::City);
    for at in [-200, 0] {
        for steps in [json!([[-200, at], [0, at]]), json!([[at, -200], [at, 0]])] {
            t.run("route.draw", json!({"class":"street","curve":"straight","steps":steps}));
        }
    }
    let park = t.fill(json!({"polygon":[square(-200.0, -200.0, 0.0, 0.0)],"mix":[{"slot":"town.tree"}],"seed":3,"core":"city.ground"}));
    let open = t.points(park);
    let quarter = t.run("houses.quarter", json!({"outline":square(-230.0, -230.0, 30.0, 30.0),"seed":3}))["quarter"].as_u64().unwrap();
    assert!(t.points(park).len() < open.len());
    clear(&t, park, quarter, "a quarter");
}

/// Rubble told nothing keeps off the furniture, and not off other rubble.
#[test]
fn rubble_keeps_off_furniture_and_not_off_other_rubble() {
    let mut t = T::new(MapKind::Battle);
    t.run("battle.room", json!({"corners":square(0.0, 0.0, 512.0, 512.0)}));
    let bed = t.object("symbol.place", json!({"slot":"prop.bed","x":256,"y":256}));
    let ask = json!({"polygon":[square(0.0, 0.0, 512.0, 512.0)],"mix":[{"slot":"prop.rubble"}],"seed":3});
    let first = t.fill(ask.clone());
    let at = t.ground(bed);
    assert!(!t.points(first).is_empty());
    assert_eq!(count(&t.points(first), &at), 0);
    let second = t.fill(ask);
    assert_eq!(t.points(second).len(), t.points(first).len(), "the second is strewn over the first");
    for fill in [first, second] {
        t.settled(fill, "strewn");
    }
    // Told to stay on what the same layer holds, a fill reads the others in it.
    let on = t.fill(json!({"polygon":[square(0.0, 0.0, 512.0, 512.0)],"mix":[{"slot":"prop.rubble"}],"seed":4,"avoid":[],"bound":[{"core":"battle.props"}]}));
    assert!(!t.points(on).is_empty(), "it stays on the rubble's ground");
    t.run("object.delete", json!({"ids":[bed]}));
    for fill in [first, second] {
        t.settled(fill, "the bed gone");
        assert!(count(&t.points(fill), &at) > 0);
    }
}

/// A storeroom is filled with what is loose (D315): as densely as asked, on none of the props placed by hand, one of the fill's own
/// kinds among them, and in no wall; a bed or a chest fills none.
#[test]
fn loose_props_fill_a_storeroom_beside_those_placed_by_hand() {
    let mut t = T::new(MapKind::Battle);
    t.run("battle.room", json!({"corners":square(0.0, 0.0, 512.0, 512.0)}));
    let by_hand: Vec<_> = [("prop.table", 256, 256), ("prop.crate", 96, 128), ("prop.rubble", 400, 96), ("prop.barrel", 128, 400)]
        .into_iter()
        .map(|(slot, x, y)| t.object("symbol.place", json!({"slot":slot,"x":x,"y":y})))
        .collect();
    let mix = ["prop.barrel", "prop.boulder", "prop.crate", "prop.sacks"].map(|slot| json!({ "slot": slot }));
    let ask = |density: f64, spacing: Value| json!({"polygon":[square(0.0, 0.0, 512.0, 512.0)],"mix":mix,"seed":3,"density":density,"spacing":spacing});
    let mut held = Vec::new();
    for (density, spacing) in [(0.3, Value::Null), (1.0, Value::Null), (1.0, json!(0.6))] {
        let fill = t.fill(ask(density, spacing));
        let of = ObjectId::from_raw(fill).unwrap();
        let filled = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { area: Some((f, _)), .. } if *f == of).then(|| o.id().raw());
        let ids: Vec<u64> = t.s.map().unwrap().objects().iter().filter_map(|o| filled(o)).collect();
        for &id in &ids {
            let ground = t.ground(id);
            // The room's walls run at 0 and 512, ten map units thick to each side.
            assert!(ground.iter().flatten().all(|v| (10.0..=502.0).contains(v)), "{density}: {id} is in a wall: {ground:?}");
            for &hand in &by_hand {
                let other = t.ground(hand);
                assert_eq!(count(&ground, &other) + count(&other, &ground), 0, "{density}: {id} on what was placed by hand");
            }
        }
        held.push(ids.len());
        t.run("object.delete", json!({ "ids": [fill] }));
    }
    assert!(held[0] > 0 && held[0] < held[1] && held[1] < held[2], "{held:?}");
    for slot in ["prop.bed", "prop.chest", "prop.table"] {
        let ask = json!({"polygon":[square(0.0, 0.0, 512.0, 512.0)],"mix":[{ "slot": slot }],"seed":3});
        assert!(call(&t.r, &mut t.s, "scatter.fill", ask).is_err(), "{slot} fills no area");
    }
}

/// With no spacing given, stored goods stand far closer than side by side, and a lower density thins them out from there; rubble
/// stands side by side as ever. A fill made with another spacing keeps it when it is edited and when it is arranged again.
#[test]
fn a_full_store_stands_close_and_a_stored_fill_stays_as_it_was() {
    let mut t = T::new(MapKind::Battle);
    t.run("battle.room", json!({"corners":square(0.0, 0.0, 768.0, 512.0)}));
    let ask = |slot: &str, more: Value| {
        let mut ask = json!({"polygon":[square(0.0, 0.0, 768.0, 512.0)],"mix":[{ "slot": slot }],"seed":7});
        ask.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ask
    };
    let spread = |t: &T, fill: u64, share: f64| {
        fantasymapcraft_tools::scatter::spread_of(t.s.map().unwrap(), t.s.packs(), ObjectId::from_raw(fill).unwrap(), share).unwrap()
    };
    for (slot, stored) in [("prop.barrel", true), ("prop.boulder", true), ("prop.crate", true), ("prop.sacks", true), ("prop.rubble", false)] {
        let mut held = Vec::new();
        let mut beside = 0.0;
        for density in [1.0, 0.5, 0.25] {
            let fill = t.fill(ask(slot, json!({ "density": density })));
            held.push(t.points(fill).len());
            // So thin a one stands side by side, with places left empty.
            beside = spread(&t, fill, 0.05).0;
            assert_eq!(spread(&t, fill, 1.0).0 < 0.6 * beside, stored, "{slot}");
            t.run("object.delete", json!({ "ids": [fill] }));
        }
        assert!(held[0] > held[1] && held[1] > held[2] && held[2] > 0, "{slot}: {held:?}");

        let old = t.fill(ask(slot, json!({ "spacing": beside })));
        let was = t.points(old).len();
        assert_eq!(held[0] > 2 * was, stored, "{slot}: {held:?} beside {was}");
        let spacing = |t: &T| match t.s.map().unwrap().object(ObjectId::from_raw(old).unwrap()).unwrap().payload() {
            Payload::FillArea(area) => area.spacing_mu,
            _ => panic!("no fill"),
        };
        let kept = spacing(&t);
        let table = t.object("symbol.place", json!({"slot":"prop.table","x":384,"y":256}));
        t.run("scatter.update", json!({"fill":old,"seed":11}));
        assert_eq!(spacing(&t), kept, "{slot}: its spacing is its own");
        assert!(t.points(old).len() < was + was / 2, "{slot}: no denser than it was: {} of {was}", t.points(old).len());
        t.run("object.delete", json!({ "ids": [old, table] }));
    }
}

/// A preview is bound to what stood there: a town placed since, or drawn larger by another look, makes its Keep a refusal.
#[test]
fn a_keep_after_what_is_kept_off_changed_is_refused() {
    let mut t = T::new(MapKind::World);
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -600.0, 900.0, 600.0)]}));
    // The trees are one drawing whatever the look.
    let ask = json!({"polygon":[square(-400.0, -300.0, 400.0, 300.0)],"mix":[{"pack":"world-parchment","item":"broadleaf.1"}],"seed":3});
    for (tool, change) in [
        ("symbol.place", json!({"slot":"settlement.town","core":"world.places","x":0,"y":0,"seed":1})),
        ("look.apply", json!({"pack":"world-pencil","look":"graphite"})),
    ] {
        let shown = t.run("scatter.preview", json!({ "fill": ask }));
        let mut keep = ask.clone();
        keep["stamp"] = shown["stamp"].clone();
        t.run(tool, change);
        let refused = call(&t.r, &mut t.s, "scatter.fill", keep).unwrap_err();
        assert!(matches!(refused.error, fantasymapcraft_engine::ToolError::BaseChanged), "{tool}: {:?}", refused.error);
    }
}

/// Mountains placed by hand in a mountain fill stand among its own: each takes the few that would stand on it, and all the
/// others stay where they are.
#[test]
fn symbols_placed_by_hand_in_a_fill_of_their_kind_take_only_those_they_stand_on() {
    let mut t = T::new(MapKind::World);
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -900.0, 900.0, 900.0)]}));
    let ask = json!({"polygon":[square(-700.0, -300.0, 700.0, 500.0)],"mix":[{"slot":"terrain.mountain"}],"size":[0.6, 0.75],"spacing":1.1,"seed":3,
        "keep_on_land":true,"avoid":[{"core":"world.places"},{"core":"world.water"},{"core":"world.terrain"}]});
    let range = t.fill(ask.clone());
    let open = t.points(range);
    let (mut placed, mut local) = (Vec::new(), false);
    for (i, [x, y]) in
        [[-520, -120], [-430, 60], [-300, 300], [-150, -100], [-20, 120], [90, 330], [200, -60], [310, 90], [430, 280], [560, -40]].into_iter().enumerate()
    {
        let (before, slot) = (t.points(range), if i % 3 == 2 { "terrain.hill" } else { "terrain.mountain" });
        let out = t.run("symbol.place", json!({"slot":slot,"x":x,"y":y,"scale":0.75,"seed":i}));
        local |= arranged(&out) == Some("local");
        placed.push(out["ids"]["object"].as_u64().unwrap());
        let after = t.points(range);
        assert!(after.iter().all(|p| before.contains(p)), "{slot} {i}: the others stay where they are, and none comes");
        assert_eq!(count(&after, &t.ground(placed[i])), 0, "{slot} {i}: none stands on it");
    }
    let (lost, hand) = (open.len() - t.points(range).len(), placed.len());
    assert!(lost > 0 && lost <= 2 * hand, "{lost} given up for {hand} of {}", open.len());
    assert!(local, "worked out near them");
    t.settled(range, "placed by hand");
    // The same fill made after them is the same, and it closes when they go.
    let stood = t.points(range);
    t.run("object.delete", json!({ "ids": [range] }));
    let range = t.fill(ask);
    assert_eq!(t.points(range), stood);
    t.run("object.delete", json!({ "ids": placed }));
    assert_eq!(t.points(range), open);

    // A mountain in a wood is none of its trees: they keep off its foot.
    let wood = t.fill(
        json!({"polygon":[square(-400.0, -880.0, 400.0, -400.0)],"mix":[{"slot":"tree.broadleaf"}],"spacing":0.3,"seed":3,"avoid":[{"core":"world.terrain"}]}),
    );
    let trees = t.points(wood);
    let peak = t.object("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":-600}));
    assert!(count(&trees, &t.ground(peak)) > 0 && count(&t.points(wood), &t.ground(peak)) == 0);
}

/// A fill kept off keeps its whole area clear, however thin: the answer says so, names it and says what to change.
#[test]
fn a_fill_mostly_in_a_fill_it_keeps_off_says_so() {
    let mut t = T::new(MapKind::World);
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -900.0, 900.0, 900.0)]}));
    let wood = t.fill(json!({"polygon":[square(-400.0, -300.0, 400.0, 200.0)],"mix":[{"slot":"tree.broadleaf"}],"spacing":3.0,"seed":3,"name":"Thin Wood"}));
    let ask = |avoid: Value| json!({"polygon":[square(-400.0, -300.0, 400.0, 300.0)],"mix":[{"slot":"terrain.mountain"}],"seed":3,"avoid":avoid});
    let said = |t: &mut T, tool: &str, p: Value| {
        let out = call(&t.r, &mut t.s, tool, p).unwrap();
        (out.value.clone(), out.notices.iter().map(|n| n.english()).filter(|n| n.contains("Thin Wood")).collect::<Vec<_>>())
    };
    let off = json!([{"core":"world.terrain"}]);
    let (_, shown) = said(&mut t, "scatter.preview", json!({ "fill": ask(off.clone()) }));
    let (kept, notices) = said(&mut t, "scatter.fill", ask(off));
    assert!(notices.len() == 1 && notices[0].contains(&wood.to_string()) && notices[0].contains("`avoid`"), "{notices:?}");
    assert_eq!(shown, notices, "its preview says so too");
    // Told to keep off nothing, as the notice says, it stands among the trees.
    let (_, notices) = said(&mut t, "scatter.update", json!({"fill":kept["fill"],"avoid":[]}));
    assert!(notices.is_empty(), "{notices:?}");
    assert!(t.points(kept["fill"].as_u64().unwrap()).len() as u64 > kept["placed"].as_u64().unwrap());
}

/// Symbols placed by hand on a fill's own take them after it is arranged, when most places are crowded out: it says why it is
/// sparse all the same.
#[test]
fn a_fill_emptied_by_symbols_placed_by_hand_says_so() {
    let mut t = T::new(MapKind::World);
    t.run("land.fill_polygon", json!({"rings":[square(-900.0, -900.0, 900.0, 900.0)]}));
    let range =
        t.fill(json!({"polygon":[square(-300.0, -200.0, 300.0, 200.0)],"mix":[{"slot":"terrain.mountain"}],"seed":3,"avoid":[{"core":"world.terrain"}]}));
    let said = |t: &mut T| -> bool {
        let out = call(&t.r, &mut t.s.clone(), "scatter.rederive", json!({ "fill": range })).unwrap();
        out.notices.iter().any(|n| n.english().contains("given up to symbols placed by hand"))
    };
    assert!(!said(&mut t));
    let all = t.points(range);
    t.run("symbol.place", json!({"slot":"terrain.mountain","x":all[0][0],"y":all[0][1]}));
    assert!(!said(&mut t), "one of {} is taken", all.len());
    for [x, y] in &all[1..] {
        t.run("symbol.place", json!({"slot":"terrain.mountain","x":x,"y":y}));
    }
    assert!(t.points(range).is_empty() && said(&mut t));
}

/// A room filled as close as its walls let it be is not said to hold few, though most places in it are too near a wall; a closet with room
/// for a few beside the many it would hold is, at any density.
#[test]
fn a_fill_is_said_to_place_few_only_where_it_does() {
    let mut t = T::new(MapKind::Battle);
    t.run("battle.room", json!({"corners":square(0.0, 0.0, 384.0, 256.0)}));
    t.run("battle.room", json!({"corners":square(1024.0, 0.0, 1152.0, 128.0)}));
    let (room, closet) = (square(0.0, 0.0, 384.0, 256.0), square(1024.0, 0.0, 1152.0, 128.0));
    for (area, few) in [(room, false), (closet, true)] {
        for density in [1.0, 0.4] {
            let ask = json!({"polygon":[area.clone()],"mix":[{"slot":"prop.rubble"}],"seed":7,"spacing":0.6,"density":density});
            let out = call(&t.r, &mut t.s, "scatter.fill", ask).unwrap();
            let r = |k: &str| out.value["report"][k].as_u64().unwrap();
            assert!(5 * r("masked") > 2 * (r("candidates") - r("outside")), "a great share of its places is too near a wall: {}", out.value["report"]);
            assert_eq!(
                out.notices.iter().any(|n| n.english().contains("symbols were placed.") || n.english().contains("symbol was placed.")),
                few,
                "{density}: {}",
                out.value["report"]
            );
            t.run("object.delete", json!({ "ids": [out.value["fill"]] }));
        }
    }
}

/// On a City map `places` is nothing to a fill, as in every map saved before a stroke read it there: told of it or not, in the park as it is made,
/// as a hall is set and moved in Ground under it, and derived again, it stands the same.
#[test]
fn a_park_told_to_keep_off_places_stands_as_one_that_is_not() {
    let mut t = T::new(MapKind::City);
    let ask = |places: bool| json!({"polygon":[square(-60.0, -60.0, 60.0, 60.0)],"mix":[{"slot":"town.tree"}],"core":"city.ground","spacing":0.3,"seed":3,"places":places,"avoid":[]});
    let (told, not) = (t.fill(ask(true)), t.fill(ask(false)));
    let open = t.points(not);
    let hall = t.object("symbol.place", json!({"slot":"town.hall","core":"city.ground","x":0,"y":0,"seed":1}));
    assert!(count(&open, &t.ground(hall)) > 0);
    for (what, tool, p) in [
        ("placed", "map.describe", json!({})),
        ("moved", "object.move", json!({"ids":[hall],"offset":[25, 10]})),
        ("derived again", "scatter.rederive", json!({"fill":told})),
        ("told again", "scatter.update", json!({"fill":not,"places":true})),
    ] {
        t.run(tool, p);
        assert!(t.points(told) == open && t.points(not) == open, "{what}");
        t.settled(told, what);
    }
}
