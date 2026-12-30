//! A role painted with the `stipple` pattern: a placed symbol's shaded parts drawn as dots, and where
//! they cannot be, the print grey with its notice. The pack is our own, written for these tests.

use std::collections::BTreeSet;
use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, Fonts, GivenCoasts, InOrder, Item, Lod, NoProgress, Notice, Paint, Partition, Sheets, SymbolDef, View, ViewId, Work,
    build_display_list_given,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, ObjectContent, RefId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Geometry, Pack, PackLimits, Role, Symbol};

use super::instances::{instance, slot};
use super::{LOOK, extent, look, new_map};

const MANIFEST: &str = "format = 1\nid = \"test-pen\"\nversion = 1\nname = \"Pen\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";

const PALETTE: &str = r##"
id = "pen"
name = "Pen"
mode = "world"

[roles]
ground = "#fafafa"
shade = "stipple"
ink = "#101014"

[print]
ground = { grey = 255 }
shade = { grey = 200 }
ink = { grey = 0 }
"##;

const INK: Colour = Colour([0x10, 0x10, 0x14, 0xff]);

/// A block placed `placed` quanta wide, its shaded side two bands: a triangle, and a square in its
/// corner (its `kind` as given).
fn block(id: &str, side: i64, placed: i64, kind: &str) -> String {
    let (half, low) = (side / 2, side / 4 * 3);
    format!(
        r#"
id = "{id}"
mode = "world"
slot = "terrain.{id}"
weight = 1
view = "oblique"
size = [{side}, {side}]
anchor = [{half}, {side}]
default_size = {placed}
footprint = {{ outer = [[0, {low}], [0, {side}], [{side}, {side}], [{side}, {low}]] }}

[[parts]]
role = "ground"
kind = "fill"
fill = [{{ outer = [[0, 0], [0, {side}], [{side}, {side}], [{side}, 0]] }}]

[[parts]]
role = "shade"
kind = "{kind}"
fill = [{{ outer = [[0, {side}], [{side}, {side}], [{side}, 0]] }}]

[[parts]]
role = "shade"
kind = "shade"
fill = [{{ outer = [[{half}, {half}], [{half}, {side}], [{side}, {side}], [{side}, {half}]] }}]

[[parts]]
role = "ink"
kind = "ink"
line = {{ points = [[0, {side}], [{side}, 0]] }}
"#
    )
}

const SIDE: i64 = 16_384;

/// One block that can be dotted, one so large it would take too many dots, one on too coarse a grid
/// for a dot, and one whose shading is also a body.
fn packs() -> Vec<Arc<Pack>> {
    let files = [
        ("pack.toml", MANIFEST.to_owned()),
        ("palettes/pen.toml", PALETTE.to_owned()),
        ("symbols/block.toml", block("block", SIDE, SIDE / 4, "shade")),
        ("symbols/body.toml", block("body", SIDE, SIDE / 4, "fill")),
        ("symbols/coarse.toml", block("coarse", 64, 4096, "shade")),
        ("symbols/vast.toml", block("vast", 1 << 22, 1 << 22, "shade")),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (*path, text.as_bytes())).collect();
    vec![Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())]
}

fn map_of(contents: Vec<ObjectContent>) -> Map {
    let mut bk = Bookkeeping::default();
    contents.into_iter().fold(new_map(&mut bk), |map, c| map.with_new_object(CoreKind::WorldTerrain, None, c, &mut bk).unwrap().0)
}

fn build_in(map: &Map, packs: &[Arc<Pack>], region: GridRect, given: &GivenCoasts) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs, fonts: Fonts::none(), workers: &InOrder };
    build_display_list_given(view, &look(LOOK), given, Lod::FULL, region, &Partition::none(), &mut work).unwrap()
}

fn build(map: &Map, packs: &[Arc<Pack>]) -> Built {
    build_in(map, packs, extent(), &GivenCoasts::new())
}

/// What `role` is painted with in each instance, in list order.
fn paints(built: &Built, role: Role) -> Vec<Option<Paint>> {
    fn walk(items: &[Item], role: Role, out: &mut Vec<Option<Paint>>) {
        for item in items {
            match item {
                Item::Instance { paints, .. } => out.push(paints.paint(role)),
                Item::Group { items, .. } => walk(items, role, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(built.list.items(), role, &mut out);
    out
}

fn arts(built: &Built) -> Vec<&Symbol> {
    built.list.defs().symbols().iter().filter_map(|d| if let SymbolDef::Art(s) = d { Some(&**s) } else { None }).collect()
}

/// The regions of a symbol's shaded parts.
fn shaded(symbol: &Symbol) -> Vec<&MultiPolygon> {
    let shade = symbol.parts().iter().filter(|p| p.role == Role::Shade);
    shade.filter_map(|p| if let Geometry::Fill(r) = &p.geometry { Some(r) } else { None }).collect()
}

#[test]
fn a_stippled_shade_is_dots_inside_its_parts_closer_where_they_overlap() {
    let packs = packs();
    let built = build(&map_of(vec![instance(slot("terrain.block", 0), 0, 0)]), &packs);
    let [drawn] = arts(&built)[..] else { panic!("one symbol is drawn") };
    let plain = packs[0].symbols().find(|s| s.id().as_str() == "block").unwrap();
    assert!(built.notices.iter().all(|n| !matches!(n, Notice::PatternGrey { .. })), "{:?}", built.notices);
    assert_eq!(paints(&built, Role::Shade), [Some(Paint::Solid(INK))], "dots are the palette's ink");
    // Nothing but the shading is another drawing than the pack's.
    let rest = |s: &Symbol| s.parts().iter().filter(|p| p.role != Role::Shade).cloned().collect::<Vec<_>>();
    assert_eq!(rest(drawn), rest(plain));

    let dots: Vec<GridRect> = shaded(drawn).iter().flat_map(|r| r.polygons()).map(|p| p.outer().bounds()).collect();
    let mut points = shaded(drawn).into_iter().flat_map(MultiPolygon::rings).flat_map(|r| r.points());
    assert!(dots.len() > 20 && points.all(|p| p.x + p.y >= SIDE && p.x <= SIDE && p.y <= SIDE), "every dot lies in the triangle");
    for (i, a) in dots.iter().enumerate() {
        assert!(dots[i + 1..].iter().all(|b| !a.intersects(b)), "two dots touch");
    }
    // The square is a quarter of the block, the triangle without it as much.
    let deep = dots.iter().filter(|d| d.min().x >= SIDE / 2 && d.min().y >= SIDE / 2).count();
    assert!(deep > dots.len() - deep, "{deep} of {} dots where both bands lie", dots.len());
}

#[test]
fn instances_share_one_stippled_symbol_whatever_is_drawn_and_their_own_colour_paints_its_dots() {
    let packs = packs();
    let mut red = instance(slot("terrain.block", 2), 40_960, 0);
    red.style = red.style.with_colour(RefId::new("shade").unwrap(), [200, 30, 30, 255]).unwrap();
    let map = map_of(vec![instance(slot("terrain.block", 0), 0, 0), instance(slot("terrain.block", 1), 20_480, 0), red]);
    let built = build(&map, &packs);
    assert_eq!(arts(&built).len(), 1);
    let ink = Some(Paint::Solid(INK));
    assert_eq!(paints(&built, Role::Shade), [ink, ink, Some(Paint::Solid(Colour([200, 30, 30, 255])))]);

    // A tile over one of them draws the same dots, also when they are kept from tile to tile.
    let given = GivenCoasts::new().with_sheets(Arc::new(Sheets::default()));
    for region in [GridRect::new(GridPoint::new(-1024, -1024), GridPoint::new(1024, 0)), extent(), extent()] {
        assert_eq!(arts(&build_in(&map, &packs, region, &given)), arts(&built));
    }
}

#[test]
fn a_shade_that_cannot_be_stippled_is_the_packs_own_in_its_print_grey_and_said() {
    let packs = packs();
    for id in ["vast", "coarse", "body"] {
        let built = build(&map_of(vec![instance(slot(&format!("terrain.{id}"), 0), 0, 0)]), &packs);
        let plain: Vec<&Symbol> = packs[0].symbols().filter(|s| s.id().as_str() == id).collect();
        assert_eq!(arts(&built), plain, "{id}");
        assert_eq!(paints(&built, Role::Shade), [Some(Paint::Solid(Colour([200, 200, 200, 255])))], "{id}");
        let said: BTreeSet<Role> = built.notices.iter().filter_map(|n| if let Notice::PatternGrey { role } = n { Some(*role) } else { None }).collect();
        assert_eq!(said, BTreeSet::from([Role::Shade]), "{id}");
    }
}

/// Many placements of one detailed stippled symbol read its parts once (Codex on #888): the check
/// that orders and draws them walks every point to bound its dots, so that walk is charged, and
/// charged once, not once a placement, also where the region drawn shows none of them.
#[test]
fn many_placements_of_a_detailed_symbol_are_charged_its_points_once() {
    // A triangle whose long side is a staircase of 1,024 steps: 2,050 points in its shading.
    let stairs = 1024;
    let step = SIDE / stairs;
    let mut stair = vec![GridPoint::new(0, SIDE)];
    for i in 0..stairs {
        stair.push(GridPoint::new(i * step, SIDE - (i + 1) * step));
        stair.push(GridPoint::new((i + 1) * step, SIDE - (i + 1) * step));
    }
    stair.push(GridPoint::new(SIDE, SIDE));
    // As the pack tool writes it.
    let shading = MultiPolygon::new([Polygon::new(Ring::new(stair, &Limits::default()).unwrap(), [])]);
    let ring: Vec<String> = shading.rings().flat_map(|r| r.points()).map(|p| format!("[{}, {}]", p.x, p.y)).collect();
    let detailed = format!(
        "id = \"detailed\"\nmode = \"world\"\nslot = \"terrain.detailed\"\nweight = 1\nview = \"oblique\"\nsize = [{SIDE}, {SIDE}]\nanchor = [{h}, {SIDE}]\ndefault_size = {p}\nfootprint = {{ outer = [[0, {SIDE}], [{SIDE}, {SIDE}], [{SIDE}, {f}]] }}\n\n[[parts]]\nrole = \"shade\"\nkind = \"shade\"\nfill = [{{ outer = [{r}] }}]\n",
        h = SIDE / 2,
        p = SIDE / 4,
        f = SIDE / 4 * 3,
        r = ring.join(", ")
    );
    let files = [("pack.toml", MANIFEST.to_owned()), ("palettes/pen.toml", PALETTE.to_owned()), ("symbols/detailed.toml", detailed)];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (*path, text.as_bytes())).collect();
    let packs = vec![Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())];
    let points = 2 * stairs.unsigned_abs() + 2;

    // A corner of the map none of them is in: nothing is drawn, the order and the check still run.
    let corner = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(-(1 << 19), -(1 << 19)));
    let spent = |n: i64| {
        let map = map_of((0..n).map(|i| instance(slot("terrain.detailed", 0), i * 4096, 1 << 19)).collect());
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: Fonts::none(), workers: &InOrder };
        let built = build_display_list_given(view, &look(LOOK), &GivenCoasts::new(), Lod::FULL, corner, &Partition::none(), &mut work).unwrap();
        assert!(arts(&built).is_empty(), "none is in the corner");
        work.spent()
    };
    let (none, one, many) = (spent(0), spent(1), spent(201));
    assert!(one - none >= points, "one placement charged {} steps, less than the symbol's {points} points", one - none);
    assert!(many - one < 200 * points / 4, "200 more placements charged {} steps: the points again for each", many - one);
}

/// What a host keeps from one look's list never comes into another's (Codex on the melting foot): the same hill, its foot melting,
/// is drawn in a look that dots one more role as if nothing had been kept, though the pack, the grid and the roles that melt are the same.
#[test]
fn a_melting_symbol_kept_from_one_look_is_drawn_anew_in_one_that_dots_more() {
    let more = block("block", SIDE, SIDE / 4, "shade")
        + &format!("\n[[parts]]\nrole = \"forest_shade\"\nkind = \"shade\"\nfill = [{{ outer = [[0, {h}], [0, {SIDE}], [{h}, {SIDE}]] }}]\n", h = SIDE / 2);
    let forest = |paint: &str| {
        let roles = PALETTE.replace("shade = \"stipple\"\n", &format!("shade = \"stipple\"\nforest_shade = \"{paint}\"\n"));
        roles.replace("shade = { grey = 200 }\n", "shade = { grey = 200 }\nforest_shade = { grey = 180 }\n")
    };
    let packs_of = |paint: &str| {
        let palette = forest(paint).replace("\"pen\"", "\"look\"");
        let look_pack = [
            ("pack.toml", MANIFEST.replace("test-pen", "test-look")),
            ("palettes/look.toml", palette),
            ("looks/plain.toml", format!("palette = \"look\"\n{LOOK}")),
        ];
        let art = [("pack.toml", MANIFEST.to_owned()), ("palettes/pen.toml", forest("#203020")), ("symbols/block.toml", more.clone())];
        [art.to_vec(), look_pack.to_vec()]
            .map(|files| {
                let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (*path, text.as_bytes())).collect();
                Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
            })
            .to_vec()
    };
    let mut hill = instance(slot("terrain.block", 0), 0, 0);
    hill.style = hill.style.with_colour(RefId::new("ground").unwrap(), [200, 30, 30, 255]).unwrap();
    let map = map_of(vec![hill]);
    let given = GivenCoasts::new().with_sheets(Arc::new(Sheets::default()));
    let palette = look(&format!("palette = \"look\"\n{LOOK}"));
    let drawn = |packs: &[Arc<Pack>], given: &GivenCoasts| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs, fonts: Fonts::none(), workers: &InOrder };
        build_display_list_given(view, &palette, given, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap().list
    };
    let (plain, dotted) = (packs_of("#203020"), packs_of("stipple"));
    let first = drawn(&plain, &given);
    let second = drawn(&dotted, &given);
    assert_ne!(first, second, "one more role in dots");
    assert_eq!(second, drawn(&dotted, &GivenCoasts::new()), "as with nothing kept");
}
