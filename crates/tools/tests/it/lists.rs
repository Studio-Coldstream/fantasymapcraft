//! What there is to choose from (`symbol.list`, `brush.list`, `paper.list`): whatever a list names, the command it is a list
//! for takes, so nobody has to guess a name.

use std::collections::BTreeSet;

use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::Session;
use fantasymapcraft_tools::packs::{host_look, host_packs};
use serde_json::{Value, json};

fn session(kind: MapKind) -> Session {
    let mut s = Session::new().with_look(host_look(kind).unwrap()).with_packs(host_packs().unwrap());
    let r = fantasymapcraft_tools::registry().unwrap();
    let name = match kind {
        MapKind::World => "world",
        MapKind::City => "city",
        MapKind::Battle => "battle",
    };
    crate::call(&r, &mut s, "map.new", json!({ "kind": name })).unwrap();
    s
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("not a text: {v}"))
}

/// Every slot listed can be placed, on each kind of map and in another look, and each of a slot's drawings is what its seed
/// and its id place, at the size given.
#[test]
fn every_symbol_listed_can_be_placed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for (kind, look) in [
        (MapKind::World, None),
        (MapKind::World, Some(("world-pencil", "ink"))),
        (MapKind::World, Some(("world-marker", "black"))),
        (MapKind::City, None),
        (MapKind::Battle, None),
    ] {
        let mut s = session(kind);
        if let Some((pack, look)) = look {
            crate::call(&r, &mut s, "look.apply", json!({ "pack": pack, "look": look })).unwrap();
        }
        let all = crate::call(&r, &mut s, "symbol.list", json!({ "picture": false })).unwrap();
        assert!(all.image.is_none(), "no picture was asked for");
        let slots = all.value["slots"].as_array().unwrap().clone();
        fills_as_listed(&r, &mut s, &slots);
        assert!(slots.len() > 5, "{kind:?}: {slots:?}");
        for row in &slots {
            let slot = text(&row["slot"]);
            let one = crate::call(&r, &mut s, "symbol.list", json!({ "slot": slot, "picture": false })).unwrap().value;
            let symbols = one["symbols"].as_array().unwrap();
            assert_eq!((symbols.len() as u64, &one["pack"]), (row["variants"].as_u64().unwrap(), &row["pack"]), "{slot}");
            for symbol in symbols {
                let by_seed = json!({ "slot": slot, "seed": symbol["seed"], "x": 0, "y": 0 });
                let by_id = json!({ "item": symbol["item"], "pack": one["pack"], "x": 0, "y": 0 });
                let boxes = [by_seed, by_id].map(|p| {
                    let placed = crate::call(&r, &mut s, "symbol.place", p).unwrap().value;
                    drawn(&s, placed["ids"]["object"].as_u64().unwrap())
                });
                assert_eq!(boxes[0], boxes[1], "{slot} {symbol}: the seed and the id place different drawings");
                // The width listed is its drawing's where it stands, which its box holds (and may be much wider than). The box
                // is measured as drawn, a line's width round it, so both are a little wider than listed.
                let (wide, ink, listed) = (boxes[0].2, boxes[0].3, symbol["width"].as_f64().unwrap());
                assert!(listed <= wide && ink >= listed * 0.99 && ink <= listed * 1.1 + 0.5, "{slot} {symbol}: {listed} listed, {ink} drawn, {wide} its box");
            }
        }
    }
}

/// Whether each slot can fill an area is as listed: `scatter.fill` refuses the others for that.
fn fills_as_listed(r: &fantasymapcraft_engine::Registry, s: &mut Session, slots: &[Value]) {
    for row in slots {
        // One that does not follow what is placed on it next.
        let fill = json!({ "mix": [{ "slot": row["slot"] }], "polygon": [[[-30, -30], [30, -30], [30, 30], [-30, 30]]], "adapts": false });
        let refused = crate::call(r, s, "scatter.fill", fill).err().is_some_and(|e| format!("{:?}", e.error).contains("not declared for filling"));
        assert_eq!(row["fills_areas"], !refused, "{row}");
    }
}

/// With one pack loaded nothing stands in for what its theme names but it does not hold: what is listed can still be placed.
#[test]
fn a_pack_alone_lists_only_what_can_be_placed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for pack in host_packs().unwrap() {
        let id = pack.manifest().id.as_str().to_owned();
        let looks: Vec<_> = pack.looks().filter(|l| l.mode == fantasymapcraft_pack::Mode::World).cloned().collect();
        for look in looks {
            let mut s = Session::new().with_look(look).with_packs([pack.clone()]);
            crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
            let all = crate::call(&r, &mut s, "symbol.list", json!({ "picture": false })).unwrap().value;
            assert!(!all["slots"].as_array().unwrap().is_empty(), "{id}");
            for row in all["slots"].as_array().unwrap() {
                crate::call(&r, &mut s, "symbol.place", json!({ "slot": row["slot"], "x": 0, "y": 0 })).unwrap_or_else(|e| panic!("{id} {row}: {:?}", e.error));
            }
        }
    }
}

/// What the symbol `raw` is drawn as: the pack and id its choice resolves to, and how wide its box is on the map.
/// The drawing an instance shows: its pack's index, its id, its box's width where it stands and its drawing's width.
fn drawn(s: &Session, raw: u64) -> (usize, String, f64, f64) {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Resolved, Resolver, Work, instance_list};
    let map = s.map().unwrap();
    let id = fantasymapcraft_base::ObjectId::from_raw(raw).unwrap();
    let fantasymapcraft_doc::Payload::Instance { choice, xform, .. } = map.object(id).unwrap().payload() else { panic!("not a symbol") };
    let layer = map.layers().iter().flat_map(|c| c.nodes.iter()).find(|n| n.objects().contains(&id)).unwrap().id;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let mode = match map.kind() {
        MapKind::World => fantasymapcraft_pack::Mode::World,
        MapKind::City => fantasymapcraft_pack::Mode::City,
        MapKind::Battle => fantasymapcraft_pack::Mode::Battle,
    };
    let shown = instance_list(s.packs(), s.look().unwrap(), Some(map), choice, xform, map.effective_scale(layer, false), &mut work).unwrap().unwrap().1;
    let wide = (shown.max().x - shown.min().x) as f64 / fantasymapcraft_base::units::QUANTA_PER_MU as f64;
    match Resolver::of(Some(map), s.packs(), s.look()).resolve(s.packs(), mode, choice, &mut work).unwrap() {
        Resolved::Art { pack, symbol, .. } => {
            let xs = symbol.parts().iter().flat_map(|p| match &p.geometry {
                fantasymapcraft_pack::Geometry::Fill(region) => region.rings().flat_map(|r| r.points().iter().map(|q| q.x)).collect::<Vec<_>>(),
                fantasymapcraft_pack::Geometry::Line(line) => line.points().iter().map(|q| q.x).collect(),
            });
            let (lo, hi) = xs.fold((i64::MAX, i64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            let ink = (hi - lo) as f64 * wide / symbol.size().x as f64;
            (pack, symbol.id().as_str().to_owned(), wide, ink)
        }
        Resolved::Missing { missing } => panic!("nothing drawn: {missing:?}"),
    }
}

/// The picture has a tile for each row, with a drawing in it, on a ground: dark ink on nothing would show black on black.
#[test]
fn the_picture_shows_a_drawing_for_each_row_on_paper() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session(MapKind::World);
    for params in [json!({}), json!({ "slot": "terrain.mountain" })] {
        let out = crate::call(&r, &mut s, "symbol.list", params).unwrap();
        let rows = out.value.get("slots").or(out.value.get("symbols")).unwrap().as_array().unwrap().len();
        let columns = out.value["columns"].as_u64().unwrap() as usize;
        let image = out.image.unwrap();
        let tile = image.width() as usize / columns;
        assert_eq!(image.height() as usize / tile, rows.div_ceil(columns));
        let px = image.rgba().as_chunks::<4>().0;
        assert!(px.iter().all(|p| p[3] == u8::MAX), "the picture has holes");
        for row in 0..rows {
            let (x0, y0) = (row % columns * tile, row / columns * tile);
            let inside: BTreeSet<[u8; 4]> = (0..tile * tile).map(|i| px[(y0 + i / tile) * image.width() as usize + x0 + i % tile]).collect();
            assert!(inside.len() > 1, "tile {row} is empty");
        }
    }
}

#[test]
fn a_slot_no_pack_has_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session(MapKind::World);
    for slot in ["terrain.nonsense", "town.house.small"] {
        assert!(crate::call(&r, &mut s, "symbol.list", json!({ "slot": slot })).is_err(), "{slot}");
    }
}

/// Every brush listed as usable paints a new object of its kind, and every paper listed can be set, after which it is the
/// current one.
#[test]
fn every_brush_and_paper_listed_can_be_used() {
    let r = fantasymapcraft_tools::registry().unwrap();
    // A new map is offered land brushes; one from development also the ink of the pack it names.
    let old = crate::look::from_development(session(MapKind::World));
    for (mut s, kinds) in [(session(MapKind::World), 1), (old, 2)] {
        let brushes = crate::call(&r, &mut s, "brush.list", json!({})).unwrap().value["brushes"].as_array().unwrap().clone();
        let mut painted = BTreeSet::new();
        for b in &brushes {
            assert_eq!(b["usable"], true, "{b}");
            let (kind, core) = match text(&b["kind"]) {
                "region" => ("region", "world.land"),
                "mark" => ("mark_group", "world.terrain"),
                _ => continue,
            };
            let stroke = json!({
                "new": { "kind": kind, "core": core }, "brush": { "id": b["id"], "version": b["version"] }, "mode": "add",
                "input": { "device": "synthetic", "samples": [{ "t_ms": 0, "x": -40, "y": 0 }, { "t_ms": 60, "x": 0, "y": 10 }, { "t_ms": 120, "x": 40, "y": 0 }] },
                "default_scale": 1.0
            });
            crate::call(&r, &mut s, "brush.stroke", stroke).unwrap_or_else(|e| panic!("{b}: {:?}", e.error));
            painted.insert(kind);
        }
        assert_eq!(painted.len(), kinds, "{brushes:?}");
        assert!(painted.contains("region"));
        let papers = crate::call(&r, &mut s, "paper.list", json!({})).unwrap().value["papers"].as_array().unwrap().clone();
        assert!(!papers.is_empty());
        for p in &papers {
            crate::call(&r, &mut s, "paper.set", json!({ "pack": p["pack"], "preset": p["preset"] })).unwrap();
            let current = crate::call(&r, &mut s, "paper.list", json!({})).unwrap().value["current"].clone();
            assert_eq!((&current["pack"], &current["preset"]), (&p["pack"], &p["preset"]));
        }
    }
}

/// Another look's pack is listed without changing the map's look, and what it lists is placed as it is by item and pack; the
/// slot alone gives this map's own drawings.
#[test]
fn another_packs_symbols_are_listed_and_placed_without_its_look() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new().with_packs(host_packs().unwrap()).with_look(host_look(MapKind::World).unwrap());
    crate::call(&r, &mut s, "map.new", json!({"kind":"world"})).unwrap();
    let list = |s: &mut Session, params: Value| crate::call(&r, s, "symbol.list", params).map(|o| o.value);
    let packs = list(&mut s, json!({"picture":false})).unwrap()["packs"].clone();
    let own = "world-parchment";
    let other = packs.as_array().unwrap().iter().filter_map(Value::as_str).find(|p| p.starts_with("world-") && *p != own).unwrap().to_owned();
    assert_eq!(list(&mut s, json!({"pack":own,"slot":"terrain.mountain","picture":false})).unwrap()["by_slot"], true);
    let all = list(&mut s, json!({"pack":other,"picture":false})).unwrap();
    let mut placed = 0;
    for row in all["slots"].as_array().unwrap() {
        let one = list(&mut s, json!({"pack":other,"slot":row["slot"],"picture":false})).unwrap();
        assert_eq!(one["symbols"].as_array().unwrap().len(), row["items"].as_array().unwrap().len(), "{row}");
        for symbol in one["symbols"].as_array().unwrap() {
            let out = crate::call(&r, &mut s, "symbol.place", json!({"item":symbol["item"],"pack":other,"x":0,"y":0})).unwrap();
            assert_eq!((&out.value["placed"]["pack"], &out.value["placed"]["slot"]), (&json!(other), &row["slot"]));
            placed += 1;
        }
    }
    assert!(placed > 10 && list(&mut s, json!({"pack":"no-such"})).is_err());
}
