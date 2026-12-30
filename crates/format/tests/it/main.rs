//! Integration tests of `fantasymapcraft-format` (one binary, AGENTS.md rule 30): the bundle's
//! round trip and determinism, its version and build refusals, the strict ZIP envelope and the
//! hostile-input sweeps, the patch codec against direct `doc` edits, and checkpoint content stored
//! and replayed through the journal.
//!
//! Format 0 is development only, so these tests run in development builds (as CI runs them).

mod batches;
mod bundle;
mod checkpoint;
mod fixtures;
mod fmpack;
mod hostile;
mod later;
mod patch;
mod revert;
mod schema;
mod spec;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, Knot, Mode, Outline, Owner, OwnerSpan, Painted, Part, PolygonEntry, Ribbon};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{
    Align, Biome, Bookkeeping, CoreKind, Decoration, FillArea, Folds, GenerationRecord, Label, LabelAnchor, LabelOverrides, Line, LineEnd, LineShape, LineSide,
    Map, MapKind, MapLook, MapMeta, MixItem, ObjectContent, PackItemRef, PackRef, PaintedKind, PaperParams, PaperSheet, Payload, PlacementOverrides, Realm,
    RecipeParam, RefId, RiverPreset, ScaleBar, SlotKey, SymbolChoice, Xform,
};
use fantasymapcraft_format::{Build, Stamp};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_journal::Seq;

pub fn meta(kind: MapKind) -> MapMeta {
    MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind,
        title: "Untitled".into(),
        extent: GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20)),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    }
}

/// A square of land at `x`, painted as one polygon fill, its entry id from `bk`.
pub fn land(bk: &mut Bookkeeping, x: i64, side: i64) -> ObjectContent {
    let ring = Ring::new([(x, 0), (x + side, 0), (x + side, side), (x, side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// Land whose outline and polygon fill follow a crenellated coast of about `vertices` vertices:
/// large enough, at some hundred thousand, that the patch writing it is past one journal record.
pub fn coast(bk: &mut Bookkeeping, vertices: i64) -> ObjectContent {
    let mut points = vec![GridPoint::new(0, 0), GridPoint::new(4 * vertices + 8, 0)];
    points.extend((0..vertices).rev().map(|i| GridPoint::new(4 * i + 4, 100_000 + (i % 2) * 1000)));
    let ring = Ring::new(points, &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            (0..r.points().len())
                .map(|i| OwnerSpan { from: r.points()[i], interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// A stroke of three knots at `x`, its id from `bk`.
pub fn ribbon(bk: &mut Bookkeeping, x: i64) -> Entry {
    let knot = |i: i64| Knot { x: x + 100 * i, y: 50 * i, u: 112 * i, dt_ms: 16, pressure: 40_000, tilt_x: 0, tilt_y: 0, twist: 0, speed: 9_000 };
    Entry::ribbon(Ribbon {
        id: bk.ids.allocate().unwrap(),
        brush: BrushRef { id: BrushId::new("solid-rough").unwrap(), version: 1 },
        seed: Seed(x.unsigned_abs()),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 0.5,
        lattice_pitch: 64,
        device: Device::Mouse,
        parts: vec![Part { knots: (0..3).map(knot).collect() }],
        overrides: Default::default(),
    })
    .unwrap()
}

/// A mark group of `n` strokes, its entry ids from `bk`; a mark group's outline is not used.
pub fn marks(bk: &mut Bookkeeping, n: i64) -> ObjectContent {
    let painted = Painted { base: None, entries: (0..n).map(|i| ribbon(bk, 1000 * i)).collect(), outline: Outline::empty() };
    ObjectContent::new("Ink", Payload::Painted { kind: PaintedKind::MarkGroup, painted })
}

/// `land` with shore tips (R5 CO2a) on its fill, or, `settled`, with its fill settled into a base
/// whose one run carries them.
pub fn tipped_land(bk: &mut Bookkeeping, x: i64, side: i64, settled: bool) -> ObjectContent {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, EntryContent, SettledRun, TipRun, Tips};
    let brush = |id: &str| BrushRef { id: BrushId::new(id).unwrap(), version: 1 };
    let tips = Tips {
        moved: [0; 2],
        draw_scale: 0.5,
        runs: vec![TipRun { first_segment: 0, brush: brush("land-beach") }, TipRun { first_segment: 2, brush: brush("land-rocky") }],
    };
    let mut c = land(bk, x, side);
    let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
    let EntryContent::Polygon(fill) = painted.entries[0].to_content() else { unreachable!() };
    if settled {
        let run = BaseRunContent {
            id: fill.id,
            brush: fill.brush.clone(),
            seed: fill.seed,
            overrides: Default::default(),
            channels: Vec::new(),
            settled: Some(SettledRun { draw_scale: None, segments: 4, tips: Some(tips) }),
        };
        let outline = painted.outline.with_owners(&|o| match o {
            Owner::Entry(id) => Owner::BaseRun(id),
            o => o,
        });
        *painted = Painted { base: Some(Base { outline: outline.clone(), runs: vec![BaseRun::new(run).unwrap()] }), entries: Vec::new(), outline };
    } else {
        painted.entries[0] = Entry::polygon(PolygonEntry { tips: Some(tips), ..fill }).unwrap();
    }
    c
}

pub fn paper(bk: &mut Bookkeeping) -> PaperSheet {
    PaperSheet {
        id: bk.ids.allocate().unwrap(),
        preset: PackItemRef { pack: RefId::new("core").unwrap(), id: RefId::new("parchment").unwrap() },
        recipe_version: 1,
        params: PaperParams { age: 0.4, edge_wear: 0.2, folds: Folds { cols: 2, rows: 1 }, ..PaperParams::default() },
        seed: Seed(5),
        surface: None,
    }
}

/// A World map with paper, a pack, a group with a layer in it, and three pieces of land.
/// A reference picture whose file is 4 KiB (nothing here decodes it).
pub fn reference() -> fantasymapcraft_doc::ReferencePicture {
    fantasymapcraft_doc::ReferencePicture {
        name: "sketch.png".into(),
        size_px: [300, 200],
        file: std::sync::Arc::new(fantasymapcraft_doc::PictureFile::new((0..4096).map(|i| (i % 251) as u8).collect()).unwrap()),
        place: fantasymapcraft_doc::ReferencePlace {
            centre: fantasymapcraft_geom::GridPoint::new(512, -1024),
            width_mu: 300.5,
            rotation: 1 << 14,
            opacity: 50,
            visible: true,
            locked: false,
        },
    }
}

pub fn world(bk: &mut Bookkeeping) -> Map {
    let map = Map::new(meta(MapKind::World), bk).unwrap();
    let map = map.with_paper(Some(paper(bk))).unwrap();
    let pack = PackRef { id: RefId::new("core").unwrap(), version: 3, content_hash: [9; 32], name: None };
    let map = map.with_look(MapLook::uniform(PackItemRef { pack: RefId::new("core").unwrap(), id: RefId::new("inked").unwrap() }), vec![pack]).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(bk, 0, 4096), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(bk, 8192, 2048), bk).unwrap();
    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Seas", true, bk).unwrap();
    let (map, bays) = map.with_new_node(CoreKind::WorldWater, Some(group), "Bays", false, bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, Some(bays), land(bk, -4096, 1024), bk).unwrap();
    map
}

/// A forest of two symbols in a square of `side` quanta at `x`.
pub fn fill_area(x: i64, side: i64) -> ObjectContent {
    let ring = Ring::new([(x, 0), (x + side, 0), (x + side, side), (x, side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let slot = |s: &str| SymbolChoice::Slot { slot: RefId::new(s).unwrap(), variant_seed: Seed(1) };
    let area = FillArea {
        shape: MultiPolygon::new([Polygon::new(ring, [])]),
        mix: vec![
            MixItem { symbol: slot("tree.conifer"), weight: 2, style: Default::default() },
            MixItem { symbol: slot("tree.broadleaf"), weight: 1, style: Default::default() },
        ],
        spacing_mu: 2.0,
        density: 0.8,
        size: [SCALE_ONE / 2, SCALE_ONE * 2],
        rotation: [65_000, 500],
        flip: false,
        edge_falloff: 0.3,
        keep_on_land: true,
        seed: Seed(21),
        recipe_version: 1,
        sources: Vec::new(),
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    };
    ObjectContent::new("Forest", Payload::FillArea(area))
}

/// A tree at `x`, in slot `ordinal` of `area` (or placed by hand), pinned there.
pub fn instance(x: i64, area: Option<(ObjectId, u32)>) -> ObjectContent {
    let choice = SymbolChoice::Pinned {
        pack: PackRef { id: RefId::new("dev-world").unwrap(), version: 1, content_hash: [5; 32], name: None },
        symbol: RefId::new("tree.oak").unwrap(),
    };
    let xform = Xform { x, y: -512, rotation: 300, scale: SCALE_ONE, flip: true };
    let area = area.map(|(id, ordinal)| (id, SlotKey { cell: [-1, 4], ordinal }));
    ObjectContent::new("Oak", Payload::Instance { choice, xform, area, placement: PlacementOverrides { moved: true, ..Default::default() } })
}

/// A river whose last end meets `joins`, a biome, a label along a curve, a realm, and a scale bar:
/// one of each kind R5 DM2 and BI1 add, each in the World core layer that takes it.
pub fn lines_and_labels(joins: ObjectId) -> [(CoreKind, ObjectContent); 5] {
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let preset = RiverPreset { amplitude_mu: 2.0, wavelength_mu: 30.0, mouth_width_mu: 1.5, taper: 0.5, jaggedness: 0.3, irregularity: 0.4, bank_mu: None };
    let river = Line {
        shape: LineShape::River { preset, mouth: LineSide::Last, recipe_version: 2 },
        steps: vec![p(-2048, 0), p(0, 1024), p(2048, 0)],
        seed: Seed(31),
        ends: [LineEnd::Free, LineEnd::Joins(joins)],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    let label = Label {
        text: "Mere".into(),
        style: RefId::new("names.lake").unwrap(),
        anchor: LabelAnchor::Curve(vec![p(0, 0), p(1024, 512)]),
        align: Align::Start,
        overrides: LabelOverrides { letter_spacing: Some(0.1), ..LabelOverrides::default() },
        leader: None,
    };
    let ring = Ring::new([(0, 0), (4096, 0), (0, 4096)].map(|(x, y)| p(x, y)), &Limits::default()).unwrap();
    let biome = Biome { colour: RefId::new("biome_grass").unwrap(), softness: 4096, area: MultiPolygon::new([Polygon::new(ring.clone(), [])]) };
    let realm = Realm { colour: RefId::new("realm.green").unwrap(), parent: None, intent: MultiPolygon::new([Polygon::new(ring, [])]) };
    let bar = ScaleBar { at: p(512, 512), length_mu: 50.0, divisions: 5, style: RefId::new("bar.plain").unwrap() };
    [
        (CoreKind::WorldWater, ObjectContent::new("River", Payload::Line(river))),
        (CoreKind::WorldLand, ObjectContent::new("Grassland", Payload::Biome(biome))),
        (CoreKind::WorldNames, ObjectContent::new("Mere", Payload::Label(label))),
        (CoreKind::WorldRealms, ObjectContent::new("Westmarch", Payload::Realm(realm))),
        (CoreKind::WorldFinish, ObjectContent::new("Scale", Payload::Decoration(Decoration::ScaleBar(bar)))),
    ]
}

/// [`world`] with what R5 adds: a fill area and two of its symbols, a symbol by hand, a river, a
/// label, a realm and a scale bar, a generation record and a renamed, half-opaque terrain layer.
pub fn every_kind(bk: &mut Bookkeeping) -> Map {
    let map = world(bk);
    let (map, area) = map.with_new_object(CoreKind::WorldTerrain, None, fill_area(0, 8192), bk).unwrap();
    let (map, a) = map.with_new_object(CoreKind::WorldTerrain, None, instance(100, Some((area, 0))), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldTerrain, None, instance(200, Some((area, 1))), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, None, instance(300, None), bk).unwrap();
    let map = lines_and_labels(area).into_iter().fold(map, |m, (core, c)| m.with_new_object(core, None, c, bk).unwrap().0);
    let record = GenerationRecord {
        recipe: RefId::new("world.continents").unwrap(),
        recipe_version: 2,
        seed: Seed(8),
        params: vec![RecipeParam { name: RefId::new("land_share").unwrap(), value: 0.35 }],
        packs: Vec::new(),
        outputs: vec![area, a],
    };
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    map.with_records(vec![record]).unwrap().with_node_renamed(terrain, "Woods").unwrap().with_node_opacity(terrain, 60).unwrap()
}

pub fn stamp() -> Stamp {
    Stamp::new("0.1.0-dev", 1_700_000_000_000, 1_700_000_360_000).unwrap()
}

/// `map` as a development bundle at `seq`.
pub fn bundle_bytes(map: &Map, bk: &Bookkeeping, seq: u64) -> Vec<u8> {
    fantasymapcraft_format::bundle::write(map, bk, Seq::new(seq), &stamp(), &fantasymapcraft_format::BundleLimits::default(), Build::Development).unwrap()
}

/// A stroke's recovery envelope with every optional field present: a new mark group in its own
/// user layer, `n` pen samples with pressure, tilt and twist.
pub fn envelope(n: usize) -> fantasymapcraft_format::StrokeRecovery {
    use fantasymapcraft_base::{InvocationId, ObjectId, Sample, Tilt, Tool, TxId};
    let samples = (0..n)
        .map(|i| {
            let t = i as f64;
            Sample {
                t_ms: 8.0 * t,
                x: 10.0 + t,
                y: 20.0 - 0.5 * t,
                scale: 0.5,
                pressure: Some(0.5),
                tilt: Some(Tilt { x: 0.1, y: -0.1 }),
                twist: Some(0.25),
                tool: if i % 2 == 0 { Tool::Pen } else { Tool::Eraser },
            }
        })
        .collect();
    fantasymapcraft_format::StrokeRecovery {
        tx: TxId::new(41).unwrap(),
        invocation: InvocationId::new("gui-7"),
        target: fantasymapcraft_format::RecoveryTarget::New {
            kind: PaintedKind::MarkGroup,
            core: CoreKind::WorldLand,
            layer: Some(fantasymapcraft_doc::LayerId(ObjectId::from_raw(9).unwrap())),
        },
        reserved: Some((ObjectId::from_raw(30).unwrap(), 32)),
        mode: Mode::Remove,
        brush: BrushRef { id: BrushId::new("solid-rough").unwrap(), version: 3 },
        device: Device::Pen,
        seed: Seed(0xfeed),
        roughness: Some(2.5),
        recipe_hash: [7; 32],
        pack_hash: [9; 32],
        hand_version: 1,
        algorithm_version: 1,
        default_scale: Some(0.25),
        draw_scale: 0.5,
        samples,
    }
}
