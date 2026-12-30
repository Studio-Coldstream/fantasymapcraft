//! R5 DM2's payloads (lines, labels, realms, decorations): where they may go, the values every
//! route refuses, reading against their budgets, and locks (D54).

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_doc::label::{MAX_CURVE_POINTS, MAX_LABEL_TEXT};
use fantasymapcraft_doc::line::MAX_LINE_STEPS;
use fantasymapcraft_doc::realm::MAX_REALM_VERTICES;
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DashPattern, Decoration, DocError, LabelAnchor, LayerTarget, LineShape, LoadedMap, Map, MapKind, ObjectContent, Payload,
    PayloadKind, Realm, RiverBridge, RiverPreset, RoadBridges, RouteClass, RouteStyle, StepJunction,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use serde_json::{Value, json};

use crate::{crossroads, decorations, every_kind, junction, label, realm, river, road, world};

const KINDS: [PayloadKind; 4] = [PayloadKind::Line, PayloadKind::Label, PayloadKind::Realm, PayloadKind::Decoration];

fn read(v: &Value) -> Result<LoadedMap, serde_json::Error> {
    serde_json::from_value(v.clone())
}

/// The first object of `kind` in `map`.
fn first(map: &Map, kind: PayloadKind) -> ObjectId {
    map.objects().iter().find(|o| o.payload().kind() == kind).map(|o| o.id()).unwrap()
}

/// One object of each kind, and the core layer it is in.
fn one_of_each(map: &Map) -> [(PayloadKind, ObjectId, CoreKind); 4] {
    let core = |id: ObjectId| map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).unwrap().kind;
    KINDS.map(|k| {
        let id = first(map, k);
        (k, id, core(id))
    })
}

#[test]
fn lines_labels_realms_and_decorations_go_only_where_their_core_layer_takes_them() {
    let mut bk = Bookkeeping::default();
    let (map, _, _) = every_kind(&mut bk);
    let v = serde_json::to_value(&map).unwrap();
    for (kind, id, home) in one_of_each(&map) {
        let content = map.object(id).unwrap().content().clone();
        for &core in map.kind().core_kinds() {
            // Unlocked first: the paper layer starts locked.
            let added = map.with_locked(LayerTarget::Core(core), false).unwrap().with_new_object(core, None, content.clone(), &mut bk);
            assert_eq!(added.is_ok(), core.accepts(kind), "{} into {}: {:?}", kind.english(), core.id(), added.err());
            if let Err(e) = added {
                assert!(matches!(e, DocError::Refused { .. }), "{e:?}");
                // Nor is one read into a layer that refuses it.
                let mut bad = v.clone();
                let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(id.raw())).unwrap();
                bad["objects"][at]["layer"] = serde_json::to_value(map.layer(core).unwrap().insert_into).unwrap();
                assert!(read(&bad).is_err(), "{} read into {}", kind.english(), core.id());
            }
        }
        assert!(home.accepts(kind));
    }
    // Each kind has a home on World maps.
    assert!(KINDS.iter().all(|&k| map.kind().core_kinds().iter().any(|c| c.accepts(k))));
}

/// Applies `f` to a copy of the payload of object `id`.
fn edited(map: &Map, id: ObjectId, f: &dyn Fn(&mut Payload)) -> ObjectContent {
    let mut c = map.object(id).unwrap().content().clone();
    f(&mut c.payload);
    c
}

#[test]
fn line_label_realm_and_decoration_values_out_of_range_are_refused_on_every_route() {
    let mut bk = Bookkeeping::default();
    let (map, _, _) = every_kind(&mut bk);
    let [(_, line, _), (_, name, _), (_, kingdom, _), _] = one_of_each(&map);
    let bar = map.objects().iter().find(|o| matches!(o.payload(), Payload::Decoration(Decoration::ScaleBar(_)))).unwrap().id();
    let frame = map.objects().iter().find(|o| matches!(o.payload(), Payload::Decoration(Decoration::Frame(_)))).unwrap().id();
    let far = Limits::default().max_extent_quanta() + 1;
    macro_rules! on {
        ($id:expr, $pat:pat => $body:expr) => {
            (
                $id,
                edited(&map, $id, &|p| {
                    if let $pat = p {
                        $body;
                    }
                }),
            )
        };
    }
    let river = |f: fn(&mut RiverPreset)| {
        edited(&map, line, &move |p| {
            if let Payload::Line(l) = p
                && let LineShape::River { preset, .. } = &mut l.shape
            {
                f(preset)
            }
        })
    };
    // A road's, on the line's own steps.
    let bridged = |size, over: &[(ObjectId, f64)]| {
        let over: Vec<_> = over.iter().map(|&(river, size)| RiverBridge { river, size }).collect();
        on!(line, Payload::Line(l) => {
            l.shape = LineShape::Route { curve: None, class: RouteClass::Road, style: RouteStyle { casing_mu: 1.0, fill_mu: 0.5, dash: None } };
            l.bridges = Some(RoadBridges { size, over: over.clone() });
        })
    };
    let corner = |size| fantasymapcraft_doc::FrameCorners {
        slot: fantasymapcraft_doc::RefId::new("ornament.corner").unwrap(),
        variant_seed: fantasymapcraft_base::Seed(0),
        size: Some(size),
    };
    let cases: Vec<(&str, (ObjectId, ObjectContent))> = vec![
        ("one step", on!(line, Payload::Line(l) => l.steps.truncate(1))),
        ("steps all on one point", on!(line, Payload::Line(l) => l.steps = vec![l.steps[0]; 3])),
        ("a step outside the limits", on!(line, Payload::Line(l) => l.steps[1].x = far)),
        ("a negative amplitude", (line, river(|r| r.amplitude_mu = -1.0))),
        ("a wavelength too short", (line, river(|r| r.wavelength_mu = 0.5))),
        ("a mouth too wide", (line, river(|r| r.mouth_width_mu = 1e9))),
        ("a taper over 1", (line, river(|r| r.taper = 1.5))),
        ("jaggedness not a number", (line, river(|r| r.jaggedness = f64::NAN))),
        ("irregularity not a number", (line, river(|r| r.irregularity = f64::NAN))),
        ("irregularity over 1", (line, river(|r| r.irregularity = 1.5))),
        ("banks too thin to draw", (line, river(|r| r.bank_mu = Some(0.001)))),
        ("bridges of a river", on!(line, Payload::Line(l) => l.bridges = Some(RoadBridges { size: Some(2.0), over: vec![] }))),
        ("a bridge too large", bridged(Some(9.0), &[])),
        ("bridges that say nothing", bridged(None, &[])),
        ("a river's bridges twice", bridged(None, &[(name, 2.0), (name, 3.0)])),
        ("recipe version 0", on!(line, Payload::Line(l) => if let LineShape::River { recipe_version, .. } = &mut l.shape { *recipe_version = 0 })),
        ("irregularity under recipe 1", on!(line, Payload::Line(l) => if let LineShape::River { recipe_version, .. } = &mut l.shape { *recipe_version = 1 })),
        (
            "a casing too thin to draw",
            on!(line, Payload::Line(l) => l.shape = LineShape::Route { curve: None, class: RouteClass::Trail, style: RouteStyle { casing_mu: 0.001, fill_mu: 0.0, dash: None } }),
        ),
        (
            "a dash gap of 0",
            on!(line, Payload::Line(l) => l.shape = LineShape::Route { curve: None, class: RouteClass::SeaRoute, style: RouteStyle { casing_mu: 0.0, fill_mu: 0.0, dash: Some(DashPattern { width_mu: 0.3, on_mu: 1.0, off_mu: 0.0 }) } }),
        ),
        ("no text", on!(name, Payload::Label(l) => l.text.clear())),
        ("a control character", on!(name, Payload::Label(l) => l.text.push('\u{7}'))),
        ("a text past the cap", on!(name, Payload::Label(l) => l.text = "a".repeat(MAX_LABEL_TEXT as usize + 1))),
        ("a point outside the limits", on!(name, Payload::Label(l) => l.anchor = LabelAnchor::Point(GridPoint::new(0, far)))),
        ("a curve of one point", on!(name, Payload::Label(l) => l.anchor = LabelAnchor::Curve(vec![GridPoint::new(0, 0)]))),
        ("a size too small", on!(name, Payload::Label(l) => l.overrides.size_scale = Some(0.0))),
        ("letters too heavy", on!(name, Payload::Label(l) => l.overrides.weight = Some(0.3))),
        ("a halo of no width", on!(name, Payload::Label(l) => l.overrides.halo = Some(0.0))),
        ("a coloured halo and none", on!(name, Payload::Label(l) => (l.overrides.halo_colour, l.overrides.bare) = (Some([0; 4]), true))),
        ("a halo and none", on!(name, Payload::Label(l) => (l.overrides.halo, l.overrides.bare) = (Some(0.1), true))),
        ("letter spacing too wide", on!(name, Payload::Label(l) => l.overrides.letter_spacing = Some(9.0))),
        ("an offset not finite", on!(name, Payload::Label(l) => l.overrides.offset_mu = f64::INFINITY)),
        ("an empty realm", on!(kingdom, Payload::Realm(r) => r.intent = MultiPolygon::default())),
        ("a scale bar of no length", on!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.length_mu = 0.0)),
        ("a scale bar of no divisions", on!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.divisions = 0)),
        ("a scale bar outside the limits", on!(bar, Payload::Decoration(Decoration::ScaleBar(s)) => s.at.y = -far)),
        ("a frame inset below 0", on!(frame, Payload::Decoration(Decoration::Frame(f)) => f.inset_mu = -1.0)),
        ("a frame of no thickness", on!(frame, Payload::Decoration(Decoration::Frame(f)) => f.thickness = Some(0.0))),
        ("a frame said to be as thick as it is made", on!(frame, Payload::Decoration(Decoration::Frame(f)) => f.thickness = Some(1.0))),
        ("a corner said to be as large as it is", on!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(corner(1.0)))),
        ("a corner too large", on!(frame, Payload::Decoration(Decoration::Frame(f)) => f.corners = Some(corner(2.5)))),
    ];
    let v = serde_json::to_value(&map).unwrap();
    for (what, (id, c)) in cases {
        assert_ne!(&c, map.object(id).unwrap().content(), "{what}: the case changes nothing");
        assert!(map.with_object(id, c.clone(), &mut bk).is_err(), "{what}: edited in");
        let mut bad = v.clone();
        let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(id.raw())).unwrap();
        bad["objects"][at]["content"] = serde_json::to_value(&c).unwrap();
        assert!(read(&bad).is_err(), "{what}: read in");
    }
    assert!(read(&v).is_ok(), "the map itself reads");
}

#[test]
fn steps_curves_and_realm_shapes_past_their_budget_are_refused_while_read() {
    // A list one point past its cap: the point past it would not even parse, so a refusal that
    // names the cap shows the read stopped there.
    let past = |max: u64| Value::Array((0..=max).map(|i| if i < max { json!([i, 0]) } else { json!([0, "x"]) }).collect());
    let line = match river(0, None).payload {
        Payload::Line(l) => l,
        _ => unreachable!(),
    };
    let mut v = serde_json::to_value(&line).unwrap();
    v["steps"] = past(MAX_LINE_STEPS);
    let err = serde_json::from_value::<fantasymapcraft_doc::Line>(v).unwrap_err().to_string();
    assert!(err.contains("line steps") && !err.contains("invalid type"), "{err}");

    let name = match label(true).payload {
        Payload::Label(l) => l,
        _ => unreachable!(),
    };
    let mut v = serde_json::to_value(&name).unwrap();
    v["anchor"]["curve"] = past(MAX_CURVE_POINTS);
    let err = serde_json::from_value::<fantasymapcraft_doc::Label>(v).unwrap_err().to_string();
    assert!(err.contains("label curve") && !err.contains("invalid type"), "{err}");

    let kingdom = match realm(0, 4096, None).payload {
        Payload::Realm(r) => r,
        _ => unreachable!(),
    };
    let mut v = serde_json::to_value(&kingdom).unwrap();
    v["intent"] = json!([{ "outer": past(MAX_REALM_VERTICES) }]);
    let err = serde_json::from_value::<Realm>(v).unwrap_err().to_string();
    assert!(err.contains("region vertices") && !err.contains("invalid type"), "{err}");
    // Within the budget, a realm of many vertices reads.
    let ring =
        Ring::new((0..1024i64).map(|i| GridPoint::new(i * 4, if i % 2 == 0 { 0 } else { 3 })).chain([GridPoint::new(0, 4096)]), &Limits::default()).unwrap();
    let big = Realm { intent: MultiPolygon::new([Polygon::new(ring, [])]), ..kingdom };
    assert!(serde_json::from_value::<Realm>(serde_json::to_value(&big).unwrap()).is_ok());
}

#[test]
fn lines_labels_realms_and_decorations_are_refused_under_any_lock() {
    let mut bk = Bookkeeping::default();
    let mut map = world(&mut bk);
    let [compass, ..] = decorations();
    let contents = [
        (CoreKind::WorldWater, river(0, None)),
        (CoreKind::WorldNames, label(true)),
        (CoreKind::WorldRealms, realm(0, 4096, None)),
        (CoreKind::WorldFinish, compass),
    ];
    let mut placed = Vec::new();
    for (core, content) in contents {
        // Each in a user layer inside a group, so the node, the group and the core layer can each lock it.
        let (m, group) = map.with_new_node(core, None, "Group", true, &mut bk).unwrap();
        let (m, layer) = m.with_new_node(core, Some(group), "Layer", false, &mut bk).unwrap();
        let (m, id) = m.with_new_object(core, Some(layer), content.clone(), &mut bk).unwrap();
        map = m;
        placed.push((core, group, layer, id, content));
    }
    let road = road(ObjectId::from_raw(1).unwrap());
    for (core, group, layer, id, content) in placed {
        let changed = match &content.payload {
            Payload::Line(_) => road.clone(),
            _ => ObjectContent { name: "Changed".into(), ..content.clone() },
        };
        let edits = |m: &Map, bk: &mut Bookkeeping| {
            [
                m.with_new_object(core, Some(layer), content.clone(), bk).map(|_| ()),
                m.with_object(id, changed.clone(), bk).map(|_| ()),
                m.without_object(id).map(|_| ()),
            ]
        };
        assert!(edits(&map, &mut bk).iter().all(Result::is_ok), "{}: unlocked, every edit applies", core.id());
        for target in [LayerTarget::Node(layer), LayerTarget::Node(group), LayerTarget::Core(core)] {
            let locked = map.with_locked(target, true).unwrap();
            for refused in edits(&locked, &mut bk) {
                assert!(matches!(refused, Err(DocError::Locked { .. })), "{} under {target:?}: {refused:?}", core.id());
            }
        }
        // A locked object refuses every edit but unlocking it.
        let locked = map.with_object(id, ObjectContent { locked: true, ..content.clone() }, &mut bk).unwrap();
        assert!(matches!(locked.with_object(id, ObjectContent { locked: true, ..changed.clone() }, &mut bk), Err(DocError::Locked { .. })));
        assert!(matches!(locked.without_object(id), Err(DocError::Locked { .. })));
    }
}

#[test]
fn rivers_stored_before_recipes_and_irregularity_load_as_recipe_1_without_irregularity() {
    // The map as written before R5 LI1b: its river with neither field.
    let mut bk = Bookkeeping::default();
    let (map, _, _) = every_kind(&mut bk);
    let line = first(&map, PayloadKind::Line);
    let mut v = serde_json::to_value(&map).unwrap();
    let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(line.raw())).unwrap();
    let river = &mut v["objects"][at]["content"]["payload"]["line"]["shape"]["river"];
    assert!(river["recipe_version"].is_u64() && river["preset"]["irregularity"].is_f64(), "the map writes both fields: {river}");
    river.as_object_mut().unwrap().remove("recipe_version");
    river["preset"].as_object_mut().unwrap().remove("irregularity");
    let loaded = read(&v).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    let Payload::Line(l) = loaded.object(line).unwrap().payload() else { panic!("not a line") };
    let LineShape::River { preset, recipe_version, .. } = &l.shape else { panic!("not a river") };
    assert_eq!((*recipe_version, preset.irregularity), (1, 0.0));
    // A field no version wrote is still refused.
    v["objects"][at]["content"]["payload"]["line"]["shape"]["river"]["preset"]["wobble"] = json!(0.5);
    assert!(read(&v).is_err(), "an unknown field was read");
}

/// The hex BLAKE3 of `bytes`.
fn digest(bytes: &[u8]) -> String {
    fantasymapcraft_base::blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Junctions are additive (R5 LI5a): a map, and every object's content as a journal patch carries
/// it, written before them reads and writes back to the same bytes and the same semantic hash. The
/// digests were recorded before junctions were added: exact values, as a byte compatibility
/// contract is (a departure from rule 28, like `format`'s patch digests).
#[test]
fn maps_and_patches_from_before_junctions_round_trip_byte_for_byte_with_the_same_hash() {
    let mut bk = Bookkeeping::default();
    let (map, _, _) = every_kind(&mut bk);
    let bytes = serde_json::to_vec(&map).unwrap();
    let contents: Vec<u8> = map.objects().iter().flat_map(|o| serde_json::to_vec(o.content()).unwrap()).collect();
    assert_eq!(digest(&crate::as_before(&bytes)), "ebd65cdc2cc1aa79e77f3c441018025e38bdf1ffc6e119366081e4cf73d53681");
    assert_eq!(digest(&contents), "d55567de0a19e75f6b234a280fe4ed496a9a6ea2e6d77407e5d4aa5020d4b4ed");
    assert_eq!(map.semantic_hash().to_string(), "e931b4636cd4fd41ecfcdd63f367bea027a92b43b9bff1c812fc1174e0520e9e");
    let again = read(&serde_json::from_slice(&bytes).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes, "the map writes back to its bytes");
    assert_eq!(again.semantic_hash(), map.semantic_hash());
    for o in map.objects().iter() {
        let written = serde_json::to_vec(o.content()).unwrap();
        let back: ObjectContent = serde_json::from_slice(&written).unwrap();
        assert_eq!(serde_json::to_vec(&back).unwrap(), written, "object {} writes back to its bytes", o.id());
    }
}

#[test]
fn junctions_go_only_where_routes_go_and_rivers_name_none() {
    let mut bk = Bookkeeping::default();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let map = crate::full_map(kind, &mut bk);
        for &core in kind.core_kinds() {
            let open = map.with_locked(LayerTarget::Core(core), false).unwrap();
            let added = open.with_new_object(core, None, junction(0, 0), &mut bk);
            assert_eq!(added.is_ok(), core.takes_routes(), "a junction into {}: {:?}", core.id(), added.err());
            // A layer that takes them takes routes.
            assert!(!core.takes_routes() || core.accepts(PayloadKind::Line));
        }
    }
    // Nor is one read into a layer that refuses it.
    let (map, j, _, _) = crossroads(&mut bk);
    let mut v = serde_json::to_value(&map).unwrap();
    let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(j.raw())).unwrap();
    v["objects"][at]["layer"] = serde_json::to_value(map.layer(CoreKind::WorldTerrain).unwrap().insert_into).unwrap();
    assert!(read(&v).is_err(), "a junction read into the terrain layer");
    // A river names no junction, by an edit or when read.
    let river_id = map.with_new_object(CoreKind::WorldWater, None, river(0, None), &mut bk).unwrap();
    let (with_river, river_id) = river_id;
    let mut tagged = with_river.object(river_id).unwrap().content().clone();
    if let Payload::Line(l) = &mut tagged.payload {
        l.junctions = vec![StepJunction { step: 0, node: j }];
    }
    assert!(matches!(with_river.with_object(river_id, tagged.clone(), &mut bk), Err(DocError::OutOfRange { field: "river junctions" })));
    let mut v = serde_json::to_value(&with_river).unwrap();
    let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(river_id.raw())).unwrap();
    v["objects"][at]["content"] = serde_json::to_value(&tagged).unwrap();
    assert!(read(&v).is_err(), "a river naming a junction was read");
}

#[test]
fn junction_steps_past_the_line_or_out_of_order_are_refused_on_every_route() {
    let mut bk = Bookkeeping::default();
    let (map, j, end, through) = crossroads(&mut bk);
    let far = Limits::default().max_extent_quanta() + 1;
    let tags = |id: ObjectId, tags: Vec<(u32, ObjectId)>| {
        let mut c = map.object(id).unwrap().content().clone();
        if let Payload::Line(l) = &mut c.payload {
            l.junctions = tags.into_iter().map(|(step, node)| StepJunction { step, node }).collect();
        }
        c
    };
    let cases: Vec<(&str, ObjectId, ObjectContent)> = vec![
        ("a step past the line", end, tags(end, vec![(2, j)])),
        ("steps out of order", through, tags(through, vec![(2, j), (1, j)])),
        ("one step twice", through, tags(through, vec![(1, j), (1, j)])),
        ("a junction outside the limits", j, junction(far, 0)),
    ];
    let v = serde_json::to_value(&map).unwrap();
    for (what, id, c) in cases {
        assert!(map.with_object(id, c.clone(), &mut bk).is_err(), "{what}: edited in");
        let core = map.layers().iter().find(|l| l.nodes.iter().any(|n| n.objects().contains(&id))).unwrap().kind;
        assert!(map.with_new_object(core, None, c.clone(), &mut bk).is_err(), "{what}: added");
        let mut bad = v.clone();
        let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(id.raw())).unwrap();
        bad["objects"][at]["content"] = serde_json::to_value(&c).unwrap();
        assert!(read(&bad).is_err(), "{what}: read in");
    }
    // A list one past the steps' cap stops reading there; an unknown field is refused.
    let mut bad = v.clone();
    let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(end.raw())).unwrap();
    let past: Vec<Value> = (0..=MAX_LINE_STEPS).map(|i| if i < MAX_LINE_STEPS { json!({"step": i, "node": j.raw()}) } else { json!("x") }).collect();
    bad["objects"][at]["content"]["payload"]["line"]["junctions"] = Value::Array(past);
    let err = read(&bad).unwrap_err().to_string();
    assert!(err.contains("line junctions") && !err.contains("invalid type"), "{err}");
    let mut bad = v.clone();
    bad["objects"][at]["content"]["payload"]["line"]["junctions"][0]["arm"] = json!(1);
    assert!(read(&bad).is_err(), "an unknown field was read");
    assert!(read(&v).is_ok(), "the map itself reads");
}

#[test]
fn a_routes_optional_curve_is_content_and_absence_stays_straight() {
    use fantasymapcraft_doc::RouteCurve;
    let mut bk = Bookkeeping::default();
    let (map, ids, _) = every_kind(&mut bk);
    let _ = ids;
    let object = map.objects().iter().find(|o| matches!(o.payload(), Payload::Line(l) if matches!(l.shape, LineShape::Route { .. }))).unwrap();
    let legacy_bytes = serde_json::to_vec(object.content()).unwrap();
    assert!(!String::from_utf8_lossy(&legacy_bytes).contains("\"curve\""));
    let old: ObjectContent = serde_json::from_slice(&legacy_bytes).unwrap();
    assert!(matches!(&old.payload, Payload::Line(l) if matches!(l.shape, LineShape::Route { curve: None, .. })));
    assert_eq!(serde_json::to_vec(&old).unwrap(), legacy_bytes);
    let mut hashes = vec![map.semantic_hash()];
    for curve in [RouteCurve::Smooth, RouteCurve::Straight] {
        let mut content = old.clone();
        let Payload::Line(l) = &mut content.payload else { panic!() };
        let LineShape::Route { curve: field, .. } = &mut l.shape else { panic!() };
        *field = Some(curve);
        let updated = map.with_object(object.id(), content, &mut bk).unwrap();
        let bytes = serde_json::to_vec(&updated).unwrap();
        let loaded = read(&serde_json::from_slice(&bytes).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
        assert_eq!(loaded.semantic_hash(), updated.semantic_hash());
        assert_eq!(serde_json::to_vec(&loaded).unwrap(), bytes);
        assert!(!hashes.contains(&updated.semantic_hash()), "absence and both explicit choices are distinct content");
        hashes.push(updated.semantic_hash());
    }
}
