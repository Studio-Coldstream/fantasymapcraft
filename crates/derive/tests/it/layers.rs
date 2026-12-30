//! User layers and groups composed at their opacity (R5 LO1; E1.4).

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{Item, Partition, RunKind};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerId, LayerTarget, Map};

use super::{LOOK, build_in, extent, look, new_map, square};

/// The opacities of the layers' groups (`object: None`) around object `id`'s own group,
/// outermost first, the core group's included; `None` when the object draws no group.
fn around(items: &[Item], id: ObjectId) -> Option<Vec<f64>> {
    items.iter().find_map(|item| match item {
        Item::Group { object: Some(o), consequence: false, opacity, .. } if *o == id => {
            assert_eq!(opacity.get(), 1.0, "an object's own group is opaque: opacity is the layer's");
            Some(Vec::new())
        }
        Item::Group { object: None, opacity, items, .. } => around(items, id).map(|mut inner| {
            inner.insert(0, opacity.get());
            inner
        }),
        _ => None,
    })
}

fn node(map: &Map, parent: Option<LayerId>, name: &str, group: bool, bk: &mut Bookkeeping) -> (Map, LayerId) {
    map.with_new_node(CoreKind::WorldLand, parent, name, group, bk).unwrap()
}

fn object(map: &Map, layer: LayerId, x: i64, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    map.with_new_object(CoreKind::WorldLand, Some(layer), square(bk, x, 0, 4096), bk).unwrap()
}

#[test]
fn a_translucent_layer_is_one_group_around_its_objects_and_nested_groups_multiply() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, group) = node(&map, None, "Old borders", true, &mut bk);
    let (map, inner) = node(&map, Some(group), "Sketch", false, &mut bk);
    let (map, top) = node(&map, None, "Coast", false, &mut bk);
    // Two overlapping objects in the inner layer, one in an opaque layer above.
    let (map, a) = object(&map, inner, 0, &mut bk);
    let (map, b) = object(&map, inner, 2048, &mut bk);
    let (map, c) = object(&map, top, 1024, &mut bk);
    let map = map.with_node_opacity(group, 50).unwrap().with_node_opacity(inner, 40).unwrap();
    let built = build_in(&map, &look(LOOK), extent(), &Partition::none());
    let items = built.list.items();
    let (pa, pb, pc) = (around(items, a).unwrap(), around(items, b).unwrap(), around(items, c).unwrap());
    assert_eq!(pa, pb, "both objects are in one composed layer");
    assert_eq!(pa.len(), 3, "the core group, the group's and the layer's: {pa:?}");
    let product: f64 = pa.iter().product();
    assert!((product - 0.5 * 0.4).abs() < 1e-12, "opacities multiply down the tree: {pa:?}");
    assert_eq!(pc, [1.0], "an opaque layer adds no group");
    let faded = items.iter().map(|i| match i {
        Item::Group { items, .. } => items.iter().filter(|i| matches!(i, Item::Group { object: None, .. })).count(),
        _ => 0,
    });
    assert_eq!(faded.sum::<usize>(), 1, "one group for the translucent group, not one per object");
}

#[test]
fn a_layer_at_zero_draws_as_if_hidden_and_one_back_at_full_draws_as_before() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, group) = node(&map, None, "Group", true, &mut bk);
    let (map, layer) = node(&map, Some(group), "Wash", false, &mut bk);
    let (map, _) = object(&map, layer, 0, &mut bk);
    let (map, _) = object(&map, layer, 2048, &mut bk);
    let look = look(LOOK);
    let built = |m: &Map| build_in(m, &look, extent(), &Partition::none());
    let shown = built(&map);
    for target in [layer, group] {
        let zero = built(&map.with_node_opacity(target, 0).unwrap());
        let hidden = built(&map.with_visible(LayerTarget::Node(target), false).unwrap());
        assert_eq!(zero, hidden, "0 % draws nothing and says nothing, as hidden does");
        assert_ne!(zero.list, shown.list);
    }
    let back = map.with_node_opacity(layer, 50).unwrap().with_node_opacity(layer, 100).unwrap();
    assert_eq!(built(&back), shown, "a layer back at 100 % draws the list it drew before");
}

#[test]
fn a_target_in_a_translucent_layer_is_cut_out_at_its_opacity() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, layer) = node(&map, None, "Wash", false, &mut bk);
    let (map, a) = object(&map, layer, 0, &mut bk);
    let (map, b) = object(&map, layer, 2048, &mut bk);
    let (map, c) = object(&map, layer, 4096, &mut bk);
    let map = map.with_node_opacity(layer, 50).unwrap();
    let built = build_in(&map, &look(LOOK), extent(), &Partition::at([b]).unwrap());
    let run = built.runs.iter().find(|r| r.kind == RunKind::Target(b)).expect("the target has a run of its own");
    let items = built.list.items();
    let target = &items[run.items.clone()];
    assert_eq!(around(target, b).unwrap(), [1.0, 0.5], "the target's piece keeps its layer's opacity");
    for other in [a, c] {
        assert!(around(target, other).is_none(), "the target's run holds only the target");
        let at = items.iter().position(|i| around(std::slice::from_ref(i), other).is_some()).unwrap();
        assert!(built.runs.iter().any(|r| r.kind == RunKind::Static && r.items.contains(&at)));
        assert_eq!(around(items, other).unwrap(), [1.0, 0.5], "the pieces around it keep it too");
    }
}

/// #175: what is in a group lies together in every map that is drawn, so the group is faded once, as a whole.
#[test]
fn a_group_whose_layers_were_put_together_is_faded_whole() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, group) = node(&map, None, "Group", true, &mut bk);
    let (map, first) = node(&map, Some(group), "First", false, &mut bk);
    let (map, between) = node(&map, None, "Between", false, &mut bk);
    // Added to the group last, so listed above the layer outside it, as a draft's map could have it.
    let (map, second) = node(&map, Some(group), "Second", false, &mut bk);
    let (map, a) = object(&map, first, 0, &mut bk);
    let (map, b) = object(&map, between, 1024, &mut bk);
    let (map, c) = object(&map, second, 2048, &mut bk);
    let map = map.with_node_opacity(group, 50).unwrap().with_groups_together().0;
    let list = build_in(&map, &look(LOOK), extent(), &Partition::none()).list;
    let holds = |item: &Item, o: ObjectId| around(std::slice::from_ref(item), o).is_some();
    let with: Vec<_> =
        list.items().iter().flat_map(|core| if let Item::Group { items, .. } = core { items.as_slice() } else { &[] }).filter(|i| holds(i, a)).collect();
    assert_eq!(with.len(), 1);
    assert!(holds(with[0], c) && !holds(with[0], b), "one sheet with both of its layers, and not the other");
    assert_eq!(around(list.items(), a).unwrap(), [1.0, 0.5]);
}

/// Review P2-1: the passes that read which objects are drawn (lakes cutting the land under realms
/// and rivers, river mouths cutting the coast's line) see a 0 % layer as hidden too.
#[test]
fn a_lake_or_river_in_a_layer_at_zero_cuts_nothing_as_if_hidden() {
    use super::lines::{LOOK as LINES, MU, p, preset, river};
    use super::realms::{poly, realm};
    use fantasymapcraft_doc::{LineEnd, LineSide};
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, square(&mut bk, 0, 0, 100 * MU), &mut bk).unwrap();
    let intent = poly(&[(-10.0, -10.0), (110.0, -10.0), (110.0, 110.0), (-10.0, 110.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldRealms, None, realm(intent, "realm_1"), &mut bk).unwrap();
    let water = |map: &Map, name: &str, bk: &mut Bookkeeping| map.with_new_node(CoreKind::WorldWater, None, name, false, bk).unwrap();
    let (map, lakes) = water(&map, "Lakes", &mut bk);
    let (map, rivers) = water(&map, "Rivers", &mut bk);
    let lake = super::region(&mut bk, poly(&[(40.0, 40.0), (60.0, 40.0), (60.0, 60.0), (40.0, 60.0)]));
    let (map, _) = map.with_new_object(CoreKind::WorldWater, Some(lakes), lake, &mut bk).unwrap();
    let r = river(vec![p(20.0, 80.0), p(101.0, 80.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = map.with_new_object(CoreKind::WorldWater, Some(rivers), r, &mut bk).unwrap();
    let look = look(LINES);
    let built = |m: &Map| build_in(m, &look, extent(), &Partition::none());
    for layer in [lakes, rivers] {
        let zero = built(&map.with_node_opacity(layer, 0).unwrap());
        let hidden = built(&map.with_visible(LayerTarget::Node(layer), false).unwrap());
        assert_eq!(zero, hidden, "a layer at 0 % cuts the land and the coast as a hidden one does");
        assert_ne!(zero.list, built(&map).list);
    }
}

/// Every object group in `items`, depth first, as (object, consequence), with the opacities of
/// the layers' groups around it.
fn drawn_order(items: &[Item], around: &mut Vec<f64>, out: &mut Vec<(ObjectId, bool, Vec<f64>)>) {
    for item in items {
        match item {
            Item::Group { object: Some(o), consequence, .. } => out.push((*o, *consequence, around.clone())),
            Item::Group { object: None, opacity, items, .. } => {
                around.push(opacity.get());
                drawn_order(items, around, out);
                around.pop();
            }
            _ => {}
        }
    }
}

/// Review P3-1: a faded layer's water lines stay at the bottom of the core layer, under the land
/// of opaque layers below it, as at 100 %; they fade with the layer.
#[test]
fn a_faded_layers_water_lines_stay_under_the_opaque_land_below_it() {
    use super::lines::{LOOK as LINES, MU};
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, continent) = map.with_new_object(CoreKind::WorldLand, None, square(&mut bk, 0, 0, 100 * MU), &mut bk).unwrap();
    let (map, isles) = node(&map, None, "Isles", false, &mut bk);
    // Touching the continent's east coast, so its water line runs over the continent's land.
    let (map, island) = map.with_new_object(CoreKind::WorldLand, Some(isles), square(&mut bk, 100 * MU, 20 * MU, 30 * MU), &mut bk).unwrap();
    let look = look(LINES);
    for opacity in [100, 99] {
        let built = build_in(&map.with_node_opacity(isles, opacity).unwrap(), &look, extent(), &Partition::none());
        let mut order = Vec::new();
        drawn_order(built.list.items(), &mut Vec::new(), &mut order);
        let at = |o: ObjectId, c: bool| order.iter().position(|(x, y, _)| (*x, *y) == (o, c)).unwrap();
        assert!(at(island, true) < at(continent, false), "{opacity} %: the island's water line is drawn over the continent: {order:?}");
        let faded: f64 = order[at(island, true)].2.iter().product();
        assert!((faded - f64::from(opacity) / 100.0).abs() < 1e-12, "{opacity} %: the water line fades with its layer: {order:?}");
    }
}
