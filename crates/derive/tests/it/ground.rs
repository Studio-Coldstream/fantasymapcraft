//! The ground under placed symbols (R5 BI1b): a symbol's `ground` parts take the colour the map has
//! where it stands.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, Fonts, GivenCoasts, InOrder, Item, Lod, NoProgress, Paint, Partition, Sheets, SymbolDef, View, ViewId, Work,
    build_display_list_given,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Map, Payload, RefId, RoleColour};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Ring, boolean};
use fantasymapcraft_pack::{Colour, Geometry, Pack, PackLimits, Role};

use super::biomes::{biome, drawn, square};
use super::instances::{build, instance, packs, slot};
use super::{LOOK, add, look, new_map, region};

/// The test pack's ground.
const PLAIN: Colour = Colour([0xc0, 0xa0, 0x70, 0xff]);

/// The `ground` colour symbol `id` is drawn with.
fn ground(built: &Built, id: ObjectId) -> Colour {
    paint(built, id, Role::Ground)
}

/// The colour symbol `id` paints `role` with.
fn paint(built: &Built, id: ObjectId, role: Role) -> Colour {
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        let Item::Group { object, items, .. } = item else { continue };
        if *object == Some(id) {
            let [Item::Instance { paints, .. }] = &items[..] else { panic!("a symbol in one piece: {items:?}") };
            let Some(Paint::Solid(c)) = paints.paint(role) else { panic!("a plain colour") };
            return c;
        }
        stack.extend(items);
    }
    panic!("not drawn")
}

/// The colour the biome `id` leaves at (`x`, `y`) over the plain ground: its drawn areas there,
/// painted one over the other.
fn shown_at(built: &Built, id: ObjectId, colour: Colour, x: f64, y: f64) -> Colour {
    let probe = square(x - 0.01, y - 0.01, 0.02);
    let mut out = PLAIN.0.map(f64::from);
    for (area, alpha) in drawn(built, id) {
        if boolean(&probe, &area, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty() {
            for (under, over) in out.iter_mut().zip(colour.0.map(f64::from)).take(3) {
                *under += (over - *under) * f64::from(alpha) / 255.0;
            }
        }
    }
    Colour(out.map(|c| c.round() as u8))
}

fn near(a: Colour, b: Colour) -> bool {
    a.0.iter().zip(b.0).all(|(a, b)| a.abs_diff(b) <= 3)
}

/// A map of land 200 map units a side, with symbols standing at `at`.
fn standing(bk: &mut Bookkeeping, at: &[(f64, f64)]) -> (Map, Vec<ObjectId>) {
    let (mut map, _) = add(&new_map(bk), CoreKind::WorldLand, region(bk, square(0.0, 0.0, 200.0)), bk);
    let mut ids = Vec::new();
    for &(x, y) in at {
        let (next, id) = add(&map, CoreKind::WorldTerrain, instance(slot("terrain.peak", 1), (x * 1024.0) as i64, (y * 1024.0) as i64), bk);
        map = next;
        ids.push(id);
    }
    (map, ids)
}

#[test]
fn a_symbols_ground_is_the_colour_the_biome_shows_where_it_stands() {
    let mut bk = Bookkeeping::default();
    // In the core, in the fade (nearer, further, round a corner), past it.
    let at = [(100.0, 100.0), (46.3, 100.0), (33.1, 100.0), (44.2, 42.9), (20.0, 100.0)];
    let (map, ids) = standing(&mut bk, &at);
    let (map, grass) = add(&map, CoreKind::WorldLand, biome(square(50.0, 50.0, 100.0), "biome_grass", 24), &mut bk);
    let built = build(&map, &packs());
    let full = drawn(&built, grass).pop().unwrap();
    assert_eq!(full.1, 255);
    let colours: Vec<Colour> = ids.iter().map(|&id| ground(&built, id)).collect();
    for (&(x, y), &c) in at.iter().zip(&colours) {
        let map_shows = shown_at(&built, grass, colours[0], x, y);
        assert!(near(c, map_shows), "at {x}, {y}: {c:?}, the map shows {map_shows:?}");
    }
    assert!(!near(colours[0], PLAIN) && !near(colours[1], PLAIN) && !near(colours[1], colours[0]));
    assert_eq!(colours[4], PLAIN);
}

#[test]
fn a_symbols_ground_follows_the_order_and_what_shows() {
    let mut bk = Bookkeeping::default();
    let (map, ids) = standing(&mut bk, &[(100.0, 100.0)]);
    let core = |s: &str| biome(square(50.0, 50.0, 100.0), s, 0);
    let (map, _) = add(&map, CoreKind::WorldLand, core("biome_grass"), &mut bk);
    let grass = ground(&build(&map, &packs()), ids[0]);
    let (map, upper) = map.with_new_node(CoreKind::WorldLand, None, "Upper", false, &mut bk).unwrap();
    let (desert_over, _) = map.with_new_object(CoreKind::WorldLand, Some(upper), core("biome_desert"), &mut bk).unwrap();
    let desert = ground(&build(&desert_over, &packs()), ids[0]);
    assert_ne!(desert, grass, "the later one is on top");

    let hidden = desert_over.with_visible(LayerTarget::Node(upper), false).unwrap();
    assert_eq!(ground(&build(&hidden, &packs()), ids[0]), grass);
    let half = ground(&build(&desert_over.with_node_opacity(upper, 50).unwrap(), &packs()), ids[0]);
    assert!(half != grass && half != desert, "half over the other: {half:?}");

    // A translucent layer fades as one: what its own desert covers does not show through it.
    let (both, under) = map.with_new_object(CoreKind::WorldLand, Some(upper), core("biome_waste"), &mut bk).unwrap();
    let (both, _) = both.with_new_object(CoreKind::WorldLand, Some(upper), core("biome_desert"), &mut bk).unwrap();
    let both = both.with_node_opacity(upper, 50).unwrap();
    assert_eq!(ground(&build(&both, &packs()), ids[0]), half, "over {under:?}");

    // Land of a later layer covers the biomes below.
    let (covered, _) = map.with_new_object(CoreKind::WorldLand, Some(upper), region(&mut bk, square(90.0, 90.0, 20.0)), &mut bk).unwrap();
    assert_eq!(ground(&build(&covered, &packs()), ids[0]), PLAIN);
}

#[test]
fn off_the_land_shown_a_symbols_ground_is_plain() {
    let mut bk = Bookkeeping::default();
    // On the land, past its coast at x = 200, and where a lake is put below.
    let (map, ids) = standing(&mut bk, &[(180.0, 100.0), (220.0, 100.0), (180.0, 60.0)]);
    let (map, _) = add(&map, CoreKind::WorldLand, biome(square(150.0, 50.0, 100.0), "biome_grass", 4), &mut bk);
    let colours = |map: &Map| ids.iter().map(|&id| ground(&build(map, &packs()), id)).collect::<Vec<_>>();
    let green = colours(&map)[0];
    assert_ne!(green, PLAIN);
    assert_eq!(colours(&map), [green, PLAIN, green]);
    let (lake, _) = add(&map, CoreKind::WorldWater, region(&mut bk, square(170.0, 50.0, 20.0)), &mut bk);
    assert_eq!(colours(&lake), [green, PLAIN, PLAIN]);

    // All the land hidden, the biome's layer shown: the biome draws nothing to stand on.
    let (map, upper) = new_map(&mut bk).with_new_node(CoreKind::WorldLand, None, "Biomes", false, &mut bk).unwrap();
    let lower = map.layer(CoreKind::WorldLand).unwrap().nodes[0].id;
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(lower), region(&mut bk, square(0.0, 0.0, 200.0)), &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, Some(upper), biome(square(50.0, 50.0, 100.0), "biome_grass", 4), &mut bk).unwrap();
    let (map, id) = add(&map, CoreKind::WorldTerrain, instance(slot("terrain.peak", 1), 100 << 10, 100 << 10), &mut bk);
    assert_eq!(ground(&build(&map, &packs()), id), green);
    let hidden = map.with_visible(LayerTarget::Node(lower), false).unwrap();
    assert_eq!(ground(&build(&hidden, &packs()), id), PLAIN);
}

#[test]
fn a_symbols_own_ground_colour_wins() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 200.0)), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, biome(square(50.0, 50.0, 100.0), "biome_grass", 4), &mut bk);
    let mut hill = instance(slot("terrain.peak", 1), 100 << 10, 100 << 10);
    let red = [0xa0, 0x20, 0x20, 0xff];
    hill.style.colours.push(RoleColour { role: RefId::new("ground").unwrap(), rgba: red });
    let (map, id) = add(&map, CoreKind::WorldTerrain, hill, &mut bk);
    assert_eq!(pieces(&build(&map, &packs()), id).last().unwrap().1, Colour(red), "the body, over what melts");
}

/// The items symbol `id` is drawn in.
fn items_of(built: &Built, id: ObjectId) -> &[Item] {
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        let Item::Group { object, items, .. } = item else { continue };
        if *object == Some(id) {
            return items;
        }
        stack.extend(items);
    }
    panic!("not drawn")
}

/// The ground symbol `id` is drawn on, without its shaded side, in order: each area on the map and its colour.
fn pieces(built: &Built, id: ObjectId) -> Vec<(MultiPolygon, Colour)> {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let mut out = Vec::new();
    let mut add = |item: &Item, clip: Option<&MultiPolygon>| {
        let Item::Instance { symbol, xform, paints } = item else { panic!("a symbol: {item:?}") };
        let Some(SymbolDef::Art(art)) = built.list.defs().symbol(*symbol) else { panic!("a drawing") };
        for part in art.parts().iter().filter(|p| p.role == Role::Ground) {
            let Some(Paint::Solid(colour)) = paints.paint(Role::Ground) else { continue };
            let Geometry::Fill(region) = &part.geometry else { panic!("filled") };
            let on = |p: &GridPoint| {
                let [x, y] = xform.apply(p.x as f64, p.y as f64);
                GridPoint::new(x.round() as i64, y.round() as i64)
            };
            let rings: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().map(on).collect()).collect();
            let area = MultiPolygon::from_loops(&rings, &limits, &budget).unwrap();
            out.push((clip.map_or_else(|| area.clone(), |c| boolean(&area, c, BoolOp::Intersection, &limits, &budget).unwrap()), colour));
        }
    };
    let mut melted = false;
    for item in items_of(built, id) {
        match item {
            // The first is the ground's, the next its shaded side's.
            Item::Group { clip: Some(clip), items, .. } if !melted => {
                melted = true;
                items.iter().for_each(|i| add(i, built.list.defs().clip(*clip).map(|c| &**c)));
            }
            Item::Group { .. } => {}
            item => add(item, None),
        }
    }
    out
}

/// What `pieces` show at (`x`, `y`) map units, one laid over the other.
fn seen(pieces: &[(MultiPolygon, Colour)], x: f64, y: f64) -> Option<Colour> {
    let probe = square(x - 0.01, y - 0.01, 0.02);
    let over = |area: &MultiPolygon| boolean(&probe, area, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty();
    let mut out: Option<[f64; 3]> = None;
    for (_, Colour([r, g, b, a])) in pieces.iter().filter(|(area, _)| over(area)) {
        let (new, a) = ([r, g, b].map(|&v| f64::from(v)), f64::from(*a) / 255.0);
        assert!(out.is_some() || a == 1.0, "nothing behind shows through");
        out = Some(out.map_or(new, |was| [0, 1, 2].map(|k| was[k] + (new[k] - was[k]) * a)));
    }
    out.map(|c| Colour([c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, 255]))
}

/// The list of `map` over `region` alone, as a tile is made, with what `given` keeps.
fn build_in(map: &Map, packs: &[Arc<Pack>], region: GridRect, given: &GivenCoasts) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs, fonts: Fonts::none(), workers: &InOrder };
    build_display_list_given(view, &look(LOOK), given, Lod::FULL, region, &Partition::none(), &mut work).unwrap()
}

/// A mound 40 map units wide and as high, its foot at (`x`, 100).
fn mound(x: i64, own: &[(&str, [u8; 4])]) -> fantasymapcraft_doc::ObjectContent {
    let mut mound = instance(slot("terrain.mound", 1), x << 10, 100 << 10);
    if let Payload::Instance { xform, .. } = &mut mound.payload {
        xform.scale *= 20;
    }
    mound.style.colours.extend(own.iter().map(|(role, rgba)| RoleColour { role: RefId::new(*role).unwrap(), rgba: *rgba }));
    mound
}

/// A mound across the edge of a biome has, along its foot, the ground below it, and hides what is behind it as before; one
/// on ground of one colour is drawn as it is, in one piece.
#[test]
fn the_foot_of_a_symbol_across_a_biomes_edge_has_the_ground_below_it() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
    let (map, across) = add(&map, CoreKind::WorldTerrain, mound(100, &[]), &mut bk);
    let (map, within) = add(&map, CoreKind::WorldTerrain, mound(300, &[]), &mut bk);
    let packs = shaded();
    let whole: Vec<MultiPolygon> = pieces(&build(&map, &packs), across).into_iter().map(|(area, _)| area).collect();
    assert_eq!(whole.len(), 1);
    let (map, grass) = add(&map, CoreKind::WorldLand, biome(square(110.0, 50.0, 280.0), "biome_tundra", 16), &mut bk);
    let built = build(&map, &packs);
    let tundra = paint(&built, within, Role::Ground);
    assert_eq!(pieces(&built, within).len(), 1);
    let cut = pieces(&built, across);
    let mut colours = std::collections::BTreeSet::new();
    for k in 1..40 {
        let x = 80.0 + f64::from(k);
        let (foot, below) = (seen(&cut, x, 99.9).unwrap(), shown_at(&built, grass, tundra, x, 100.1));
        // Within a band of the fade, whose bands and the pieces do not end at the same places.
        assert!(foot.0.iter().zip(below.0).all(|(a, b)| a.abs_diff(b) <= 10), "at {x}: {foot:?} on {below:?}");
        colours.insert(foot.0);
    }
    assert!(colours.len() > 5, "from one to the other in steps: {colours:?}");
    let all = MultiPolygon::from_loops(
        &cut.iter().flat_map(|(area, _)| area.rings().map(|r| r.points().to_vec())).collect::<Vec<_>>(),
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    let left = boolean(&whole[0], &all, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
    assert!((left.twice_area() as f64) < 0.001 * whole[0].twice_area() as f64, "the body hides all it did");

    // The same in every tile, and when what it is cut into is kept from tile to tile.
    let given = GivenCoasts::new().with_sheets(Arc::new(Sheets::default()));
    for _ in 0..2 {
        assert_eq!(pieces(&build_in(&map, &packs, GridRect::new(GridPoint::new(90 << 10, 0), GridPoint::new(95 << 10, 200 << 10)), &given), across), cut);
    }
}

/// A mound given a colour has it at its top and the ground's at its foot, its shaded side as well; what is no part of the
/// land, as a keep, has its own colour to the foot.
#[test]
fn a_hill_of_its_own_colour_melts_into_the_ground_and_a_keep_does_not() {
    let mut bk = Bookkeeping::default();
    let (red, dark) = ([0xa0, 0x20, 0x20, 0xff], [0x60, 0x10, 0x10, 0xff]);
    let own = [("ground", red), ("shade", dark)];
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
    let (map, hill) = add(&map, CoreKind::WorldTerrain, mound(100, &own), &mut bk);
    let mut keep = mound(200, &own);
    if let Payload::Instance { choice, .. } = &mut keep.payload {
        *choice = slot("place.keep", 1);
    }
    let (map, keep) = add(&map, CoreKind::WorldTerrain, keep, &mut bk);
    let built = build(&map, &shaded());
    let cut = pieces(&built, hill);
    // The mound's left side is its ground's, from the left foot to the box's far corner.
    assert_eq!(seen(&cut, 81.0, 65.0), Some(Colour(red)));
    assert!(near(seen(&cut, 90.0, 99.9).unwrap(), PLAIN));
    let reds: Vec<u8> = (60..100).filter_map(|y| seen(&cut, 90.0, f64::from(y))).map(|c| c.0[1]).collect();
    assert!(reds.is_sorted() && reds.windows(2).all(|w| w[1] - w[0] < 30), "gently, never back: {reds:?}");
    assert_eq!(pieces(&built, keep).iter().map(|p| p.1).collect::<Vec<_>>(), [Colour(red)]);
}

/// A pack of a mound, all ground, and a keep, whose walls are another colour: both with a shaded
/// side of an opaque `shade`.
fn shaded() -> Vec<Arc<Pack>> {
    many_mounds(0)
}

/// [`shaded`], with `more` mounds, each of a slot of its own.
fn many_mounds(more: usize) -> Vec<Arc<Pack>> {
    let manifest = "format = 1\nid = \"test-shaded\"\nversion = 1\nname = \"Shaded\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let palette = r##"
id = "shades"
name = "Shades"
mode = "world"

[roles]
ground = "#c0a070"
shade = "#907040"
settlement = "#b05040"

[print]
ground = { grey = 255 }
shade = { grey = 128 }
settlement = { grey = 60 }
"##;
    let part = |role: &str, kind: &str, x: i64| {
        format!("\n[[parts]]\nrole = \"{role}\"\nkind = \"{kind}\"\nfill = [{{ outer = [[{x}, 0], [{x}, 4096], [4096, 4096]] }}]\n")
    };
    let symbol = |id: &str, slot: &str, parts: String| {
        let head = format!(
            "id = \"{id}\"\nmode = \"world\"\nslot = \"{slot}\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 4096]\nanchor = [2048, 4096]\ndefault_size = 2048\n"
        );
        format!("{head}footprint = {{ outer = [[0, 3072], [0, 4096], [4096, 4096], [4096, 3072]] }}\n{parts}")
    };
    let mound = symbol("mound", "terrain.mound", part("ground", "fill", 0) + &part("shade", "shade", 2048));
    let keep = symbol("keep", "place.keep", part("ground", "fill", 0) + &part("settlement", "fill", 1024) + &part("shade", "shade", 2048));
    let mut files = vec![("pack.toml".to_owned(), manifest.to_owned()), ("palettes/shades.toml".to_owned(), palette.to_owned())];
    files.extend([("symbols/mound.toml".to_owned(), mound), ("symbols/keep.toml".to_owned(), keep)]);
    for k in 0..more {
        let parts = part("ground", "fill", 0) + &part("shade", "shade", 1024 + k as i64);
        files.push((format!("symbols/mound{k}.toml"), symbol(&format!("mound{k}"), &format!("terrain.mound{k}"), parts)));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(name, text)| (name.as_str(), text.as_bytes())).collect();
    vec![Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())]
}

#[test]
fn a_hills_shade_keeps_its_proportion_to_the_ground_and_a_walls_shade_stays() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 200.0)), &mut bk);
    let at = |s: &str, x: i64| instance(slot(s, 1), x << 10, 100 << 10);
    let (map, mound) = add(&map, CoreKind::WorldTerrain, at("terrain.mound", 80), &mut bk);
    let (map, keep) = add(&map, CoreKind::WorldTerrain, at("place.keep", 120), &mut bk);
    let packs = shaded();
    let plain = build(&map, &packs);
    let (ground_was, shade_was) = (paint(&plain, mound, Role::Ground), paint(&plain, mound, Role::Shade));

    let (map, _) = add(&map, CoreKind::WorldLand, biome(square(50.0, 50.0, 100.0), "biome_tundra", 4), &mut bk);
    let built = build(&map, &packs);
    let (ground_is, shade_is) = (paint(&built, mound, Role::Ground), paint(&built, mound, Role::Shade));
    assert_eq!(ground(&built, keep), ground_is);
    for k in 0..3 {
        assert_ne!(ground_is.0[k], ground_was.0[k]);
        let ratio = |shade: Colour, ground: Colour| f64::from(shade.0[k]) / f64::from(ground.0[k]);
        assert!((ratio(shade_is, ground_is) - ratio(shade_was, ground_was)).abs() < 0.01, "channel {k}");
    }
    assert_eq!(paint(&built, keep, Role::Shade), shade_was);
}

/// Whether a symbol melts, and in what, follows from it and the ground alone: in a tile that holds only it, it is drawn as in the
/// whole map, whatever and however much else that has.
#[test]
fn a_foot_is_drawn_alike_in_a_tile_and_in_a_map_of_many() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
    let (mut map, _) = add(&map, CoreKind::WorldLand, biome(square(110.0, 50.0, 280.0), "biome_tundra", 16), &mut bk);
    // As many different drawings as there are, each cut its own way: more than any cap on what a build may cut.
    let many = many_mounds(1000);
    for (k, x) in (0..1000).flat_map(|k| [(k, 104 + k % 12), (k, 340)]) {
        let mut other = mound(x, &[("ground", [0xa0, 0x20, 0x20, 0xff]), ("shade", [0x60, 0x10, 0x10, 0xff])]);
        if let Payload::Instance { choice, .. } = &mut other.payload {
            *choice = slot(&format!("terrain.mound{k}"), 1);
        }
        map = add(&map, CoreKind::WorldTerrain, other, &mut bk).0;
    }
    let mut last = mound(300, &[("ground", [0x20, 0x20, 0xa0, 0xff])]);
    if let Payload::Instance { choice, .. } = &mut last.payload {
        *choice = slot("terrain.mound999", 1);
    }
    let (map, last) = add(&map, CoreKind::WorldTerrain, last, &mut bk);
    let whole = pieces(&build(&map, &many), last);
    let tile = GridRect::new(GridPoint::new(290 << 10, 0), GridPoint::new(310 << 10, 200 << 10));
    assert!(whole.len() > 5, "it melts in the whole map");
    assert_eq!(pieces(&build_in(&map, &many, tile, &GivenCoasts::new()), last), whole);
}

/// A symbol of ground alone is clipped once to what it is, however many strips lie in it, and each strip reaches past it all round
/// but where another lies over it: no edge of the drawing is painted twice, and none but its own is seen.
#[test]
fn a_melting_symbols_outline_is_painted_once() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
    let (map, plain) = add(&map, CoreKind::WorldTerrain, mound(300, &[]), &mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, biome(square(110.0, 50.0, 100.0), "biome_tundra", 16), &mut bk);
    let (map, across) = add(&map, CoreKind::WorldTerrain, mound(100, &[]), &mut bk);
    let (map, own) = add(&map, CoreKind::WorldTerrain, mound(100, &[("ground", [0xa0, 0x20, 0x20, 0xff])]), &mut bk);
    let built = build(&map, &shaded());
    let body = pieces(&built, plain).remove(0).0;
    for id in [across, own] {
        let [first, rest @ ..] = items_of(&built, id) else { panic!("drawn") };
        assert!(matches!(first, Item::Instance { paints, .. } if paints.is_empty()), "the whole, for what looks for it");
        let mut outlines = Vec::new();
        for item in rest {
            match item {
                Item::Group { clip: Some(clip), .. } if item.clips_as_one() => outlines.push(built.list.defs().clip(*clip).unwrap()),
                // The shaded side of one with a ground of its own alone follows that.
                Item::Instance { .. } => {}
                item => panic!("nothing with an edge of its own: {item:?}"),
            }
        }
        assert_eq!(outlines[0].twice_area(), body.twice_area(), "the outline is the drawing's own");
        assert!(outlines.len() == rest.iter().filter(|i| i.clips_as_one()).count());
    }
}

/// Every melting symbol is charged the points of the outline it is given before it is placed, however many share a drawing, and none of
/// its strips carries a copy of what the drawing has (Codex: a large footprint was copied into each).
#[test]
fn a_melting_symbols_outline_is_charged_to_the_work_each_time() {
    let steps = 1000;
    let mut stairs: Vec<GridPoint> = (0..steps).flat_map(|i| [GridPoint::new(i * 4, i * 4), GridPoint::new(i * 4, i * 4 + 4)]).collect();
    stairs.push(GridPoint::new(0, 4000));
    // As the pack tool writes it.
    let ring = Ring::new(stairs, &Limits::default()).unwrap().with_winding(fantasymapcraft_geom::Winding::CounterClockwise);
    let ring: Vec<String> = ring.points().iter().map(|p| format!("[{}, {}]", p.x, p.y)).collect();
    let packs = pack_of(&ring.join(", "));
    let spent = |n: i64, own: &[(&str, [u8; 4])]| {
        let mut bk = Bookkeeping::default();
        let (mut map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
        for k in 0..n {
            map = add(&map, CoreKind::WorldTerrain, mound(100 + k, own), &mut bk).0;
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: Fonts::none(), workers: &InOrder };
        let everywhere = super::extent();
        let built = build_display_list_given(view, &look(LOOK), &GivenCoasts::new(), Lod::FULL, everywhere, &Partition::none(), &mut work).unwrap();
        (work.spent(), built)
    };
    let red = [("ground", [0xa0, 0x20, 0x20, 0xff])];
    let ((one, _), (many, built)) = (spent(1, &red), spent(21, &red));
    assert!(many - one >= 20 * 2 * steps as u64, "{one} for one, {many} for 21");
    let mut footprints: Vec<usize> = built
        .list
        .defs()
        .symbols()
        .iter()
        .filter_map(|d| if let SymbolDef::Art(s) = d { Some(s.footprint().rings().map(|r| r.points().len()).sum()) } else { None })
        .collect();
    footprints.sort_unstable();
    assert!(footprints.len() > 10 && footprints[footprints.len() - 2] <= 4, "only the drawing itself has its footprint: {footprints:?}");
}

/// A pack of a mound whose ground and footprint are the ring `ring`.
fn pack_of(ring: &str) -> Vec<Arc<Pack>> {
    let manifest = "format = 1\nid = \"test-stairs\"\nversion = 1\nname = \"Stairs\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let palette = "id = \"stairs\"\nname = \"Stairs\"\nmode = \"world\"\n\n[roles]\nground = \"#c0a070\"\n\n[print]\nground = { grey = 255 }\n";
    let symbol = format!(
        "id = \"mound\"\nmode = \"world\"\nslot = \"terrain.mound\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 4096]\nanchor = [1024, 3000]\ndefault_size = 2048\n\
         footprint = {{ outer = [{ring}] }}\n\n[[parts]]\nrole = \"ground\"\nkind = \"fill\"\nfill = [{{ outer = [{ring}] }}]\n"
    );
    let files = [("pack.toml", manifest), ("palettes/stairs.toml", palette), ("symbols/mound.toml", &symbol)];
    vec![Arc::new(Pack::load(&files.map(|(name, text)| (name, text.as_bytes())), &PackLimits::default()).unwrap())]
}

/// However a symbol is turned, and though its ground reaches the edge of its box, every strip that goes to the edge goes past it:
/// the outline alone gives the ground its edge, or that would be painted faint (Codex).
#[test]
fn a_turned_symbols_strips_run_past_its_outline() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, region(&mut bk, square(0.0, 0.0, 400.0)), &mut bk);
    let (mut map, _) = add(&map, CoreKind::WorldLand, biome(square(110.0, 50.0, 100.0), "biome_tundra", 16), &mut bk);
    let mut ids = Vec::new();
    for (x, turn) in [(100, 0), (100, 5000), (300, 5000), (300, 40_000)] {
        let mut turned = mound(x, &[("ground", [0xa0, 0x20, 0x20, 0xff])]);
        if let Payload::Instance { xform, .. } = &mut turned.payload {
            xform.rotation = turn;
        }
        let (next, id) = add(&map, CoreKind::WorldTerrain, turned, &mut bk);
        map = next;
        ids.push(id);
    }
    let built = build(&map, &shaded());
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    for id in ids {
        for item in items_of(&built, id).iter().filter(|i| i.clips_as_one()) {
            let Item::Group { clip: Some(clip), items, .. } = item else { panic!("clipped") };
            let outline = built.list.defs().clip(*clip).unwrap();
            let around = fantasymapcraft_geom::grow(outline, fantasymapcraft_base::Mu(1.0), fantasymapcraft_base::Mu(0.1), &limits, &budget).unwrap();
            let Some(Item::Instance { symbol, xform, .. }) = items.first() else { panic!("a strip") };
            let Some(SymbolDef::Art(first)) = built.list.defs().symbol(*symbol) else { panic!("a drawing") };
            let Geometry::Fill(strip) = &first.parts()[0].geometry else { panic!("filled") };
            let ring: Vec<GridPoint> = strip
                .rings()
                .flat_map(|r| r.points())
                .map(|p| {
                    let [x, y] = xform.apply(p.x as f64, p.y as f64);
                    GridPoint::new(x.round() as i64, y.round() as i64)
                })
                .collect();
            let strip = MultiPolygon::from_loops(&[ring], &limits, &budget).unwrap();
            assert!(boolean(&around, &strip, BoolOp::Difference, &limits, &budget).unwrap().is_empty(), "past the outline on every side");
        }
    }
}
