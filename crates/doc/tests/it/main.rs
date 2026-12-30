//! Integration tests of `fantasymapcraft-doc` (one binary, AGENTS.md rule 30).

mod biomes;
mod hash;
mod hostile;
mod houses;
mod layers;
mod lines_labels;
mod looks;
mod network;
mod payloads;
mod surfaces;
mod versions;
mod wall_plans;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{
    Align, Bookkeeping, CoreKind, DashPattern, Decoration, FillArea, Folds, Frame, GenerationRecord, Junction, Label, LabelAnchor, LabelOverrides, Line,
    LineEnd, LineShape, LineSide, Map, MapKind, MapMeta, MixItem, ObjectContent, PackItemRef, PackRef, PaintedKind, PaperParams, PaperSheet, Payload,
    PlacementOverrides, Realm, RecipeParam, RefId, RiverPreset, RouteClass, RouteStyle, ScaleBar, SlotKey, StepJunction, SymbolChoice, Xform,
};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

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

pub fn new_map(kind: MapKind, bk: &mut Bookkeeping) -> Map {
    Map::new(meta(kind), bk).unwrap()
}

/// It with every core layer of its kind, those too that a map gets when it needs them.
pub fn full_map(kind: MapKind, bk: &mut Bookkeeping) -> Map {
    let lacks = |map: &Map, core| map.lacks_core(core);
    kind.core_kinds().iter().fold(new_map(kind, bk), |map, &core| {
        if lacks(&map, core) { map.with_core(core, fantasymapcraft_doc::LayerId(bk.ids.allocate().unwrap())).unwrap() } else { map }
    })
}

/// A square of land at `x`, painted as one polygon fill (what P0c paints), its entry id from `bk`.
pub fn land(bk: &mut Bookkeeping, x: i64, side: i64) -> ObjectContent {
    let ring = Ring::new([(x, 0), (x + side, 0), (x + side, side), (x, side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    // Each edge of the canonical ring owned by the fill's matching edge.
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

/// A tip table (R5 CO2a) of `runs` (first segment, brush id, version 1) at `draw_scale`.
pub fn tips(draw_scale: f64, runs: &[(u32, &str)]) -> fantasymapcraft_brush_model::Tips {
    let runs = runs
        .iter()
        .map(|&(first_segment, id)| fantasymapcraft_brush_model::TipRun { first_segment, brush: BrushRef { id: BrushId::new(id).unwrap(), version: 1 } })
        .collect();
    fantasymapcraft_brush_model::Tips { moved: [0; 2], draw_scale, runs }
}

/// `land` with `tips` on its fill, or, `settled`, with its fill settled into a base whose one run
/// carries them (none: as `land` is, or settled without tips).
pub fn tipped_land(bk: &mut Bookkeeping, x: i64, side: i64, tips: Option<fantasymapcraft_brush_model::Tips>, settled: bool) -> ObjectContent {
    use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, EntryContent, SettledRun};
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
            settled: Some(SettledRun { draw_scale: None, segments: 4, tips }),
        };
        let outline = painted.outline.with_owners(&|o| match o {
            Owner::Entry(id) => Owner::BaseRun(id),
            o => o,
        });
        *painted = Painted { base: Some(Base { outline: outline.clone(), runs: vec![BaseRun::new(run).unwrap()] }), entries: Vec::new(), outline };
    } else {
        painted.entries[0] = Entry::polygon(PolygonEntry { tips, ..fill }).unwrap();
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

/// A World map with paper and two pieces of land.
pub fn world(bk: &mut Bookkeeping) -> Map {
    let map = new_map(MapKind::World, bk);
    let sheet = paper(bk);
    let map = map.with_paper(Some(sheet)).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(bk, 0, 4096), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldLand, None, land(bk, 8192, 2048), bk).unwrap();
    map
}

pub fn ref_id(s: &str) -> RefId {
    RefId::new(s).unwrap()
}

pub fn pack_ref() -> PackRef {
    PackRef { id: ref_id("dev-world"), version: 2, content_hash: [4; 32], name: None }
}

/// A symbol by slot.
pub fn slot(name: &str) -> SymbolChoice {
    SymbolChoice::Slot { slot: ref_id(name), variant_seed: Seed(11) }
}

/// A mountain placed at `x` by hand, or in slot `ordinal` of `area`.
pub fn instance(x: i64, area: Option<(ObjectId, u32)>) -> ObjectContent {
    let xform = Xform { x, y: 2048, rotation: 1 << 12, scale: SCALE_ONE * 2, flip: true };
    let area = area.map(|(id, ordinal)| (id, SlotKey { cell: [3, -2], ordinal }));
    ObjectContent::new(
        "Peak",
        Payload::Instance { choice: slot("mountain.peak"), xform, area, placement: PlacementOverrides { pinned: true, ..Default::default() } },
    )
}

/// A pinned symbol of one exact pack, placed by hand at `x`.
pub fn pinned(x: i64) -> ObjectContent {
    let choice = SymbolChoice::Pinned { pack: pack_ref(), symbol: ref_id("tower.round") };
    ObjectContent::new("Tower", Payload::Instance { choice, xform: Xform::at(GridPoint::new(x, 0)), area: None, placement: PlacementOverrides::default() })
}

/// A square fill area of `side` quanta at `x` with two symbols.
pub fn fill_area(x: i64, side: i64) -> FillArea {
    let ring = Ring::new([(x, 0), (x + side, 0), (x + side, side), (x, side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    FillArea {
        shape: MultiPolygon::new([Polygon::new(ring, [])]),
        mix: vec![
            MixItem { symbol: slot("tree.conifer"), weight: 3, style: Default::default() },
            MixItem { symbol: slot("tree.broadleaf"), weight: 1, style: Default::default() },
        ],
        spacing_mu: 4.0,
        density: 0.7,
        size: [SCALE_ONE / 2, SCALE_ONE],
        rotation: [0, 0],
        flip: true,
        edge_falloff: 0.5,
        keep_on_land: true,
        seed: Seed(13),
        recipe_version: 1,
        sources: Vec::new(),
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    }
}

pub fn record(outputs: Vec<ObjectId>) -> GenerationRecord {
    GenerationRecord {
        recipe: ref_id("world.continents"),
        recipe_version: 1,
        seed: Seed(17),
        params: vec![RecipeParam { name: ref_id("land_share"), value: 0.4 }, RecipeParam { name: ref_id("roughness"), value: 0.6 }],
        packs: vec![pack_ref()],
        outputs,
    }
}

fn points(p: &[(i64, i64)]) -> Vec<GridPoint> {
    p.iter().map(|&(x, y)| GridPoint::new(x, y)).collect()
}

/// A river from the coast (its mouth, the first step) inland, its last end meeting `joins` if any.
pub fn river(x: i64, joins: Option<ObjectId>) -> ObjectContent {
    let preset = RiverPreset { amplitude_mu: 3.0, wavelength_mu: 40.0, mouth_width_mu: 2.5, taper: 0.4, jaggedness: 0.2, irregularity: 0.4, bank_mu: None };
    let line = Line {
        shape: LineShape::River { preset, mouth: LineSide::First, recipe_version: 2 },
        steps: points(&[(x, 0), (x + 8192, 4096), (x + 16_384, 2048)]),
        seed: Seed(23),
        ends: [LineEnd::Coast, joins.map_or(LineEnd::Free, LineEnd::Joins)],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("River", Payload::Line(line))
}

/// A dashed road from `from` (a junction with that object) to a free end.
pub fn road(from: ObjectId) -> ObjectContent {
    let style = RouteStyle { casing_mu: 2.0, fill_mu: 1.2, dash: Some(DashPattern { width_mu: 0.3, on_mu: 1.5, off_mu: 1.0 }) };
    let line = Line {
        shape: LineShape::Route { class: RouteClass::Road, style, curve: None },
        steps: points(&[(-4096, -4096), (0, -8192), (4096, -4096), (8192, -8192)]),
        seed: Seed(29),
        ends: [LineEnd::Joins(from), LineEnd::Free],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("King's road", Payload::Line(line))
}

/// A label at a point, or along a curve.
pub fn label(curve: bool) -> ObjectContent {
    let anchor = if curve { LabelAnchor::Curve(points(&[(0, 0), (4096, -1024), (8192, 0)])) } else { LabelAnchor::Point(GridPoint::new(2048, 2048)) };
    let overrides = if curve {
        LabelOverrides { size_scale: Some(1.5), letter_spacing: Some(0.2), offset_mu: -0.5, ..LabelOverrides::default() }
    } else {
        LabelOverrides::default()
    };
    let text = if curve { "The Grey\nSea" } else { "Ærøskøbing" };
    let label =
        Label { text: text.into(), style: ref_id("names.sea"), anchor, align: if curve { Align::Start } else { Align::Centre }, overrides, leader: None };
    ObjectContent::new("Name", Payload::Label(label))
}

/// A realm over a square of `side` quanta at `x`, a province of `parent` if any.
pub fn realm(x: i64, side: i64, parent: Option<ObjectId>) -> ObjectContent {
    let ring = Ring::new([(x, 0), (x + side, 0), (x + side, side), (x, side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let realm = Realm { colour: ref_id("realm.red"), parent, intent: MultiPolygon::new([Polygon::new(ring, [])]) };
    ObjectContent::new(if parent.is_some() { "March" } else { "Kingdom" }, Payload::Realm(realm))
}

/// The JSON `bytes` of a map as it was while every map had a `tooth` in its settings, made of its seed: what was recorded of maps then is held
/// against that, so it says that nothing else of them changed. ([`every_kind`] had a compass, a decoration that is gone too: what was
/// recorded of it was recorded again without one, by the code from before.)
pub fn as_before(bytes: &[u8]) -> Vec<u8> {
    let seed = serde_json::from_slice::<serde_json::Value>(bytes).unwrap()["meta"]["seed"].as_u64().unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let with = [true, false].map(|on| (format!(r#""clip_to_paper":{on}"#), format!(r#""clip_to_paper":{on},"tooth":{{"seed":{seed},"scale":1.0}}"#)));
    with.iter().fold(text, |text, (now, then)| text.replacen(now, then, 1)).into_bytes()
}

/// Two decorations: a scale bar and a frame.
pub fn decorations() -> [ObjectContent; 2] {
    let bar = Decoration::ScaleBar(ScaleBar { at: GridPoint::new(8192, 8192), length_mu: 100.0, divisions: 4, style: ref_id("bar.plain") });
    let frame = Decoration::Frame(Frame {
        frame: PackItemRef { pack: ref_id("core"), id: ref_id("frame.vines") },
        inset_mu: 5.0,
        thickness: None,
        corners: None,
        outside: None,
    });
    [bar, frame].map(|d| ObjectContent::new("Finish", Payload::Decoration(d)))
}

/// [`world`] holding every payload kind R5 adds: a forest area with an instance of it (and one
/// tombstoned), a symbol by hand and a pinned one, a river with a tributary, a road from it, a
/// label at a point and one along a curve, a realm with a province, a scale bar and a frame, a generation record, and a terrain layer renamed and half opaque. The ids it made: the
/// area and the first instance.
pub fn every_kind(bk: &mut Bookkeeping) -> (Map, ObjectId, ObjectId) {
    let map = world(bk);
    let content = ObjectContent::new("Forest", Payload::FillArea(fill_area(0, 1 << 16)));
    let (map, area) = map.with_new_object(CoreKind::WorldTerrain, None, content, bk).unwrap();
    let (map, tree) = map.with_new_object(CoreKind::WorldTerrain, None, instance(512, Some((area, 0))), bk).unwrap();
    let mut gone = instance(1024, Some((area, 1)));
    if let Payload::Instance { placement, .. } = &mut gone.payload {
        placement.tombstone = true;
    }
    let (map, _) = map.with_new_object(CoreKind::WorldTerrain, None, gone, bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, None, pinned(4096), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, None, instance(-4096, None), bk).unwrap();
    let (map, main) = map.with_new_object(CoreKind::WorldWater, None, river(0, None), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, None, river(4096, Some(main)), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, None, road(main), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldNames, None, label(false), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldNames, None, label(true), bk).unwrap();
    let (map, kingdom) = map.with_new_object(CoreKind::WorldRealms, None, realm(0, 1 << 16, None), bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldRealms, None, realm(0, 1 << 14, Some(kingdom)), bk).unwrap();
    let map = decorations().into_iter().fold(map, |m, d| m.with_new_object(CoreKind::WorldFinish, None, d, bk).unwrap().0);
    let map = map.with_records(vec![record(vec![area, tree])]).unwrap();
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let map = map.with_node_renamed(terrain, "Forests").unwrap().with_node_opacity(terrain, 50).unwrap();
    (map, area, tree)
}

/// A junction at (`x`, `y`) quanta.
pub fn junction(x: i64, y: i64) -> ObjectContent {
    ObjectContent::new("Junction", Payload::Junction(Junction { at: GridPoint::new(x, y) }))
}

/// A road along `steps` (in quanta), its steps `tags` meeting junctions (step, junction).
pub fn route(steps: &[(i64, i64)], tags: &[(u32, ObjectId)]) -> ObjectContent {
    let line = Line {
        shape: LineShape::Route { curve: None, class: RouteClass::Road, style: RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None } },
        steps: points(steps),
        seed: Seed(37),
        ends: [LineEnd::Free, LineEnd::Free],
        junctions: tags.iter().map(|&(step, node)| StepJunction { step, node }).collect(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("Road", Payload::Line(line))
}

/// [`world`] with a T on the places layer: a junction at the origin, a road that ends there (its
/// last step) and a road through it (its middle step). Its ids: the junction and the two roads.
pub fn crossroads(bk: &mut Bookkeeping) -> (Map, ObjectId, ObjectId, ObjectId) {
    let map = world(bk);
    let (map, j) = map.with_new_object(CoreKind::WorldPlaces, None, junction(0, 0), bk).unwrap();
    let (map, end) = map.with_new_object(CoreKind::WorldPlaces, None, route(&[(-8192, 0), (0, 0)], &[(1, j)]), bk).unwrap();
    let (map, through) = map.with_new_object(CoreKind::WorldPlaces, None, route(&[(0, -8192), (0, 0), (0, 8192)], &[(1, j)]), bk).unwrap();
    (map, j, end, through)
}

/// A reference picture whose file is `bytes` (nothing here decodes it).
pub fn reference(bytes: &[u8]) -> fantasymapcraft_doc::ReferencePicture {
    fantasymapcraft_doc::ReferencePicture {
        name: "sketch.png".into(),
        size_px: [30, 20],
        file: std::sync::Arc::new(fantasymapcraft_doc::PictureFile::new(bytes.to_vec()).unwrap()),
        place: fantasymapcraft_doc::ReferencePlace {
            centre: fantasymapcraft_geom::GridPoint::new(0, 0),
            width_mu: 10.0,
            rotation: 0,
            opacity: 50,
            visible: true,
            locked: false,
        },
    }
}
