//! A town's key of places and a label's pointer line in the list (R6 C8). The key: each place
//! numbered where it stands, and a panel that lists them, as tall as its entries. The pointer line:
//! from a label to its place when the label stands away from it, and none when it is on it. The
//! pack and the faces are `labels`' test ones.

use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, InOrder, Item, Lod, NoProgress, Notice, Partition, PlaceKeyWhy, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{
    Align, Bookkeeping, CoreKind, Decoration, Label, LabelAnchor, LabelOverrides, Map, ObjectContent, Payload, PlaceKey, RefId, SurfaceKind,
};
use fantasymapcraft_geom::MultiPolygon;

use super::add;
use fantasymapcraft_pack::{ItemId, Pack, PackLimits};

use super::labels::{MANIFEST, PALETTE, bounds, fonts, inks, names, p, theme};
use super::realms::poly;
use super::surfaces::{surface, town};

/// A square of side 20 map units centred on (`x`, `y`).
fn square(x: f64, y: f64) -> ObjectContent {
    let mut s = surface(SurfaceKind::Square, poly(&[(x - 10.0, y - 10.0), (x + 10.0, y - 10.0), (x + 10.0, y + 10.0), (x - 10.0, y + 10.0)]));
    s.name = "Market".into();
    s
}

/// A town with a square at each of `at`, and their ids.
fn squares(at: &[(f64, f64)]) -> (Map, Vec<ObjectId>, Bookkeeping) {
    let mut bk = Bookkeeping::default();
    let mut map = town(&mut bk);
    let mut ids = Vec::new();
    for &(x, y) in at {
        let (m, id) = add(&map, CoreKind::CityStreets, square(x, y), &mut bk);
        map = m;
        ids.push(id);
    }
    (map, ids, bk)
}

fn keyed(map: &Map, bk: &mut Bookkeeping) -> Map {
    let key = PlaceKey { at: p(-300.0, -300.0), style: RefId::new("names.town").unwrap(), title: Some("Key".into()), order: Vec::new() };
    add(map, CoreKind::CityFinish, ObjectContent::new("Key", Payload::Decoration(Decoration::PlaceKey(key))), bk).0
}

/// `labels`' test pack made for towns: its names, palette and one look.
fn pack() -> Arc<Pack> {
    static PACK: OnceLock<Arc<Pack>> = OnceLock::new();
    PACK.get_or_init(|| {
        let city = |s: &str| s.replace("\"world\"", "\"city\"");
        let look = "id = \"named\"\nname = \"Named\"\nmode = \"city\"\ntheme = \"names\"\npalette = \"names\"\n";
        // A town's roles: its light is the streets', and it has no patterned one.
        let palette =
            city(PALETTE).replace("paper", "street").replace("forest = \"stipple\"\n", "").replace("forest = { grey = 60, pattern = \"stipple\" }\n", "");
        let theme = city(&theme()).replace("\"paper\"", "\"street\"").replace("\"forest\"", "\"ink\"");
        let manifest = city(MANIFEST);
        let files: [(&str, &[u8]); 4] = [
            ("pack.toml", manifest.as_bytes()),
            ("palettes/names.toml", palette.as_bytes()),
            ("themes/names.toml", theme.as_bytes()),
            ("looks/named.toml", look.as_bytes()),
        ];
        Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
    })
    .clone()
}

fn build(map: &Map) -> Built {
    build_in(map, super::extent())
}

/// The list of `map` over `region` only, as a tile is built.
fn build_in(map: &Map, region: fantasymapcraft_geom::GridRect) -> Built {
    let look = pack().look(&ItemId::new("named").unwrap()).unwrap().clone();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs = [pack()];
    let view = View { id: ViewId(1), map, packs: &packs, fonts: fonts(), workers: &InOrder };
    build_display_list(view, &look, Lod::FULL, region, &Partition::none(), &mut work).unwrap()
}

/// The filled shapes drawn, in drawing order.
fn shapes(built: &Built) -> Vec<MultiPolygon> {
    names(built).into_iter().filter_map(|i| if let Item::Path { geom, .. } = i { Some(MultiPolygon::clone(&geom)) } else { None }).collect()
}

fn within(inner: [f64; 4], outer: [f64; 4]) -> bool {
    inner[0] >= outer[0] && inner[1] >= outer[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

/// Each square gets its number on it; the panel holds the heading and an entry for each, below the
/// key's corner, and grows when a place is added.
#[test]
fn a_key_numbers_each_place_on_it_and_lists_them_in_a_panel_that_grows_with_them() {
    let (map, _, mut bk) = squares(&[(100.0, -100.0), (-100.0, 150.0)]);
    let two = build(&keyed(&map, &mut bk));
    let (more, _, mut bk) = squares(&[(100.0, -100.0), (-100.0, 150.0), (150.0, 150.0)]);
    let three = build(&keyed(&more, &mut bk));
    let panel = |built: &Built| {
        let all = shapes(built);
        let corner = |b: [f64; 4]| (b[0] + 300.0).abs() < 1.0 && (b[1] + 300.0).abs() < 1.0;
        let area = |b: [f64; 4]| (b[2] - b[0]) * (b[3] - b[1]);
        let at = all.iter().map(bounds).filter(|&b| corner(b));
        at.max_by(|a, b| area(*a).total_cmp(&area(*b))).expect("a panel at the key's corner")
    };
    let (small, large) = (panel(&two), panel(&three));
    assert!(large[3] > small[3], "a third place makes the panel taller: {small:?}, {large:?}");
    let words = inks(&two);
    // The heading and two entries in the panel, and the two numbers on their squares.
    let listed = words.iter().filter(|w| within(bounds(w), small)).count();
    assert_eq!(listed, 3, "the heading and an entry for each place");
    for (x, y) in [(100.0, -100.0), (-100.0, 150.0)] {
        let on = words.iter().filter(|w| within(bounds(w), [x - 10.0, y - 10.0, x + 10.0, y + 10.0])).count();
        assert_eq!(on, 1, "one number on the square at ({x}, {y})");
    }
    assert!(build(&map).list.items().len() < two.list.items().len(), "without a key, no numbers");
}

/// A place hidden (its core layer, its user layer or its group hidden, or at 0 % opacity) keeps
/// its number, in the key too, but shows no number on the map; the others keep theirs. The hidden
/// place reads first, so the one left would be renumbered if hiding changed the numbers.
#[test]
fn a_hidden_place_keeps_its_number_in_the_key_but_shows_none_on_the_map() {
    let (map, _, mut bk) = squares(&[(100.0, -100.0)]);
    let (map, group) = map.with_new_node(CoreKind::CityStreets, None, "Old town", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::CityStreets, Some(group), "Market", false, &mut bk).unwrap();
    // Above the other, so it reads first and takes number 1.
    let map = map.with_new_object(CoreKind::CityStreets, Some(layer), square(200.0, -200.0), &mut bk).unwrap().0;
    let map = keyed(&map, &mut bk);
    // The words on each square, and in the key's panel.
    let words = |map: &Map| {
        let words = inks(&build(map));
        let on = |x: f64, y: f64| -> Vec<_> { words.iter().filter(|w| within(bounds(w), [x - 10.0, y - 10.0, x + 10.0, y + 10.0])).cloned().collect() };
        let panel: Vec<_> =
            words.iter().filter(|w| bounds(w)[0] >= -301.0 && bounds(w)[1] >= -301.0 && bounds(w)[2] < -100.0 && bounds(w)[3] < -150.0).cloned().collect();
        (on(200.0, -200.0), on(100.0, -100.0), panel)
    };
    let (first, second, panel) = words(&map);
    assert_eq!((first.len(), second.len(), panel.len()), (1, 1, 3), "each place shows its number; the key its heading and an entry for each");
    assert_ne!(first, second, "the two places show different numbers");
    use fantasymapcraft_doc::LayerTarget;
    for (what, hidden) in [
        ("its user layer hidden", map.with_visible(LayerTarget::Node(layer), false).unwrap()),
        ("its user layer at 0 %", map.with_node_opacity(layer, 0).unwrap()),
        ("its group hidden", map.with_visible(LayerTarget::Node(group), false).unwrap()),
        ("its group at 0 %", map.with_node_opacity(group, 0).unwrap()),
    ] {
        let (a, b, key) = words(&hidden);
        assert!(a.is_empty(), "{what}: no number on it");
        assert_eq!(b, second, "{what}: the other keeps its own number");
        assert_eq!(key, panel, "{what}: the key as it was");
    }
    let streets = map.with_visible(LayerTarget::Core(CoreKind::CityStreets), false).unwrap();
    let (a, b, key) = words(&streets);
    assert!(a.is_empty() && b.is_empty(), "their core layer hidden: no numbers on the map");
    assert_eq!(key, panel, "their core layer hidden: the key as it was");
}

fn label_to(at: (f64, f64), leader: Option<ObjectId>) -> ObjectContent {
    let label = Label {
        text: "Fish Market".into(),
        style: RefId::new("names.town").unwrap(),
        anchor: LabelAnchor::Point(p(at.0, at.1)),
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader,
    };
    ObjectContent::new("Fish Market", Payload::Label(label))
}

/// A label away from its place gets a line that reaches the place; one standing on it gets none,
/// and neither does a label with no place to point to.
#[test]
fn a_pointer_line_reaches_its_place_only_when_the_label_stands_away() {
    let (map, ids, mut bk) = squares(&[(100.0, -100.0)]);
    let plain = shapes(&build(&add(&map, CoreKind::CityNames, label_to((0.0, 0.0), None), &mut bk).0)).len();
    let away = build(&add(&map, CoreKind::CityNames, label_to((0.0, 0.0), Some(ids[0])), &mut bk).0);
    let on = build(&add(&map, CoreKind::CityNames, label_to((100.0, -100.0), Some(ids[0])), &mut bk).0);
    let away_shapes = shapes(&away);
    assert_eq!(away_shapes.len(), plain + 1, "one more shape: the line");
    let reaches = away_shapes.iter().any(|s| {
        let b = bounds(s);
        b[2] >= 99.0 && b[1] <= -99.0 && b[0] < 50.0 && b[3] > -50.0
    });
    assert!(reaches, "a line from the label to the square's middle");
    assert_eq!(shapes(&on).len(), plain, "on its place, no line");
}

/// Each tile draws of the numbers, the key and a pointer line exactly what the whole map draws
/// where the tile is: a line across the tiles' edge, the panel, a number in each.
#[test]
fn every_tile_draws_the_same_numbers_key_and_pointer_line() {
    let (map, ids, mut bk) = squares(&[(100.0, -100.0), (-100.0, 150.0)]);
    let map = keyed(&map, &mut bk);
    let map = add(&map, CoreKind::CityNames, label_to((-60.0, 40.0), Some(ids[0])), &mut bk).0;
    let whole = build(&map);
    let e = 1 << 20;
    let halves = [
        fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(-e, -e), fantasymapcraft_geom::GridPoint::new(0, e)),
        fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, -e), fantasymapcraft_geom::GridPoint::new(e, e)),
    ];
    // Each polygon drawn: a tile draws a shape of many parts with only the parts it reaches.
    let parts = |gs: Vec<MultiPolygon>| -> Vec<fantasymapcraft_geom::Polygon> { gs.iter().flat_map(|g| g.polygons().to_vec()).collect() };
    let (all_shapes, all_inks) = (parts(shapes(&whole)), parts(inks(&whole).into_iter().map(|i| MultiPolygon::clone(&i)).collect()));
    let mut seen = 0;
    for region in halves {
        let tile = build_in(&map, region);
        let meets = |g: &&fantasymapcraft_geom::Polygon| g.outer().bounds().intersects(&region);
        let (tile_shapes, tile_inks) = (parts(shapes(&tile)), parts(inks(&tile).into_iter().map(|i| MultiPolygon::clone(&i)).collect()));
        // What the whole draws where the tile is, the tile draws; and it draws nothing the whole does
        // not (a label it reaches is drawn whole, its pointer line with it).
        for (what, all, tile) in [("shapes", &all_shapes, &tile_shapes), ("letters", &all_inks, &tile_inks)] {
            assert!(all.iter().filter(meets).all(|g| tile.contains(g)), "a tile leaves out {what} the whole draws there");
            assert!(tile.iter().all(|g| all.contains(g)), "a tile draws {what} the whole does not");
        }
        seen += tile_shapes.len();
    }
    assert!(seen > all_shapes.len(), "the pointer line crosses the tiles' edge, so both draw it");
}

/// A second key is not drawn, and the list says so; a key on a map that is not a town is not
/// drawn either; a town with no places shows the heading alone and says why.
#[test]
fn one_key_is_drawn_and_what_it_cannot_show_is_said() {
    let (map, _, mut bk) = squares(&[(100.0, -100.0)]);
    let one = keyed(&map, &mut bk);
    let two = keyed(&one, &mut bk);
    let (a, b) = (build(&one), build(&two));
    assert_eq!(names(&a).len(), names(&b).len(), "the second key draws nothing");
    assert!(b.notices.iter().any(|n| matches!(n, Notice::PlaceKey { why: PlaceKeyWhy::Second { count: 1 } })), "{:?}", b.notices);
    let (empty, _, mut bk) = squares(&[]);
    let bare = build(&keyed(&empty, &mut bk));
    assert_eq!(inks(&bare).len(), 1, "the heading alone");
    assert!(bare.notices.iter().any(|n| matches!(n, Notice::PlaceKey { why: PlaceKeyWhy::NoPlaces })), "{:?}", bare.notices);
}

/// Past what its panel holds, the key lists its columns' worth and how many more there are, and the
/// list says so; the map numbers at most 999 and says how many there are in all.
#[test]
fn a_town_of_more_places_than_the_key_holds_is_told_how_many_more() {
    let at: Vec<(f64, f64)> = (0..1000).map(|i| (f64::from(i % 40) * 25.0 - 500.0, f64::from(i / 40) * 25.0 - 300.0)).collect();
    let (map, _, mut bk) = squares(&at);
    let built = build(&keyed(&map, &mut bk));
    let listed = fantasymapcraft_derive::KEY_COLUMNS * fantasymapcraft_derive::KEY_ROWS;
    let why = PlaceKeyWhy::LeftOut { listed: listed as u64, numbered: 999, total: 1000 };
    assert!(built.notices.contains(&Notice::PlaceKey { why }), "{:?}", built.notices);
    // Numbers on 999 places, a heading, the entries listed and the line of how many more.
    assert_eq!(inks(&built).len(), 999 + 1 + listed + 1);
}

/// A pointer line to a place on a hidden layer is not drawn.
#[test]
fn no_pointer_line_reaches_a_hidden_place() {
    let (map, ids, mut bk) = squares(&[(100.0, -100.0)]);
    let hide = |m: Map| m.with_visible(fantasymapcraft_doc::LayerTarget::Core(CoreKind::CityStreets), false).unwrap();
    let plain = hide(add(&map, CoreKind::CityNames, label_to((0.0, 0.0), None), &mut bk).0);
    let pointed = hide(add(&map, CoreKind::CityNames, label_to((0.0, 0.0), Some(ids[0])), &mut bk).0);
    assert_eq!(shapes(&build(&pointed)), shapes(&build(&plain)), "the square is hidden, and so is the line to it");
}

/// Review of #1013: a key left out for want of room says nothing of what it would not have shown: only that it is left out.
#[test]
fn a_key_left_out_for_want_of_room_says_nothing_else() {
    let at: Vec<(f64, f64)> = (0..200).map(|i| (f64::from(i % 20) * 22.0 - 200.0, f64::from(i / 20) * 22.0 - 200.0)).collect();
    let (map, _, mut bk) = squares(&at);
    let map = keyed(&map, &mut bk);
    let look = pack().look(&ItemId::new("named").unwrap()).unwrap().clone();
    let (packs, cancel) = ([pack()], CancelToken::new());
    let made = |room: u64| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress).in_room(room).leaving_out();
        let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: fonts(), workers: &InOrder };
        (build_display_list(view, &look, Lod::FULL, super::extent(), &Partition::none(), &mut work), work.room_needed())
    };
    let needed = made(u64::MAX).1;
    let mut without = 0;
    for i in 0..8 {
        let Ok(built) = made(needed / 8 * i).0 else { continue };
        let left = built.notices.iter().any(|n| matches!(n, Notice::NoRoom { layer: CoreKind::CityFinish, .. }));
        let why = built.notices.iter().any(|n| matches!(n, Notice::PlaceKey { .. }));
        assert!(left != why, "{:?}", built.notices);
        without += usize::from(left);
    }
    assert!(without > 0);
}
