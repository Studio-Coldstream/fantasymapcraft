//! What docs/map-format.md §4.10 and §4.6 say of the order a map is drawn in and of the symbol a slot shows, worked out here from
//! that text alone and held against the list: a reader that has only the text draws the same.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{ObjectId, Seed, blake3};
use fantasymapcraft_derive::{Budget, Built, CancelToken, Fonts, InOrder, Item, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::layer::LayerNode;
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, FillArea, LayerId, LayerTarget, Map, MapSettings, MixItem, NodeKind, ObjectContent, Payload, PlacementOverrides, RouteClass,
    SurfaceKind,
};
use fantasymapcraft_pack::{Look, Pack, PackLimits};

use super::instances::{instance, slot};
use super::lines::{MU, p, road, route, trail};
use super::{add, extent, look, new_map, square};

fn build(map: &Map, packs: &[Arc<Pack>], look: &Look) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs, fonts: Fonts::none(), workers: &InOrder };
    build_display_list(view, look, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap()
}

/// An object drawn, or a part of one, with the opacities in percent of the sheets it is on, the outermost first.
type Drawn = (ObjectId, Vec<u32>);

/// What `built` draws of objects, from the bottom up.
fn listed(built: &Built) -> Vec<Drawn> {
    fn walk(items: &[Item], on: &mut Vec<u32>, out: &mut Vec<Drawn>) {
        for item in items {
            match item {
                Item::Group { object: Some(id), .. } => out.push((*id, on.clone())),
                Item::Group { object: None, opacity, items, .. } => {
                    on.push((opacity.get() * 100.0).round() as u32);
                    walk(items, on, out);
                    on.pop();
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for item in built.list.items() {
        if let Item::Group { items, .. } = item {
            walk(items, &mut Vec::new(), &mut out);
        }
    }
    out
}

/// A user layer that is drawn: the faded groups it is in and itself if faded, the outermost first, and its objects.
struct Layer {
    faded: Vec<(LayerId, u32)>,
    objects: Vec<ObjectId>,
}

/// §4.10 of the core layers of `map`: which of its symbols stand is told by `stands`, which are not drawn by `gone`.
fn from_the_text(map: &Map, stands: &dyn Fn(ObjectId) -> bool, gone: &dyn Fn(ObjectId) -> bool) -> Vec<Drawn> {
    let mut all = Vec::new();
    for core in map.layers().iter().filter(|c| c.visible) {
        let node = |id: LayerId| core.nodes.iter().find(|n| n.id == id).unwrap();
        let up = |n: &LayerNode| {
            let mut chain = vec![(n.id, n.visible, n.opacity)];
            let mut at = n.parent;
            while let Some(id) = at {
                chain.insert(0, (id, node(id).visible, node(id).opacity));
                at = node(id).parent;
            }
            chain
        };
        let mut layers = Vec::new();
        for n in &core.nodes {
            let NodeKind::Layer { objects } = &n.kind else { continue };
            let chain = up(n);
            if objects.is_empty() || chain.iter().any(|(_, visible, opacity)| !visible || *opacity == 0) {
                continue;
            }
            let faded = chain.iter().filter(|(.., o)| *o < 100).map(|(id, _, o)| (*id, u32::from(*o))).collect();
            // Rule 2: the standing symbols that are drawn trade places.
            let mut objects: Vec<ObjectId> = objects.iter().copied().filter(|id| !gone(*id)).collect();
            let places: Vec<usize> = (0..objects.len()).filter(|i| stands(objects[*i])).collect();
            let mut standing: Vec<ObjectId> = places.iter().map(|i| objects[*i]).collect();
            standing.sort_by_key(|id| match map.object(*id).unwrap().payload() {
                Payload::Instance { xform, .. } => (xform.y, xform.x),
                _ => unreachable!(),
            });
            for (i, id) in places.into_iter().zip(standing) {
                objects[i] = id;
            }
            // Rule 3: the biomes last.
            objects.sort_by_key(|id| matches!(map.object(*id).unwrap().payload(), Payload::Biome(_)));
            layers.push(Layer { faded, objects });
        }
        let (coast, sheet) = sheet(map, &layers, 0, &[]);
        all.extend(coast);
        all.extend(sheet);
    }
    all
}

/// The sheet that `layers` are on, `depth` faded layers down, which lies on sheets of the opacities `on`: the coasts, which go to
/// the bottom of the core layer (rule 6), and the rest.
fn sheet(map: &Map, layers: &[Layer], depth: usize, on: &[u32]) -> (Vec<Drawn>, Vec<Drawn>) {
    let (mut coast, mut rest, mut casings, mut first) = (Vec::new(), Vec::new(), Vec::new(), None);
    let mut at = 0;
    while let Some(layer) = layers.get(at) {
        // Rule 1: the layers one after another on the same faded one are a sheet of their own.
        if let Some(&(id, opacity)) = layer.faded.get(depth) {
            let many = layers[at..].iter().take_while(|l| l.faded.get(depth).is_some_and(|f| f.0 == id)).count();
            let (under, over) = sheet(map, &layers[at..at + many], depth + 1, &[on, &[opacity]].concat());
            coast.extend(under);
            rest.extend(over);
            at += many;
            continue;
        }
        for &id in &layer.objects {
            // Rule 4: what has a casing or a joined edge, directly beneath the first of those objects.
            let cased = match map.object(id).unwrap().payload() {
                Payload::Line(line) => Some(matches!(&line.shape, fantasymapcraft_doc::LineShape::Route { style, .. } if style.casing_mu > 0.0)),
                Payload::Surface(s) if matches!(s.kind, SurfaceKind::Square | SurfaceKind::Water) => Some(true),
                Payload::Painted { .. } => {
                    coast.push((id, on.to_vec()));
                    None
                }
                _ => None,
            };
            if let Some(casing) = cased {
                first.get_or_insert(rest.len());
                casings.extend(casing.then(|| (id, on.to_vec())));
            }
            rest.push((id, on.to_vec()));
        }
        at += 1;
    }
    let first = first.unwrap_or(0);
    rest.splice(first..first, casings);
    (coast, rest)
}

/// A made-up series of numbers, the same for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % n
    }
}

/// Some layers and groups on `core`, one in another, shown or not and as faded as it falls.
fn some_nodes(map: Map, core: CoreKind, dice: &mut Dice, bk: &mut Bookkeeping) -> (Map, Vec<LayerId>) {
    let (mut map, mut layers, mut groups) = (map, Vec::new(), vec![None, None]);
    for n in 0..7 {
        let parent = groups[dice.below(groups.len())];
        let group = dice.below(3) == 0;
        let (with, id) = map.with_new_node(core, parent, format!("n{n}"), group, bk).unwrap();
        map = with.with_node_opacity(id, [100, 100, 60, 40, 100, 0][dice.below(6)]).unwrap();
        map = map.with_visible(LayerTarget::Node(id), dice.below(8) > 0).unwrap();
        if group { groups.push(Some(id)) } else { layers.push(id) }
    }
    // Each is added on top of the list: what is in a group is together in a map (§4.5).
    (map.with_groups_together().0, layers)
}

/// Peaks that stand and a stone that lies flat, two of its kind to choose from.
fn symbols() -> Arc<Pack> {
    let symbol = |id: &str, slot: &str, view: &str, weight: u32| {
        format!(
            r#"
id = "{id}"
mode = "world"
slot = "{slot}"
weight = {weight}
view = "{view}"
size = [4096, 4096]
anchor = [2048, 4096]
default_size = 2048
footprint = {{ outer = [[0, 3072], [0, 4096], [4096, 4096], [4096, 3072]] }}

[[parts]]
role = "ground"
kind = "fill"
fill = [{{ outer = [[0, 4096], [4096, 4096], [2048, 0]] }}]
"#
        )
    };
    let files = [
        ("pack.toml", "format = 1\nid = \"test-order\"\nversion = 1\nname = \"Order\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n".to_owned()),
        (
            "palettes/inks.toml",
            "id = \"inks\"\nname = \"Inks\"\nmode = \"world\"\n[roles]\nground = \"#c0a070\"\nink = \"#202020\"\n[print]\nground = { grey = 255 }\nink = { grey = 0 }\n"
                .to_owned(),
        ),
        // Not in the order of their ids.
        ("symbols/peak-c.toml", symbol("peak-c", "terrain.peak", "oblique", 5)),
        ("symbols/peak-a.toml", symbol("peak-a", "terrain.peak", "oblique", 1)),
        ("symbols/peak-b.toml", symbol("peak-b", "terrain.peak", "oblique", 3)),
        ("symbols/stone.toml", symbol("stone", "terrain.stone", "top_down", 1)),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(name, text)| (*name, text.as_bytes())).collect();
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

const STANDS: &str = "stands";

/// §4.10, rules 1 to 4 and 6, of World and City maps whose layers and objects are as they fall.
#[test]
fn a_map_is_drawn_in_the_order_the_format_gives() {
    let (packs, lines) = (vec![symbols()], look(super::lines::LOOK));
    let (mut nested, mut moved, mut cased) = (0, 0, 0);
    for seed in 0..60u64 {
        let mut dice = Dice(seed * 7919 + 1);
        let mut bk = Bookkeeping::default();
        // Land under all of it, for what is shown on land alone.
        let (mut map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, square(&mut bk, -200 * MU, -200 * MU, 400 * MU), &mut bk);
        for core in [CoreKind::WorldLand, CoreKind::WorldTerrain, CoreKind::WorldPlaces] {
            let (with, layers) = some_nodes(map, core, &mut dice, &mut bk);
            map = with;
            for _ in 0..14 {
                if layers.is_empty() {
                    break;
                }
                let layer = layers[dice.below(layers.len())];
                let (x, y) = (dice.below(5) as f64 * 20.0 - 40.0, dice.below(5) as f64 * 20.0 - 40.0);
                let what = match (core, dice.below(3)) {
                    (CoreKind::WorldLand, 0) => super::biomes::biome(super::biomes::square(x, y, 9.0), "biome_1", 2),
                    (CoreKind::WorldLand, _) => square(&mut bk, x as i64 * MU, y as i64 * MU, 9 * MU),
                    (CoreKind::WorldPlaces, 0) => route(vec![p(x, y), p(x + 15.0, y + 3.0)], RouteClass::Road, road()),
                    (CoreKind::WorldPlaces, 1) => route(vec![p(x, y), p(x + 15.0, y + 3.0)], RouteClass::Trail, trail()),
                    (_, 0) => instance(slot("terrain.stone", 1), x as i64 * MU, y as i64 * MU),
                    _ => ObjectContent { name: STANDS.into(), ..instance(slot("terrain.peak", dice.below(99) as u64), x as i64 * MU, y as i64 * MU) },
                };
                map = map.with_new_object(core, Some(layer), what, &mut bk).unwrap().0;
            }
        }
        let built = build(&map, &packs, &lines);
        let stands = |id: ObjectId| map.object(id).unwrap().name() == STANDS;
        let want = from_the_text(&map, &stands, &|_| false);
        assert_eq!(listed(&built), want, "seed {seed}");
        nested += usize::from(want.iter().any(|(_, on)| on.len() > 1));
        moved += usize::from(from_the_text(&map, &|_| false, &|_| false) != want);
        cased += want.iter().filter(|(id, _)| matches!(map.object(*id).unwrap().payload(), Payload::Line(_))).count();
    }
    assert!(nested > 1 && moved > 10 && cased > 50, "every rule is met: {nested} {moved} {cased}");

    let town = super::surfaces::LOOK;
    for seed in 0..40u64 {
        let mut dice = Dice(seed * 104_729 + 3);
        let mut bk = Bookkeeping::default();
        let mut map = super::surfaces::town(&mut bk);
        for core in [CoreKind::CityGround, CoreKind::CityStreets] {
            let (with, layers) = some_nodes(map, core, &mut dice, &mut bk);
            map = with;
            for _ in 0..12 {
                if layers.is_empty() {
                    break;
                }
                let layer = layers[dice.below(layers.len())];
                let (x, y) = (dice.below(5) as f64 * 20.0 - 40.0, dice.below(5) as f64 * 20.0 - 40.0);
                let area = super::biomes::square(x, y, 9.0);
                let what = match (core, dice.below(3)) {
                    (CoreKind::CityGround, _) => super::surfaces::surface(SurfaceKind::Garden, area),
                    (_, 0) => super::surfaces::surface(SurfaceKind::Square, area),
                    (_, 1) => route(vec![p(x, y), p(x + 15.0, y + 3.0)], RouteClass::Street, road()),
                    _ => instance(slot("town.nowhere", 1), x as i64 * MU, y as i64 * MU),
                };
                map = map.with_new_object(core, Some(layer), what, &mut bk).unwrap().0;
            }
        }
        assert_eq!(listed(&build(&map, &[], &look(town))), from_the_text(&map, &|_| false, &|_| false), "town, seed {seed}");
    }
}

/// §4.10, rule 7: a wall plan's floors and openings lie beneath all else in their core layers, its walls at its place in theirs.
#[test]
fn a_wall_plan_is_drawn_in_three_layers_beneath_what_they_hold() {
    let mut bk = Bookkeeping::default();
    let map = super::wall_plans::battle(&mut bk);
    let prop = || instance(slot("room.nothing", 1), 0, 0);
    let (map, floor) = add(&map, CoreKind::BattleFloors, prop(), &mut bk);
    let (map, below) = add(&map, CoreKind::BattleWalls, prop(), &mut bk);
    let (plan, _) = super::wall_plans::two_rooms();
    let stored = fantasymapcraft_battle::stored::write(&plan, super::wall_plans::CELL_LOG2).unwrap();
    let (map, plan) = add(&map, CoreKind::BattleWalls, ObjectContent::new("Rooms", Payload::WallPlan(stored)), &mut bk);
    let (map, above) = add(&map, CoreKind::BattleWalls, prop(), &mut bk);
    let (map, opening) = add(&map, CoreKind::BattleOpenings, prop(), &mut bk);
    let order: Vec<ObjectId> = listed(&build(&map, &[], &look(super::wall_plans::LOOK))).into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, [plan, floor, below, plan, above, plan, opening]);
}

/// §4.6: with a fill hidden, none of the symbols it placed is drawn, one changed by hand neither, and no other is lost.
#[test]
fn a_hidden_fills_symbols_are_not_drawn_as_the_format_says() {
    let packs = vec![symbols()];
    let mut bk = Bookkeeping::default();
    let area = |hidden| FillArea {
        shape: super::biomes::square(0.0, 0.0, 50.0),
        mix: vec![MixItem { symbol: slot("terrain.peak", 0), weight: 1, style: Default::default() }],
        spacing_mu: 10.0,
        density: 0.5,
        size: [65_536, 65_536],
        rotation: [0, 0],
        flip: false,
        edge_falloff: 0.0,
        keep_on_land: false,
        seed: Seed(1),
        recipe_version: 1,
        sources: Vec::new(),
        adapts: false,
        hidden,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    };
    let fill = |hidden| ObjectContent::new("Fells", Payload::FillArea(area(hidden)));
    let (mut map, id) = add(&new_map(&mut bk), CoreKind::WorldTerrain, fill(false), &mut bk);
    let mut placed = Vec::new();
    for (n, by_hand) in [(0, false), (1, true)] {
        let mut content = instance(slot("terrain.peak", n), n as i64 * 9 * MU, 0);
        if let Payload::Instance { area, placement, .. } = &mut content.payload {
            *area = Some((id, fantasymapcraft_doc::SlotKey { cell: [n as i32, 0], ordinal: 0 }));
            *placement = PlacementOverrides { pinned: by_hand, moved: by_hand, ..PlacementOverrides::default() };
        }
        let (with, one) = add(&map, CoreKind::WorldTerrain, content, &mut bk);
        map = with;
        placed.push(one);
    }
    let (map, own) = add(&map, CoreKind::WorldTerrain, instance(slot("terrain.peak", 5), 0, 40 * MU), &mut bk);
    let ids = |map: &Map| listed(&build(map, &packs, &look(super::LOOK))).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(ids(&map), [placed[0], placed[1], own]);
    assert_eq!(ids(&map.with_object(id, fill(true), &mut bk).unwrap()), [own]);
}

/// §4.3, `cell_sized`: a Battle map's grid is drawn with it and not without.
#[test]
fn a_battle_maps_grid_is_drawn_only_when_it_is_sized_in_cells() {
    let map = super::wall_plans::battle(&mut Bookkeeping::default());
    for sized in [false, true] {
        let map = map.with_settings(MapSettings { cell_sized: sized, ..map.settings().clone() }).unwrap();
        let built = build(&map, &[], &look(super::wall_plans::LOOK));
        let grid = built.list.items().iter().any(|i| matches!(i, Item::Group { layer: CoreKind::BattleGrid, items, .. } if !items.is_empty()));
        assert_eq!(grid, sized);
    }
}

/// §4.6, *Which symbol a slot shows*: the rule written there picks, for every seed, the one that is drawn, by weight.
#[test]
fn a_slot_shows_the_symbol_the_format_says() {
    let packs = vec![symbols()];
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    let seeds: Vec<u64> = (0..200).chain([u64::MAX, 1 << 63, 0x0102_0304_0506_0708]).collect();
    let mut want = BTreeMap::new();
    for (n, &seed) in seeds.iter().enumerate() {
        let (with, id) = add(&map, CoreKind::WorldTerrain, instance(slot("terrain.peak", seed), 0, n as i64 * MU), &mut bk);
        map = with;
        let mut hash = blake3::Hasher::new_derive_key(b"fantasymapcraft derive symbol variant v1");
        hash.update(&seed.to_le_bytes());
        let mut left = u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap()) % 9;
        let mut shown = "";
        for (symbol, weight) in [("peak-a", 1), ("peak-b", 3), ("peak-c", 5)] {
            shown = symbol;
            if left < weight {
                break;
            }
            left -= weight;
        }
        want.insert(id, shown.to_owned());
    }
    let built = build(&map, &packs, &look(super::LOOK));
    let mut drawn = BTreeMap::new();
    fn walk(items: &[Item], of: Option<ObjectId>, built: &Built, out: &mut BTreeMap<ObjectId, String>) {
        for item in items {
            match item {
                Item::Group { object, items, .. } => walk(items, object.or(of), built, out),
                Item::Instance { symbol, .. } => {
                    if let (Some(id), Some(fantasymapcraft_derive::SymbolDef::Art(art))) = (of, built.list.defs().symbol(*symbol)) {
                        out.insert(id, art.id().as_str().to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    walk(built.list.items(), None, &built, &mut drawn);
    assert_eq!(drawn, want);
    let times = |symbol: &str| want.values().filter(|s| *s == symbol).count();
    assert!(times("peak-a") > 5 && times("peak-a") < times("peak-b") && times("peak-b") < times("peak-c"));
}
