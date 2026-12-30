//! The scale bar and the frame in the list (R5 EX3, E6.3). The bar: as long as it says, its figures true to what the map
//! measures, hidden with its layer, and drawn by every tile it reaches. The pack and the faces are
//! `labels`' test ones.

use std::sync::Arc;

use fantasymapcraft_derive::{Built, Item};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, Decoration, Frame, FrameStyle, LayerTarget, Map, MapDistance, MapSettings, ObjectContent, PackItemRef, Payload, RefId, ScaleBar,
    TitleBorder, TitleBox,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::labels::{bounds, build_in, build_with, fonts, inks, names, p};
use super::{extent, new_map};

const LENGTH: f64 = 100.0;

/// A map with one scale bar from (-50, 0) to (50, 0), each map unit measuring `distance`.
fn barred(divisions: u8, distance: Option<(&str, f64)>) -> Map {
    long(LENGTH, divisions, distance)
}

/// As [`barred`], `length_mu` long.
fn long(length_mu: f64, divisions: u8, distance: Option<(&str, f64)>) -> Map {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let bar = ScaleBar { at: p(-LENGTH / 2.0, 0.0), length_mu, divisions, style: RefId::new("names.town").unwrap() };
    let content = ObjectContent::new("Scale bar", Payload::Decoration(Decoration::ScaleBar(bar)));
    let map = map.with_new_object(CoreKind::WorldFinish, None, content, &mut bk).unwrap().0;
    let distance = distance.map(|(unit, per_mu)| Arc::new(MapDistance { unit: unit.into(), per_mu }));
    map.with_settings(MapSettings { distance, ..map.settings().clone() }).unwrap()
}

fn build(map: &Map) -> Built {
    build_with(map, fonts(), extent())
}

/// The filled shapes lower than the figures: the bar's dark body, then its light boxes.
fn body(built: &Built) -> Vec<Arc<MultiPolygon>> {
    let all = names(built).into_iter().filter_map(|i| if let Item::Path { geom, .. } = i { Some(geom) } else { None });
    let mut shapes: Vec<_> = all.collect();
    let widest = shapes.iter().position(|g| bounds(g)[2] - bounds(g)[0] >= LENGTH).expect("the body");
    shapes.drain(..widest);
    shapes.truncate(2);
    shapes
}

/// What the figures and the unit look like, wherever they are: each one's ink moved to 0, 0.
fn words(built: &Built) -> Vec<Vec<[i64; 2]>> {
    let shape = |ink: Arc<MultiPolygon>| {
        let at = ink.bounds().unwrap().min();
        ink.rings().flat_map(|r| r.points().iter().map(|q| [q.x - at.x, q.y - at.y]).collect::<Vec<_>>()).collect()
    };
    inks(built).into_iter().map(shape).collect()
}

#[test]
fn the_bar_is_as_long_as_it_says_whatever_the_maps_scale() {
    let map = barred(4, Some(("miles", 0.5)));
    let larger = map.with_settings(MapSettings { map_scale: Some(3.0), ..map.settings().clone() }).unwrap();
    let (a, b) = (body(&build(&map)), body(&build(&larger)));
    for shapes in [&a, &b] {
        let [x0, y0, x1, y1] = bounds(&shapes[0]);
        assert_eq!((x0, x1), (-LENGTH / 2.0, LENGTH / 2.0), "exactly its length");
        assert!(y0 < 0.0 && y1 > 0.0, "about its line");
        // The second and the fourth box are light, inside the body.
        assert_eq!(shapes[1].polygons().len(), 2);
        let [l0, t0, l1, t1] = bounds(&shapes[1]);
        assert!(l0 == -LENGTH / 4.0 && l1 < x1 && l1 > LENGTH / 4.0 && t0 > y0 && t1 < y1, "ink all round");
    }
    assert!(bounds(&b[0])[3] > bounds(&a[0])[3], "a larger map scale makes it higher, with its figures");
}

/// Its line is thinner on a short bar, so that many boxes on a map with large names still show.
#[test]
fn a_short_bar_of_many_boxes_keeps_its_light_ones() {
    // The second is the shortest a map can be given: a hundredth of the smallest map.
    for map in [long(2.0, 20, None), long(0.02, 20, None)] {
        let built = build(&map.with_settings(MapSettings { map_scale: Some(8.0), ..map.settings().clone() }).unwrap());
        let boxes = names(&built).into_iter().find_map(|i| match i {
            Item::Path { geom, .. } if geom.polygons().len() == 10 => Some(geom),
            _ => None,
        });
        let boxes = boxes.expect("ten light boxes");
        let mut ends: Vec<_> =
            boxes.polygons().iter().flat_map(|b| b.rings()).map(|r| r.points().iter().map(|q| q.x)).map(|x| (x.clone().min(), x.max())).collect();
        ends.sort();
        assert!(ends.iter().all(|(a, b)| a < b) && ends.windows(2).all(|w| w[0].1 < w[1].0), "apart, in order: {ends:?}");
    }
}

/// The figures say what the map measures: another distance changes them and nothing else, and one
/// that comes to the same number writes it the same.
#[test]
fn its_figures_follow_what_the_map_measures() {
    let half = build(&barred(2, Some(("miles", 0.5))));
    assert_eq!(words(&half).len(), 4, "0, 25, 50 and the unit");
    let double = build(&barred(2, Some(("miles", 1.0))));
    let (a, b) = (words(&half), words(&double));
    assert_eq!((&a[0], &a[3]), (&b[0], &b[3]), "0 and the unit stay");
    assert_eq!(a[2], b[1], "50 is the end of one bar and the middle of the other");
    assert!(a[1] != b[1] && a[2] != b[2]);
    assert_eq!(bounds(&body(&half)[0]), bounds(&body(&double)[0]), "the bar stays");
    assert_ne!(words(&build(&barred(2, Some(("leagues", 0.5)))))[3], a[3]);
    assert_eq!(words(&build(&barred(2, None)))[2], b[2], "a map that does not say counts map units");

    // The figures stand above the bar, in order, each over the end of its box.
    let at: Vec<_> = inks(&half).iter().map(|i| bounds(i)).collect();
    let top = bounds(&body(&half)[0])[1];
    for (figure, x) in at[..3].iter().zip([-50.0, 0.0, 50.0]) {
        assert!(figure[3] < top && figure[0] < x && figure[2] > x, "{figure:?}");
    }
    assert!(at[3][0] > 50.0, "the unit is after the bar");
}

/// Boxes too narrow for their figures keep the figures at both ends, none over another.
#[test]
fn figures_that_would_run_into_each_other_are_left_out() {
    let built = build(&barred(20, Some(("miles", 987_654.0))));
    let at: Vec<_> = inks(&built).iter().map(|i| bounds(i)).collect();
    assert!(at.len() >= 3 && at.len() < 21, "{} of 21 and the unit", at.len());
    for two in at[..at.len() - 1].windows(2) {
        assert!(two[0][2] < two[1][0], "{two:?}");
    }
    assert!(at[0][0] < -50.0 && at[at.len() - 2][2] > 50.0, "both ends are said");
}

#[test]
fn a_hidden_finish_layer_hides_it_and_a_tile_draws_what_reaches_it() {
    let map = barred(4, Some(("miles", 0.5)));
    let hidden = map.with_visible(LayerTarget::Core(CoreKind::WorldFinish), false).unwrap();
    assert!(names(&build(&hidden)).is_empty());
    let tile = |x0: f64, x1: f64| build_with(&map, fonts(), GridRect::new(p(x0, -4.0), p(x1, 4.0)));
    assert!(!names(&tile(49.0, 60.0)).is_empty(), "its last end");
    assert!(names(&tile(-200.0, -120.0)).is_empty(), "well beside it");
}

/// A stored bar no command would make is left out and said, never an error for the whole map.
#[test]
fn a_bar_that_cannot_be_drawn_is_reported() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    for (at, length_mu, style) in
        [(p(0.0, 0.0), 1e-9, "names.town"), (p(0.0, 0.0), 50.0, "names.nowhere"), (GridPoint::new((1 << 30) - 1, 0), 2e6, "names.town")]
    {
        let bar = ScaleBar { at, length_mu, divisions: 4, style: RefId::new(style).unwrap() };
        let Ok((map, _)) = map.with_new_object(CoreKind::WorldFinish, None, ObjectContent::new("Bar", Payload::Decoration(Decoration::ScaleBar(bar))), &mut bk)
        else {
            continue;
        };
        let built = build(&map);
        assert!(names(&built).is_empty(), "{style} {length_mu}");
        assert!(built.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::Undrawable { .. })), "{:?}", built.notices);
    }
}

/// A map with one frame, `inset_mu` inside the page's edge.
fn framed(frame: PackItemRef, inset_mu: f64) -> Map {
    framed_as(Frame { frame, inset_mu, thickness: None, corners: None, outside: None })
}

pub(super) fn framed_as(frame: Frame) -> Map {
    let mut bk = Bookkeeping::default();
    let content = ObjectContent::new("Frame", Payload::Decoration(Decoration::Frame(frame)));
    new_map(&mut bk).with_new_object(CoreKind::WorldFinish, None, content, &mut bk).unwrap().0
}

/// Every filled shape of the Finish layer, in order.
fn shapes(built: &Built) -> Vec<Arc<MultiPolygon>> {
    names(built).into_iter().filter_map(|i| if let Item::Path { geom, .. } = i { Some(geom) } else { None }).collect()
}

/// Each style goes all round the page, the same on all four sides, as far in as the map says, and
/// leaves the middle free; no two look the same.
#[test]
fn a_frame_goes_round_the_page_and_leaves_the_middle_free() {
    let page = extent();
    // Every ring's corners in order, as they are or turned over across or down the page.
    let turned = |g: &MultiPolygon, across: bool, down: bool| {
        let over = |on: bool, lo: i64, hi: i64, q: i64| if on { lo + hi - q } else { q };
        let turn = |q: &GridPoint| [over(across, page.min().x, page.max().x, q.x), over(down, page.min().y, page.max().y, q.y)];
        let mut all: Vec<Vec<_>> = g.rings().map(|r| r.points().iter().map(turn).collect::<Vec<_>>()).collect();
        all.iter_mut().for_each(|r| r.sort());
        all.sort();
        all
    };
    let mut seen = Vec::new();
    for style in FrameStyle::ALL {
        let built = build(&framed(style.reference().unwrap(), 2.0));
        let drawn = shapes(&built);
        let dark = bounds(&drawn[0]);
        let edge = |q: i64| q as f64 / 1024.0;
        assert_eq!(dark, [edge(page.min().x) + 2.0, edge(page.min().y) + 2.0, edge(page.max().x) - 2.0, edge(page.max().y) - 2.0], "{style:?}");
        for g in &drawn {
            let plain = turned(g, false, false);
            for (across, down) in [(true, false), (false, true)] {
                let other = turned(g, across, down);
                let off = plain.iter().flatten().flatten().zip(other.iter().flatten().flatten()).map(|(a, b)| (a - b).abs()).max().unwrap();
                assert!(plain.len() == other.len() && off <= 1, "{style:?} is the same on both sides, to a grid step: {off}");
            }
        }
        // A tile in the middle of the page draws none of it; one at a corner does.
        let at = |x: f64, y: f64| GridRect::new(p(x, y), p(x + 4.0, y + 4.0));
        assert!(shapes(&build_with(&framed(style.reference().unwrap(), 2.0), fonts(), at(-2.0, -2.0))).is_empty());
        assert_eq!(shapes(&build_with(&framed(style.reference().unwrap(), 2.0), fonts(), at(edge(page.min().x), edge(page.min().y)))).len(), drawn.len());
        seen.push(drawn);
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2] && seen[0] != seen[2]);
}

/// A thicker frame of any style keeps its outer edge and reaches further in, a thinner one less.
#[test]
fn a_frames_thickness_grows_inwards() {
    for style in FrameStyle::ALL {
        let drawn = |thickness| shapes(&build(&framed_as(Frame { frame: style.reference().unwrap(), inset_mu: 2.0, thickness, corners: None, outside: None })));
        // The outer edge, and how far from it the innermost ring lies.
        let reach = |drawn: &[Arc<MultiPolygon>]| {
            let outer = bounds(&drawn[0]);
            let inner = drawn[0].rings().map(|r| r.points().iter().map(|q| q.x).min().unwrap()).max().unwrap();
            (outer, inner as f64 / 1024.0 - outer[0])
        };
        let (as_made, thin, thick) = (drawn(None), drawn(Some(0.5)), drawn(Some(8.0)));
        let ((outer, made), (thin_outer, thin), (thick_outer, thick)) = (reach(&as_made), reach(&thin), reach(&thick));
        assert!(outer == thin_outer && outer == thick_outer, "{style:?}");
        assert!(thin < made && made < thick, "{style:?}: {thin} {made} {thick}");
    }
}

/// Corners asked for where no pack has a drawing for them: the frame is drawn as without them, and that is said.
#[test]
fn a_frame_whose_corners_no_pack_has_is_drawn_plain_and_said() {
    for style in FrameStyle::ALL {
        let frame = Frame { frame: style.reference().unwrap(), inset_mu: 2.0, thickness: None, corners: None, outside: None };
        let corners =
            fantasymapcraft_doc::FrameCorners { slot: RefId::new("ornament.corner").unwrap(), variant_seed: fantasymapcraft_base::Seed(0), size: None };
        let (plain, asked) = (build(&framed_as(frame.clone())), build(&framed_as(Frame { corners: Some(corners), ..frame })));
        assert_eq!(shapes(&plain), shapes(&asked), "{style:?}");
        assert!(plain.notices.is_empty() && asked.notices.iter().eq([&fantasymapcraft_derive::Notice::NoCorners]), "{:?}", asked.notices);
    }
}

/// A corner of a person's own pack, all lines: from its anchor along both edges, and back.
const LINED: &str = r#"
id = "lined-corner"
mode = "world"
slot = "ornament.corner"
weight = 1
view = "oblique"
size = [8192, 8192]
anchor = [1024, 7168]
default_size = 2048
footprint = { outer = [[1024, 6656], [1024, 7680], [7168, 7680], [7168, 6656]] }

[[parts]]
role = "ink"
kind = "ink"
line = { points = [[1024, 1024], [1024, 7168], [7168, 7168], [1024, 1024]] }
"#;

/// Every filled part of a list, and the ink of every line of a placed symbol (half its width either side of its points), as a
/// box in quanta; then those of the lines' alone.
fn inked(built: &Built) -> (Vec<[f64; 4]>, Vec<[f64; 4]>) {
    let (mut fills, mut lines) = (Vec::new(), Vec::new());
    for item in names(built) {
        match item {
            Item::Path { geom, .. } => {
                fills.extend(geom.polygons().iter().map(|p| p.outer().bounds()).map(|b| [b.min().x, b.min().y, b.max().x, b.max().y].map(|q| q as f64)))
            }
            Item::Instance { symbol, xform, paints } => {
                let Some(fantasymapcraft_derive::SymbolDef::Art(art)) = built.list.defs().symbol(symbol) else { panic!("no drawing") };
                let half = paints.line_width().0 as f64 / 2.0 * xform.get()[0].abs().max(xform.get()[1].abs());
                for part in art.parts() {
                    let fantasymapcraft_pack::Geometry::Line(line) = &part.geometry else { panic!("all lines") };
                    let on = line.points().iter().map(|q| xform.apply(q.x as f64, q.y as f64));
                    let b = on.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, [x, y]| [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]);
                    lines.push([b[0] - half, b[1] - half, b[2] + half, b[3] + half]);
                }
            }
            _ => {}
        }
    }
    (fills, lines)
}

fn cornered(style: FrameStyle, inset_mu: f64, thickness: Option<f64>, corners: bool) -> Map {
    let corners = corners.then(|| fantasymapcraft_doc::FrameCorners {
        slot: RefId::new("ornament.corner").unwrap(),
        variant_seed: fantasymapcraft_base::Seed(0),
        size: None,
    });
    framed_as(Frame { frame: style.reference().unwrap(), inset_mu, thickness, corners, outside: None })
}

/// An ornament drawn in lines keeps its ink inside the frame's outer edge, the pen's width counted: at the page's own edge too, however
/// thin the frame.
#[test]
fn a_corner_drawn_in_lines_keeps_its_ink_on_the_page() {
    let page = extent();
    for style in FrameStyle::ALL {
        for (thickness, inset) in [(Some(0.25), 0.0), (None, 0.0), (Some(8.0), 0.0), (Some(0.25), 40.0)] {
            let built = build_in(super::labels::pack_with(LINED), &cornered(style, inset, thickness, true), fonts(), page);
            let (fills, corners) = inked(&built);
            assert!(corners.len() == 4 && built.notices.is_empty(), "{style:?} {thickness:?}: {corners:?} {:?}", built.notices);
            let edge = [page.min().x as f64 + inset * 1024.0, page.max().x as f64 - inset * 1024.0];
            for b in &corners {
                assert!(b[0] >= edge[0] && b[1] >= edge[0] && b[2] <= edge[1] && b[3] <= edge[1], "{style:?} {thickness:?} {inset}: {b:?} in {edge:?}");
                assert!(fills.iter().all(|l| l[2] < b[0] || l[0] > b[2] || l[3] < b[1] || l[1] > b[3]), "{style:?} {thickness:?}: a line runs into {b:?}");
            }
        }
    }
}

/// A stepped corner of a person's own pack whose lines cannot be followed is drawn as any other ornament is: where one of leaves would be,
/// as large, with the frame's lines as far off, and left out only where that would be.
#[test]
fn a_stepped_corner_not_understood_is_drawn_as_any_other_is() {
    let stepped = |frame: &Map| {
        let slot = r#"slot = "ornament.corner.stepped""#;
        build_in(super::labels::pack_with(&LINED.replace(r#"slot = "ornament.corner""#, slot)), frame, fonts(), extent())
    };
    let of = |style, inset, thickness, slot: &str| {
        let corners = Some(fantasymapcraft_doc::FrameCorners { slot: RefId::new(slot).unwrap(), variant_seed: fantasymapcraft_base::Seed(0), size: None });
        framed_as(Frame { frame: FrameStyle::reference(style).unwrap(), inset_mu: inset, thickness, corners, outside: None })
    };
    let mut drawn = 0;
    for style in FrameStyle::ALL {
        for thickness in [0.5, 2.0, 8.0] {
            for inset in [0.0, 300.0, 600.0, 900.0, 960.0, 1000.0, 1015.0] {
                let leaves = build_in(super::labels::pack_with(LINED), &of(style, inset, Some(thickness), "ornament.corner"), fonts(), extent());
                let own = stepped(&of(style, inset, Some(thickness), "ornament.corner.stepped"));
                assert!(inked(&own) == inked(&leaves) && own.notices == leaves.notices, "{style:?} {thickness} {inset}: {:?}", own.notices);
                drawn += inked(&own).1.len();
            }
        }
    }
    assert!(drawn > 40, "{drawn}");
}

/// However deep into the page a frame lies and however thick it is, one that is drawn without corners is drawn with them: its lines, with
/// smaller ornaments where they have room, else as without them, and that is said. A tile in the page's middle agrees with the whole page.
#[test]
fn a_frame_deep_in_the_page_keeps_its_lines_with_smaller_corners_or_none() {
    let pack = super::labels::pack_with(LINED);
    let (mut small, mut none) = (0, 0);
    for style in FrameStyle::ALL {
        let largest = {
            let (_, corners) = inked(&build_in(pack.clone(), &cornered(style, 0.0, None, true), fonts(), extent()));
            corners[0][2] - corners[0][0]
        };
        for thickness in [0.25, 0.5, 2.0, 8.0] {
            for inset in [300.0, 600.0, 900.0, 960.0, 1000.0, 1015.0, 1020.0, 1023.0] {
                let name = format!("{style:?} {thickness} {inset}");
                let of = |corners: bool, region| build_in(pack.clone(), &cornered(style, inset, Some(thickness), corners), fonts(), region);
                let (plain, whole) = (of(false, extent()), of(true, extent()));
                if shapes(&plain).is_empty() {
                    assert!(names(&whole).is_empty(), "{name}: no room for the frame itself");
                    continue;
                }
                let (lines, corners) = inked(&whole);
                assert!(lines.len() >= 4 || shapes(&whole) == shapes(&plain), "{name}: its lines are gone");
                let said = whole.notices.contains(&fantasymapcraft_derive::Notice::NoRoomForCorners);
                assert!(!lines.is_empty() && said == corners.is_empty() && [0, 4].contains(&corners.len()), "{name}: {corners:?} {:?}", whole.notices);
                match corners.first() {
                    None => none += 1,
                    Some(c) => small += usize::from(c[2] - c[0] < largest / 2.0),
                }
                for b in &corners {
                    assert!(lines.iter().all(|l| l[2] < b[0] || l[0] > b[2] || l[3] < b[1] || l[1] > b[3]), "{name}: a line runs into {b:?}");
                }
                // One in the middle, and one that is the page's upper left quarter.
                for tile in [GridRect::new(p(-1.0, -1.0), p(1.0, 1.0)), GridRect::new(extent().min(), p(0.0, 0.0))] {
                    let tiled = of(true, tile);
                    assert_eq!(tiled.notices.contains(&fantasymapcraft_derive::Notice::NoRoomForCorners), said, "{name}: a tile says otherwise");
                    let near = [tile.min().x, tile.min().y, tile.max().x, tile.max().y].map(|q| q as f64);
                    let here = |b: &&[f64; 4]| b[0] < near[2] && b[2] > near[0] && b[1] < near[3] && b[3] > near[1];
                    let got = inked(&tiled).1;
                    assert!(corners.iter().filter(here).all(|b| got.contains(b)) && got.iter().all(|b| corners.contains(b)), "{name}: {got:?} of {corners:?}");
                }
            }
        }
    }
    assert!(small > 0 && none > 0, "{small} small, {none} without");
}

/// Unknown frames draw and cut as plain ones while retaining their reference; one with no
/// room is still reported as undrawable.
#[test]
fn a_frame_that_cannot_be_drawn_is_reported() {
    let plain = || FrameStyle::Plain.reference().unwrap();
    let known = build(&framed(plain(), 2.0));
    assert!(known.notices.is_empty());
    let other = PackItemRef { id: RefId::new("frame.later").unwrap(), ..plain() };
    let unknown = framed(other, 2.0);
    let built = build(&unknown);
    assert_eq!(fantasymapcraft_derive::map_end(&unknown), fantasymapcraft_derive::map_end(&framed(plain(), 2.0)));
    assert_eq!(shapes(&built), shapes(&known));
    assert!(built.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::UnknownFrame { .. })));
    let bad = build(&framed(plain(), 10_000.0));
    assert!(shapes(&bad).is_empty() && !bad.notices.is_empty());
}

/// A map with one title box, its top edge's middle at 0, 0.
fn titled(text: &str, subtitle: Option<&str>, border: TitleBorder, size: Option<f64>) -> Map {
    lettered(text, subtitle, border, size, |_| {})
}

/// The same with `change` made to it.
fn lettered(text: &str, subtitle: Option<&str>, border: TitleBorder, size: Option<f64>, change: impl Fn(&mut TitleBox)) -> Map {
    let mut bk = Bookkeeping::default();
    let style = RefId::new("names.town").unwrap();
    let (text, subtitle) = (text.into(), subtitle.map(Into::into));
    let mut title = TitleBox { at: p(0.0, 0.0), text, subtitle, style, border, drawn_as: None, size, weight: None, colour: None, outline: None, panel: None };
    change(&mut title);
    let content = ObjectContent::new("Title", Payload::Decoration(Decoration::Title(title)));
    new_map(&mut bk).with_new_object(CoreKind::WorldFinish, None, content, &mut bk).unwrap().0
}

/// A title's letters have a weight and a colour of their own, a line round them in its colour over the panel and under them, and the
/// panel its colour; the border keeps the style's ink. What is hard to read so is said.
#[test]
fn a_titles_letters_and_panel_have_colours_of_their_own() {
    use fantasymapcraft_derive::{Notice, Paint};
    use fantasymapcraft_doc::TitleOutline;
    use fantasymapcraft_pack::Colour;
    const LIGHT: [u8; 4] = [250, 240, 210, 255];
    const DARK: [u8; 4] = [40, 25, 10, 255];
    const PANEL: [u8; 4] = [225, 205, 170, 255];
    // Every fill and glyph run, bottom to top, by colour and shape.
    let painted = |map: &Map| -> Vec<(Colour, Arc<MultiPolygon>)> {
        let of = |i: Item| match i {
            Item::Path { geom, paint: Paint::Solid(c), .. } => Some((c, geom)),
            Item::Glyphs { run } => Some((run.colour(), Arc::clone(run.ink()))),
            _ => None,
        };
        names(&build(map)).into_iter().filter_map(of).collect()
    };
    let plain = painted(&titled("Vale", Some("in the west"), TitleBorder::Plain, None));
    let own = lettered("Vale", Some("in the west"), TitleBorder::Plain, None, |t| {
        (t.weight, t.colour, t.panel) = (Some(0.08), Some(LIGHT), Some(PANEL));
        t.outline = Some(TitleOutline { width: 0.08, colour: DARK });
    });
    let built = painted(&own);
    let colours: Vec<[u8; 4]> = built.iter().map(|(c, _)| c.0).collect();
    let border = plain[1].0.0;
    assert_eq!(colours, [PANEL, border, DARK, LIGHT, DARK, LIGHT], "the panel, its border, then each line's outline under it");
    let area = |r: &MultiPolygon| r.twice_area();
    assert!(area(&built[3].1) > area(&plain[2].1), "bolder letters");
    let (round, letters) = (built[2].1.bounds().unwrap(), built[3].1.bounds().unwrap());
    assert!(round.min().x < letters.min().x && round.max().y > letters.max().y, "the line is round the letters");
    // Light letters on a light panel are hard to read without it, and that is said.
    let told = |map: &Map| build(map).notices.iter().any(|n| matches!(n, Notice::LowContrast { .. }));
    assert!(!told(&own));
    assert!(told(&lettered("Vale", None, TitleBorder::Plain, None, |t| (t.colour, t.panel) = (Some(LIGHT), Some(PANEL)))));
}

/// What is drawn of a title box beneath its words, and the ink of each line.
fn panel_and_words(built: &Built) -> (Vec<Arc<MultiPolygon>>, Vec<Arc<MultiPolygon>>) {
    (shapes(built), inks(built))
}

fn inside(inner: [f64; 4], outer: [f64; 4]) -> bool {
    inner[0] > outer[0] && inner[1] > outer[1] && inner[2] < outer[2] && inner[3] < outer[3]
}

/// Each border holds both lines, one under the other, and hangs from where it is put, as far to
/// one side as to the other; no two look the same, and only a banner's ends stand out.
#[test]
fn a_title_box_holds_its_lines_whatever_its_border() {
    let mut seen = Vec::new();
    for border in TitleBorder::ALL {
        let built = build(&titled("Old Marches", Some("in the year of the flood"), border, None));
        assert!(built.notices.is_empty(), "{:?}", built.notices);
        let (shapes, words) = panel_and_words(&built);
        assert_eq!(words.len(), 2, "both lines");
        let ink = bounds(shapes.last().unwrap());
        assert!(ink[1].abs() < 0.01 && (ink[0] + ink[2]).abs() < 0.01, "{border:?} hangs from its point: {ink:?}");
        let (first, second) = (bounds(&words[0]), bounds(&words[1]));
        assert!(inside(first, ink) && inside(second, ink), "{border:?}: {first:?} {second:?} in {ink:?}");
        assert!(first[3] < second[1] && first[3] - first[1] > second[3] - second[1], "a smaller line under it");
        let out = shapes.iter().map(|g| bounds(g)[0]).fold(f64::MAX, f64::min);
        assert_eq!(out < ink[0], border == TitleBorder::Banner, "{border:?}");
        seen.push(shapes);
    }
    for (i, a) in seen.iter().enumerate() {
        assert!(seen[i + 1..].iter().all(|b| a != b), "{:?} looks like another", TitleBorder::ALL[i]);
    }
}

/// A longer text makes it wider, a line under it higher, a larger size both; a tile it does not
/// reach draws none of it, one its banner's end alone reaches does.
#[test]
fn a_title_box_is_as_large_as_what_it_says() {
    let box_of = |text: &str, under: Option<&str>, size| bounds(panel_and_words(&build(&titled(text, under, TitleBorder::Double, size))).0.last().unwrap());
    let size = |b: [f64; 4]| (b[2] - b[0], b[3] - b[1]);
    let (wide, high) = size(box_of("Marches", None, None));
    assert!(size(box_of("The Old Marches", None, None)).0 > wide);
    let under = size(box_of("Marches", Some("old"), None));
    assert!(under.0 == wide && under.1 > high);
    let larger = size(box_of("Marches", None, Some(2.0)));
    assert!((larger.0 / wide - 2.0).abs() < 0.02 && (larger.1 / high - 2.0).abs() < 0.02, "the same twice as large: {larger:?}, {wide} {high}");

    let banner = titled("Marches", None, TitleBorder::Banner, None);
    let whole = build(&banner);
    let (shapes, _) = panel_and_words(&whole);
    let (out, ink) = (bounds(&shapes[0]), bounds(shapes.last().unwrap()));
    let tile = |x: f64| build_with(&banner, fonts(), GridRect::new(p(x, ink[1]), p(x + 0.5, ink[3])));
    assert!(names(&tile(out[2] + 5.0)).is_empty(), "well beside it");
    assert!(!names(&tile((ink[2] + out[2]) / 2.0)).is_empty(), "its end");
}

/// At the ends of what text can be, where a style and a size together ask for more, or less, than
/// is drawn, the line under a title still has its room and is not larger than the title.
#[test]
fn a_title_boxs_lines_keep_apart_at_the_ends_of_what_text_can_be() {
    for (scale, size) in [(64.0, 8.0), (0.25, 0.25)] {
        let map = titled("Marches", Some("old"), TitleBorder::Plain, Some(size));
        let map = map.with_settings(MapSettings { map_scale: Some(scale), ..map.settings().clone() }).unwrap();
        let (shapes, words) = panel_and_words(&build_with(&map, fonts(), GridRect::new(p(-9000.0, -9000.0), p(9000.0, 9000.0))));
        let (panel, first, second) = (bounds(shapes.last().unwrap()), bounds(&words[0]), bounds(&words[1]));
        assert!(first[3] < second[1] && inside(first, panel) && inside(second, panel), "{first:?} {second:?} in {panel:?}");
    }
}

/// Where a frame cuts the map is the rectangle docs/map-format.md gives, worked out here as it says: whatever the style, and whether or
/// not its lines have room, until nothing is left of the rectangle.
#[test]
fn the_map_is_cut_where_the_format_says_whatever_the_frame() {
    let page = extent();
    let side = page.max().x - page.min().x;
    let (mut cut, mut whole, mut lineless) = (0, 0, 0);
    for style in FrameStyle::ALL {
        for thickness in [0.25_f64, 0.5, 1.3, 8.0] {
            for inset in [0.0_f64, 12.34, 300.0, 1015.0, 1020.0, 1023.0, 1023.9] {
                let frame = Frame {
                    frame: style.reference().unwrap(),
                    inset_mu: inset,
                    thickness: Some(thickness),
                    corners: None,
                    outside: Some(fantasymapcraft_doc::FrameOutside::Paper),
                };
                let map = framed_as(frame);
                let line = ((0.0045 * side as f64 * thickness).round_ties_even() as i64).max(1);
                let by = (inset * 1024.0).round_ties_even() as i64 + line / 2;
                let at = |k: i64| GridPoint::new(page.min().x + k, page.min().y + k);
                let want = (2 * by < side).then(|| GridRect::new(at(by), at(side - by)));
                assert_eq!(fantasymapcraft_derive::map_end(&map), want, "{style:?} {thickness} {inset}");
                match want {
                    None => whole += 1,
                    Some(_) => {
                        cut += 1;
                        lineless += usize::from(shapes(&build(&map)).is_empty());
                    }
                }
            }
        }
    }
    assert!(cut > lineless && lineless > 0 && whole > 0, "{cut} cut, {lineless} of them without lines, {whole} not");
}

/// A band along every edge, and nothing else.
const RULED: &str = r#"
id = "ruled"
name = "Ruled"
corner = { size = [512, 512], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 512], [128, 512], [128, 128], [512, 128], [512, 0]] }] }] }
top = { size = [1024, 128], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 128], [1024, 128], [1024, 0]] }] }] }
side = { size = [128, 1024], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 1024], [128, 1024], [128, 0]] }] }] }
"#;

/// Version `version` of a pack made by others with the names of the labels' tests and the border `border`, if any.
fn border_pack(version: u32, border: Option<&str>) -> Arc<fantasymapcraft_pack::Pack> {
    use super::labels::{LOOK, MANIFEST, PALETTE, theme};
    let manifest = MANIFEST.replace("format = 1", "format = 3").replace("test-names", "tests.names").replace("version = 1", &format!("version = {version}"))
        + "authors = [\"FantasyMapCraft\"]\nmade = \"hand\"\nsymbol_palettes = { world = \"names\" }\n";
    let mut theme = theme();
    // A pack made by others writes a font's hash as text.
    while let Some(start) = theme.find("sha256 = [") {
        let values = start + "sha256 = [".len();
        let end = values + theme[values..].find(']').unwrap();
        let hex: String = theme[values..end].split(',').map(|b| format!("{:02x}", b.trim().parse::<u8>().unwrap())).collect();
        theme.replace_range(start..=end, &format!("sha256 = \"{hex}\""));
    }
    let palette =
        PALETTE.replace("forest = \"stipple\"", "forest = \"#608060\"").replace("forest = { grey = 60, pattern = \"stipple\" }", "forest = { grey = 60 }");
    let mut files = vec![
        ("pack.toml", manifest.as_bytes()),
        ("looks/named.toml", LOOK.as_bytes()),
        ("palettes/names.toml", palette.as_bytes()),
        ("themes/names.toml", theme.as_bytes()),
    ];
    files.extend(border.map(|b| ("borders/ruled.toml", b.as_bytes())));
    Arc::new(fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap())
}

/// `map` with its title in the border `ruled` of `pack`.
fn bordered(map: &Map, pack: &fantasymapcraft_pack::Pack) -> Map {
    let key = pack.key();
    let id = RefId::new(key.id.as_str()).unwrap();
    let packs = vec![fantasymapcraft_doc::PackRef { id: id.clone(), version: key.version, content_hash: key.content_hash, name: Some("Border test".into()) }];
    let map = map.with_look(Default::default(), packs).unwrap();
    let object = map.objects().iter().find(|o| matches!(o.payload(), Payload::Decoration(Decoration::Title(_)))).unwrap();
    let mut content = object.content().clone();
    let Payload::Decoration(Decoration::Title(t)) = &mut content.payload else { unreachable!() };
    t.drawn_as = Some(PackItemRef { pack: id, id: RefId::new("ruled").unwrap() });
    map.with_object(object.id(), content, &mut Bookkeeping::default()).unwrap()
}

/// A pack's border is drawn round a small, a long and a large box, each of its paints in one shape however often its pieces are repeated, so that
/// no seam shows; the panel makes room for what is deeper than the room there is about a title. A version that stands in for the one named is
/// said. Without the pack, or without the border in it, and where it is too much for the box, the border named beside it is drawn, and that is said.
#[test]
fn a_packs_border_goes_round_any_title_and_what_is_beside_it_where_it_cannot() {
    use fantasymapcraft_derive::Notice;
    let pack = border_pack(1, Some(RULED));
    let says = |b: &Built, what: fn(&Notice) -> bool| b.notices.iter().any(what);
    let undone = |n: &Notice| {
        matches!(
            n,
            Notice::MissingTitleBorder { .. } | Notice::TitleBorderTooMuch { .. } | Notice::Undrawable { .. } | Notice::PackNotHere { border: true, .. }
        )
    };
    for (text, size) in [("Vale", None), ("The very wide Old Marches", None), ("Vale", Some(8.0)), ("Vale", Some(0.25))] {
        let plain = titled(text, None, TitleBorder::Plain, size);
        let map = bordered(&plain, &pack);
        let found = build_in(Arc::clone(&pack), &map, fonts(), extent());
        assert!(!says(&found, undone), "{:?}", found.notices);
        assert_eq!(body_of_title(&found).len(), 2, "the panel, and one shape of ink");
        let wide = |b: &Built| GridRect::bounding(body_of_title(b).remove(0)).unwrap();
        let as_ours = wide(&found);

        let missing = build(&map);
        assert!(says(&missing, |n| matches!(n, Notice::PackNotHere { border: true, symbols: 0, .. })), "{:?}", missing.notices);
        assert_eq!(body_of_title(&missing), body_of_title(&build(&plain)));

        let deep = RULED.replace("[1024, 128]", "[1024, 1024]").replace("[128, 1024]", "[1024, 1024]");
        let deep = border_pack(1, Some(&deep));
        let room = wide(&build_in(Arc::clone(&deep), &bordered(&plain, &deep), fonts(), extent()));
        let grown = |b: GridRect| (b.max().x - b.min().x, b.max().y - b.min().y);
        assert!(grown(room).0 > grown(as_ours).0 && grown(room).1 > grown(as_ours).1, "the text keeps clear of a deep border");
    }
    let plain = titled("The very wide Old Marches", None, TitleBorder::Plain, None);
    let map = bordered(&plain, &pack);
    let none = border_pack(2, None).as_ref().clone().standing_in(true);
    let built = build_in(Arc::new(none), &map, fonts(), extent());
    assert!(says(&built, |n| matches!(n, Notice::MissingTitleBorder { .. })), "{:?}", built.notices);
    let next = border_pack(2, Some(RULED)).as_ref().clone();
    let built = build_in(Arc::new(next.clone().standing_in(true)), &map, fonts(), extent());
    assert!(!says(&built, undone) && says(&built, |n| matches!(n, Notice::OtherPackVersion { .. })), "{:?}", built.notices);
    assert!(says(&build_in(Arc::new(next), &map, fonts(), extent()), undone), "it stands in only where the person said so");

    // As fine as a border may be, on the longest title.
    let zigzag: Vec<String> = (0..1700).map(|i| format!("[{}, {}]", i * 256 / 1699, if i % 2 == 0 { 64 } else { 100 })).collect();
    let fine = RULED.replace(
        "[1024, 128], parts = [{ role = \"ink\", fill = [{ outer = [[0, 0], [0, 128], [1024, 128], [1024, 0]] }] }]",
        &format!("[256, 128], parts = [{{ role = \"ink\", fill = [{{ outer = [{}, [256, 0], [0, 0]] }}] }}]", zigzag.join(", ")),
    );
    let fine = border_pack(1, Some(&fine));
    let long = titled(&"W".repeat(256), None, TitleBorder::Banner, Some(0.25));
    let built = build_in(Arc::clone(&fine), &bordered(&long, &fine), fonts(), extent());
    assert!(says(&built, |n| matches!(n, Notice::TitleBorderTooMuch { .. })), "{:?}", built.notices);
    assert!(body_of_title(&built).len() > 2, "the banner beside it");
}

fn body_of_title(built: &Built) -> Vec<Vec<GridPoint>> {
    names(built)
        .iter()
        .filter_map(|i| match i {
            Item::Path { geom, .. } => Some(geom.rings().flat_map(|r| r.points().iter().copied()).collect()),
            _ => None,
        })
        .collect()
}
