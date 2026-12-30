//! The ground of a Battle map outdoors (D338) in Stone and Timber's palette: `derive` makes its colours of the look's, so the palette's
//! own rules, which hold roles apart, do not see them.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Item, Lod, NoProgress, Paint, Partition, PathStyle, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, Payload, Surface, SurfaceKind as K};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Pack, PackLimits, Role};
use fantasymapcraft_pack_build::palette::{FLOOR, View as Seen, colour_of, delta_e};

fn pack() -> Pack {
    fn files(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().into_string().unwrap());
            if entry.path().is_dir() { files(&entry.path(), &format!("{name}/"), out) } else { out.push((name, std::fs::read(entry.path()).unwrap())) }
        }
    }
    let mut all = Vec::new();
    files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/battle-stone-and-timber"), "", &mut all);
    let all: Vec<(&str, &[u8])> = all.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    Pack::load(&all, &PackLimits::default()).unwrap()
}

/// What the area of `kind` is filled with.
fn fill(pack: &Arc<Pack>, kind: K) -> Colour {
    let at = |x, y| GridPoint::new(x, y);
    let side = 1 << 18;
    let extent = GridRect::new(at(0, 0), at(side, side));
    let id = MapId::from_bytes([1; 16]);
    let meta = MapMeta { id, kind: MapKind::Battle, title: String::new(), extent, seed: Seed(1), grid: None, min_feature_mu: 0.5, limits: Limits::default() };
    let mut bk = Bookkeeping::default();
    let ring = Ring::new([at(0, 0), at(side, 0), at(side, side), at(0, side)], &Limits::default()).unwrap();
    let area = Surface::new(kind, MultiPolygon::new([Polygon::new(ring, [])]));
    let map =
        Map::new(meta, &mut bk).unwrap().with_new_object(CoreKind::BattleGround, None, ObjectContent::new("", Payload::Surface(area)), &mut bk).unwrap().0;
    let (packs, cancel) = ([Arc::clone(pack)], CancelToken::new());
    let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: Fonts::none(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(view, pack.looks().next().unwrap(), Lod::FULL, extent, &Partition::none(), &mut work).unwrap();
    fn first(items: &[Item], inside: bool) -> Option<Colour> {
        items.iter().find_map(|item| match item {
            Item::Path { style: PathStyle::Fill, paint: Paint::Solid(c), .. } if inside => Some(*c),
            // What is in a clip inside the area's own group is laid on it, or beside it.
            Item::Group { object, items, .. } if !inside => first(items, object.is_some()),
            _ => None,
        })
    }
    first(built.list.items(), false).unwrap()
}

/// Bog, bare stone, rock and deep water are told from each other and from all other ground by their colour, to who sees no red, no green or
/// no blue too. Not held is stone beside grass and boards, whose colours the look's own roles are (D327): cracks, tufts and joints tell those.
#[test]
fn the_ground_outdoors_is_told_apart_in_every_view() {
    let pack = Arc::new(pack());
    let palette = pack.palettes().next().unwrap();
    let mut colours = [K::Bog, K::Stone, K::Rock, K::DeepWater, K::Water, K::Grass, K::Dirt].map(|k| (k, fill(&pack, k))).to_vec();
    // Under stones and boards the joints are laid first.
    colours.extend([(K::Flagstone, Role::Floor), (K::Planks, Role::Planks)].map(|(k, role)| (k, colour_of(palette, role).unwrap())));
    for (i, (a, one)) in colours.iter().enumerate().take(4) {
        for (b, other) in &colours[i + 1..] {
            for view in Seen::ALL {
                let told_by_marks = *a == K::Stone && matches!(b, K::Grass | K::Planks);
                let apart = delta_e(*one, *other, view);
                assert!(apart >= FLOOR || told_by_marks, "{a:?} {one:?} and {b:?} {other:?}, {}: {apart:.3}", view.name());
            }
        }
    }
}
