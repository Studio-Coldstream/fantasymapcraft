//! Biomes in the list (R5 BI1; E2.5): a core and a fade of nested bands, in the biome's colour,
//! clipped to the land as drawn, over all of its layer's land.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_derive::{Built, Item, Notice, Paint};
use fantasymapcraft_doc::{Biome, Bookkeeping, CoreKind, LayerTarget, ObjectContent, Payload, RefId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};

use super::lines::{LOOK, groups_of, paths};
use super::realms::poly;
use super::{add, build, look, new_map, region};

pub fn biome(area: MultiPolygon, colour: &str, softness_mu: u32) -> ObjectContent {
    ObjectContent::new("Grassland", Payload::Biome(Biome { colour: RefId::new(colour).unwrap(), softness: softness_mu << 10, area }))
}

/// What biome `id` draws, in order: each area with its opacity.
pub fn drawn(built: &Built, id: ObjectId) -> Vec<(MultiPolygon, u8)> {
    groups_of(built, id)
        .into_iter()
        .flat_map(|(g, _)| paths(g))
        .map(|(geom, _, paint)| match paint {
            Paint::Solid(c) => ((**geom).clone(), c.0[3]),
            other => panic!("a biome is painted in plain colours: {other:?}"),
        })
        .collect()
}

fn minus(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    boolean(a, b, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap()
}

pub fn square(x: f64, y: f64, side: f64) -> MultiPolygon {
    poly(&[(x, y), (x + side, y), (x + side, y + side), (x, y + side)])
}

#[test]
fn a_biome_fades_out_in_nested_bands_and_is_clipped_to_the_dry_land() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 100.0)), &mut bk);
    let lake = square(40.0, 40.0, 10.0);
    let (map, _) = add(&map, CoreKind::WorldWater, region(&mut bk, lake.clone()), &mut bk);
    // Its area reaches out to sea.
    let core = square(30.0, 30.0, 100.0);
    let (map, id) = add(&map, CoreKind::WorldLand, biome(core.clone(), "biome_grass", 8), &mut bk);
    let built = build(&map, &look(LOOK));

    let dry = minus(&square(0.0, 0.0, 100.0), &lake);
    let groups = groups_of(&built, id);
    assert!(!groups.is_empty());
    for (_, clip) in &groups {
        assert_eq!(clip.as_deref(), Some(&dry), "a biome never leaves the land");
    }

    let parts = drawn(&built, id);
    assert!(parts.len() > 3, "a fade of several bands: {}", parts.len());
    for pair in parts.windows(2) {
        assert!(minus(&pair[1].0, &pair[0].0).is_empty(), "each band lies in the one drawn before it");
    }
    assert_eq!(parts.last().unwrap(), &(core.clone(), 255), "the core last, in full colour");
    // It ends at its softness: 8 map units out along a straight edge.
    let reach = parts[0].0.bounds().unwrap().min().x;
    assert!((reach - (30 - 8) * 1024).abs() < 256, "{reach}");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::BiomeColour { role } if role == "biome_grass")), "a look that does not paint it says so");
}

#[test]
fn a_softness_of_nothing_is_a_hard_edge() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 100.0)), &mut bk);
    let core = square(30.0, 30.0, 20.0);
    let (map, id) = add(&map, CoreKind::WorldLand, biome(core.clone(), "biome_grass", 0), &mut bk);
    assert_eq!(drawn(&build(&map, &look(LOOK)), id), [(core, 255)]);
}

#[test]
fn land_made_after_a_biome_does_not_cover_it() {
    let mut bk = Bookkeeping::default();
    let (map, first) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 50.0)), &mut bk);
    let (map, id) = add(&map, CoreKind::WorldLand, biome(square(20.0, 20.0, 100.0), "biome_grass", 4), &mut bk);
    let (map, second) = add(&map, CoreKind::WorldLand, region(&mut bk, square(60.0, 0.0, 50.0)), &mut bk);
    let built = build(&map, &look(LOOK));
    let mut order = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().rev().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { object, items, .. } = item {
            order.extend(*object);
            stack.extend(items.iter().rev());
        }
    }
    let last = |o: ObjectId| order.iter().rposition(|&x| x == o).unwrap();
    assert!(last(id) > last(first) && last(id) > last(second), "{order:?}");
}

#[test]
fn a_biome_shows_only_on_land_that_shows() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 50.0)), &mut bk);
    let (map, upper) = map.with_new_node(CoreKind::WorldLand, None, "Upper", false, &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(upper), region(&mut bk, square(60.0, 0.0, 50.0)), &mut bk).unwrap();
    let (map, id) = add(&map, CoreKind::WorldLand, biome(square(20.0, 20.0, 100.0), "biome_grass", 0), &mut bk);
    for (what, map) in [("hidden", map.with_visible(LayerTarget::Node(upper), false).unwrap()), ("at 0 %", map.with_node_opacity(upper, 0).unwrap())] {
        let built = build(&map, &look(LOOK));
        let clips: Vec<_> = groups_of(&built, id).into_iter().map(|(_, clip)| clip).collect();
        assert!(!clips.is_empty());
        assert!(clips.iter().all(|c| c.as_deref() == Some(&square(0.0, 0.0, 50.0))), "{what}");
    }
}

/// Review of #1013: whatever a list leaves out for want of room, the first to need the land's clip among them, each other object is
/// drawn as it is with room for all, and each is drawn or told of.
#[test]
fn a_list_in_any_room_draws_or_tells_of_each_object() {
    use super::lines::{p, preset, river, road, route};
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    use fantasymapcraft_doc::{LineEnd, LineSide, RouteClass};
    let mut bk = Bookkeeping::default();
    let mut map = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 100.0)), &mut bk).0;
    let mut ids = Vec::new();
    let mut put = |core, content| {
        let (next, id) = add(&map, core, content, &mut bk);
        map = next;
        ids.push(id);
    };
    // The large ones first: a biome of many corners, a river to and fro.
    let comb = (0..150).map(|i| (90.0 - f64::from(i) * 0.5, if i % 2 == 0 { 40.0 } else { 20.0 })).chain([(10.0, 5.0), (90.0, 5.0)]).collect::<Vec<_>>();
    put(CoreKind::WorldLand, biome(poly(&comb), "biome_grass", 2));
    put(CoreKind::WorldLand, biome(square(20.0, 60.0, 20.0), "biome_grass", 4));
    let zigzag = (0..30).map(|i| p(10.0 + f64::from(i) * 2.5, if i % 2 == 0 { 10.0 } else { 90.0 })).collect();
    for steps in [zigzag, vec![p(20.0, 50.0), p(60.0, 55.0)]] {
        put(CoreKind::WorldWater, river(steps, preset(1.0, 2.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Free]));
    }
    put(CoreKind::WorldPlaces, route(vec![p(10.0, 70.0), p(90.0, 75.0)], RouteClass::Road, road()));
    let cancel = CancelToken::new();
    let made = |room: u64| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress).in_room(room).leaving_out();
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        (build_display_list(view, &look(LOOK), Lod::FULL, map.meta().extent, &Partition::none(), &mut work), work.room_needed())
    };
    let (whole, needed) = made(u64::MAX);
    let shown = |built: &Built| {
        ids.iter()
            .map(|&id| {
                groups_of(built, id)
                    .into_iter()
                    .map(|(g, clip)| (paths(g).into_iter().map(|(g, ..)| Arc::clone(g)).collect::<Vec<_>>(), clip))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let whole = shown(&whole.unwrap());
    let mut left = std::collections::BTreeSet::new();
    for i in 0..=40 {
        let built = match made(needed / 40 * i + 40).0 {
            Ok(built) => built,
            Err(fantasymapcraft_derive::DeriveError::OutOfRoom { .. }) => continue,
            Err(e) => panic!("{e:?}"),
        };
        let drawn = shown(&built);
        let out: Vec<usize> = (0..ids.len()).filter(|&i| drawn[i].is_empty()).collect();
        let told: u64 = built.notices.iter().map(|n| if let Notice::NoRoom { count, .. } = n { *count } else { 0 }).sum();
        assert_eq!(told, out.len() as u64, "{:?}", built.notices);
        for i in (0..ids.len()).filter(|i| !out.contains(i)) {
            // A road crosses the rivers there are.
            assert!(drawn[i] == whole[i] || i == 4, "object {i} without {out:?}");
        }
        left.insert(out);
    }
    assert!(left.len() > 2 && left.contains(&Vec::new()), "{left:?}");
}
