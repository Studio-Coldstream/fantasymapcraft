//! Integration tests of `fantasymapcraft-brush-model` (one binary, AGENTS.md rule 30).

mod after;
mod delta;
mod hostile;
mod lattice;
mod outline;
mod shared;
mod splice;
mod values;

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::recipe::{
    Body, Budget, Compose, Curve, EdgeTerm, EndTaper, Hand, Kind, Lattice, Length, MouseHand, Nib, RoughStyle, Stabiliser,
};
use fantasymapcraft_brush_model::{
    Base, BaseRun, BaseRunContent, BrushId, BrushRef, Channel, Device, Entry, Knot, Mode, Outline, Overrides, Owner, OwnerSpan, Painted, Part, PolygonEntry,
    RECIPE_FORMAT, Recipe, Ribbon,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

pub fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

pub fn brush(name: &str) -> BrushRef {
    BrushRef { id: BrushId::new(name).unwrap(), version: 1 }
}

pub fn curve() -> Curve {
    Curve { points: vec![[0.0, 0.0], [0.5, 0.7], [1.0, 1.0]] }
}

/// A flat land fill: what P0c paints with.
pub fn land_fill() -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("land.fill").unwrap(),
        version: 1,
        name: "Land".into(),
        kind: Kind::Region,
        hand: Hand {
            dejitter: Some(0.2),
            stabiliser: Some(Stabiliser::Pulled { px: 8.0 }),
            prediction_ms: Some(12),
            mouse: MouseHand { speed_to_pressure: curve(), taper_in: Length::Px(4.0), taper_out: Length::Px(4.0) },
        },
        dynamics: vec![],
        body: Body { nib: Nib::Round, size: Length::Px(40.0), min_size_ratio: 0.5, end_taper: EndTaper { length: Length::Px(0.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::MapUnits(0.5), scale: Length::MapUnits(4.0), octaves: 3, style: RoughStyle::Rocky }],
        lattice: None,
        deposit: None,
        compose: Compose::Unite,
        budget: Budget { max_vertices_per_mu: 64, max_cells: 1, max_instances: 0 },
    }
}

/// A rough ink mark, which needs a lattice of `cells_across` and a cell budget of `max_cells`.
pub fn ink_mark(cells_across: u16, max_cells: u64) -> Recipe {
    Recipe {
        kind: Kind::Mark,
        id: BrushId::new("ink.rough").unwrap(),
        name: "Rough ink".into(),
        body: Body {
            nib: Nib::Ellipse { aspect: 0.3, angle: 0.125 },
            size: Length::Px(6.0),
            min_size_ratio: 0.25,
            end_taper: EndTaper { length: Length::Px(10.0) },
        },
        lattice: Some(Lattice { cells_across }),
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 64, max_cells, max_instances: 0 },
        ..land_fill()
    }
}

pub fn knot(x: i64, y: i64, u: i64) -> Knot {
    Knot { x, y, u, dt_ms: 8, pressure: 40_000, tilt_x: -2000, tilt_y: 1500, twist: 300, speed: 90_000 }
}

/// A two-part ribbon (linked parts) of land.
pub fn ribbon(n: u64) -> Ribbon {
    Ribbon {
        id: id(n),
        brush: brush("land.fill"),
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 0.5,
        lattice_pitch: 0,
        device: Device::Pen,
        parts: vec![Part { knots: vec![knot(0, 0, 0), knot(1024, 0, 1024)] }, Part { knots: vec![knot(2048, 512, 2200)] }],
        overrides: Overrides { moved: [0; 2], size_scale: Some(1.5), roughness: Some(0.3), softness: None, pressure: Some(curve()) },
    }
}

pub fn pt(x: i64, y: i64) -> GridPoint {
    GridPoint::new(x, y)
}

pub fn square(x: i64, y: i64, side: i64) -> MultiPolygon {
    let ring = Ring::new([pt(x, y), pt(x + side, y), pt(x + side, y + side), pt(x, y + side)], &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

pub fn span(from: GridPoint, owner: Owner, segment: u32) -> OwnerSpan {
    OwnerSpan { from, interval: OwnerInterval { owner, segment, t: [0.0, 1.0] } }
}

/// The outline of `region` with each edge owned by `owner`, edge `i` from source segment `i`.
pub fn owned(region: MultiPolygon, owner: Owner) -> Outline {
    let spans = region.rings().map(|r| r.points().iter().enumerate().map(|(i, &p)| span(p, owner, i as u32)).collect()).collect();
    Outline::new(region, spans).unwrap()
}

/// A painted object with a settled base, a polygon fill and a ribbon; the outline's first edge is
/// split part-way between the fill and a base run.
pub fn painted() -> Painted {
    let base_run = BaseRun::new(BaseRunContent {
        id: id(1),
        brush: brush("land.fill"),
        seed: Seed(3),
        overrides: Overrides::default(),
        channels: vec![Channel { output: fantasymapcraft_brush_model::painted::RunOutput::Roughness, samples: vec![[0.0, 0.2], [0.5, 0.9], [1.0, 0.4]] }],
        settled: None,
    })
    .unwrap();
    let region = square(0, 0, 4096);
    let ring = region.rings().next().unwrap().clone();
    let mut spans: Vec<OwnerSpan> = ring.points().iter().enumerate().map(|(i, &p)| span(p, Owner::Entry(id(10)), i as u32)).collect();
    // The first edge changes owner part-way along it.
    let (a, b) = ring.edges().next().unwrap();
    spans.insert(1, span(pt((a.x + b.x) / 2, (a.y + b.y) / 2), Owner::BaseRun(id(1)), 0));
    Painted {
        base: Some(Base { outline: owned(square(0, 0, 2048), Owner::BaseRun(id(1))), runs: vec![base_run] }),
        entries: vec![
            Entry::polygon(PolygonEntry { id: id(10), brush: brush("land.fill"), seed: Seed(9), mode: Mode::Add, body: square(1024, 0, 3072), tips: None })
                .unwrap(),
            Entry::ribbon(ribbon(11)).unwrap(),
        ],
        outline: Outline::new(region, vec![spans]).unwrap(),
    }
}
