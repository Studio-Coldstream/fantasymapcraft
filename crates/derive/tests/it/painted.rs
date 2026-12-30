//! Painted objects drawn with their brushes (P1-6): rough region edges, dry marks in ink, the water
//! line as a region's consequence group, consequence runs, and what is reported.
//!
//! The recipes below are our own, written for these tests after the P1 plan §2.2 brushes.

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::BodyBudget;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, Knot, Mode, Outline, Overrides, Painted, Part, Ribbon};
use fantasymapcraft_derive::{
    Brushes, Budget, Built, CancelToken, Item, Lod, NoProgress, Notice, Paint, Partition, PathStyle, Role, RunKind, View, ViewId, Work, build_display_list,
    build_painted_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};
use fantasymapcraft_pack::{Colour, Look, Pack, PackLimits};
use fantasymapcraft_region::{Lod as EdgeLod, apply_ribbon};
use fantasymapcraft_region::{WaterLine, water_line};

use crate::{MANIFEST, add, extent, new_map};

const Q: i64 = 1024;

const LOOK: &str = r##"
id = "inked"
name = "Inked"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
ink = "#3b2f22"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#2c4a5a"
"##;

pub(crate) const LAND: &str = r#"
format = 1
id = "land-rough"
version = 1
name = "Land rough"
kind = "region"
compose = "unite"

[hand.mouse]
speed_to_pressure = { points = [[0.0, 1.0], [1.0, 0.45]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[[dynamics]]
input = "pressure"
output = "size"
curve = { points = [[0.0, 0.4], [1.0, 1.0]] }

[body]
nib = "round"
size = { px = 40.0 }
min_size_ratio = 0.25
end_taper = { length = { px = 30.0 } }

[[edge]]
rough = { amp = { px = 4.0 }, scale = { px = 28.0 }, octaves = 4, style = "rocky" }

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#;

const DRY: &str = r#"
format = 1
id = "dry"
version = 1
name = "Dry"
kind = "mark"
compose = "layer"

[hand.mouse]
speed_to_pressure = { points = [[0.0, 1.0], [1.0, 0.45]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[[dynamics]]
input = "pressure"
output = "size"
curve = { points = [[0.0, 0.5], [1.0, 1.0]] }

[[dynamics]]
input = "pressure"
output = "load"
curve = { points = [[0.0, 0.4], [1.0, 1.0]] }

[body]
nib = "round"
size = { px = 14.0 }
min_size_ratio = 0.4
end_taper = { length = { px = 20.0 } }

[[edge]]
rough = { amp = { px = 0.5 }, scale = { px = 4.0 }, octaves = 2, style = "smooth" }

[lattice]
cells_across = 10

[deposit]
terms = [{ tooth = { strength = 0.2, scale = { px = 3.0 } } }]
levels = [{ threshold = 0.25, tone = 0.35 }, { threshold = 0.45, tone = 0.7 }]

[budget]
max_vertices_per_mu = 65536
max_cells = 4096
max_instances = 0
"#;

/// Dry with a fine lattice and a vertex budget of one per map unit: its ink in a tile is refused
/// for its vertices (a drying limit), while the plain body of a short stroke fits.
fn dry_tight() -> String {
    DRY.replacen("id = \"dry\"", "id = \"dry-tight\"", 1)
        .replacen("cells_across = 10", "cells_across = 48", 1)
        .replacen("max_cells = 4096", "max_cells = 262144", 1)
        .replacen("max_vertices_per_mu = 65536", "max_vertices_per_mu = 1", 1)
}

pub(crate) fn pack() -> Pack {
    let tight = dry_tight();
    Pack::load(
        &[
            ("pack.toml", MANIFEST.as_bytes()),
            ("looks/inked.toml", LOOK.as_bytes()),
            ("brushes/land-rough.toml", LAND.as_bytes()),
            ("brushes/dry.toml", DRY.as_bytes()),
            ("brushes/dry-tight.toml", tight.as_bytes()),
        ],
        &PackLimits::default(),
    )
    .unwrap()
}

fn look(pack: &Pack) -> Look {
    pack.looks().next().unwrap().clone()
}

fn knots(points: &[(i64, i64)]) -> Vec<Knot> {
    let mut u = 0.0f64;
    let mut prev: Option<(i64, i64)> = None;
    points
        .iter()
        .map(|&(x, y)| {
            if let Some((px, py)) = prev {
                u += (((x - px) * (x - px) + (y - py) * (y - py)) as f64).sqrt();
            }
            prev = Some((x, y));
            Knot { x, y, u: u.round() as i64, dt_ms: 8, pressure: 50_000, tilt_x: 0, tilt_y: 0, twist: 0, speed: 400_000 }
        })
        .collect()
}

fn ribbon(pack: &Pack, brush: &str, id: ObjectId, mode: Mode, points: &[(i64, i64)]) -> Ribbon {
    let brush = BrushRef { id: BrushId::new(brush).unwrap(), version: 1 };
    let lattice_pitch = pack.brush(brush.id.as_str()).map_or(0, |r| r.lattice_pitch(1.0).unwrap());
    Ribbon {
        id,
        brush,
        seed: Seed(7),
        hand_version: 1,
        mode,
        draw_scale: 1.0,
        lattice_pitch,
        device: Device::Pen,
        parts: vec![Part { knots: knots(points) }],
        overrides: Overrides::default(),
    }
}

/// An island of two Land-rough strokes.
fn island(pack: &Pack, bk: &mut Bookkeeping) -> ObjectContent {
    let recipe = pack.brush("land-rough").unwrap();
    let mut outline = Outline::empty();
    let mut entries = Vec::new();
    for points in [[(-60 * Q, 0), (0, 30 * Q), (60 * Q, 0)], [(-40 * Q, -20 * Q), (0, -40 * Q), (50 * Q, -10 * Q)]] {
        let r = ribbon(pack, "land-rough", bk.ids.allocate().unwrap(), Mode::Add, &points);
        outline = apply_ribbon(&outline, &r, recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap().outline;
        entries.push(Entry::ribbon(r).unwrap());
    }
    ObjectContent::new("Island", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } })
}

/// Two marks, crossing, and (with `erase`) an eraser across both.
fn marks(pack: &Pack, bk: &mut Bookkeeping, brush: &str, erase: bool) -> ObjectContent {
    let mut entries = vec![
        Entry::ribbon(ribbon(pack, brush, bk.ids.allocate().unwrap(), Mode::Add, &[(-150 * Q, 60 * Q), (-100 * Q, 80 * Q), (-50 * Q, 60 * Q)])).unwrap(),
        Entry::ribbon(ribbon(pack, brush, bk.ids.allocate().unwrap(), Mode::Add, &[(-150 * Q, 70 * Q), (-100 * Q, 50 * Q), (-60 * Q, 75 * Q)])).unwrap(),
    ];
    if erase {
        entries.push(Entry::ribbon(ribbon(pack, brush, bk.ids.allocate().unwrap(), Mode::Remove, &[(-110 * Q, 40 * Q), (-100 * Q, 90 * Q)])).unwrap());
    }
    ObjectContent::new("Marks", Payload::Painted { kind: PaintedKind::MarkGroup, painted: Painted { base: None, entries, outline: Outline::empty() } })
}

pub(crate) fn world(pack: &Pack, mark_brush: &str) -> (Map, ObjectId, ObjectId) {
    world_with(pack, mark_brush, true)
}

fn world_with(pack: &Pack, mark_brush: &str, erase: bool) -> (Map, ObjectId, ObjectId) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let content = island(pack, &mut bk);
    let (map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let content = marks(pack, &mut bk, mark_brush, erase);
    let (map, marks) = add(&map, CoreKind::WorldLand, content, &mut bk);
    (map, land, marks)
}

pub(crate) fn painted(map: &Map, pack: &Pack, partition: &Partition) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let brushes = Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() };
    build_painted_list(
        View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(pack),
        &brushes,
        Lod::FULL,
        extent(),
        partition,
        &mut work,
    )
    .unwrap()
}

/// The land core group's children.
fn land_children(built: &Built) -> Vec<&Item> {
    built
        .list
        .items()
        .iter()
        .filter_map(|i| match i {
            Item::Group { layer: CoreKind::WorldLand, object: None, items, .. } => Some(items),
            _ => None,
        })
        .flatten()
        .collect()
}

fn object_of(item: &Item) -> Option<(ObjectId, bool, &[Item])> {
    match item {
        Item::Group { object: Some(id), consequence, items, .. } => Some((*id, *consequence, items)),
        _ => None,
    }
}

#[test]
fn regions_marks_and_water_lines_are_drawn_with_their_brushes() {
    let pack = pack();
    let (map, land, marks) = world(&pack, "dry");
    let built = painted(&map, &pack, &Partition::none());
    let children = land_children(&built);
    let groups: Vec<(ObjectId, bool, &[Item])> = children.iter().filter_map(|i| object_of(i)).collect();
    // The water line first, under every object of its layer; then the island and the marks.
    assert_eq!(groups.iter().map(|(id, c, _)| (*id, *c)).collect::<Vec<_>>(), [(land, true), (land, false), (marks, false)]);

    let stored = match map.object(land).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => unreachable!(),
    };
    // The island is its rough edge, not its stored outline.
    let [Item::Path { geom, style: PathStyle::Fill, .. }] = groups[1].2 else { panic!("{:?}", groups[1].2) };
    assert!(**geom != stored && !geom.is_empty());
    // The water line: around the drawn coast, in the water layer's ink, 0.15 map units wide.
    let [Item::Path { geom: line, style: PathStyle::Stroke { width }, paint: Paint::Solid(ink) }] = groups[0].2 else { panic!("{:?}", groups[0].2) };
    assert_eq!(*ink, Colour::parse("#2c4a5a").unwrap());
    assert_eq!(width.0, (0.15f64 * 1024.0).round() as i64);
    let expected = water_line(geom, &WaterLine::new(Mu(1.5), Mu(0.15)).unwrap(), &Limits::default(), &Default::default()).unwrap();
    assert_eq!(**line, expected);
    // The marks: one path per tone level and stroke, in the layer's ink at the level's tone.
    let tones: Vec<u8> = groups[2]
        .2
        .iter()
        .map(|i| match i {
            Item::Path { style: PathStyle::Fill, paint: Paint::Solid(c), .. } => c.0[3],
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(tones.contains(&((255.0f64 * 0.35).round() as u8)) && tones.contains(&((255.0f64 * 0.7).round() as u8)), "{tones:?}");
    assert!(
        !built
            .notices
            .iter()
            .any(|n| matches!(n, Notice::NotDrawn { .. } | Notice::FlatRegions { .. } | Notice::Simplified { .. } | Notice::MissingRole { .. })),
        "{:?}",
        built.notices
    );

    // The eraser took ink away: without it the marks cover more.
    let ink_area = |built: &Built, marks: ObjectId| -> i128 {
        land_children(built)
            .iter()
            .filter_map(|i| object_of(i))
            .filter(|(id, ..)| *id == marks)
            .flat_map(|(.., items)| items)
            .map(|i| match i {
                Item::Path { geom, .. } => geom.twice_area(),
                _ => 0,
            })
            .sum()
    };
    let (whole, _, unerased) = world_with(&pack, "dry", false);
    assert!(ink_area(&painted(&whole, &pack, &Partition::none()), unerased) > ink_area(&built, marks));
}

#[test]
fn without_brushes_regions_are_flat_and_marks_not_drawn_but_the_water_line_is() {
    let pack = pack();
    let (map, land, _) = world(&pack, "dry");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(&pack),
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    assert!(built.notices.contains(&Notice::FlatRegions { layer: CoreKind::WorldLand }));
    assert!(built.notices.iter().any(|n| matches!(n, Notice::NotDrawn { layer: CoreKind::WorldLand, .. })));
    let groups: Vec<(ObjectId, bool)> = land_children(&built).iter().filter_map(|i| object_of(i)).map(|(id, c, _)| (id, c)).collect();
    assert_eq!(groups, [(land, true), (land, false)]);
}

#[test]
fn a_pending_targets_water_line_is_a_consequence_run_at_its_own_place() {
    let pack = pack();
    let (map, land, marks) = world(&pack, "dry");
    let built = painted(&map, &pack, &Partition::at([land]).unwrap());
    let kinds: Vec<(RunKind, bool)> = built.runs.iter().map(|r| (r.kind, r.consequence)).collect();
    // Paper and anything below, then the line, then the island, then the marks and the rest.
    let line = kinds.iter().position(|k| k.1).unwrap();
    assert_eq!(kinds.get(line + 1), Some(&(RunKind::Target(land), false)));
    assert!(kinds[line + 2..].iter().all(|k| *k == (RunKind::Static, false)));
    let run = &built.runs[line];
    assert_eq!(run.items.len(), 1);
    let Some(Item::Group { items, .. }) = built.list.items().get(run.items.start) else { panic!() };
    assert!(matches!(items.as_slice(), [Item::Group { object: Some(id), consequence: true, .. }] if *id == land));

    // The marks as a target: their own run; the land's line stays static.
    let built = painted(&map, &pack, &Partition::at([marks]).unwrap());
    assert!(built.runs.iter().all(|r| !r.consequence));
    assert!(built.runs.iter().any(|r| r.kind == RunKind::Target(marks)));
}

#[test]
fn a_brush_the_pack_lacks_is_reported_and_its_strokes_left_out() {
    let pack = pack();
    let (map, _, marks) = world(&pack, "no-such-brush");
    let built = painted(&map, &pack, &Partition::none());
    assert!(built.notices.contains(&Notice::UnknownBrush { brush: "no-such-brush 1".into() }), "{:?}", built.notices);
    assert!(land_children(&built).iter().filter_map(|i| object_of(i)).all(|(id, ..)| id != marks));

    // A look without the water layer's ink falls back, and says so.
    let plain = Look { styles: look(&pack).styles.into_iter().filter(|(k, _)| k.as_str() != "world.water").collect(), ..look(&pack) };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let brushes = Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() };
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &plain,
        &brushes,
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    assert!(built.notices.contains(&Notice::MissingRole { layer: CoreKind::WorldWater, role: Role::Ink }));
}

/// The loop of a mark: its dry ink in tile 0 has more vertices than Dry-tight's budget allows.
fn a_loop() -> Vec<(i64, i64)> {
    (0..80)
        .map(|i| {
            let t = f64::from(i) / 79.0;
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(1.15 * t);
            (((90.0 + 45.0 * cos * (1.0 - 0.3 * t)) * 1024.0) as i64, ((110.0 + 45.0 * sin * (1.0 - 0.3 * t)) * 1024.0) as i64)
        })
        .collect()
}

/// A map with one mark group: a Dry stroke, a Dry-tight loop whose ink is refused (its plain body
/// is given back too), and a Dry eraser across the loop.
fn with_a_refused_stroke(pack: &Pack) -> (Map, ObjectId, MultiPolygon) {
    let tight = pack.brush("dry-tight").unwrap();
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let mut id = || bk.ids.allocate().unwrap();
    let refused = ribbon(pack, "dry-tight", id(), Mode::Add, &a_loop());
    let body = fantasymapcraft_marks::stored_body(&refused, tight, Mu(0.5), &Limits::default(), &BodyBudget::of(&tight.budget)).unwrap();
    assert!(fantasymapcraft_marks::ribbon_ink(&refused, tight, Seed(1), Mu(0.5), &Limits::default(), &fantasymapcraft_marks::RibbonBudget::of(tight)).is_err());
    let entries = vec![
        Entry::ribbon(ribbon(pack, "dry", id(), Mode::Add, &[(-150 * Q, 60 * Q), (-100 * Q, 80 * Q), (-50 * Q, 60 * Q)])).unwrap(),
        Entry::ribbon(refused).unwrap(),
        Entry::ribbon(ribbon(pack, "dry", id(), Mode::Remove, &[(40 * Q, 110 * Q), (140 * Q, 110 * Q)])).unwrap(),
    ];
    let content =
        ObjectContent::new("Marks", Payload::Painted { kind: PaintedKind::MarkGroup, painted: Painted { base: None, entries, outline: Outline::empty() } });
    let (map, marks) = add(&map, CoreKind::WorldLand, content, &mut bk);
    (map, marks, body)
}

/// Verification of #61, finding 2: a group whose composition is refused after one of its strokes
/// fell back to its plain body is reported as not drawn, and not also as drawn plain.
#[test]
fn a_refused_group_is_not_also_reported_as_drawn_plain() {
    let pack = pack();
    let (map, marks, _) = with_a_refused_stroke(&pack);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let brushes = Brushes {
        packs: &[std::sync::Arc::new(pack.clone())],
        pinned: &[],
        edge_lod: EdgeLod::FULL,
        compose: BooleanBudget { max_vertices: 100, ..BooleanBudget::default() },
    };
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look(&pack),
        &brushes,
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    assert!(land_children(&built).iter().filter_map(|i| object_of(i)).all(|(id, ..)| id != marks), "a refused group was drawn");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::Refused { layer: CoreKind::WorldLand, count: 1, .. })), "{:?}", built.notices);
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::Simplified { .. })), "{:?}", built.notices);
}

/// Review of #61, finding 3: one stroke whose ink is refused is drawn as its plain body in its place
/// in the stack (an eraser above still takes from it), the group's other strokes keep their ink,
/// and the list says so.
#[test]
fn a_stroke_whose_ink_is_refused_is_drawn_plain_and_the_rest_of_its_group_kept() {
    let pack = pack();
    let (map, marks, body) = with_a_refused_stroke(&pack);
    let built = painted(&map, &pack, &Partition::none());

    let paths: Vec<(u8, i128)> = land_children(&built)
        .iter()
        .filter_map(|i| object_of(i))
        .filter(|(id, ..)| *id == marks)
        .flat_map(|(.., items)| items)
        .map(|i| match i {
            Item::Path { geom, paint: Paint::Solid(c), .. } => (c.0[3], geom.twice_area()),
            other => panic!("{other:?}"),
        })
        .collect();
    let toned = |t: f64| (255.0 * t).round() as u8;
    assert!(paths.iter().any(|p| p.0 == toned(0.35)) && paths.iter().any(|p| p.0 == toned(0.7)), "the other stroke lost its ink: {paths:?}");
    let plain: Vec<i128> = paths.iter().filter(|p| p.0 == 255).map(|p| p.1).collect();
    assert_eq!(plain.len(), 1, "{paths:?}");
    assert!(plain[0] > 0 && plain[0] < body.twice_area(), "the eraser above took nothing from the plain stroke");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::Simplified { layer: CoreKind::WorldLand, count: 1, .. })), "{:?}", built.notices);
}

/// Review of #61, finding 2: a rough edge that gives a ring back as stored (its detail would leave
/// the map) draws that ring smooth, and the list says so.
#[test]
fn a_rough_edge_given_back_as_stored_is_reported() {
    let pack = pack();
    let recipe = pack.brush("land-rough").unwrap();
    // The map ends 1,000 mu out; the stroke's edge comes within a map unit of it.
    let limits = Limits::default().with_max_extent_mu(1000).unwrap();
    let mut bk = Bookkeeping::default();
    let meta = fantasymapcraft_doc::MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([8; 16]),
        kind: fantasymapcraft_doc::MapKind::World,
        title: "Edge".into(),
        extent: fantasymapcraft_geom::GridRect::new(
            fantasymapcraft_geom::GridPoint::new(-1000 * Q, -1000 * Q),
            fantasymapcraft_geom::GridPoint::new(1000 * Q, 1000 * Q),
        ),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits,
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let r = ribbon(&pack, "land-rough", bk.ids.allocate().unwrap(), Mode::Add, &[(982 * Q, -100 * Q), (982 * Q, 0), (982 * Q, 100 * Q)]);
    let applied = apply_ribbon(&Outline::empty(), &r, recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap();
    let stored = applied.outline.to_region();
    let content = ObjectContent::new(
        "Coast",
        Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::ribbon(r).unwrap()], outline: applied.outline } },
    );
    let (map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    // No water line, whose own refusal (it would leave the map) would be reported anyway.
    let mut dry_look = look(&pack);
    dry_look.styles.values_mut().for_each(|style| style.water_line = None);
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let brushes = Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() };
    let built = build_painted_list(
        View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &dry_look,
        &brushes,
        Lod::FULL,
        extent(),
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    let drawn = land_children(&built).iter().filter_map(|i| object_of(i)).find(|(id, c, _)| *id == land && !c).map(|(.., items)| items.to_vec()).unwrap();
    assert!(matches!(drawn.as_slice(), [Item::Path { geom, .. }] if **geom == stored), "the ring was not given back as stored");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::Simplified { layer: CoreKind::WorldLand, count: 1, .. })), "{:?}", built.notices);
}

/// With brushes, rivers and realms follow the land as drawn, its rough edge, not its stored
/// outline (R5 LI3): the river is clipped to the drawn island and the realm's area is the drawn
/// island within its intent.
#[test]
fn rivers_and_realms_follow_the_drawn_rough_coast() {
    use crate::lines::{groups_of, paths, preset, river};
    use fantasymapcraft_doc::{LineEnd, LineSide};
    use fantasymapcraft_geom::{BoolOp, GridPoint, boolean};
    let pack = pack();
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let content = island(&pack, &mut bk);
    let (map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let r = river(vec![GridPoint::new(0, 0), GridPoint::new(0, 90 * Q)], preset(1.0, 3.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, river_id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let intent = crate::realms::poly(&[(-30.0, -80.0), (30.0, -80.0), (30.0, 80.0), (-30.0, 80.0)]);
    let (map, realm) = add(&map, CoreKind::WorldRealms, crate::realms::realm(intent.clone(), "realm_1"), &mut bk);
    let built = painted(&map, &pack, &Partition::none());
    let drawn = groups_of(&built, land)
        .into_iter()
        .filter(|(g, _)| matches!(g, Item::Group { consequence: false, .. }))
        .flat_map(|(g, _)| paths(g))
        .find(|(_, s, _)| *s == PathStyle::Fill)
        .map(|(g, _, _)| (**g).clone())
        .unwrap();
    let stored = match map.object(land).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => unreachable!(),
    };
    assert_ne!(drawn, stored, "the island is not drawn with its rough edge");
    let (_, clip) = groups_of(&built, river_id).into_iter().next().unwrap();
    assert_eq!(clip.as_deref(), Some(&drawn), "the river is not clipped to the island as drawn");
    let area = crate::realms::area(&built, realm).unwrap();
    let limits = Limits::default();
    let expected = boolean(&intent, &drawn, BoolOp::Intersection, &limits, &BooleanBudget::default()).unwrap();
    assert!(boolean(&area, &expected, BoolOp::Xor, &limits, &BooleanBudget::default()).unwrap().is_empty(), "the realm is not the drawn land in its intent");
}

/// With a rocky land brush, a mouth placed just past the stored coast often ends on the drawn
/// land, where the rough edge bulges past it; its coast's line is still cut where the river meets
/// the drawn sea (R5 LI3), in every direction.
#[test]
fn a_mouth_inside_the_drawn_rough_coast_still_breaks_its_line() {
    use crate::lines::{broken_at_one, groups_of, inside, paths, preset, river};
    use fantasymapcraft_base::canon::canon_sin_cos;
    use fantasymapcraft_doc::{LineEnd, LineSide};
    use fantasymapcraft_geom::GridPoint;
    let pack = pack();
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let content = island(&pack, &mut bk);
    let (mut map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let stored = match map.object(land).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => unreachable!(),
    };
    let q = Q as f64;
    // Rays from a point inside the island: each river runs from 12 map units inside the stored
    // coast to half a map unit past it, where the ray first leaves the stored land.
    let centre = (0.0, 20.0);
    let mut rivers = Vec::new();
    for k in 0..16 {
        let (s, c) = canon_sin_cos((k as f64 + 0.25) / 16.0);
        let mut t = 0.0;
        while inside(&stored, (centre.0 + t * c) * q, (centre.1 + t * s) * q) {
            t += 0.05;
        }
        if t < 14.0 {
            continue;
        }
        let from = (centre.0 + (t - 12.0) * c, centre.1 + (t - 12.0) * s);
        let mouth = (centre.0 + (t + 0.5) * c, centre.1 + (t + 0.5) * s);
        let p = |(x, y): (f64, f64)| GridPoint::new((x * q) as i64, (y * q) as i64);
        let r = river(vec![p(from), p(mouth)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
        map = add(&map, CoreKind::WorldWater, r, &mut bk).0;
        rivers.push((from, mouth));
    }
    let built = painted(&map, &pack, &Partition::none());
    let drawn: Vec<MultiPolygon> = groups_of(&built, land)
        .iter()
        .filter(|(g, _)| matches!(g, Item::Group { consequence: false, .. }))
        .flat_map(|(g, _)| paths(g))
        .filter(|(_, s, _)| *s == PathStyle::Fill)
        .map(|(g, _, _)| (**g).clone())
        .collect();
    let on_land = rivers.iter().filter(|(_, m)| drawn.iter().any(|d| inside(d, m.0 * q, m.1 * q))).count();
    assert!(rivers.len() >= 8 && on_land >= 2, "{} rivers, {on_land} mouths on the drawn land: the case is not exercised", rivers.len());
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. })), "{:?}", built.notices);
    for (from, mouth) in rivers {
        // Up to the water line past where the river meets the drawn sea, seaward of its mouth.
        let (dx, dy) = (mouth.0 - from.0, mouth.1 - from.1);
        let l = (dx * dx + dy * dy).sqrt();
        let mut t = 0.0;
        while drawn.iter().any(|d| inside(d, (mouth.0 + dx / l * t) * q, (mouth.1 + dy / l * t) * q)) {
            t += 0.05;
        }
        broken_at_one(&built, land, from, mouth, 1.0, t + 2.0);
    }
}

/// A mouth past which a rocky edge bulges looks seaward only for its own coast: an island three
/// map units across the strait in front of it keeps its whole line (R5 LI3).
#[test]
fn a_bulging_mouth_never_cuts_an_island_across_a_strait() {
    use crate::lines::{groups_of, inside, paths, preset, river, water_line};
    use fantasymapcraft_base::canon::canon_sin_cos;
    use fantasymapcraft_doc::{LineEnd, LineSide};
    use fantasymapcraft_geom::GridPoint;
    let pack = pack();
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let content = island(&pack, &mut bk);
    let (mut map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let stored = match map.object(land).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region(),
        _ => unreachable!(),
    };
    let q = Q as f64;
    let drawn: Vec<MultiPolygon> = {
        let built = painted(&map, &pack, &Partition::none());
        groups_of(&built, land)
            .iter()
            .filter(|(g, _)| matches!(g, Item::Group { consequence: false, .. }))
            .flat_map(|(g, _)| paths(g))
            .filter(|(_, s, _)| *s == PathStyle::Fill)
            .map(|(g, _, _)| (**g).clone())
            .collect()
    };
    let on = |x: f64, y: f64| drawn.iter().any(|d| inside(d, x * q, y * q));
    // Mouths half a map unit past the stored coast that end on the drawn land, each with a small
    // smooth island three map units past where the ray leaves the drawn land.
    let centre = (0.0, 20.0);
    let mut islands = Vec::new();
    for k in 0..32 {
        let (s, c) = canon_sin_cos((k as f64 + 0.25) / 32.0);
        let mut t = 0.0;
        while inside(&stored, (centre.0 + t * c) * q, (centre.1 + t * s) * q) {
            t += 0.05;
        }
        let mouth = (centre.0 + (t + 0.5) * c, centre.1 + (t + 0.5) * s);
        if t < 14.0 || !on(mouth.0, mouth.1) {
            continue;
        }
        let mut u = t + 0.5;
        while on(centre.0 + u * c, centre.1 + u * s) {
            u += 0.05;
        }
        let from = (centre.0 + (t - 12.0) * c, centre.1 + (t - 12.0) * s);
        let p = |(x, y): (f64, f64)| GridPoint::new((x * q) as i64, (y * q) as i64);
        let r = river(vec![p(from), p(mouth)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
        map = add(&map, CoreKind::WorldWater, r, &mut bk).0;
        let at = (centre.0 + (u + 3.0) * c, centre.1 + (u + 3.0) * s);
        let isle = crate::realms::poly(&[(at.0 - 2.0, at.1 - 2.0), (at.0 + 2.0, at.1 - 2.0), (at.0 + 2.0, at.1 + 2.0), (at.0 - 2.0, at.1 + 2.0)]);
        let (m, id) = add(&map, CoreKind::WorldLand, crate::region(&mut bk, isle), &mut bk);
        map = m;
        islands.push(id);
    }
    assert!(islands.len() >= 2, "only {} bulging mouths: the case is not exercised", islands.len());
    let built = painted(&map, &pack, &Partition::none());
    assert!(water_line(&built, land).1.is_some(), "no mouth cut its own coast");
    for id in islands {
        assert!(water_line(&built, id).1.is_none(), "an island across a strait had its line cut");
    }
}

/// A land of one polygon fill (R5 CO2a) over a six-sided coast, with tips: Land rough on its
/// first three source segments, `land-beach` on the other three.
pub(crate) fn tipped_coast(bk: &mut Bookkeeping) -> (ObjectContent, MultiPolygon) {
    use fantasymapcraft_brush_model::{PolygonEntry, TipRun, Tips};
    let points = [(-900, -300), (0, -330), (900, -300), (900, 300), (0, 330), (-900, 300)];
    let ring: Vec<_> = points.iter().map(|&(x, y)| fantasymapcraft_geom::GridPoint::new(x * Q, y * Q)).collect();
    let body = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap();
    let brush = |id: &str| BrushRef { id: BrushId::new(id).unwrap(), version: 1 };
    let tips = Tips {
        moved: [0; 2],
        draw_scale: 1.0,
        runs: vec![TipRun { first_segment: 0, brush: brush("land-rough") }, TipRun { first_segment: 3, brush: brush("land-beach") }],
    };
    let id = bk.ids.allocate().unwrap();
    let fill = PolygonEntry { id, brush: brush("land-fill"), seed: Seed(3), mode: Mode::Add, body: body.clone(), tips: Some(tips) };
    let outline = fantasymapcraft_region::stack_apply(&Outline::empty(), &body, Mode::Add, id, &Limits::default(), &Default::default()).unwrap().outline;
    let content = ObjectContent::new(
        "Coast",
        Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline } },
    );
    (content, body)
}

/// `land-beach`: Land rough's recipe under that id, with an edge of its own (`amp` pixels).
pub(crate) fn beach(amp: f64) -> String {
    LAND.replacen("id = \"land-rough\"", "id = \"land-beach\"", 1).replacen("amp = { px = 4.0 }", &format!("amp = {{ px = {amp:?} }}"), 1)
}

/// R5 CO2a: a tip no recipe is resolved for, because no pack holds it or because two packs define
/// it differently, draws its run smooth and says so as a stroke's brush does, while the rest of
/// the coast keeps its tips: Land rough's run is drawn rough, the beach run as stored. So does one
/// whose recipe is found but whose edge is refused (roughness driven by pressure, a3 review), said
/// as the region drawn plainer than its brushes ask, naming the tip.
#[test]
fn a_tip_that_is_missing_or_refused_draws_its_run_smooth_and_says_so() {
    let base = pack();
    let other = |id: &str, amp: f64| {
        let manifest = MANIFEST.replacen("id = \"test-derive\"", &format!("id = \"{id}\""), 1);
        // A negative amplitude names a beach whose roughness pressure drives (refused by the edge).
        let brush = if amp < 0.0 {
            beach(-amp).replacen(
                "[body]",
                "[[dynamics]]\ninput = \"pressure\"\noutput = \"roughness\"\ncurve = { points = [[0.0, 0.5], [1.0, 1.0]] }\n\n[body]",
                1,
            )
        } else {
            beach(amp)
        };
        std::sync::Arc::new(Pack::load(&[("pack.toml", manifest.as_bytes()), ("brushes/land-beach.toml", brush.as_bytes())], &PackLimits::default()).unwrap())
    };
    let base_arc = std::sync::Arc::new(base.clone());
    type Case = (&'static str, Vec<std::sync::Arc<Pack>>, Option<Notice>);
    let cases: [Case; 4] = [
        ("found", vec![base_arc.clone(), other("test-shores", 2.0)], None),
        ("undrawable", vec![base_arc.clone(), other("test-shores", -2.0)], None),
        ("missing", vec![base_arc.clone()], Some(Notice::UnknownBrush { brush: "land-beach 1".into() })),
        ("conflicting", vec![base_arc.clone(), other("test-shores", 2.0), other("test-more", 3.0)], None),
    ];
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (content, body) = tipped_coast(&mut bk);
    let (map, land) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let mut dry_look = look(&base);
    dry_look.styles.values_mut().for_each(|style| style.water_line = None);
    // A box over the middle of a source segment of each run (the body's canonical ring numbers
    // them): segment 1 is Land rough's, segment 4 `land-beach`'s.
    let window = |segment: usize| {
        let (a, b) = body.rings().next().unwrap().edges().nth(segment).unwrap();
        let (x, y) = ((a.x + b.x) / 2 / Q, (a.y + b.y) / 2 / Q);
        let ring =
            [(x - 100, y - 100), (x + 100, y - 100), (x + 100, y + 100), (x - 100, y + 100)].map(|(x, y)| fantasymapcraft_geom::GridPoint::new(x * Q, y * Q));
        MultiPolygon::from_loops(&[ring.to_vec()], &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    let within = |m: &MultiPolygon, w: &MultiPolygon| {
        fantasymapcraft_geom::boolean(m, w, fantasymapcraft_geom::BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    let (upper, lower) = (window(1), window(4));
    for (what, packs, said) in cases {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let brushes = Brushes { packs: &packs, pinned: &[], edge_lod: EdgeLod::FULL, compose: BooleanBudget::default() };
        let built = build_painted_list(
            View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            &dry_look,
            &brushes,
            Lod::FULL,
            extent(),
            &Partition::none(),
            &mut work,
        )
        .unwrap();
        let drawn = land_children(&built).iter().filter_map(|i| object_of(i)).find(|(id, c, _)| *id == land && !c).map(|(.., items)| items.to_vec()).unwrap();
        let [Item::Path { geom, .. }] = drawn.as_slice() else { panic!("{what}: {drawn:?}") };
        assert_ne!(within(geom, &upper), within(&body, &upper), "{what}: Land rough's run is rough");
        let refused =
            built.notices.iter().any(|n| matches!(n, Notice::UnknownBrush { brush } | Notice::ConflictingBrush { brush, .. } if brush == "land-beach 1"));
        match what {
            "found" => {
                assert!(!refused, "{what}: {:?}", built.notices);
                assert_ne!(within(geom, &lower), within(&body, &lower), "{what}: the beach run is rough");
            }
            "undrawable" => {
                assert!(!refused, "{what}: found, so not said missing or conflicting: {:?}", built.notices);
                let said = built.notices.iter().any(
                    |n| matches!(n, Notice::Simplified { layer: CoreKind::WorldLand, count: 1, reason } if reason.contains("land-beach 1") && reason.contains("roughness")),
                );
                assert!(said, "{what}: the tip and why: {:?}", built.notices);
                assert_eq!(within(geom, &lower), within(&body, &lower), "{what}: the beach run is drawn as stored");
            }
            _ => {
                if let Some(n) = said {
                    assert!(built.notices.contains(&n), "{what}: {:?}", built.notices);
                }
                assert!(refused, "{what}: the tip is said to be refused: {:?}", built.notices);
                assert!(
                    !built
                        .notices
                        .iter()
                        .any(|n| matches!(n, Notice::UnknownBrush { brush } | Notice::ConflictingBrush { brush, .. } if brush == "land-fill 1")),
                    "{what}: the fill's own brush is never drawn with, so never asked for: {:?}",
                    built.notices
                );
                assert_eq!(within(geom, &lower), within(&body, &lower), "{what}: the beach run is drawn as stored");
            }
        }
    }
}
