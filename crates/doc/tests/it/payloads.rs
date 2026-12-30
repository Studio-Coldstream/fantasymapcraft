//! R5's payloads (placed symbols, fill areas), generation records and layer opacity: where they
//! may go, the values every route refuses, and the one walk of the ids a payload holds.

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush_model::Owner;
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::object::{FillArea, MAX_AREA_VERTICES, MAX_SCALE, MIN_SCALE};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, DocError, LayerTarget, LoadedMap, ObjectContent, Payload, PayloadKind, RecipeParam, SourceRef, SourceRole};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use serde_json::{Value, json};

use crate::{every_kind, fill_area, instance, record, ref_id, world};

fn read(v: &Value) -> Result<LoadedMap, serde_json::Error> {
    serde_json::from_value(v.clone())
}

#[test]
fn symbols_and_fill_areas_go_only_where_their_core_layer_takes_them() {
    for &core in CoreKind::ALL {
        assert!(!core.accepts(PayloadKind::FillArea) || core.accepts(PayloadKind::Instance), "{} takes fill areas but not their symbols", core.id());
    }
    let mut bk = Bookkeeping::default();
    let (map, area, _) = every_kind(&mut bk);
    let refused = map.with_new_object(CoreKind::WorldLand, None, instance(0, None), &mut bk);
    assert!(matches!(refused, Err(DocError::Refused { layer: CoreKind::WorldLand, kind: PayloadKind::Instance })), "{refused:?}");
    let forest = ObjectContent::new("Forest", Payload::FillArea(fill_area(0, 4096)));
    let refused = map.with_new_object(CoreKind::WorldPlaces, None, forest, &mut bk);
    assert!(matches!(refused, Err(DocError::Refused { layer: CoreKind::WorldPlaces, kind: PayloadKind::FillArea })), "{refused:?}");
    // Nor is one read where its layer refuses it.
    let mut v = serde_json::to_value(&map).unwrap();
    let names = map.layer(CoreKind::WorldNames).unwrap().insert_into;
    let objects = v["objects"].as_array_mut().unwrap();
    let at = objects.iter().position(|o| o["id"] == json!(area.raw())).unwrap();
    objects[at]["layer"] = serde_json::to_value(names).unwrap();
    assert!(read(&v).is_err(), "a fill area read into the names layer");
}

#[test]
fn values_out_of_range_are_refused_on_every_route() {
    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    let content = |f: &dyn Fn(&mut Payload)| {
        let mut c = map.object(tree).unwrap().content().clone();
        f(&mut c.payload);
        c
    };
    let edits: [(&str, ObjectContent); 4] = [
        (
            "scale below the least",
            content(&|p| {
                if let Payload::Instance { xform, .. } = p {
                    xform.scale = MIN_SCALE - 1
                }
            }),
        ),
        (
            "scale above the most",
            content(&|p| {
                if let Payload::Instance { xform, .. } = p {
                    xform.scale = MAX_SCALE + 1
                }
            }),
        ),
        (
            "outside the limits",
            content(&|p| {
                if let Payload::Instance { xform, .. } = p {
                    xform.x = Limits::default().max_extent_quanta() + 1
                }
            }),
        ),
        (
            "a tombstone placed by hand",
            content(&|p| {
                if let Payload::Instance { area, placement, .. } = p {
                    *area = None;
                    placement.tombstone = true;
                }
            }),
        ),
    ];
    let forest = |f: &dyn Fn(&mut fantasymapcraft_doc::FillArea)| {
        let mut a = fill_area(0, 4096);
        f(&mut a);
        ObjectContent::new("Forest", Payload::FillArea(a))
    };
    let source = |role, of| fantasymapcraft_doc::FillSource { role, of };
    let (water, land) = (SourceRef::Core(CoreKind::WorldWater), SourceRef::Core(CoreKind::WorldLand));
    let areas: [(&str, ObjectContent); 14] = [
        ("sources out of order", forest(&|a| a.sources = vec![source(SourceRole::Avoid, water), source(SourceRole::Avoid, land)])),
        ("a source twice", forest(&|a| a.sources = vec![source(SourceRole::Avoid, water), source(SourceRole::Avoid, water)])),
        ("two areas", forest(&|a| a.sources = vec![source(SourceRole::Area, SourceRef::Object(tree)), source(SourceRole::Area, SourceRef::Object(area))])),
        ("an area that is a layer", forest(&|a| a.sources = vec![source(SourceRole::Area, water)])),
        ("too many sources", forest(&|a| a.sources = (1..=65).map(|i| source(SourceRole::Avoid, SourceRef::Object(ObjectId::from_raw(i).unwrap()))).collect())),
        ("no mix", forest(&|a| a.mix.clear())),
        ("a zero weight", forest(&|a| a.mix[0].weight = 0)),
        ("no spacing", forest(&|a| a.spacing_mu = 0.0)),
        ("a density over 1", forest(&|a| a.density = 1.5)),
        ("banks too thin to draw", forest(&|a| a.bank_mu = Some(0.001))),
        ("banks too wide", forest(&|a| a.bank_mu = Some(1000.5))),
        ("banks of less than nothing", forest(&|a| a.bank_mu = Some(-1.0))),
        ("sizes the wrong way round", forest(&|a| a.size = [a.size[1], a.size[0] - 1])),
        ("falloff not a number", forest(&|a| a.edge_falloff = f64::NAN)),
    ];
    let v = serde_json::to_value(&map).unwrap();
    let object_at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(tree.raw())).unwrap();
    for (what, c) in edits.into_iter().chain(areas) {
        let on = if matches!(c.payload, Payload::FillArea(_)) { area } else { tree };
        assert!(map.with_object(on, c.clone(), &mut bk).is_err(), "{what}: edited in");
        // The same content written into the map's bytes is refused on reading.
        let mut bad = v.clone();
        let at = if on == tree { object_at } else { v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(area.raw())).unwrap() };
        bad["objects"][at]["content"] = serde_json::to_value(&c).unwrap();
        assert!(read(&bad).is_err(), "{what}: read in");
    }

    // Records: names out of order, outputs out of order, a value that is not a number.
    let mut r = record(vec![area, tree]);
    r.params.reverse();
    let mut outputs = record(vec![tree, area]);
    outputs.outputs.sort_by(|a, b| b.cmp(a));
    let mut nan = record(vec![]);
    nan.params = vec![RecipeParam { name: ref_id("land_share"), value: f64::INFINITY }];
    for (what, r) in [("params out of order", r), ("outputs out of order", outputs), ("a value not finite", nan)] {
        assert!(map.with_records(vec![r.clone()]).is_err(), "{what}: edited in");
        let mut bad = v.clone();
        bad["records"] = json!([serde_json::to_value(&r).unwrap()]);
        assert!(read(&bad).is_err(), "{what}: read in");
    }

    // Opacity past full, edited and read; a slot id that is not a ref id.
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    assert!(matches!(map.with_node_opacity(terrain, FULL_OPACITY + 1), Err(DocError::OutOfRange { .. })));
    let mut bad = v.clone();
    let core = v["layers"].as_array().unwrap().iter().position(|c| c["kind"] == "world.terrain").unwrap();
    bad["layers"][core]["nodes"][0]["opacity"] = json!(101);
    assert!(read(&bad).is_err(), "opacity over 100 read in");
    let mut bad = v.clone();
    bad["objects"][object_at]["content"]["payload"]["instance"]["choice"]["slot"]["slot"] = json!("Mountain Peak");
    assert!(read(&bad).is_err(), "a bad slot id read in");
    assert!(read(&v).is_ok(), "the map itself reads");
}

#[test]
fn renaming_and_opacity_are_refused_under_any_lock() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldLand, None, "Continents", true, &mut bk).unwrap();
    let (map, inner) = map.with_new_node(CoreKind::WorldLand, Some(group), "Isles", false, &mut bk).unwrap();
    let edits = |m: &fantasymapcraft_doc::Map| [m.with_node_renamed(inner, "Islands"), m.with_node_opacity(inner, 0)];
    assert!(edits(&map).iter().all(Result::is_ok), "unlocked, both apply");
    // The node itself, the group it is in and its core layer each refuse both edits.
    for target in [LayerTarget::Node(inner), LayerTarget::Node(group), LayerTarget::Core(CoreKind::WorldLand)] {
        let locked = map.with_locked(target, true).unwrap();
        for refused in edits(&locked) {
            assert!(matches!(refused, Err(DocError::Locked { .. })), "{target:?}: {:?}", refused.err());
        }
    }
    // Unlocked again, they apply; a lock elsewhere does not refuse them.
    let unlocked = map.with_locked(LayerTarget::Node(group), true).unwrap().with_locked(LayerTarget::Node(group), false).unwrap();
    let elsewhere = unlocked.with_locked(LayerTarget::Core(CoreKind::WorldWater), true).unwrap();
    let edited = elsewhere.with_node_renamed(inner, "Islands").unwrap().with_node_opacity(inner, 0).unwrap();
    let node = edited.layer(CoreKind::WorldLand).unwrap().node(inner).unwrap();
    assert_eq!((node.name.as_str(), node.opacity), ("Islands", 0));
    assert_eq!(map.layer(CoreKind::WorldLand).unwrap().node(inner).unwrap().opacity, FULL_OPACITY, "the old version is unchanged");
    assert!(map.with_node_renamed(inner, "n".repeat(300)).is_err(), "a name over the cap");
    let nowhere = fantasymapcraft_doc::LayerId(ObjectId::from_raw(9999).unwrap());
    assert!(matches!(map.with_node_opacity(nowhere, 10), Err(DocError::UnknownLayer { .. })));
}

#[test]
fn remapping_ids_maps_every_id_a_payload_holds() {
    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    // A fill area made from another's area, kept off an instance, a user layer and a core layer.
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let mut sourced = fill_area(0, 4096);
    let source = |role, of| fantasymapcraft_doc::FillSource { role, of };
    sourced.sources = vec![
        source(SourceRole::Area, SourceRef::Object(area)),
        source(SourceRole::Avoid, SourceRef::Object(tree)),
        source(SourceRole::Avoid, SourceRef::Layer(terrain)),
        source(SourceRole::Avoid, SourceRef::Core(CoreKind::WorldWater)),
    ];
    let (map, _) = map.with_new_object(CoreKind::WorldTerrain, None, ObjectContent::new("Glade", Payload::FillArea(sourced)), &mut bk).unwrap();
    // A junction and a route tagging it at its middle step, and a settled land whose
    // one base run owns its outline: neither the kinds `every_kind` has.
    let (map, junction) = map.with_new_object(CoreKind::WorldPlaces, None, crate::junction(0, 0), &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, None, crate::route(&[(-8192, 0), (0, 0), (8192, 0)], &[(1, junction)]), &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, crate::tipped_land(&mut bk, 16_384, 4096, None, true), &mut bk).unwrap();
    // A label with a pointer line to the tree, and a key of places in an order of the user's.
    let mut pointer = crate::label(false);
    if let Payload::Label(l) = &mut pointer.payload {
        l.leader = Some(tree);
    }
    let (map, _) = map.with_new_object(CoreKind::WorldNames, None, pointer, &mut bk).unwrap();
    let key = fantasymapcraft_doc::PlaceKey { at: GridPoint::new(0, 0), style: ref_id("names.sea"), title: None, order: vec![tree, junction] };
    let key = ObjectContent::new("Key", Payload::Decoration(fantasymapcraft_doc::Decoration::PlaceKey(key)));
    let (map, _) = map.with_new_object(CoreKind::WorldFinish, None, key, &mut bk).unwrap();
    let shift = |id: ObjectId| ObjectId::from_raw(id.raw() + 1000).unwrap();
    for o in map.objects().iter() {
        let p = o.payload();
        assert_eq!(&p.remap_ids(&|id| id).unwrap(), p, "the identity changes nothing");
        let moved = p.remap_ids(&shift).unwrap();
        assert_eq!(moved.nested_ids().collect::<Vec<_>>(), p.nested_ids().map(shift).collect::<Vec<_>>(), "every owned id is mapped");
        match (p, &moved) {
            (Payload::Painted { painted: a, .. }, Payload::Painted { painted: b, .. }) => {
                let owner = |w: Owner| match w {
                    Owner::Entry(id) => Owner::Entry(shift(id)),
                    Owner::BaseRun(id) => Owner::BaseRun(shift(id)),
                };
                assert_eq!(b.outline.owners().collect::<Vec<_>>(), a.outline.owners().map(owner).collect::<Vec<_>>(), "outline owners");
                match (&a.base, &b.base) {
                    (Some(a_base), Some(b_base)) => {
                        assert_eq!(
                            b_base.runs.iter().map(|r| r.id).collect::<Vec<_>>(),
                            a_base.runs.iter().map(|r| shift(r.id)).collect::<Vec<_>>(),
                            "the ids of a settled base's runs"
                        );
                        assert_eq!(
                            b_base.outline.owners().collect::<Vec<_>>(),
                            a_base.outline.owners().map(owner).collect::<Vec<_>>(),
                            "the owners of a settled base's outline"
                        );
                    }
                    (None, None) => {}
                    _ => panic!("the base came or went"),
                }
            }
            (Payload::Instance { area: a, .. }, Payload::Instance { area: b, .. }) => {
                assert_eq!(*b, a.map(|(id, slot)| (shift(id), slot)), "the area an instance names");
            }
            (Payload::FillArea(a), Payload::FillArea(b)) => {
                let shifted: Vec<_> = a.sources.iter().map(|s| s.remap(&shift)).collect();
                assert_eq!(b.sources, shifted, "the objects and layers a fill area's sources name");
                assert!(b.sources.iter().zip(&a.sources).all(|(b, a)| b.role == a.role && (b.of != a.of) == !matches!(a.of, SourceRef::Core(_))));
                assert_eq!((&b.shape, &b.mix, b.seed), (&a.shape, &a.mix, a.seed), "nothing else");
            }
            (Payload::Line(a), Payload::Line(b)) => {
                assert_eq!(b.ends, a.ends.map(|e| e.remap(&shift)), "the objects a line's ends meet");
                assert_eq!(
                    b.junctions.iter().map(|t| (t.step, t.node)).collect::<Vec<_>>(),
                    a.junctions.iter().map(|t| (t.step, shift(t.node))).collect::<Vec<_>>(),
                    "the junctions a route's steps tag"
                );
                assert_eq!((&b.steps, &b.shape, b.seed), (&a.steps, &a.shape, a.seed), "nothing else");
                let references = a.ends.iter().filter_map(|e| e.object()).chain(a.junctions.iter().map(|t| t.node));
                assert_eq!(p.named_ids().collect::<Vec<_>>(), references.collect::<Vec<_>>(), "a line names what each end meets and its junctions");
            }
            (Payload::Realm(a), Payload::Realm(b)) => {
                assert_eq!(b.parent, a.parent.map(shift), "a province's realm");
                assert_eq!((&b.intent, &b.colour), (&a.intent, &a.colour), "nothing else");
            }
            (Payload::Label(a), Payload::Label(b)) => {
                assert_eq!(b.leader, a.leader.map(shift), "what a label's pointer line points to");
                assert_eq!((&b.text, &b.anchor, &b.style), (&a.text, &a.anchor, &a.style), "nothing else");
            }
            (Payload::Decoration(fantasymapcraft_doc::Decoration::PlaceKey(a)), Payload::Decoration(fantasymapcraft_doc::Decoration::PlaceKey(b))) => {
                assert_eq!(b.order, a.order.iter().copied().map(shift).collect::<Vec<_>>(), "the places a key numbers in the user's order");
                assert_eq!((b.at, &b.style, &b.title), (a.at, &a.style, &a.title), "nothing else");
            }
            (Payload::Decoration(a), Payload::Decoration(b)) => assert_eq!(a, b),
            (Payload::Junction(a), Payload::Junction(b)) => assert_eq!(a, b),
            _ => panic!("the kind changed"),
        }
        // Whatever a payload names, owned or not, is mapped.
        assert_eq!(moved.named_ids().collect::<Vec<_>>(), p.named_ids().map(shift).collect::<Vec<_>>(), "every named id is mapped");
    }
    for end in 0..2 {
        let meets = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Line(l) if l.ends[end].object().is_some());
        assert!(map.objects().iter().any(|o| meets(o)), "a line's end {end} meets an object above");
    }
    let named = |k: PayloadKind| map.objects().iter().filter(|o| o.payload().kind() == k).flat_map(|o| o.payload().named_ids().collect::<Vec<_>>()).count();
    assert!(named(PayloadKind::Line) >= 2 && named(PayloadKind::Realm) >= 1, "the map names objects from lines and realms");
    assert!(named(PayloadKind::Label) == 1 && named(PayloadKind::Decoration) == 2, "a pointer line and a key's order are remapped above");
    assert_eq!(named(PayloadKind::FillArea), 2, "a fill area names the objects of its sources, not its layers");
    assert!(matches!(map.object(tree).unwrap().payload(), Payload::Instance { area: Some((a, _)), .. } if *a == area));
    assert!(
        map.objects().iter().any(|o| matches!(o.payload(), Payload::Line(l) if l.junctions.iter().any(|t| t.node == junction))),
        "a route tags the junction above"
    );
    // The rivers a road's bridges are sized for, in order again whatever they are mapped to.
    let mut content = crate::road(junction);
    let Payload::Line(l) = &mut content.payload else { unreachable!() };
    let over = |river| fantasymapcraft_doc::RiverBridge { river, size: 2.0 };
    let (low, high) = (tree.min(area), tree.max(area));
    l.bridges = Some(fantasymapcraft_doc::RoadBridges { size: None, over: vec![over(low), over(high)] });
    let swapped = content
        .payload
        .remap_ids(&|id| {
            if id == low {
                high
            } else if id == high {
                low
            } else {
                id
            }
        })
        .unwrap();
    assert!(content.payload.named_ids().filter(|id| *id == high).count() == 1);
    assert_eq!(swapped.named_ids().skip(1).collect::<Vec<_>>(), [low, high]);
    swapped.validate(&Limits::default()).unwrap();
    assert!(
        map.objects().iter().any(|o| matches!(o.payload(), Payload::Painted { painted, .. } if painted.base.as_ref().is_some_and(|b| !b.runs.is_empty()))),
        "a settled base is remapped above"
    );
}

/// A remap need not keep the order of a fill area's sources (the engine's re-keying of
/// provisional ids is a hash): the remapped sources are sorted again, two that come to name one
/// thing in the same role are merged, and two of different roles are refused, naming it.
#[test]
fn remapped_fill_area_sources_are_sorted_merged_or_refused() {
    use fantasymapcraft_base::CommandId;
    use fantasymapcraft_doc::FillSource;
    let id = |raw: u64| ObjectId::from_raw(raw).unwrap();
    let source = |role, raw| FillSource { role, of: SourceRef::Object(id(raw)) };
    let remapped = |mut sources: Vec<FillSource>, map: &dyn Fn(ObjectId) -> ObjectId| {
        sources.sort_unstable();
        let mut f = fill_area(0, 4096);
        f.sources = sources;
        f.validate().unwrap();
        match Payload::FillArea(f).remap_ids(map) {
            Ok(Payload::FillArea(f)) => Ok(f),
            Ok(other) => panic!("the kind changed: {other:?}"),
            Err(e) => Err(e),
        }
    };
    let valid = |f: &FillArea| {
        f.validate().unwrap();
        // It reads back as it is written.
        assert_eq!(&serde_json::from_value::<FillArea>(serde_json::to_value(f).unwrap()).unwrap(), f);
    };
    // An order-reversing remap.
    let reverse = |i: ObjectId| match i.raw() {
        10 => id(30),
        20 => id(5),
        _ => i,
    };
    let f = remapped(vec![source(SourceRole::Avoid, 10), source(SourceRole::Avoid, 20)], &reverse).unwrap();
    valid(&f);
    assert_eq!(f.sources, vec![source(SourceRole::Avoid, 5), source(SourceRole::Avoid, 30)]);
    // Provisional ids re-keyed to derived ones, as the engine does at commit.
    let provisional: Vec<u64> = (1..=6).map(|i| (1 << 63) | (i * 0x9e37_79b9)).collect();
    let command = CommandId::new(7).unwrap();
    let rekey = |i: ObjectId| if provisional.contains(&i.raw()) { ObjectId::derived(id(99), command, i.raw() & 0xff) } else { i };
    let mut sources = vec![source(SourceRole::Area, provisional[0])];
    sources.extend(provisional[1..4].iter().map(|&p| source(SourceRole::Avoid, p)));
    sources.extend(provisional[4..].iter().map(|&p| source(SourceRole::Bound, p)));
    sources.push(FillSource { role: SourceRole::Avoid, of: SourceRef::Layer(fantasymapcraft_doc::LayerId(id(provisional[5]))) });
    sources.sort_unstable();
    let f = remapped(sources.clone(), &rekey).unwrap();
    valid(&f);
    let mut expected: Vec<FillSource> = sources.iter().map(|s| s.remap(&rekey)).collect();
    expected.sort_unstable();
    assert_eq!(f.sources, expected, "every source is kept, in order");
    assert_eq!(f.area_source(), Some(rekey(id(provisional[0]))));
    // Two of one role that come to name one object are one source.
    let onto = |i: ObjectId| if matches!(i.raw(), 10 | 20) { id(7) } else { i };
    let f = remapped(vec![source(SourceRole::Avoid, 10), source(SourceRole::Avoid, 20), source(SourceRole::Avoid, 40)], &onto).unwrap();
    valid(&f);
    assert_eq!(f.sources, vec![source(SourceRole::Avoid, 7), source(SourceRole::Avoid, 40)]);
    // Two of different roles are refused, by the id they would share.
    for (a, b) in [(SourceRole::Avoid, SourceRole::Bound), (SourceRole::Area, SourceRole::Avoid)] {
        let refused = remapped(vec![source(a, 10), source(b, 20)], &onto).unwrap_err();
        assert_eq!(refused, DocError::SourceRoles { id: id(7) });
        assert!(fantasymapcraft_base::Explain::message(&refused).english().contains('7'));
    }
    // One object a fill kept to and off before the remap stays so.
    let f = remapped(vec![source(SourceRole::Bound, 10), source(SourceRole::Avoid, 10)], &reverse).unwrap();
    valid(&f);
    assert_eq!(f.sources, vec![source(SourceRole::Bound, 30), source(SourceRole::Avoid, 30)]);
}

#[test]
fn a_fill_area_shape_past_its_vertex_budget_is_refused_while_it_is_read() {
    let budget = usize::try_from(MAX_AREA_VERTICES).unwrap();
    let area = serde_json::to_value(fill_area(0, 4096)).unwrap();
    let with_shape = |shape: Value| {
        let mut v = area.clone();
        v["shape"] = shape;
        serde_json::from_value::<FillArea>(v)
    };
    // Disjoint triangles up to the budget (each ring costs three), canonical as the map writes them.
    let triangle = |i: i64| {
        let (x, y) = ((i % 256) * 16, (i / 256) * 16);
        Polygon::new(Ring::new([(x, y), (x + 8, y), (x, y + 8)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap(), [])
    };
    let triangles =
        |n: usize| serde_json::to_value(FillArea { shape: MultiPolygon::new((0..n as i64).map(triangle)), ..fill_area(0, 4096) }).unwrap()["shape"].clone();
    assert!(with_shape(triangles(budget / 3)).is_ok(), "a shape within the budget reads");
    // Past it, by many rings or by one, the read stops at the budget: the vertex past it is
    // refused before it is read (here it would not even parse as a point), and no geometry is built.
    let mut many = triangles(budget / 3 - 1);
    let left = budget % 3 + 3;
    let ring: Vec<Value> = (0..=left).map(|i| if i < left { json!([i, 0]) } else { json!([0, "x"]) }).collect();
    many.as_array_mut().unwrap().push(json!({ "outer": ring }));
    let one = json!([{ "outer": (0..=budget).map(|i| if i < budget { json!([i, 0]) } else { json!([0, "x"]) }).collect::<Vec<_>>() }]);
    for (what, shape) in [("many rings", many), ("one ring", one)] {
        let err = with_shape(shape).unwrap_err().to_string();
        assert!(err.contains("region vertices") && !err.contains("invalid type"), "{what}: {err}");
    }
}

/// The hex BLAKE3 of `bytes`.
fn digest(bytes: &[u8]) -> String {
    fantasymapcraft_base::blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A fill area's sources are additive (R5 SC4, D110): a map, and every object's content as a
/// journal patch carries it, written before them reads and writes back to the same bytes and the
/// same semantic hash. The digests were recorded before sources were added: exact values, as a
/// byte compatibility contract is (a departure from rule 28, like `format`'s patch digests).
#[test]
fn maps_from_before_fill_sources_round_trip_byte_for_byte_with_the_same_hash() {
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

/// A fill from before adapting (R5 AD1a): `every_kind`'s map with its fill given SC4's sources
/// (an area object, a bound object, a layer and a core layer to avoid).
fn sc4_era_map() -> fantasymapcraft_doc::Map {
    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let source = |role, of| fantasymapcraft_doc::FillSource { role, of };
    let mut forest = map.object(area).unwrap().content().clone();
    if let Payload::FillArea(f) = &mut forest.payload {
        f.sources = vec![
            source(SourceRole::Area, SourceRef::Object(tree)),
            source(SourceRole::Bound, SourceRef::Object(tree)),
            source(SourceRole::Avoid, SourceRef::Layer(terrain)),
            source(SourceRole::Avoid, SourceRef::Core(CoreKind::WorldPlaces)),
        ];
        f.sources.sort();
    }
    map.with_object(area, forest, &mut bk).unwrap()
}

/// D217's two scale numbers are additive (#660): a map written with no scale at all and one with
/// D181's `content_scale` alone read and write back to the bytes and semantic hashes they had
/// before the two numbers existed, and read as map scale 1 with symbol scale 1 or the anchor.
/// The digests are recorded, not computed here: the no-scale form's are the literal goldens
/// above (recorded before fill sources); the anchored form had none, so its were printed once
/// by the code of the commit this change starts from (a throwaway test there, not kept: the same
/// `every_kind` map with `content_scale` 40, its `serde_json` bytes' BLAKE3 and semantic hash),
/// which also printed the no-scale goldens unchanged. Exact values, as a byte compatibility
/// contract is (a departure from rule 28, like `format`'s patch digests).
#[test]
fn maps_from_before_the_two_scale_numbers_keep_their_bytes_and_hashes() {
    let mut bk = Bookkeeping::default();
    let (legacy, _, _) = every_kind(&mut bk);
    let mut settings = legacy.settings().clone();
    settings.content_scale = Some(40.0);
    let anchored = legacy.with_settings(settings).unwrap();
    let cases = [
        (&legacy, "ebd65cdc2cc1aa79e77f3c441018025e38bdf1ffc6e119366081e4cf73d53681", "e931b4636cd4fd41ecfcdd63f367bea027a92b43b9bff1c812fc1174e0520e9e", 1.0),
        (
            &anchored,
            "0f5bee4a272bc45b5838af17ca39ccb8aca51d7a46b6c87161e98e0c49c706f0",
            "2bf2d805707c18c19f1311d9f0e0309612a8928da73228f94d118aa7139d248c",
            40.0,
        ),
    ];
    for (map, bytes_digest, hash, symbol_scale) in cases {
        let bytes = serde_json::to_vec(map).unwrap();
        assert_eq!(digest(&crate::as_before(&bytes)), bytes_digest);
        assert_eq!(map.semantic_hash().to_string(), hash);
        let again = read(&serde_json::from_slice(&bytes).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
        assert_eq!(serde_json::to_vec(&again).unwrap(), bytes, "the map writes back to its bytes");
        assert_eq!(again.semantic_hash().to_string(), hash, "and keeps its hash");
        let s = again.settings();
        assert_eq!((s.map_scale, s.symbol_scale), (None, None), "neither number is stored on reading");
        assert_eq!((s.map_scale(), s.symbol_scale()), (1.0, symbol_scale), "it reads as map scale 1 and its old symbol size");
    }
}

/// `adapts` is additive (R5 AD1a): fills written before it (before SC4's sources, e93ca93, and
/// with SC4's sources) read and write back to the same bytes, as a map and as the object content
/// a journal patch carries, with the same semantic hash, and read as not adapting. The digests
/// were recorded before the field was added: exact values, as a byte compatibility contract is
/// (a departure from rule 28, like `format`'s patch digests).
#[test]
fn fills_from_before_adapting_round_trip_byte_for_byte_with_the_same_hash() {
    let mut bk = Bookkeeping::default();
    let (before_sources, _, _) = every_kind(&mut bk);
    let cases = [
        (
            before_sources,
            "ebd65cdc2cc1aa79e77f3c441018025e38bdf1ffc6e119366081e4cf73d53681",
            "d55567de0a19e75f6b234a280fe4ed496a9a6ea2e6d77407e5d4aa5020d4b4ed",
            "e931b4636cd4fd41ecfcdd63f367bea027a92b43b9bff1c812fc1174e0520e9e",
        ),
        (
            sc4_era_map(),
            "7f3ed1e4f591287021e94eb10c4adeef96fb42cd4be256fa5156d41530acca85",
            "43d1762d293c427aaf4d110f4a27dcc15641bf97ce070d3ae0df19c4eb332848",
            "b635e8a8dd621f4d733950e8048b48f4ac2f3a61d71016d081dc4b446accfd8a",
        ),
    ];
    for (map, bytes_digest, contents_digest, hash) in cases {
        let bytes = serde_json::to_vec(&map).unwrap();
        let contents: Vec<u8> = map.objects().iter().flat_map(|o| serde_json::to_vec(o.content()).unwrap()).collect();
        assert_eq!(digest(&crate::as_before(&bytes)), bytes_digest);
        assert_eq!(digest(&contents), contents_digest);
        assert_eq!(map.semantic_hash().to_string(), hash);
        let again = read(&serde_json::from_slice(&bytes).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
        assert_eq!(serde_json::to_vec(&again).unwrap(), bytes, "the map writes back to its bytes");
        assert_eq!(again.semantic_hash(), map.semantic_hash());
        for o in map.objects().iter() {
            let written = serde_json::to_vec(o.content()).unwrap();
            let back: ObjectContent = serde_json::from_slice(&written).unwrap();
            assert_eq!(serde_json::to_vec(&back).unwrap(), written, "object {} writes back to its bytes", o.id());
            if let Payload::FillArea(f) = &back.payload {
                assert!(!f.adapts, "a fill written before adapting reads as not adapting");
                assert!(!f.hidden, "old fills remain visible with the same bytes and hash");
            }
        }
    }
    // Switched on, it is written and hashed; switched off again, it is the fill it was.
    let map = sc4_era_map();
    let id = map.objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id();
    let mut on = map.object(id).unwrap().content().clone();
    if let Payload::FillArea(f) = &mut on.payload {
        f.adapts = true;
    }
    let written = serde_json::to_value(&on).unwrap();
    assert_eq!(written["payload"]["fill_area"]["adapts"], json!(true), "{written}");
    let mut bk = Bookkeeping::default();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let adapting = map.with_object(id, on, &mut bk).unwrap();
    assert_ne!(adapting.semantic_hash(), map.semantic_hash());
}

/// Shore tips (R5 CO2a) are additive: a map whose fills and settled runs have none keeps the hash
/// recorded before tips (`every_kind`'s, with its polygon fills, recorded before SC4 above) and
/// writes no `tips`; a fill or a settled run with a table hashes apart from one without and from
/// one with any other table (its draw scale, a run's first segment, a brush, a run more), a fill
/// apart from a settled run with the same table; and each reads back to its bytes and its hash.
#[test]
fn tips_change_the_hash_and_their_absence_does_not() {
    let mut bk = Bookkeeping::default();
    let (map, _, _) = every_kind(&mut bk);
    assert_eq!(map.semantic_hash().to_string(), "e931b4636cd4fd41ecfcdd63f367bea027a92b43b9bff1c812fc1174e0520e9e", "recorded before tips");
    assert!(!String::from_utf8(serde_json::to_vec(&map).unwrap()).unwrap().contains("tips"), "no tips, none written");
    let tables = [
        None,
        Some(crate::tips(1.0, &[(0, "land-beach")])),
        Some(crate::tips(1.0, &[(0, "land-beach"), (2, "land-rocky")])),
        Some(crate::tips(0.5, &[(0, "land-beach"), (2, "land-rocky")])),
        Some(crate::tips(1.0, &[(0, "land-beach"), (3, "land-rocky")])),
        Some(crate::tips(1.0, &[(0, "land-beach"), (2, "land-ragged")])),
        Some(crate::tips(1.0, &[(0, "land-beach"), (2, "land-rocky"), (3, "land-beach")])),
    ];
    let mut hashes = Vec::new();
    for settled in [false, true] {
        for t in &tables {
            let mut bk = Bookkeeping::default();
            let content = crate::tipped_land(&mut bk, 0, 4096, t.clone(), settled);
            let (m, _) = world(&mut bk).with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
            let bytes = serde_json::to_vec(&m).unwrap();
            assert_eq!(String::from_utf8(bytes.clone()).unwrap().contains("tips"), t.is_some(), "tips written only when there are some");
            let again = read(&serde_json::from_slice(&bytes).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
            assert_eq!(serde_json::to_vec(&again).unwrap(), bytes, "{t:?} writes back to its bytes");
            assert_eq!(again.semantic_hash(), m.semantic_hash(), "{t:?} reads back to its hash");
            hashes.push((format!("settled {settled}, {t:?}"), m.semantic_hash()));
        }
    }
    for (i, (a, ha)) in hashes.iter().enumerate() {
        for (b, hb) in &hashes[i + 1..] {
            assert_ne!(ha, hb, "{a} and {b} share a hash");
        }
    }
}

/// A mix item's colours, and that an instance's are by hand, are content, kept by writing and reading; without them neither is
/// written, which leaves the recorded digests above as they are. Only a fill area's mix may have some.
#[test]
fn a_mixs_colours_are_additive_and_only_a_fills() {
    let mut bk = Bookkeeping::default();
    let (map, area, tree) = every_kind(&mut bk);
    assert!(!serde_json::to_string(&map).unwrap().contains("coloured"));
    let red = fantasymapcraft_doc::StyleOverrides::default().with_colour(ref_id("foliage"), [200, 20, 30, 255]).unwrap();
    let with = |of: ObjectId, change: &dyn Fn(&mut Payload)| {
        let mut content = map.object(of).unwrap().content().clone();
        change(&mut content.payload);
        map.with_object(of, content, &mut bk.clone())
    };
    let coloured = with(area, &|p| {
        let Payload::FillArea(f) = p else { unreachable!() };
        f.mix[0].style = red.clone();
    })
    .unwrap();
    let by_hand = with(tree, &|p| {
        let Payload::Instance { placement, .. } = p else { unreachable!() };
        placement.coloured = true;
    })
    .unwrap();
    let hashes = [&map, &coloured, &by_hand].map(|m| m.semantic_hash());
    assert!(hashes[0] != hashes[1] && hashes[1] != hashes[2] && hashes[0] != hashes[2]);
    for m in [&coloured, &by_hand] {
        let again = read(&serde_json::to_value(m).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
        assert_eq!(again.semantic_hash(), m.semantic_hash());
        assert!([area, tree].iter().all(|id| again.object(*id).unwrap().content() == m.object(*id).unwrap().content()));
    }
    let Payload::FillArea(fill) = coloured.object(area).unwrap().payload() else { unreachable!() };
    let mut style = crate::houses::style(1);
    style.validate().unwrap();
    style.mix = fill.mix.clone();
    assert_eq!(style.validate(), Err(DocError::OutOfRange { field: "mix colours" }));
}

/// A width of banks has one form, however it is written: the usual one is left out, a zero has no sign, and `null`, read for any field left
/// out, is that here too. So maps that mean the same are written the same, and hash the same. One made otherwise is refused, as is one that
/// is no width.
#[test]
fn a_width_of_banks_has_one_form() {
    use fantasymapcraft_doc::{FillArea, ObjectContent, Payload};
    let area = crate::fill_area(0, 4096);
    let with = |bank: serde_json::Value| {
        let mut v = serde_json::to_value(&area).unwrap();
        v["bank_mu"] = bank;
        // As text, as a file holds it.
        serde_json::from_str::<FillArea>(&v.to_string()).unwrap()
    };
    let hash = |a: &FillArea| {
        let mut bk = Bookkeeping::default();
        let content = ObjectContent::new("Forest", Payload::FillArea(a.clone()));
        world(&mut bk).with_new_object(CoreKind::WorldTerrain, None, content, &mut bk).unwrap().0.semantic_hash()
    };
    let written = |a: &FillArea| serde_json::to_string(a).unwrap();
    for (one, other) in [(json!(0.15), json!(null)), (json!(0.15), json!(1.5e-1)), (json!(-0.0), json!(0)), (json!(4), json!(4.0))] {
        let (a, b) = (with(one.clone()), with(other.clone()));
        assert_eq!((written(&a), hash(&a)), (written(&b), hash(&b)), "{one} and {other}");
        assert_eq!(written(&serde_json::from_str(&written(&a)).unwrap()), written(&a), "{one} read again");
    }
    assert_eq!(written(&with(json!(0.15))), written(&area), "the usual width is left out");
    assert_eq!(with(json!(-0.0)).bank_mu.map(f64::to_bits), Some(0.0f64.to_bits()));

    let made = |bank: f64| FillArea { bank_mu: Some(bank), ..area.clone() }.validate();
    // JSON has no way to write the first two.
    for bank in [f64::NAN, f64::INFINITY, 0.15, -0.0] {
        assert!(made(bank).is_err(), "{bank:?}");
    }
    assert!(made(0.0).is_ok() && made(4.0).is_ok());
}
