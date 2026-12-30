//! The weathered paper drawn (R5-PA2): the map is clipped to the sheet's ragged edge alike in the
//! raster (and so the PNG) and in SVG.

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_derive::{Budget, CancelToken, DisplayList, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, PackItemRef, PaperParams, PaperSheet, RefId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::golden::lines::{land, poly};
use super::labels::svg;
use super::{at, render_in};

const LOOK: &[u8] = br##"
id = "clip"
name = "Clip"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#3c8c3c"
"##;

/// Pixels per map unit.
const PX_PER_MU: i64 = 4;
const SIDE_MU: i64 = 96;

/// Land over the whole page and past it, on an aged, ragged sheet.
pub(crate) fn map() -> Map {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([8; 16]),
        kind: MapKind::World,
        title: "Clip".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(SIDE_MU << 10, SIDE_MU << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let all = poly(&[(-8.0, -8.0), (104.0, -8.0), (104.0, 104.0), (-8.0, 104.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, all), &mut bk).unwrap();
    let sheet = PaperSheet {
        id: ObjectId::from_raw(1000).unwrap(),
        preset: PackItemRef { pack: RefId::new("test").unwrap(), id: RefId::new("aged").unwrap() },
        recipe_version: 1,
        params: PaperParams { age: 0.9, edge_jaggedness: 0.8, edge_wear: 0.8, tint: 0.6, ..PaperParams::default() },
        seed: Seed(21),
        surface: None,
    };
    map.with_paper(Some(sheet)).unwrap()
}

pub(crate) fn list(map: &Map) -> DisplayList {
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    build_display_list(view, &look, Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap().list
}

/// The winding number of `region`'s rings round `(x, y)` (quanta) and its distance to their edges.
fn winding_and_distance(region: &MultiPolygon, x: f64, y: f64) -> (i32, f64) {
    let (mut winding, mut nearest) = (0, f64::INFINITY);
    for ring in region.rings() {
        let pts = ring.points();
        for (i, a) in pts.iter().enumerate() {
            let b = pts[(i + 1) % pts.len()];
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (ex, ey) = (ax + t * dx - x, ay + t * dy - y);
            nearest = nearest.min((ex * ex + ey * ey).sqrt());
            let cross = dx * (y - ay) - dy * (x - ax);
            if ay <= y && by > y && cross > 0.0 {
                winding += 1;
            } else if ay > y && by <= y && cross < 0.0 {
                winding -= 1;
            }
        }
    }
    (winding, nearest)
}

/// The SVG's one clip region, read back.
fn svg_clip(doc: &str) -> Vec<Vec<GridPoint>> {
    let clip = &doc[doc.find("<clipPath ").expect("a clip")..];
    let d = &clip[clip.find(" d=\"").unwrap() + 4..];
    let d = &d[..d.find('"').unwrap()];
    super::svg::points(d)
}

#[test]
fn the_clip_follows_the_ragged_edge_alike_in_png_and_svg() {
    let map = map();
    let dl = list(&map);
    let [sheet] = dl.defs().clips() else { panic!("one clip, the sheet") };
    let area = map.meta().extent;
    let side = (SIDE_MU * PX_PER_MU) as u32;
    let pixels = render_in(&dl, area, side, side);
    let qpp = (1024 / PX_PER_MU) as f64;
    // Points either side of the edge, a little way along each sample's normal: content just
    // inside the ragged edge is drawn, just outside it is not (nothing is: the paper is clipped
    // too). Only points at least two pixels from the edge are judged, so anti-aliasing never
    // decides.
    let ring = sheet.rings().next().unwrap().points();
    let (mut inside, mut outside) = (0, 0);
    for i in (0..ring.len()).step_by(7) {
        let (a, b) = (ring[(i + ring.len() - 1) % ring.len()], ring[(i + 1) % ring.len()]);
        let (tx, ty) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let len = (tx * tx + ty * ty).sqrt();
        if len == 0.0 {
            continue;
        }
        for along in [-3.0, 3.0] {
            let (x, y) = (ring[i].x as f64 + along * qpp * ty / len, ring[i].y as f64 - along * qpp * tx / len);
            let (winding, distance) = winding_and_distance(sheet, x, y);
            if distance < 2.0 * qpp || x < 0.0 || y < 0.0 {
                continue;
            }
            let (px, py) = ((x / qpp) as u32, (y / qpp) as u32);
            if px >= side || py >= side {
                continue;
            }
            let rgba = at(&pixels, px, py);
            if winding != 0 {
                inside += 1;
                assert_eq!(rgba, [0x3c, 0x8c, 0x3c, 0xff], "land just inside the edge at ({px}, {py})");
            } else {
                outside += 1;
                assert_eq!(rgba, [0, 0, 0, 0], "nothing just outside the edge at ({px}, {py})");
            }
        }
    }
    assert!(inside > 100 && outside > 100, "{inside} inside, {outside} outside");
    // The SVG clips to the very same outline.
    let doc = svg(&dl, area);
    let rings: Vec<Vec<GridPoint>> = sheet.rings().map(|r| r.points().to_vec()).collect();
    assert_eq!(svg_clip(&doc), rings);
    assert!(doc.matches("clip-path=\"url(#clip0)\"").count() >= 2, "the paper and the land are clipped to it");
}

/// D166: on a World map whose look gives `world.water` a fill, a sea pixel away from land differs
/// from the aged paper colour and equals an unaged water-layer fill on the same aged sheet (never
/// aged by the paper's tint), while land is unchanged.
#[test]
fn a_world_map_draws_sea_pixels_in_unaged_water_fill_while_land_holds() {
    let build = |map: &Map, look_bytes: &[u8]| {
        let look = fantasymapcraft_derive::pack::read_look(look_bytes, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        build_display_list(view, &look, Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap().list
    };
    let aged_sheet = PaperSheet {
        id: ObjectId::from_raw(1001).unwrap(),
        preset: PackItemRef { pack: RefId::new("test").unwrap(), id: RefId::new("aged").unwrap() },
        recipe_version: 1,
        params: PaperParams { age: 0.7, edge_jaggedness: 0.3, edge_wear: 0.2, tint: 0.5, ..PaperParams::default() },
        seed: Seed(17),
        surface: None,
    };

    // World map with an island (and a lake on it) in the left half and open sea in the right half,
    // on aged paper.
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([11; 16]),
        kind: MapKind::World,
        title: "Sea".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(SIDE_MU << 10, SIDE_MU << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let island = poly(&[(16.0, 24.0), (44.0, 24.0), (44.0, 72.0), (16.0, 72.0)]);
    let lake = poly(&[(22.0, 52.0), (38.0, 52.0), (38.0, 66.0), (22.0, 66.0)]);
    let world = Map::new(meta, &mut bk).unwrap();
    let (world, _) = world.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let (world, _) = world.with_new_object(CoreKind::WorldWater, None, land(&mut bk, lake), &mut bk).unwrap();
    let world = world.with_paper(Some(aged_sheet)).unwrap();

    const WITH_WATER: &[u8] = br##"
id = "sea"
name = "Sea"
mode = "world"
[styles."world.paper"]
fill = "#f0e6d0"
[styles."world.land"]
fill = "#3c8c3c"
[styles."world.water"]
fill = "#9fb8b0"
"##;
    const WITHOUT_WATER: &[u8] = br##"
id = "dry"
name = "Dry"
mode = "world"
[styles."world.paper"]
fill = "#f0e6d0"
[styles."world.land"]
fill = "#3c8c3c"
"##;
    // Reference look: uses the water colour as `world.paper` with no `world.water`, so its open
    // area pixel is what an aged sea would have drawn.
    const WATER_AS_PAPER: &[u8] = br##"
id = "ref"
name = "Ref"
mode = "world"
[styles."world.paper"]
fill = "#9fb8b0"
[styles."world.land"]
fill = "#3c8c3c"
"##;

    let area = world.meta().extent;
    let side = (SIDE_MU * 2) as u32;
    let with_water = render_in(&build(&world, WITH_WATER), area, side, side);
    let without_water = render_in(&build(&world, WITHOUT_WATER), area, side, side);
    let aged_water_ref = render_in(&build(&world, WATER_AS_PAPER), area, side, side);

    // Sample points well inside land (30, 36 mu), inside the lake (30, 59 mu) and in open sea
    // (70, 48 mu).
    let (land_px, lake_px, sea_px) = ((60, 72), (60, 118), (140, 96));
    let sea = at(&with_water, sea_px.0, sea_px.1);
    let lake_colour = at(&with_water, lake_px.0, lake_px.1);
    let paper = at(&without_water, sea_px.0, sea_px.1);
    let aged_water = at(&aged_water_ref, sea_px.0, sea_px.1);
    assert_ne!(sea, paper, "sea pixel differs from the aged paper colour");
    assert_eq!(sea, lake_colour, "sea pixel equals the unaged water-layer lake colour");
    assert_ne!(sea, aged_water, "sea pixel is not aged by the sheet's tint");
    assert_eq!(at(&with_water, land_px.0, land_px.1), at(&without_water, land_px.0, land_px.1), "land pixel is unchanged");
}

/// A grained sheet always draws (#767): its grain is sized by the sheet's area and its copies are
/// bounded, so even a long, thin sheet drawn small stays within the raster's pattern bound.
#[test]
fn a_long_thin_grained_sheet_draws() {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([9; 16]),
        kind: MapKind::World,
        title: "Strip".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(100_000 << 10, 1000 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let sheet = PaperSheet {
        id: ObjectId::from_raw(1000).unwrap(),
        preset: PackItemRef { pack: RefId::new("test").unwrap(), id: RefId::new("aged").unwrap() },
        // Recipe 6, the first with grain.
        recipe_version: 6,
        params: PaperParams { age: 0.6, grain: 0.8, ..PaperParams::default() },
        seed: Seed(21),
        surface: None,
    };
    let map = Map::new(meta, &mut bk).unwrap().with_paper(Some(sheet)).unwrap();
    let dl = list(&map);
    assert!(dl.defs().patterns().len() >= 2, "the grain's two tiles are in the list");
    let _ = crate::render_in(&dl, map.meta().extent, 2000, 20);
}

/// D291: what a frame that ends the map leaves is the same in a PNG, an SVG and a PDF: land and names inside it, and outside it, on
/// all four sides, the paper alone.
#[test]
fn a_frame_ends_the_map_alike_in_png_svg_and_pdf() {
    use fantasymapcraft_doc::{Decoration, Frame, FrameOutside, ObjectContent, Payload};
    let map = super::labels::named_map(true);
    let area = map.meta().extent;
    let framed = |outside| {
        let frame = PackItemRef { pack: RefId::new("fantasymapcraft").unwrap(), id: RefId::new("frame.plain").unwrap() };
        let frame = Frame { frame, inset_mu: 16.0, thickness: None, corners: None, outside };
        let content = ObjectContent::new("Frame", Payload::Decoration(Decoration::Frame(frame)));
        let mut bk = Bookkeeping::default();
        while bk.ids.allocate().unwrap() <= map.max_id().unwrap() {}
        map.with_new_object(CoreKind::WorldFinish, None, content, &mut bk).unwrap().0
    };
    let side = 256u32;
    let per_px = 64.0 / f64::from(side);
    let mut outside_all = Vec::new();
    for outside in [None, Some(FrameOutside::Paper)] {
        let dl = super::labels::named_list(&framed(outside), area);
        let png = render_in(&dl, area, side, side);
        let doc = super::coast::svg_doc(&svg(&dl, area));
        let pdf = super::pdf::rendered(&super::pdf::bytes(&dl, area), side);
        let (mut compared, mut seen_past, mut land) = (0, 0, 0);
        for y in (2..side - 2).step_by(3) {
            for x in (2..side - 2).step_by(3) {
                let want = at(&png, x, y);
                // Away from every edge, where the readers' sampling differs.
                if (y - 1..=y + 1).any(|y| (x - 1..=x + 1).any(|x| at(&png, x, y) != want)) {
                    continue;
                }
                compared += 1;
                let hex = format!("#{:02x}{:02x}{:02x}", want[0], want[1], want[2]);
                let p = ((f64::from(x) + 0.5) * per_px, (f64::from(y) + 0.5) * per_px);
                assert_eq!(doc.seen_at(p).unwrap_or_default(), hex, "the SVG at {p:?}");
                let i = ((y * side + x) * 4) as usize;
                assert!((0..4).all(|k| pdf[i + k].abs_diff(want[k]) <= 1), "the PDF at {p:?}: {:?} for {want:?}", &pdf[i..i + 4]);
                let past = [p.0, p.1, 64.0 - p.0, 64.0 - p.1].iter().any(|d| *d < 15.5);
                seen_past += usize::from(past);
                land += usize::from(past && hex == "#d8c49a");
            }
        }
        assert!(compared > 2000, "{compared} pixels compared");
        outside_all.push((land, seen_past));
    }
    // The map goes on past the first frame, its land beside its water; past the one that ends it there is only the sheet, in the colour
    // of bare land (D309).
    let [(land, all), (sheet, past)] = outside_all[..] else { panic!("two frames") };
    assert!(land > 200 && land < all && sheet == past && past > 200, "{outside_all:?}");
}
