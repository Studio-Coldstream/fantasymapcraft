//! Road junctions as rasterised (R5-LI5b, #234): a patch's edge under the fill it continues shows
//! no seam, and the strip it reaches past the casing leaves the lower road's edges and dashes as
//! they are drawn without the junction. The scenes are our own.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, InOrder, Lod, NoProgress, Output, Partition, Pixels, Target, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DashPattern, Junction, Line, LineEnd, LineShape, Map, MapKind, MapMeta, ObjectContent, Payload, RouteClass, RouteStyle, StepJunction,
};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::CpuBackend;

use super::golden::lines::{land, poly};

const LOOK: &[u8] = br##"
id = "junctions"
name = "Junctions"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.places"]
fill = "#f4ecd8"
ink = "#4a3a2a"
"##;

/// Pixels per map unit: the map's 64 units on 256 pixels.
const PX: f64 = 4.0;
/// The upper road's style: its casing shows 0.8 units past its fill.
const UPPER: RouteStyle = RouteStyle { casing_mu: CASING, fill_mu: FILL, dash: None };
/// Where the roads meet, in map units: off the pixel grid, so the upper road's casing edges cut
/// their pixels partly.
const AT: f64 = 32.1;
const CASING: f64 = 4.0;
const FILL: f64 = 2.4;

fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * 1024.0).round() as i64, (y * 1024.0).round() as i64)
}

fn road(style: RouteStyle, steps: &[(f64, f64)], at: u32, junction: Option<ObjectId>) -> ObjectContent {
    ObjectContent::new(
        "Road",
        Payload::Line(Line {
            shape: LineShape::Route { class: RouteClass::Road, style, curve: None },
            steps: steps.iter().map(|&(x, y)| p(x, y)).collect(),
            seed: Seed(3),
            ends: [LineEnd::Free, LineEnd::Free],
            junctions: junction.map(|node| StepJunction { step: at, node }).into_iter().collect(),
            houses: None,
            bridges: None,
        }),
    )
}

/// A T: an opaque road across the map through the junction, and a road from below ending there
/// in a layer at `opacity` %, so it is joined by a patch (the lower fill under its casing).
fn rendered(opacity: u8) -> Pixels {
    scene(UPPER, Some(opacity), PX)
}

/// The T with the lower road drawn in `lower` and, with `upper` (its layer's opacity), the upper
/// road joined to it; without, the lower road alone. Drawn at `px` pixels per map unit.
fn scene(lower: RouteStyle, upper: Option<u8>, px: f64) -> Pixels {
    let mut bk = Bookkeeping::default();
    let meta = MapMeta {
        id: MapId::from_bytes([9; 16]),
        kind: MapKind::World,
        title: "Junction".into(),
        extent: GridRect::new(GridPoint::new(0, 0), GridPoint::new(64 << 10, 64 << 10)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let island = poly(&[(2.0, 2.0), (62.0, 2.0), (62.0, 62.0), (2.0, 62.0)]);
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(&mut bk, island), &mut bk).unwrap();
    let (map, lower_road) = map.with_new_node(CoreKind::WorldPlaces, None, "Roads", false, &mut bk).unwrap();
    let (map, upper_layer) = map.with_new_node(CoreKind::WorldPlaces, None, "Tracks", false, &mut bk).unwrap();
    let steps = [(6.0, AT), (AT, AT), (58.0, AT)];
    let map = match upper {
        Some(opacity) => {
            let map = map.with_node_opacity(upper_layer, opacity).unwrap();
            let junction = ObjectContent::new("Junction", Payload::Junction(Junction { at: p(AT, AT) }));
            let (map, j) = map.with_new_object(CoreKind::WorldPlaces, Some(lower_road), junction, &mut bk).unwrap();
            let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(lower_road), road(lower, &steps, 1, Some(j)), &mut bk).unwrap();
            map.with_new_object(CoreKind::WorldPlaces, Some(upper_layer), road(UPPER, &[(AT, 58.0), (AT, AT)], 1, Some(j)), &mut bk).unwrap().0
        }
        None => map.with_new_object(CoreKind::WorldPlaces, Some(lower_road), road(lower, &steps, 1, None), &mut bk).unwrap().0,
    };
    assert!(map.check_network().is_ok());
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let area = map.meta().extent;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &look, Lod::FULL, area, &Partition::none(), &mut work).unwrap();
    assert!(!built.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::JunctionSeam { .. })), "{:?}", built.notices);
    let side = (64.0 * px) as u32;
    match CpuBackend.render(&built.list, Target::raster(area, side, side).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        _ => panic!("not pixels"),
    }
}

fn pixel(px: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * px.width() + x) * 4) as usize;
    px.rgba()[i..i + 4].try_into().unwrap()
}

#[test]
fn a_patch_edge_under_the_fill_it_continues_shows_no_seam() {
    for opacity in [60, 30] {
        let px = rendered(opacity);
        // Rows across the lower road's fill, below the junction, where the upper road's casing is
        // straight; its two edges cut the pixels of these columns partly.
        let rows = ((AT + 0.2) * PX).ceil() as u32..((AT + FILL / 2.0 - 0.2) * PX).floor() as u32;
        assert!(!rows.is_empty());
        let edges = [((AT - CASING / 2.0) * PX).floor() as u32, ((AT + CASING / 2.0) * PX).floor() as u32];
        for y in rows {
            // The lower fill well away from the upper road, on the same row.
            let fill = pixel(&px, ((AT - 4.0 * CASING) * PX) as u32, y);
            for x in edges {
                let got = pixel(&px, x, y);
                let off = got.iter().zip(fill).map(|(&a, b)| a.abs_diff(b)).max().unwrap_or(0);
                assert!(off <= 2, "at {opacity} %: a seam at pixel ({x}, {y}) on the patch's edge: {got:?} against the fill's {fill:?}");
            }
        }
    }
}

#[test]
fn the_lower_road_beside_a_patch_is_drawn_as_it_is_alone() {
    // 8 px per unit; the lower roads' edges at 32.1 ± half a width fall inside pixels.
    let px = 8.0;
    let narrow = RouteStyle { casing_mu: 1.3, fill_mu: 1.0, dash: None };
    let dashed = RouteStyle { casing_mu: 2.2, fill_mu: 1.5, dash: Some(DashPattern { width_mu: 0.25, on_mu: 1.2, off_mu: 0.9 }) };
    for (what, lower) in [("a narrow road with a thin casing", narrow), ("a dashed highway", dashed)] {
        let alone = scene(lower, None, px);
        for opacity in [60, 30] {
            let joined = scene(lower, Some(opacity), px);
            // Beside the upper casing (2 units either side of the junction, its anti-aliasing
            // aside) as far as the strip reaches (its border, 0.8), across the whole lower road.
            let columns = (((AT + 2.3) * px) as u32..((AT + 3.2) * px) as u32).chain(((AT - 3.2) * px) as u32..((AT - 2.3) * px) as u32);
            let half = lower.casing_mu / 2.0 + 0.3;
            let rows = ((AT - half) * px) as u32..((AT + half) * px) as u32;
            let mut dash_seen = false;
            for x in columns {
                for y in rows.clone() {
                    let (a, j) = (pixel(&alone, x, y), pixel(&joined, x, y));
                    let off = a.iter().zip(j).map(|(&p, q)| p.abs_diff(q)).max().unwrap_or(0);
                    assert!(off <= 2, "{what} at {opacity} %: pixel ({x}, {y}) is {j:?} joined but {a:?} alone");
                    // The dashes' ink is dark against the fill: a pixel of one is sampled.
                    dash_seen |= (y as f64 / px - AT).abs() < 0.1 && a[0] < 160;
                }
            }
            assert_eq!(dash_seen, lower.dash.is_some(), "{what}: the window does not hold a dash as expected");
        }
    }
}
