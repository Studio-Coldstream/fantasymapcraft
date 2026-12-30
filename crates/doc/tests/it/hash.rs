//! The semantic hash: unchanged by bookkeeping, sharing and edits that change nothing; changed by
//! every edit of content.

use std::collections::BTreeSet;

use fantasymapcraft_base::{MapId, ObjectId};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, FillArea, FillSource, GenerationRecord, LayerTarget, LoadedMap, Map, MapDistance, MapLook, MapSettings, ObjectContent, PackItemRef,
    PackRef, Payload, PlacementOverrides, RefId, ReferencePlace, RollEdges, RollSurface, SlotKey, SourceRef, SourceRole, SymbolChoice, Xform,
};

use fantasymapcraft_geom::GridPoint;

use crate::{every_kind, land, reference, world};

/// The map read back from its serialized form into another session.
fn reload(map: &Map, bk: &mut Bookkeeping) -> Map {
    let loaded: LoadedMap = serde_json::from_slice(&serde_json::to_vec(map).unwrap()).unwrap();
    loaded.into_map(bk).unwrap()
}

#[test]
fn bookkeeping_sharing_and_no_op_edits_leave_the_hash() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let h = map.semantic_hash();
    let first = map.objects().iter().next().unwrap().clone();

    // An edit that changes nothing gives the object a fresh generation, not new content.
    let same = map.with_object(first.id(), first.content().clone(), &mut bk).unwrap();
    assert_ne!(same.object(first.id()).unwrap().generation(), first.generation());
    assert_eq!(same.semantic_hash(), h, "a no-op edit");

    // Setting what is already set, and an edit undone by its inverse.
    assert_eq!(map.with_visible(LayerTarget::Core(CoreKind::WorldLand), true).unwrap().semantic_hash(), h);
    let renamed = map.with_title("Elsewhere").unwrap().with_title(map.meta().title.clone()).unwrap();
    assert_eq!(renamed.semantic_hash(), h, "apply then undo");

    // Another session: fresh generations, another allocator; and a copy under another map id.
    let mut other = Bookkeeping::default();
    other.ids.raise_floor(1000);
    let again = reload(&map, &mut other);
    assert_eq!(again.semantic_hash(), h, "read back in another session");
    let mut copy = serde_json::to_value(&map).unwrap();
    copy["meta"]["id"] = serde_json::to_value(MapId::from_bytes([9; 16])).unwrap();
    let copy: LoadedMap = serde_json::from_value(copy).unwrap();
    assert_eq!(copy.into_map(&mut other).unwrap().semantic_hash(), h, "the map id is identity, not content");
}

#[test]
fn every_content_edit_changes_the_hash() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let first = map.objects().iter().next().unwrap().clone();
    let land_layer = map.layer(CoreKind::WorldLand).unwrap().insert_into;
    let sheet = map.paper().unwrap().clone();
    let pictured = map.with_reference(Some(reference(&[1, 2, 3]))).unwrap();
    let lies = reference(&[1, 2, 3]).place;
    let place = |p: ReferencePlace| pictured.with_reference_place(p).unwrap();
    let edits: Vec<(&str, Map)> = vec![
        ("reference picture", pictured.clone()),
        ("another picture's file", map.with_reference(Some(reference(&[1, 2, 4]))).unwrap()),
        ("reference moved", place(ReferencePlace { centre: GridPoint::new(1, 0), ..lies })),
        ("reference sized", place(ReferencePlace { width_mu: 11.0, ..lies })),
        ("reference turned", place(ReferencePlace { rotation: 1, ..lies })),
        ("reference faded", place(ReferencePlace { opacity: 49, ..lies })),
        ("reference hidden", place(ReferencePlace { visible: false, ..lies })),
        ("reference locked", place(ReferencePlace { locked: true, ..lies })),
        ("title", map.with_title("Elsewhere").unwrap()),
        ("new object", map.with_new_object(CoreKind::WorldWater, None, land(&mut bk, 0, 1024), &mut bk).unwrap().0),
        ("payload", map.with_object(first.id(), land(&mut bk, 16, 4096), &mut bk).unwrap()),
        ("object name", map.with_object(first.id(), ObjectContent { name: "Isle".into(), ..first.content().clone() }, &mut bk).unwrap()),
        ("object lock", map.with_object(first.id(), ObjectContent { locked: true, ..first.content().clone() }, &mut bk).unwrap()),
        ("removal", map.without_object(first.id()).unwrap()),
        ("core visibility", map.with_visible(LayerTarget::Core(CoreKind::WorldLand), false).unwrap()),
        ("core lock", map.with_locked(LayerTarget::Core(CoreKind::WorldWater), true).unwrap()),
        ("layer visibility", map.with_visible(LayerTarget::Node(land_layer), false).unwrap()),
        ("layer lock", map.with_locked(LayerTarget::Node(land_layer), true).unwrap()),
        ("new layer", map.with_new_node(CoreKind::WorldLand, None, "Islands", false, &mut bk).unwrap().0),
        ("new group", map.with_new_node(CoreKind::WorldLand, None, "Islands", true, &mut bk).unwrap().0),
        (
            "paper age",
            map.with_paper(Some(fantasymapcraft_doc::PaperSheet {
                params: fantasymapcraft_doc::PaperParams { age: 0.9, ..sheet.params.clone() },
                ..sheet.clone()
            }))
            .unwrap(),
        ),
        (
            "paper roll",
            map.with_paper(Some(fantasymapcraft_doc::PaperSheet {
                surface: Some(RollSurface {
                    turns: 1.0,
                    looseness: 0.5,
                    taper: 0.0,
                    skew: 0.0,
                    waviness: 0.1,
                    edges: RollEdges { top: true, ..RollEdges::default() },
                    corner_curl: 0.2,
                    end_flare: [0.1, 0.3],
                    seed: fantasymapcraft_base::Seed(1),
                    whole_map: false,
                }),
                ..sheet.clone()
            }))
            .unwrap(),
        ),
        ("the whole map between the rolls", {
            let surface = Some(RollSurface {
                turns: 1.0,
                looseness: 0.5,
                taper: 0.0,
                skew: 0.0,
                waviness: 0.1,
                edges: RollEdges { top: true, ..RollEdges::default() },
                corner_curl: 0.2,
                end_flare: [0.1, 0.3],
                seed: fantasymapcraft_base::Seed(1),
                whole_map: true,
            });
            map.with_paper(Some(fantasymapcraft_doc::PaperSheet { surface, ..sheet.clone() })).unwrap()
        }),
        ("no paper", map.with_paper(None).unwrap()),
        ("clip", map.with_settings(MapSettings { clip_to_paper: false, ..map.settings().clone() }).unwrap()),
        (
            "distance",
            map.with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu: 0.5 })), ..map.settings().clone() })
                .unwrap(),
        ),
        (
            "look",
            map.with_look(
                MapLook::uniform(PackItemRef { pack: RefId::new("core").unwrap(), id: RefId::new("ink").unwrap() }),
                vec![PackRef { id: RefId::new("core").unwrap(), version: 1, content_hash: [3; 32], name: None }],
            )
            .unwrap(),
        ),
    ];
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
}

fn src(role: SourceRole, of: SourceRef) -> FillSource {
    FillSource { role, of }
}

/// Every field R5 adds is content: changing any one of them changes the hash, and no two changes
/// give the same hash.
#[test]
fn every_new_field_changes_the_hash() {
    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let base = map.object(tree).unwrap().content().clone();
    let tree_with = |bk: &mut Bookkeeping, f: &dyn Fn(&mut Payload)| {
        let mut c = base.clone();
        f(&mut c.payload);
        map.with_object(tree, c, bk).unwrap()
    };
    let forest = map.object(area).unwrap().content().clone();
    let area_with = |bk: &mut Bookkeeping, f: &dyn Fn(&mut FillArea)| {
        let mut c = forest.clone();
        let Payload::FillArea(a) = &mut c.payload else { unreachable!() };
        f(a);
        map.with_object(area, c, bk).unwrap()
    };
    let record_with = |f: &dyn Fn(&mut GenerationRecord)| {
        let mut r = map.records()[0].clone();
        f(&mut r);
        map.with_records(vec![r]).unwrap()
    };
    let inst = |f: fn(&mut SymbolChoice, &mut Xform, &mut Option<(ObjectId, SlotKey)>, &mut PlacementOverrides)| {
        move |p: &mut Payload| {
            let Payload::Instance { choice, xform, area, placement } = p else { unreachable!() };
            f(choice, xform, area, placement)
        }
    };
    let b = &mut bk;
    let edits: Vec<(&str, Map)> = vec![
        ("fill visibility", area_with(b, &|f| f.hidden = !f.hidden)),
        ("layer opacity", map.with_node_opacity(terrain, 49).unwrap()),
        ("layer name", map.with_node_renamed(terrain, "Woods").unwrap()),
        (
            "slot",
            tree_with(
                b,
                &inst(|c, _, _, _| *c = SymbolChoice::Slot { slot: RefId::new("mountain.range").unwrap(), variant_seed: fantasymapcraft_base::Seed(11) }),
            ),
        ),
        (
            "variant seed",
            tree_with(
                b,
                &inst(|c, _, _, _| *c = SymbolChoice::Slot { slot: RefId::new("mountain.peak").unwrap(), variant_seed: fantasymapcraft_base::Seed(12) }),
            ),
        ),
        ("pinned", tree_with(b, &inst(|c, _, _, _| *c = SymbolChoice::Pinned { pack: crate::pack_ref(), symbol: RefId::new("mountain.peak").unwrap() }))),
        ("x", tree_with(b, &inst(|_, x, _, _| x.x += 1))),
        ("y", tree_with(b, &inst(|_, x, _, _| x.y += 1))),
        ("rotation", tree_with(b, &inst(|_, x, _, _| x.rotation += 1))),
        ("scale", tree_with(b, &inst(|_, x, _, _| x.scale += 1))),
        ("flip", tree_with(b, &inst(|_, x, _, _| x.flip = !x.flip))),
        ("no area", tree_with(b, &inst(|_, _, a, _| *a = None))),
        ("area id", tree_with(b, &inst(|_, _, a, _| a.as_mut().unwrap().0 = ObjectId::from_raw(1).unwrap()))),
        ("cell x", tree_with(b, &inst(|_, _, a, _| a.as_mut().unwrap().1.cell[0] += 1))),
        ("cell y", tree_with(b, &inst(|_, _, a, _| a.as_mut().unwrap().1.cell[1] += 1))),
        ("ordinal", tree_with(b, &inst(|_, _, a, _| a.as_mut().unwrap().1.ordinal += 1))),
        ("unpinned", tree_with(b, &inst(|_, _, _, p| p.pinned = false))),
        ("tombstone", tree_with(b, &inst(|_, _, _, p| p.tombstone = true))),
        ("moved", tree_with(b, &inst(|_, _, _, p| p.moved = true))),
        ("scaled", tree_with(b, &inst(|_, _, _, p| p.scaled = true))),
        ("variant", tree_with(b, &inst(|_, _, _, p| p.variant = true))),
        ("shape", area_with(b, &|a| a.shape = crate::fill_area(0, 1 << 15).shape)),
        ("mix symbol", area_with(b, &|a| a.mix[0].symbol = crate::slot("tree.palm"))),
        ("mix weight", area_with(b, &|a| a.mix[0].weight += 1)),
        ("mix order", area_with(b, &|a| a.mix.reverse())),
        ("spacing", area_with(b, &|a| a.spacing_mu += 1.0)),
        ("density", area_with(b, &|a| a.density = 0.5)),
        ("least size", area_with(b, &|a| a.size[0] += 1)),
        ("most size", area_with(b, &|a| a.size[1] += 1)),
        ("rotation from", area_with(b, &|a| a.rotation[0] = 7)),
        ("rotation to", area_with(b, &|a| a.rotation[1] = 7)),
        ("area flip", area_with(b, &|a| a.flip = !a.flip)),
        ("edge falloff", area_with(b, &|a| a.edge_falloff = 0.25)),
        ("keep on land", area_with(b, &|a| a.keep_on_land = !a.keep_on_land)),
        ("area seed", area_with(b, &|a| a.seed.0 += 1)),
        ("area recipe", area_with(b, &|a| a.recipe_version += 1)),
        ("area source", area_with(b, &|a| a.sources = vec![src(SourceRole::Area, SourceRef::Object(tree))])),
        ("bound source", area_with(b, &|a| a.sources = vec![src(SourceRole::Bound, SourceRef::Object(tree))])),
        ("avoid source", area_with(b, &|a| a.sources = vec![src(SourceRole::Avoid, SourceRef::Object(tree))])),
        ("source layer", area_with(b, &|a| a.sources = vec![src(SourceRole::Avoid, SourceRef::Layer(terrain))])),
        ("source core", area_with(b, &|a| a.sources = vec![src(SourceRole::Avoid, SourceRef::Core(CoreKind::WorldWater))])),
        ("other source core", area_with(b, &|a| a.sources = vec![src(SourceRole::Avoid, SourceRef::Core(CoreKind::WorldPlaces))])),
        ("source object", area_with(b, &|a| a.sources = vec![src(SourceRole::Avoid, SourceRef::Object(area))])),
        ("two sources", area_with(b, &|a| a.sources = vec![src(SourceRole::Bound, SourceRef::Object(tree)), src(SourceRole::Avoid, SourceRef::Object(tree))])),
        ("adapts", area_with(b, &|a| a.adapts = true)),
        ("off roads by its feet", area_with(b, &|a| a.roads = Some(fantasymapcraft_doc::RoadRoom::Feet))),
        ("whole off roads", area_with(b, &|a| a.roads = Some(fantasymapcraft_doc::RoadRoom::Whole))),
        ("off water by its feet", area_with(b, &|a| a.water = Some(fantasymapcraft_doc::RoadRoom::Feet))),
        ("whole off water", area_with(b, &|a| a.water = Some(fantasymapcraft_doc::RoadRoom::Whole))),
        ("off wide banks", area_with(b, &|a| a.bank_mu = Some(4.0))),
        ("off wider banks", area_with(b, &|a| a.bank_mu = Some(5.0))),
        ("off places", area_with(b, &|a| a.off_places = true)),
        ("off no banks", area_with(b, &|a| a.bank_mu = Some(0.0))),
        (
            "adapts with a source",
            area_with(b, &|a| {
                a.adapts = true;
                a.sources = vec![src(SourceRole::Avoid, SourceRef::Object(tree))];
            }),
        ),
        ("record recipe", record_with(&|r| r.recipe = RefId::new("world.islands").unwrap())),
        ("record version", record_with(&|r| r.recipe_version += 1)),
        ("record seed", record_with(&|r| r.seed.0 += 1)),
        ("record param", record_with(&|r| r.params[0].value = 0.5)),
        ("record param name", record_with(&|r| r.params[0].name = RefId::new("land").unwrap())),
        ("record packs", record_with(&|r| r.packs.clear())),
        (
            "record outputs",
            record_with(&|r| {
                r.outputs.pop();
            }),
        ),
        ("no records", map.with_records(Vec::new()).unwrap()),
    ];
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        assert!(edited.validate().is_ok(), "{what}: valid");
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
}

#[test]
fn every_field_of_lines_labels_realms_and_decorations_changes_the_hash() {
    use fantasymapcraft_doc::{Align, DashPattern, Decoration, LabelAnchor, LineEnd, LineShape, LineSide, RiverBridge, RoadBridges, RouteClass, RouteStyle};
    use fantasymapcraft_geom::GridPoint;

    let mut bk = Bookkeeping::default();
    let (map, area, _) = every_kind(&mut bk);
    let find = |f: &dyn Fn(&Payload) -> bool| map.objects().iter().find(|o| f(o.payload())).unwrap().id();
    let river = find(&|p| matches!(p, Payload::Line(l) if matches!(l.shape, LineShape::River { .. })));
    let road = find(&|p| matches!(p, Payload::Line(l) if matches!(l.shape, LineShape::Route { .. })));
    let curved = find(&|p| matches!(p, Payload::Label(l) if matches!(l.anchor, LabelAnchor::Curve(_))));
    let province = find(&|p| matches!(p, Payload::Realm(r) if r.parent.is_some()));
    let bar = find(&|p| matches!(p, Payload::Decoration(Decoration::ScaleBar(_))));
    let frame = find(&|p| matches!(p, Payload::Decoration(Decoration::Frame(_))));
    let b = &mut bk;
    let mut with = |id: ObjectId, f: &dyn Fn(&mut Payload)| {
        let mut c = map.object(id).unwrap().content().clone();
        f(&mut c.payload);
        map.with_object(id, c, b).unwrap()
    };
    macro_rules! edit {
        ($id:expr, $pat:pat => $body:expr) => {
            with($id, &|p| {
                let $pat = p else { unreachable!() };
                $body;
            })
        };
    }
    let preset = |f: fn(&mut fantasymapcraft_doc::RiverPreset)| {
        move |p: &mut Payload| {
            let Payload::Line(l) = p else { unreachable!() };
            let LineShape::River { preset, .. } = &mut l.shape else { unreachable!() };
            f(preset)
        }
    };
    let style = |f: fn(&mut RouteStyle)| {
        move |p: &mut Payload| {
            let Payload::Line(l) = p else { unreachable!() };
            let LineShape::Route { style, .. } = &mut l.shape else { unreachable!() };
            f(style)
        }
    };
    let corners =
        |slot: &str, seed| fantasymapcraft_doc::FrameCorners { slot: RefId::new(slot).unwrap(), variant_seed: fantasymapcraft_base::Seed(seed), size: None };
    let edits: Vec<(&str, Map)> = vec![
        ("amplitude", with(river, &preset(|r| r.amplitude_mu += 1.0))),
        ("wavelength", with(river, &preset(|r| r.wavelength_mu += 1.0))),
        ("mouth width", with(river, &preset(|r| r.mouth_width_mu += 1.0))),
        ("taper", with(river, &preset(|r| r.taper = 0.9))),
        ("jaggedness", with(river, &preset(|r| r.jaggedness = 0.9))),
        ("irregularity", with(river, &preset(|r| r.irregularity = 0.9))),
        ("banks", with(river, &preset(|r| r.bank_mu = Some(0.4)))),
        ("no banks", with(river, &preset(|r| r.bank_mu = Some(0.0)))),
        ("recipe version", edit!(river, Payload::Line(l) => if let LineShape::River { recipe_version, .. } = &mut l.shape { *recipe_version += 1 })),
        ("mouth", edit!(river, Payload::Line(l) => if let LineShape::River { mouth, .. } = &mut l.shape { *mouth = LineSide::Last })),
        (
            "river to route",
            edit!(river, Payload::Line(l) => l.shape = LineShape::Route { curve: None, class: RouteClass::Road, style: RouteStyle { casing_mu: 1.0, fill_mu: 0.5, dash: None } }),
        ),
        ("class", edit!(road, Payload::Line(l) => if let LineShape::Route { class, .. } = &mut l.shape { *class = RouteClass::Trail })),
        ("casing", with(road, &style(|s| s.casing_mu += 0.5))),
        ("fill", with(road, &style(|s| s.fill_mu += 0.5))),
        ("no dash", with(road, &style(|s| s.dash = None))),
        ("dash width", with(road, &style(|s| s.dash = Some(DashPattern { width_mu: 0.4, ..s.dash.unwrap() })))),
        ("dash on", with(road, &style(|s| s.dash = Some(DashPattern { on_mu: 2.0, ..s.dash.unwrap() })))),
        ("dash off", with(road, &style(|s| s.dash = Some(DashPattern { off_mu: 2.0, ..s.dash.unwrap() })))),
        ("a step moved", edit!(river, Payload::Line(l) => l.steps[1].y += 1)),
        ("a step added", edit!(river, Payload::Line(l) => l.steps.push(GridPoint::new(0, 0)))),
        ("line seed", edit!(river, Payload::Line(l) => l.seed.0 += 1)),
        ("first end free", edit!(river, Payload::Line(l) => l.ends[0] = LineEnd::Free)),
        ("last end joins", edit!(river, Payload::Line(l) => l.ends[1] = LineEnd::Joins(area))),
        ("larger bridges", edit!(road, Payload::Line(l) => l.bridges = Some(RoadBridges { size: Some(2.0), over: vec![] }))),
        ("no bridges", edit!(road, Payload::Line(l) => l.bridges = Some(RoadBridges { size: Some(0.0), over: vec![] }))),
        ("larger over one river", edit!(road, Payload::Line(l) => l.bridges = Some(RoadBridges { size: None, over: vec![RiverBridge { river, size: 2.0 }] }))),
        ("over another", edit!(road, Payload::Line(l) => l.bridges = Some(RoadBridges { size: None, over: vec![RiverBridge { river: area, size: 2.0 }] }))),
        ("joins another", edit!(road, Payload::Line(l) => l.ends[0] = LineEnd::Joins(area))),
        ("text", edit!(curved, Payload::Label(l) => l.text.push('!'))),
        ("text style", edit!(curved, Payload::Label(l) => l.style = RefId::new("names.realm").unwrap())),
        ("curve point", edit!(curved, Payload::Label(l) => if let LabelAnchor::Curve(c) = &mut l.anchor { c[0].x += 1 })),
        ("point anchor", edit!(curved, Payload::Label(l) => l.anchor = LabelAnchor::Point(GridPoint::new(0, 0)))),
        ("align", edit!(curved, Payload::Label(l) => l.align = Align::End)),
        ("size", edit!(curved, Payload::Label(l) => l.overrides.size_scale = None)),
        ("no halo", edit!(curved, Payload::Label(l) => l.overrides.bare = true)),
        ("a thin halo", edit!(curved, Payload::Label(l) => l.overrides.halo = Some(0.04))),
        ("a wider one", edit!(curved, Payload::Label(l) => l.overrides.halo = Some(0.1))),
        ("a halo's colour", edit!(curved, Payload::Label(l) => l.overrides.halo_colour = Some([9, 9, 9, 255]))),
        ("another", edit!(curved, Payload::Label(l) => l.overrides.halo_colour = Some([9, 9, 8, 255]))),
        ("letter weight", edit!(curved, Payload::Label(l) => l.overrides.weight = Some(0.0))),
        ("letter spacing", edit!(curved, Payload::Label(l) => l.overrides.letter_spacing = Some(0.3))),
        ("offset", edit!(curved, Payload::Label(l) => l.overrides.offset_mu = 1.0)),
        ("label flip", edit!(curved, Payload::Label(l) => l.overrides.flip = true)),
        ("a pointer line", edit!(curved, Payload::Label(l) => l.leader = Some(area))),
        ("another pointer line", edit!(curved, Payload::Label(l) => l.leader = Some(province))),
        ("colour", edit!(province, Payload::Realm(r) => r.colour = RefId::new("realm.blue").unwrap())),
        ("no parent", edit!(province, Payload::Realm(r) => r.parent = None)),
        ("another parent", edit!(province, Payload::Realm(r) => r.parent = Some(area))),
        ("intent", edit!(province, Payload::Realm(r) => r.intent = crate::fill_area(0, 1 << 13).shape)),
        ("scale bar at", edit!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.at.x += 1)),
        ("scale bar length", edit!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.length_mu += 1.0)),
        ("scale bar divisions", edit!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.divisions += 1)),
        ("scale bar style", edit!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.style = RefId::new("bar.ornate").unwrap())),
        ("frame", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.frame.id = RefId::new("frame.rope").unwrap())),
        ("frame pack", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.frame.pack = RefId::new("extra").unwrap())),
        ("frame inset", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.inset_mu += 1.0)),
        ("frame thickness", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.thickness = Some(2.0))),
        ("another frame thickness", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.thickness = Some(3.0))),
        ("frame corners", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(corners("ornament.corner", 0)))),
        ("the map ended at its frame", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.outside = Some(fantasymapcraft_doc::FrameOutside::Paper))),
        ("another corner", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(corners("ornament.knot", 0)))),
        ("another drawing of a corner", edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(corners("ornament.corner", 1)))),
        (
            "a corner of a size of its own",
            edit!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(fantasymapcraft_doc::FrameCorners { size: Some(0.5), ..corners("ornament.corner", 0) })),
        ),
        (
            "corners and a thickness",
            edit!(frame, Payload::Decoration(Decoration::Frame(f)) => (f.corners, f.thickness) = (Some(corners("ornament.corner", 0)), Some(2.0))),
        ),
    ];
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        assert!(edited.validate().is_ok(), "{what}: valid");
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
}

#[test]
fn every_field_of_junctions_changes_the_hash() {
    use fantasymapcraft_doc::StepJunction;
    let mut bk = Bookkeeping::default();
    let (map, j, end, through) = crate::crossroads(&mut bk);
    let (other, k) = map.with_new_object(CoreKind::WorldPlaces, None, crate::junction(4096, 4096), &mut bk).unwrap();
    let b = &mut bk;
    let mut tags = |id: ObjectId, tags: &[(u32, ObjectId)]| {
        let mut c = other.object(id).unwrap().content().clone();
        let Payload::Line(l) = &mut c.payload else { unreachable!() };
        l.junctions = tags.iter().map(|&(step, node)| StepJunction { step, node }).collect();
        other.with_object(id, c, b).unwrap()
    };
    let edits: Vec<(&str, Map)> = vec![
        ("no junctions", tags(end, &[])),
        ("another step", tags(through, &[(2, j)])),
        ("another junction", tags(through, &[(1, k)])),
        ("a junction added", tags(through, &[(0, k), (1, j)])),
        ("the junction moved", other.with_object(j, crate::junction(1, 0), b).unwrap()),
    ];
    let mut seen = BTreeSet::from([other.semantic_hash(), map.semantic_hash()]);
    assert_eq!(seen.len(), 2, "a junction object is content");
    for (what, edited) in &edits {
        assert!(edited.validate().is_ok(), "{what}: valid");
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
    // Read back elsewhere, a network keeps its hash.
    assert_eq!(reload(&map, &mut Bookkeeping::default()).semantic_hash(), map.semantic_hash());
}

/// P1b-O6: what a settled run keeps of its entry (`SettledRun`: the draw scale its edge is read at,
/// the segments its spans may name) is content: each changes the hash, and a run without it hashes
/// otherwise than a run with it.
#[test]
fn a_settled_runs_draw_scale_and_segments_change_the_hash() {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, Owner, SettledRun};
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let first = map.objects().iter().next().unwrap().id();
    let content = land(&mut bk, 0, 1024);
    let Payload::Painted { kind, painted } = content.payload.clone() else { panic!("land is painted") };
    let mut kept = |s: Option<SettledRun>, moved: [i64; 2]| {
        let run = painted.entries[0].id();
        let outline = painted.outline.with_owners(&|_| Owner::BaseRun(run));
        let brush = fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("land.fill").unwrap(), version: 1 };
        let base = Base {
            outline: outline.clone(),
            runs: vec![
                BaseRun::new(BaseRunContent {
                    id: run,
                    brush,
                    seed: fantasymapcraft_base::Seed(9),
                    overrides: fantasymapcraft_brush_model::Overrides { moved, ..Default::default() },
                    channels: Vec::new(),
                    settled: s,
                })
                .unwrap(),
            ],
        };
        let p = fantasymapcraft_brush_model::Painted { base: Some(base), entries: Vec::new(), outline };
        let c = ObjectContent { payload: Payload::Painted { kind, painted: p }, ..content.clone() };
        map.with_object(first, c, &mut bk).unwrap().semantic_hash()
    };
    // A fill's tips say where they were made; a stroke's run says it itself (R5 CO2b).
    let tipped =
        |moved| SettledRun { draw_scale: None, segments: 4, tips: Some(fantasymapcraft_brush_model::Tips { moved, ..crate::tips(0.5, &[(0, "land-beach")]) }) };
    let hashes = [
        kept(Some(tipped([0; 2])), [0; 2]),
        kept(Some(tipped([3, 0])), [0; 2]),
        kept(Some(tipped([0, 3])), [0; 2]),
        kept(Some(SettledRun { draw_scale: Some(1.0), segments: 4, tips: None }), [3, 0]),
        kept(Some(SettledRun { draw_scale: Some(1.0), segments: 4, tips: None }), [0, 3]),
        kept(None, [0; 2]),
        kept(Some(SettledRun { draw_scale: None, segments: 4, tips: None }), [0; 2]),
        kept(Some(SettledRun { draw_scale: Some(1.0), segments: 4, tips: None }), [0; 2]),
        kept(Some(SettledRun { draw_scale: Some(2.0), segments: 4, tips: None }), [0; 2]),
        kept(Some(SettledRun { draw_scale: Some(1.0), segments: 5, tips: None }), [0; 2]),
    ];
    assert!(hashes.iter().enumerate().all(|(i, h)| hashes[..i].iter().all(|o| o != h)), "{hashes:?}");
}

/// `FillArea::settled` (R5 AD1c) is bookkeeping: it chooses how a fill's next adapting edit is
/// worked out, never what it gives, so it leaves the hash; written only when set, it is read back
/// as it was, and a fill without it writes no `settled`.
#[test]
fn a_fills_settled_marker_is_bookkeeping_left_out_of_the_hash() {
    let mut bk = Bookkeeping::default();
    let (map, area, _) = every_kind(&mut bk);
    let mut c = map.object(area).unwrap().content().clone();
    assert!(!String::from_utf8(serde_json::to_vec(&c).unwrap()).unwrap().contains("settled"), "absent, not written");
    let Payload::FillArea(a) = &mut c.payload else { unreachable!() };
    assert!(a.settled.is_none());
    a.settled = Some(0x0123_4567_89ab_cdef);
    let marked = map.with_object(area, c.clone(), &mut bk).unwrap();
    assert_eq!(marked.semantic_hash(), map.semantic_hash());
    let bytes = serde_json::to_vec(&c).unwrap();
    let back: fantasymapcraft_doc::ObjectContent = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(back, c, "read back as it was");
}

#[test]
fn optional_map_scale_is_content_and_absence_preserves_legacy_bytes() {
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("content_scale"));
    let loaded: LoadedMap = serde_json::from_slice(&bytes).unwrap();
    let again = loaded.into_map(&mut bk).unwrap();
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), legacy.semantic_hash());
    let scaled = legacy.with_settings(MapSettings { content_scale: Some(40.0), ..legacy.settings().clone() }).unwrap();
    assert_ne!(scaled.semantic_hash(), legacy.semantic_hash());
    assert_eq!(reload(&scaled, &mut bk).semantic_hash(), scaled.semantic_hash());
    for scale in [0.0, 0.249, 64.01, f64::NAN, f64::INFINITY] {
        assert!(legacy.with_settings(MapSettings { content_scale: Some(scale), ..legacy.settings().clone() }).is_err());
        if scale.is_finite() {
            let mut raw = serde_json::to_value(&legacy).unwrap();
            raw["settings"]["content_scale"] = serde_json::json!(scale);
            assert!(serde_json::from_value::<LoadedMap>(raw).and_then(|m| m.into_map(&mut bk).map_err(serde::de::Error::custom)).is_err());
        }
    }
}

/// D217 (#660): the two numbers read back off a stored map without moving it — a legacy map
/// (no fields) at map scale 1 and symbol scale 1, an anchored map (D181's `content_scale`
/// alone) at map scale 1 and symbol scale S — with their bytes and hashes untouched until a
/// number is edited; the symbol scale then moves symbols alone and the map scale both.
#[test]
fn the_two_scale_numbers_read_off_stored_maps_and_move_only_their_own() {
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let layer = legacy.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let read = |m: &Map| (m.settings().map_scale(), m.settings().symbol_scale(), m.effective_scale(layer, false), m.effective_scale(layer, true));
    let bytes = serde_json::to_vec(&legacy).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("map_scale") && !text.contains("symbol_scale"), "a legacy map writes neither number");
    assert_eq!(read(&legacy), (1.0, 1.0, 1.0, 1.0));
    let anchored = legacy.with_settings(MapSettings { content_scale: Some(40.0), ..legacy.settings().clone() }).unwrap();
    let bytes = serde_json::to_vec(&anchored).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("content_scale") && !text.contains("map_scale") && !text.contains("symbol_scale"), "an anchored map writes the anchor alone");
    assert_eq!(read(&anchored), (1.0, 40.0, 40.0, 40.0 / 24.0), "it reads as map scale 1, symbol scale S");
    assert_eq!(reload(&anchored, &mut bk).semantic_hash(), anchored.semantic_hash());
    let mut wider = |f: &dyn Fn(&mut MapSettings, &mut Bookkeeping)| {
        let mut settings = anchored.settings().clone();
        f(&mut settings, &mut bk);
        anchored.with_settings(settings).unwrap()
    };
    let by_map = wider(&|s, _| s.map_scale = Some(2.0));
    assert_eq!(read(&by_map), (2.0, 40.0, 80.0, 80.0 / 24.0), "the map scale moves both");
    let by_symbol = wider(&|s, _| s.symbol_scale = Some(10.0));
    assert_eq!(read(&by_symbol), (1.0, 10.0, 10.0, 40.0 / 24.0), "the symbol scale moves symbols alone");
    let both = by_symbol
        .with_settings({
            let mut s = by_symbol.settings().clone();
            s.map_scale = Some(2.0);
            s
        })
        .unwrap();
    assert_eq!(read(&both), (2.0, 10.0, 20.0, 80.0 / 24.0));
    for edited in [&by_map, &by_symbol, &both] {
        assert_ne!(edited.semantic_hash(), anchored.semantic_hash(), "editing a number is content");
        assert_eq!(reload(edited, &mut bk).semantic_hash(), edited.semantic_hash());
    }
    assert_ne!(by_map.semantic_hash(), both.semantic_hash());
    for scale in [0.0, 0.249, 64.01, f64::NAN, f64::INFINITY] {
        // The symbol scale goes four times as far.
        let symbols = if scale == 64.01 { 256.01 } else { scale };
        for set in [&(|s: &mut MapSettings| s.map_scale = Some(scale)) as &dyn Fn(&mut MapSettings), &|s: &mut MapSettings| s.symbol_scale = Some(symbols)] {
            let mut settings = anchored.settings().clone();
            set(&mut settings);
            assert!(anchored.with_settings(settings).is_err(), "{scale}");
        }
        if scale.is_finite() {
            let mut raw = serde_json::to_value(&anchored).unwrap();
            raw["settings"]["map_scale"] = serde_json::json!(scale);
            assert!(serde_json::from_value::<LoadedMap>(raw).and_then(|m| m.into_map(&mut bk).map_err(serde::de::Error::custom)).is_err());
            let mut raw = serde_json::to_value(&anchored).unwrap();
            raw["settings"]["symbol_scale"] = serde_json::json!(symbols);
            assert!(serde_json::from_value::<LoadedMap>(raw).and_then(|m| m.into_map(&mut bk).map_err(serde::de::Error::custom)).is_err());
        }
    }
}

/// R5 EX3: `MapSettings::distance` is additive content — absent in existing maps without changing
/// their bytes or hash, distinct in hash for any change to unit or scale, and validated on both
/// programmatic edits and serde reading.
#[test]
fn optional_map_distance_is_content_and_absence_preserves_legacy_bytes() {
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("\"distance\""), "absent distance writes no field");
    let again = reload(&legacy, &mut bk);
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), legacy.semantic_hash());

    let with_miles = legacy
        .with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu: 0.5 })), ..legacy.settings().clone() })
        .unwrap();
    let with_km = legacy
        .with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit: "km".into(), per_mu: 0.5 })), ..legacy.settings().clone() })
        .unwrap();
    let with_other_scale = legacy
        .with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu: 0.25 })), ..legacy.settings().clone() })
        .unwrap();
    let hashes = BTreeSet::from([legacy.semantic_hash(), with_miles.semantic_hash(), with_km.semantic_hash(), with_other_scale.semantic_hash()]);
    assert_eq!(hashes.len(), 4, "setting, unit and scale each hash apart");
    assert_eq!(reload(&with_miles, &mut bk).semantic_hash(), with_miles.semantic_hash());
    assert_eq!(reload(&with_miles, &mut bk).settings().distance, with_miles.settings().distance);
    let cleared = with_miles.with_settings(MapSettings { distance: None, ..with_miles.settings().clone() }).unwrap();
    assert_eq!(cleared.semantic_hash(), legacy.semantic_hash(), "clearing restores the legacy hash");

    // Boundary valid values: 24 multibyte characters, spaces inside, min and max per_mu.
    for (unit, per_mu) in [("days on foot".to_owned(), MapSettings::DISTANCE_PER_MU_MIN), ("里".repeat(24), MapSettings::DISTANCE_PER_MU_MAX)] {
        let valid =
            legacy.with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit, per_mu })), ..legacy.settings().clone() }).unwrap();
        assert_eq!(reload(&valid, &mut bk).settings().distance, valid.settings().distance);
    }

    // Bad units are refused both on edit and when read from JSON.
    let bad_units = [
        String::new(),
        "   ".into(),
        "a\nb".into(),
        "a\rb".into(),
        "a\tb".into(),
        "a\0b".into(),
        "miles\n".into(),
        "a\u{2028}b".into(),
        "a\u{2029}b".into(),
        "x".repeat(25),
        "里".repeat(25),
        "a".repeat(300),
    ];
    for unit in bad_units {
        assert!(
            legacy
                .with_settings(MapSettings {
                    distance: Some(std::sync::Arc::new(MapDistance { unit: unit.clone(), per_mu: 1.0 })),
                    ..legacy.settings().clone()
                })
                .is_err()
        );
        let mut raw = serde_json::to_value(&legacy).unwrap();
        raw["settings"]["distance"] = serde_json::json!({ "unit": unit, "per_mu": 1.0 });
        assert!(serde_json::from_value::<LoadedMap>(raw).and_then(|m| m.into_map(&mut bk).map_err(serde::de::Error::custom)).is_err());
    }

    // Bad numbers are refused both on edit and when read from JSON.
    for per_mu in [0.0, -1.0, 1e-7, 1e6 + 1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            legacy
                .with_settings(MapSettings { distance: Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu })), ..legacy.settings().clone() })
                .is_err()
        );
        if per_mu.is_finite() {
            let mut raw = serde_json::to_value(&legacy).unwrap();
            raw["settings"]["distance"] = serde_json::json!({ "unit": "miles", "per_mu": per_mu });
            assert!(serde_json::from_value::<LoadedMap>(raw).and_then(|m| m.into_map(&mut bk).map_err(serde::de::Error::custom)).is_err());
        }
    }
}

#[test]
fn optional_layer_and_group_sizes_preserve_legacy_content_and_multiply() {
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("size_multiplier"));
    let original = legacy.semantic_hash();
    let loaded: LoadedMap = serde_json::from_slice(&bytes).unwrap();
    let again = loaded.into_map(&mut bk).unwrap();
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), original);
    let (map, group) = legacy.with_new_node(CoreKind::WorldTerrain, None, "Group", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::WorldTerrain, Some(group), "Layer", false, &mut bk).unwrap();
    let before = map.semantic_hash();
    let base = map.effective_scale(layer, false);
    let map = map.with_node_size_multiplier(layer, Some(2.0)).unwrap();
    assert_ne!(map.semantic_hash(), before);
    let wide = map.effective_scale(layer, false);
    assert!(wide > base);
    let map = map.with_node_size_multiplier(group, Some(3.0)).unwrap();
    assert!(map.effective_scale(layer, false) > wide);
    assert_eq!(reload(&map, &mut bk).semantic_hash(), map.semantic_hash());
    for id in [layer, group] {
        for scale in [0.0, 0.099, 10.01, f64::NAN, f64::INFINITY] {
            assert!(map.with_node_size_multiplier(id, Some(scale)).is_err());
        }
    }
}

#[test]
fn point_label_turns_are_additive_content_and_survive_reopening() {
    let mut bk = Bookkeeping::default();
    let (map, id) = world(&mut bk).with_new_object(CoreKind::WorldNames, None, crate::label(false), &mut bk).unwrap();
    let bytes = serde_json::to_vec(&map).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("rotation"), "an old point label gains no serialized field");
    let before = map.semantic_hash();
    let mut content = map.object(id).unwrap().content().clone();
    let Payload::Label(label) = &mut content.payload else { panic!() };
    label.overrides.rotation = (fantasymapcraft_doc::object::ROTATION_STEPS / 4) as u16;
    let turned = map.with_object(id, content, &mut bk).unwrap();
    assert_ne!(turned.semantic_hash(), before);
    assert_eq!(reload(&turned, &mut bk).semantic_hash(), turned.semantic_hash());
    let mut content = turned.object(id).unwrap().content().clone();
    let Payload::Label(label) = &mut content.payload else { panic!() };
    label.overrides.rotation = 0;
    let reset = turned.with_object(id, content, &mut bk).unwrap();
    assert_eq!(reset.semantic_hash(), before, "no zero-turn hash extension");
    assert_eq!(serde_json::to_vec(&reset).unwrap(), bytes);
}

#[test]
fn optional_paper_marks_are_content_and_absence_preserves_legacy_bytes() {
    // D240: a map that has set no paper marks writes no field and keeps its exact hash; each place
    // and visibility hashes apart and survives reopening; clearing restores the legacy hash.
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("paper_marks"), "absent marks write no field");
    let again = reload(&legacy, &mut bk);
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), legacy.semantic_hash());
    assert_eq!(legacy.settings().paper_marks(), fantasymapcraft_doc::PaperMarks::DEFAULT);
    let with = |over_all, visible| {
        legacy.with_settings(MapSettings { paper_marks: Some(fantasymapcraft_doc::PaperMarks { over_all, visible }), ..legacy.settings().clone() }).unwrap()
    };
    let (over, hidden) = (with(true, true), with(false, false));
    let hashes = BTreeSet::from([legacy.semantic_hash(), over.semantic_hash(), hidden.semantic_hash()]);
    assert_eq!(hashes.len(), 3, "place and visibility each hash apart");
    for map in [&over, &hidden] {
        let back = reload(map, &mut bk);
        assert_eq!((back.semantic_hash(), back.settings().paper_marks), (map.semantic_hash(), map.settings().paper_marks));
    }
    let cleared = over.with_settings(MapSettings { paper_marks: None, ..over.settings().clone() }).unwrap();
    assert_eq!(cleared.semantic_hash(), legacy.semantic_hash(), "clearing restores the legacy hash");
}

#[test]
fn own_colours_are_content_and_bad_lists_are_refused_on_load() {
    // #787: a map with no colours of its own writes no field and keeps its exact hash; a name, a
    // value and the order each hash apart and survive reopening; a list past its bounds, a
    // repeated name (whatever its case) or an empty name is refused when read.
    let mut bk = Bookkeeping::default();
    let legacy = world(&mut bk);
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("\"colours\":[{\"name\""), "absent colours write no field");
    let own = |list: &[(&str, [u8; 3])]| {
        let colours = list.iter().map(|(name, rgb)| fantasymapcraft_doc::OwnColour { name: (*name).into(), rgb: *rgb }).collect();
        legacy.with_settings(MapSettings { colours: Some(std::sync::Arc::new(colours)), ..legacy.settings().clone() })
    };
    let maps = [
        own(&[("Moss", [1, 2, 3])]).unwrap(),
        own(&[("Lichen", [1, 2, 3])]).unwrap(),
        own(&[("Moss", [1, 2, 4])]).unwrap(),
        own(&[("Moss", [1, 2, 3]), ("Ash", [9, 9, 9])]).unwrap(),
        own(&[("Ash", [9, 9, 9]), ("Moss", [1, 2, 3])]).unwrap(),
    ];
    let hashes: BTreeSet<_> = maps.iter().map(Map::semantic_hash).chain([legacy.semantic_hash()]).collect();
    assert_eq!(hashes.len(), maps.len() + 1, "name, value and order each hash apart");
    for map in &maps {
        let back = reload(map, &mut bk);
        assert_eq!((back.semantic_hash(), back.settings().own_colours()), (map.semantic_hash(), map.settings().own_colours()));
    }
    assert!(own(&[("Moss", [1, 2, 3]), (" moss ", [4, 5, 6])]).is_err(), "a repeated name");
    assert!(own(&[("  ", [1, 2, 3])]).is_err(), "an empty name");
    for hidden in ["Moss\u{200b}", "\u{202e}ssoM", "Mo\u{00ad}ss"] {
        assert!(own(&[(hidden, [1, 2, 3])]).is_err(), "a name that could pass for another: {hidden:?}");
    }
    let empty = own(&[]).unwrap();
    assert_eq!((empty.semantic_hash(), serde_json::to_vec(&empty).unwrap()), (legacy.semantic_hash(), bytes.clone()), "an empty list is none");
    let many: Vec<(String, [u8; 3])> = (0..=fantasymapcraft_doc::OwnColour::MAX).map(|i| (format!("c{i}"), [0, 0, 0])).collect();
    let many: Vec<(&str, [u8; 3])> = many.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    assert!(own(&many).is_err(), "past the most a map keeps");
    // The same refusals when a file says so.
    let mut json: serde_json::Value = serde_json::to_value(&maps[0]).unwrap();
    let first = json["settings"]["colours"][0].clone();
    json["settings"]["colours"] = serde_json::json!([first.clone(), first]);
    assert!(serde_json::from_value::<LoadedMap>(json).is_err(), "a repeated name in a file");
}

/// A key of places (R6 C8) is content: each of its fields changes the hash, and what it holds is
/// checked when the map is (a blank heading, a place twice in its order).
#[test]
fn every_field_of_a_key_of_places_changes_the_hash_and_a_bad_one_is_refused() {
    use fantasymapcraft_doc::{Decoration, PlaceKey};

    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    let key = PlaceKey { at: GridPoint::new(-4096, -4096), style: RefId::new("names.sea").unwrap(), title: None, order: Vec::new() };
    let content = |k: &PlaceKey| ObjectContent::new("Key", Payload::Decoration(Decoration::PlaceKey(k.clone())));
    let (map, id) = map.with_new_object(CoreKind::WorldFinish, None, content(&key), &mut bk).unwrap();
    let b = &mut bk;
    let mut with = |f: &dyn Fn(&mut PlaceKey)| {
        let mut k = key.clone();
        f(&mut k);
        map.with_object(id, content(&k), b)
    };
    let edits = [
        ("at", with(&|k| k.at.x += 1)),
        ("style", with(&|k| k.style = RefId::new("names.realm").unwrap())),
        ("a heading", with(&|k| k.title = Some("Key".into()))),
        ("another heading", with(&|k| k.title = Some("Places".into()))),
        ("an order", with(&|k| k.order = vec![area])),
        ("another order", with(&|k| k.order = vec![area, tree])),
        ("that order turned", with(&|k| k.order = vec![tree, area])),
    ];
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        let edited = edited.as_ref().unwrap();
        assert!(edited.validate().is_ok(), "{what}: valid");
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
    let mut bad_title = |t: &'static str| with(&move |k: &mut PlaceKey| k.title = Some(t.into()));
    for (what, bad) in
        [("a blank heading", bad_title("  ")), ("a heading with a bidirectional control", bad_title("Key\u{202e}")), ("a line break", bad_title("Ke\ny"))]
    {
        assert!(matches!(bad, Err(fantasymapcraft_doc::DocError::BadText { field: "key title" })), "{what}: {bad:?}");
    }
    let twice = with(&|k| k.order = vec![area, area]);
    assert!(matches!(twice, Err(fantasymapcraft_doc::DocError::OutOfRange { field: "key order" })), "a place twice: {twice:?}");
}

/// As every field above; and what a title box may not hold is refused.
#[test]
fn every_field_of_a_title_box_changes_the_hash_and_a_bad_one_is_refused() {
    use fantasymapcraft_doc::{Decoration, DocError, TitleBorder, TitleBox, TitleOutline};

    let outline = |width, colour| TitleOutline { width, colour };
    let mut bk = Bookkeeping::default();
    let (map, ..) = every_kind(&mut bk);
    let title = TitleBox {
        at: GridPoint::new(-4096, -4096),
        text: "Old Marches".into(),
        subtitle: None,
        style: RefId::new("names.sea").unwrap(),
        border: TitleBorder::Plain,
        drawn_as: None,
        size: None,
        weight: None,
        colour: None,
        outline: None,
        panel: None,
    };
    let content = |t: &TitleBox| ObjectContent::new("Title", Payload::Decoration(Decoration::Title(t.clone())));
    let (map, id) = map.with_new_object(CoreKind::WorldFinish, None, content(&title), &mut bk).unwrap();
    let b = &mut bk;
    let mut with = |f: &dyn Fn(&mut TitleBox)| {
        let mut t = title.clone();
        f(&mut t);
        map.with_object(id, content(&t), b)
    };
    let edits = [
        ("at", with(&|t| t.at.y += 1)),
        ("text", with(&|t| t.text = "Marches".into())),
        ("a subtitle", with(&|t| t.subtitle = Some("in the year 400".into()))),
        ("another subtitle", with(&|t| t.subtitle = Some("in the year 401".into()))),
        ("style", with(&|t| t.style = RefId::new("names.realm").unwrap())),
        ("double", with(&|t| t.border = TitleBorder::Double)),
        ("notched", with(&|t| t.border = TitleBorder::Notched)),
        ("banner", with(&|t| t.border = TitleBorder::Banner)),
        ("size", with(&|t| t.size = Some(2.0))),
        ("another size", with(&|t| t.size = Some(0.25))),
        ("bold letters", with(&|t| t.weight = Some(0.04))),
        ("their colour", with(&|t| t.colour = Some([240, 230, 200, 255]))),
        ("a panel in it", with(&|t| t.panel = Some([240, 230, 200, 255]))),
        ("an outline", with(&|t| t.outline = Some(outline(0.05, [30, 20, 10, 255])))),
        ("a wider one", with(&|t| t.outline = Some(outline(0.1, [30, 20, 10, 255])))),
        ("in another colour", with(&|t| t.outline = Some(outline(0.05, [30, 20, 11, 255])))),
    ];
    let mut seen = BTreeSet::from([map.semantic_hash()]);
    for (what, edited) in &edits {
        let edited = edited.as_ref().unwrap();
        assert!(edited.validate().is_ok(), "{what}: valid");
        assert!(seen.insert(edited.semantic_hash()), "{what} left the hash, or matched another edit's");
    }
    for bad in ["", "  ", "Old\nMarches", "Old\u{202e}Marches"] {
        assert!(matches!(with(&|t| t.text = bad.into()), Err(DocError::BadText { .. })), "{bad:?}");
        assert!(matches!(with(&|t| t.subtitle = Some(bad.into())), Err(DocError::BadText { .. })), "{bad:?} below it");
    }
    assert!(matches!(with(&|t| t.text = "a".repeat(257)), Err(DocError::TooLong { .. })));
    for bad in [1.0, 0.0, 9.0, f64::NAN] {
        assert!(with(&|t| t.size = Some(bad)).is_err(), "size {bad}");
    }
    for bad in [-0.1, 0.3, f64::NAN] {
        assert!(with(&|t| t.weight = Some(bad)).is_err(), "weight {bad}");
    }
    for bad in [0.0, 0.6, f64::NAN] {
        assert!(with(&|t| t.outline = Some(outline(bad, [0; 4]))).is_err(), "outline {bad}");
    }
}

/// Moved by any steps from one cell to another, in whatever direction, a travel grid is the same grid, and is written so.
#[test]
fn a_travel_grid_in_one_place_has_one_offset() {
    use fantasymapcraft_doc::{GridShape, TravelGrid};
    for shape in GridShape::ALL {
        for cell_mu in [60.0, 81.92, 7.0 / 3.0, 0.2501] {
            let grid = TravelGrid { shape, cell_mu, numbers: false, opacity: 45, offset_mu: None };
            let (columns, rows) = grid.apart();
            // From one column, and one row, to the next: of hexes, one of the two goes half a cell aside.
            let (aside, down) = match shape {
                GridShape::Square => (0.0, 0.0),
                GridShape::HexPointed => (columns / 2.0, 0.0),
                GridShape::HexFlat => (0.0, rows / 2.0),
            };
            // A program that writes one some other way is told, not taken at its word: less than a grid step, or a whole cell but for one.
            for other in [[0.0001, 0.0], [0.0, 1.5 / 1024.0], [(columns - 0.3) / 1024.0, 0.0], [0.0, (rows - 0.3) / 1024.0], [-0.0, 0.0625]] {
                assert!(TravelGrid { offset_mu: Some(other), ..grid }.validate().is_err(), "{shape:?} {cell_mu} {other:?}");
            }
            // Whole and all but whole steps either way, where rounding could take more than one turn to settle.
            for (x, y) in [(columns, rows), (columns - 0.5, rows / 2.0), (columns / 2.0, rows - 0.5), (columns - 1.0, rows - 1.0)] {
                for d in [-0.6, -0.4, 0.0, 0.4, 0.6] {
                    let one = grid.moved([(x + d) / 1024.0, (y + d) / 1024.0]);
                    assert!(one.validate().is_ok(), "{one:?}");
                }
            }
            for by in [[0.0, 0.0], [cell_mu * 0.3, cell_mu * 0.7], [0.05, 0.0]] {
                let one = grid.moved(by);
                assert!(one.validate().is_ok(), "{one:?}");
                assert_eq!(one, one.moved(one.offset_mu.unwrap_or_default()), "written again as it is");
                for (c, r) in [(1.0, 0.0), (0.0, 1.0), (-3.0, 2.0), (5.0, -7.0)] {
                    let step = [(c * columns + r * aside) / 1024.0, (r * rows + c * down) / 1024.0];
                    let other = grid.moved([by[0] + step[0], by[1] + step[1]]);
                    // To a grid step or two: a step of hexes is no whole number of them.
                    let (a, b) = (one.offset(), other.offset());
                    assert!((a.0 - b.0).abs() <= 2.0 && (a.1 - b.1).abs() <= 2.0, "{shape:?} {cell_mu} {by:?} {c} {r}: {a:?} {b:?}");
                }
            }
        }
    }
}

/// Whether a map's rocks have height on top is content, read back as it was; a map without it is written and hashed as before there was such a
/// thing, and anything but yes or no is refused.
#[test]
fn raised_rocks_are_content_and_absent_on_a_map_of_before() {
    let mut bk = Bookkeeping::default();
    let before = world(&mut bk);
    let text = |map: &fantasymapcraft_doc::Map| serde_json::to_string(map).unwrap();
    assert!(!text(&before).contains("raised_rocks") && !before.settings().raised_rocks);
    let with = |raised_rocks| before.with_settings(MapSettings { raised_rocks, ..before.settings().clone() }).unwrap();
    let raised = with(true);
    assert!(raised.semantic_hash() != before.semantic_hash() && with(false).semantic_hash() == before.semantic_hash());
    let back = reload(&raised, &mut bk);
    assert!(back.settings().raised_rocks && back.semantic_hash() == raised.semantic_hash());
    for bad in ["1", "null", "\"yes\"", "[true]", "{}"] {
        let broken = text(&raised).replace("\"raised_rocks\":true", &format!("\"raised_rocks\":{bad}"));
        assert!(serde_json::from_str::<fantasymapcraft_doc::LoadedMap>(&broken).is_err(), "{bad}");
    }
}

/// A travel grid is content, each of its fields apart; a map without one is written and hashed as
/// before there were any, and one with a size or an opacity no grid has is refused.
#[test]
fn every_field_of_a_travel_grid_changes_the_hash_and_a_bad_one_is_refused() {
    use fantasymapcraft_doc::{GridShape, TravelGrid};
    let mut bk = Bookkeeping::default();
    let without = world(&mut bk);
    assert!(!String::from_utf8_lossy(&serde_json::to_vec(&without).unwrap()).contains("travel_grid"), "an absent grid writes no field");
    let with = |grid| without.with_settings(MapSettings { travel_grid: grid, ..without.settings().clone() });
    let grid = TravelGrid { shape: GridShape::HexPointed, cell_mu: 60.0, numbers: false, opacity: 45, offset_mu: None };
    let changed = [
        grid,
        TravelGrid { shape: GridShape::HexFlat, ..grid },
        TravelGrid { shape: GridShape::Square, ..grid },
        TravelGrid { cell_mu: 61.0, ..grid },
        TravelGrid { numbers: true, ..grid },
        TravelGrid { opacity: 46, ..grid },
        TravelGrid { offset_mu: Some([20.0, 0.0]), ..grid },
        TravelGrid { offset_mu: Some([0.0, 20.0]), ..grid },
    ];
    let mut hashes = BTreeSet::from([without.semantic_hash()]);
    for grid in changed {
        let map = with(Some(grid)).unwrap();
        hashes.insert(map.semantic_hash());
        let back = reload(&map, &mut bk);
        assert_eq!((back.semantic_hash(), back.settings().travel_grid), (map.semantic_hash(), Some(grid)));
    }
    assert_eq!(hashes.len(), changed.len() + 1);
    assert_eq!(with(None).unwrap().semantic_hash(), without.semantic_hash());
    for bad in
        [TravelGrid { cell_mu: 0.0, ..grid }, TravelGrid { cell_mu: f64::NAN, ..grid }, TravelGrid { opacity: 0, ..grid }, TravelGrid { opacity: 101, ..grid }]
    {
        assert!(with(Some(bad)).is_err(), "{bad:?}");
    }
    // An offset is written in one way: none for none, and never as much as a step of the grid, of whatever shape.
    for shape in GridShape::ALL {
        let grid = TravelGrid { shape, ..grid };
        let (columns, rows) = grid.apart();
        for by in [[0.0, 0.0], [-1.0, 5.0], [5.0, -0.0], [columns / 1024.0, 0.0], [0.0, rows / 1024.0], [f64::NAN, 1.0], [f64::INFINITY, 1.0]] {
            assert!(with(Some(TravelGrid { offset_mu: Some(by), ..grid })).is_err(), "{shape:?} {by:?}");
        }
    }
}

/// D330: a roll says that the whole map lies beside it or says nothing: a sheet from before there was a choice is written and read as it
/// was, and `false` is refused, so one sheet is written one way.
#[test]
fn a_roll_beside_the_whole_map_is_written_one_way() {
    let into = r#"{"turns":1.0,"looseness":0.5,"taper":0.0,"skew":0.0,"waviness":0.1,"edges":{"top":true,"bottom":false,"left":false,"right":false},"corner_curl":0.2,"end_flare":[0.1,0.3],"seed":"1"}"#;
    let mut value: serde_json::Value = serde_json::from_str(into).unwrap();
    value["seed"] = serde_json::to_value(fantasymapcraft_base::Seed(1)).unwrap();
    let read = |v: &serde_json::Value| serde_json::from_value::<RollSurface>(v.clone());
    let surface = read(&value).unwrap();
    assert!(!surface.whole_map);
    assert_eq!(serde_json::to_value(&surface).unwrap(), value, "nothing is said of it");
    value["whole_map"] = true.into();
    assert_eq!(serde_json::to_value(read(&value).unwrap()).unwrap(), value);
    value["whole_map"] = false.into();
    assert!(read(&value).is_err());
}

/// Absent references preserve old JSON and hashes; references cannot outlive their pack entry.
#[test]
fn title_border_references_survive_and_require_a_listed_pack() {
    use fantasymapcraft_doc::{Decoration, DocError, LoadedMap, PackItemRef, TitleBox};
    let mut bk = Bookkeeping::default();
    let (map, ..) = every_kind(&mut bk);
    let map = map
        .with_look(
            Default::default(),
            vec![fantasymapcraft_doc::PackRef { id: RefId::new("tests.borders").unwrap(), version: 1, content_hash: [7; 32], name: Some("Borders".into()) }],
        )
        .unwrap();
    let legacy = r#"{"at":[0,0],"text":"Marches","style":"names.sea","border":"plain"}"#;
    let mut title: TitleBox = serde_json::from_str(legacy).unwrap();
    assert_eq!(serde_json::to_string(&title).unwrap(), legacy);
    let content = |t: &TitleBox| ObjectContent::new("Title", Payload::Decoration(Decoration::Title(t.clone())));
    let (old, id) = map.with_new_object(CoreKind::WorldFinish, None, content(&title), &mut bk).unwrap();
    let bytes = serde_json::to_vec(&old).unwrap();
    let reopened: LoadedMap = serde_json::from_slice(&bytes).unwrap();
    let reopened = reopened.into_map(&mut bk).unwrap();
    assert_eq!(reopened.semantic_hash(), old.semantic_hash());
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
    title.drawn_as = Some(PackItemRef { pack: map.packs()[0].id.clone(), id: RefId::new("braided").unwrap() });
    let edited = old.with_object(id, content(&title), &mut bk).unwrap();
    assert_ne!(edited.semantic_hash(), old.semantic_hash());
    let changed = edited.semantic_hash();
    title.drawn_as.as_mut().unwrap().id = RefId::new("leaves").unwrap();
    assert_ne!(old.with_object(id, content(&title), &mut bk).unwrap().semantic_hash(), changed);
    let reopened: LoadedMap = serde_json::from_slice(&serde_json::to_vec(&edited).unwrap()).unwrap();
    let reopened = reopened.into_map(&mut bk).unwrap();
    assert_eq!(reopened.semantic_hash(), changed);
    assert_eq!(reopened.object(id).unwrap().payload(), edited.object(id).unwrap().payload());
    assert!(matches!(edited.with_look(Default::default(), vec![]), Err(DocError::BorderPack { .. })));
    // Put back, one or several at once, as undo and a journal do, into a map that has let go of the pack.
    let (layer, at) = (old.layer(CoreKind::WorldFinish).unwrap().insert_into, 0);
    let bare = old.without_object(id).unwrap().with_look(Default::default(), vec![]).unwrap();
    assert!(matches!(bare.with_object_restored(layer, at, id, content(&title), &mut bk), Err(DocError::BorderPack { .. })));
    let two = ["one", "another"].map(|_| (at, bk.ids.allocate().unwrap(), content(&title)));
    assert!(matches!(bare.with_objects_restored(layer, two.to_vec(), &mut bk), Err(DocError::BorderPack { .. })));
    title.drawn_as.as_mut().unwrap().pack = RefId::new("absent.pack").unwrap();
    assert!(matches!(old.with_object(id, content(&title), &mut bk), Err(DocError::BorderPack { .. })));
    assert!(matches!(map.with_new_object(CoreKind::WorldFinish, None, content(&title), &mut bk), Err(DocError::BorderPack { .. })));
    let mut invalid = serde_json::to_value(&edited).unwrap();
    invalid["packs"] = serde_json::json!([]);
    assert!(serde_json::from_value::<LoadedMap>(invalid).is_err());
}
