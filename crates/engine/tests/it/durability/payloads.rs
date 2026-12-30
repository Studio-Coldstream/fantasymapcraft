//! R5's payloads through the engine (r5-plan E1.6; DM1, DM2): placed symbols, fill areas, lines,
//! labels, realms and decorations re-keyed behind a pending edit that derives ids, and a map
//! holding every kind R5 adds recovered from its recovery folder. The plan names these tests in `tools` (`tools/it::durability::…`); that crate
//! does not exist yet, so they live here, where the commit and the journal are, and drive the
//! engine through two test commands of their own.

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BaseRun, BrushId, BrushRef, Entry, EntryContent, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry, TipRun, Tips};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{
    Align, CoreKind, FillArea, GenerationRecord, Label, LabelAnchor, LabelOverrides, Line, LineEnd, LineShape, LineSide, Map, MixItem, ObjectContent,
    PaintedKind, Payload, PayloadKind, PlacementOverrides, Realm, RecipeParam, RefId, RiverPreset, SlotKey, SymbolChoice, Xform,
};
use fantasymapcraft_engine::{
    Area, Authority, Effects, Key, Keys, ModeSet, NoParams, Outcome, ParamLimits, Params, ReadWriteSet, Registry, Session, Settled, Status, ToolError,
    ToolSpec, Tx,
};
use fantasymapcraft_format::{BundleLimits, Patch};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::{Value, json};

use super::{hash, options, owned, stamp, target, user_file};
use crate::{WORLD_LOOK, admit, call, look, registry, test_pack, world_session};
use fantasymapcraft_doc::{Decoration, LookGroup, LookOverrides, MapLook, PackItemRef, PackRef, RoleColour, ScaleBar, StyleOverrides};
use fantasymapcraft_engine::DurableOptions;

fn ref_id(s: &str) -> RefId {
    RefId::new(s).unwrap()
}

/// What `world.generate` will do, in one transaction: land whose entry id is derived (provisional
/// until it commits), a fill area, and a symbol of that area.
const GENERATE: ToolSpec = ToolSpec {
    id: "land.test_generate",
    title: "Test generate",
    summary: "Adds land with a derived entry id, a fill area and a symbol of it, for the durability tests.",
    beginner: "Test.",
    area: Area::Land,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<NoParams>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: generate_deps,
    run: generate,
};

/// `land.test_generate` with shore tips on its land's fill (R5 CO2a: no command makes tips yet).
const GENERATE_TIPPED: ToolSpec = ToolSpec {
    id: "land.test_generate_tipped",
    title: "Test generate tipped",
    summary: "Adds land whose fill has shore tips, with a fill area and a symbol of it, for the durability tests.",
    run: generate_tipped,
    ..GENERATE
};

fn generate_tipped(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    generate_with(tx, Some(shore_tips()))
}

/// A tip table of two runs, `first` from segment 0 and `then` from `at`, at draw scale 0.5.
fn table(first: &str, at: u32, then: &str) -> Tips {
    let brush = |id: &str| BrushRef { id: BrushId::new(id).unwrap(), version: 1 };
    Tips { moved: [0; 2], draw_scale: 0.5, runs: vec![TipRun { first_segment: 0, brush: brush(first) }, TipRun { first_segment: at, brush: brush(then) }] }
}

/// The table `land.test_tipped_stack` gives its lower fill, then `land.test_retip_entry` and
/// `land.test_retip_run`; and its upper fill's.
fn lower_table() -> Tips {
    table("land-beach", 2, "land-rocky")
}
fn retipped_entry() -> Tips {
    table("land-rocky", 1, "land-beach")
}
fn retipped_run() -> Tips {
    table("land-rocky", 3, "land-beach")
}
fn upper_table() -> Tips {
    table("land-beach", 1, "land-rocky")
}

/// R5 CO2a (a3 review): a land of two tipped square fills, the upper overlapping the lower.
const TIPPED_STACK: ToolSpec = ToolSpec {
    id: "land.test_tipped_stack",
    title: "Test tipped stack",
    summary: "Adds land of two overlapping fills with shore tips, for the durability tests.",
    deps: tipped_stack_deps,
    run: tipped_stack,
    ..GENERATE
};

fn tipped_stack_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldLand)]), 3)
}

fn tipped_stack(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    use fantasymapcraft_region::{RegionBudget, stack_apply};
    let object = tx.allocate()?;
    let mut outline = Outline::empty();
    let mut entries = Vec::new();
    for (k, tips) in [lower_table(), upper_table()].into_iter().enumerate() {
        let (x, y) = (1000 + 40 * k as i64, 1000 + 30 * k as i64);
        let ring = Ring::new([(x, y), (x + 64, y), (x + 64, y + 64), (x, y + 64)].map(|(x, y)| GridPoint::new(x << 10, y << 10)), &Limits::default()).unwrap();
        let body = MultiPolygon::new([Polygon::new(ring, [])]);
        let id = tx.allocate()?;
        outline = stack_apply(&outline, &body, Mode::Add, id, &Limits::default(), &RegionBudget::default())
            .map_err(|e| ToolError::Failed(fantasymapcraft_base::Explain::message(&e)))?
            .outline;
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        entries.push(Entry::polygon(PolygonEntry { id, brush, seed: Seed(3 + k as u64), mode: Mode::Add, body, tips: Some(tips) }).unwrap());
    }
    let land = ObjectContent::new("Tipped land", Payload::Painted { kind: PaintedKind::Region, painted: Painted { base: None, entries, outline } });
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: object, content: land })?;
    tx.report_id("object", object)?;
    Ok(Outcome::value(Value::Null))
}

/// The land `land.test_tipped_stack` made: its id and stack.
fn tipped_land(map: &Map) -> Option<(ObjectId, Painted)> {
    map.objects().iter().find(|o| o.name() == "Tipped land").and_then(|o| match o.payload() {
        Payload::Painted { painted, .. } => Some((o.id(), painted.clone())),
        _ => None,
    })
}

/// Writes `painted` over the tipped land as a tool does: by what changed, else whole.
fn write_tipped(tx: &mut Tx<'_>, object: ObjectId, before: &Painted, painted: Painted) -> Result<Outcome, ToolError> {
    let patch = fantasymapcraft_format::painted_patch(object, before, &painted, &mut fantasymapcraft_brush_model::outline::DeltaWork::default());
    let kind = match &patch {
        Some(Patch::StackEntryEdit { .. }) => "entry edit",
        Some(_) => "chunk patch",
        None => "whole",
    };
    match patch {
        Some(p) => tx.apply(p)?,
        None => {
            let old = tx.map()?.object(object).ok_or(ToolError::NoMap)?.content().clone();
            tx.apply(Patch::ObjectReplace { id: object, content: ObjectContent { payload: Payload::Painted { kind: PaintedKind::Region, painted }, ..old } })?
        }
    }
    Ok(Outcome::value(json!({ "written": kind })))
}

/// Gives the tipped land's lower fill (below the top: a deep edit) `retipped_entry`'s table.
const RETIP_ENTRY: ToolSpec = ToolSpec {
    id: "land.test_retip_entry",
    title: "Test retip entry",
    summary: "Changes the tip table of the tipped land's lower fill, for the durability tests.",
    deps: ReadWriteSet::writes_map,
    run: retip_entry,
    ..TIPPED_STACK
};

fn retip_entry(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    let (object, before) = tipped_land(tx.map()?).ok_or(ToolError::NoMap)?;
    let mut painted = before.clone();
    let EntryContent::Polygon(g) = painted.entries[0].to_content() else { return Err(ToolError::NoMap) };
    painted.entries[0] = Entry::polygon(PolygonEntry { tips: Some(retipped_entry()), ..g }).unwrap();
    write_tipped(tx, object, &before, painted)
}

/// Gives the tipped land's first settled run `retipped_run`'s table.
const RETIP_RUN: ToolSpec = ToolSpec {
    id: "land.test_retip_run",
    title: "Test retip run",
    summary: "Changes the tip table of the tipped land's settled run, for the durability tests.",
    deps: ReadWriteSet::writes_map,
    run: retip_run,
    ..TIPPED_STACK
};

fn retip_run(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    let (object, before) = tipped_land(tx.map()?).ok_or(ToolError::NoMap)?;
    let mut painted = before.clone();
    let base = painted.base.as_mut().ok_or(ToolError::NoMap)?;
    let mut run = base.runs[0].to_content();
    run.settled = run.settled.map(|s| fantasymapcraft_brush_model::SettledRun { tips: Some(retipped_run()), ..s });
    base.runs[0] = BaseRun::new(run).unwrap();
    write_tipped(tx, object, &before, painted)
}

fn generate_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldLand), Key::Core(CoreKind::WorldTerrain)]), 3)
}

fn generate(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    generate_with(tx, None)
}

/// Shore tips (R5 CO2a): Beach from the fill's first source segment, Rocky from its third.
fn shore_tips() -> Tips {
    let brush = |id: &str| BrushRef { id: BrushId::new(id).unwrap(), version: 1 };
    Tips {
        moved: [0; 2],
        draw_scale: 0.5,
        runs: vec![TipRun { first_segment: 0, brush: brush("land-beach") }, TipRun { first_segment: 2, brush: brush("land-rocky") }],
    }
}

/// What `land.test_generate` does, its land's fill with `tips`.
fn generate_with(tx: &mut Tx<'_>, tips: Option<Tips>) -> Result<Outcome, ToolError> {
    let object = tx.allocate()?;
    let entry = tx.provisional_id(object, 0)?;
    let ring = Ring::new([(0, 0), (4096, 0), (4096, 4096), (0, 4096)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring.clone(), [])]);
    let spans = body
        .rings()
        .map(|r| {
            (0..r.points().len())
                .map(|i| OwnerSpan { from: r.points()[i], interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill = PolygonEntry {
        id: entry,
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: Seed(3),
        mode: Mode::Add,
        body: body.clone(),
        tips,
    };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    let land = ObjectContent::new("Land", Payload::Painted { kind: PaintedKind::Region, painted });
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldLand, layer: None, id: object, content: land })?;

    let area = tx.allocate()?;
    let slot = SymbolChoice::Slot { slot: ref_id("tree.conifer"), variant_seed: Seed(5) };
    let forest = FillArea {
        shape: body,
        mix: vec![MixItem { symbol: slot.clone(), weight: 1, style: Default::default() }],
        spacing_mu: 1.0,
        density: 1.0,
        size: [SCALE_ONE, SCALE_ONE],
        rotation: [0, 0],
        flip: false,
        edge_falloff: 0.0,
        keep_on_land: true,
        seed: Seed(7),
        recipe_version: 1,
        sources: Vec::new(),
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: Some(4.0),
        off_places: true,
        settled: None,
    };
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: None, id: area, content: ObjectContent::new("Forest", Payload::FillArea(forest)) })?;
    let tree = tx.allocate()?;
    let content = ObjectContent::new(
        "Conifer",
        Payload::Instance {
            choice: slot,
            xform: Xform::at(GridPoint::new(2048, 2048)),
            area: Some((area, SlotKey { cell: [0, 0], ordinal: 0 })),
            placement: PlacementOverrides::default(),
        },
    );
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldTerrain, layer: None, id: tree, content })?;
    for (name, id) in [("object", object), ("entry", entry), ("area", area), ("tree", tree)] {
        tx.report_id(name, id)?;
    }
    Ok(Outcome::value(Value::Null))
}

/// What the line, label, realm and finish commands will write, in one transaction: a river, a
/// label along a curve, a realm and a scale bar. The river's far end and the realm's parent name
/// an id the transaction derives (provisional until it commits), so its commit must re-key them.
const ANNOTATE: ToolSpec = ToolSpec {
    id: "land.test_annotate",
    title: "Test annotate",
    summary: "Adds a river, a label, a realm and a scale bar, naming a derived id, for the durability tests.",
    beginner: "Test.",
    area: Area::Land,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<NoParams>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: annotate_deps,
    run: annotate,
};

fn annotate_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    let cores = [CoreKind::WorldWater, CoreKind::WorldNames, CoreKind::WorldRealms, CoreKind::WorldFinish];
    ReadWriteSet::edits(Keys::of(cores.map(Key::Core)), 4)
}

fn annotate(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let river = tx.allocate()?;
    let named = tx.provisional_id(river, 0)?;
    let preset = RiverPreset { amplitude_mu: 2.0, wavelength_mu: 30.0, mouth_width_mu: 1.5, taper: 0.5, jaggedness: 0.3, irregularity: 0.0, bank_mu: None };
    let line = Line {
        shape: LineShape::River { preset, mouth: LineSide::First, recipe_version: 1 },
        steps: vec![p(0, 0), p(2048, 1024), p(4096, 0)],
        seed: Seed(31),
        ends: [LineEnd::Coast, LineEnd::Joins(named)],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldWater, layer: None, id: river, content: ObjectContent::new("River", Payload::Line(line)) })?;
    let label = tx.allocate()?;
    let text = Label {
        text: "The Long Water".into(),
        style: ref_id("names.river"),
        anchor: LabelAnchor::Curve(vec![p(0, 0), p(4096, 0)]),
        align: Align::Centre,
        overrides: LabelOverrides::default(),
        leader: None,
    };
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldNames, layer: None, id: label, content: ObjectContent::new("Name", Payload::Label(text)) })?;
    let realm = tx.allocate()?;
    let ring = Ring::new([(0, 0), (8192, 0), (0, 8192)].map(|(x, y)| p(x, y)), &Limits::default()).unwrap();
    let shape = Realm { colour: ref_id("realm.red"), parent: Some(named), intent: MultiPolygon::new([Polygon::new(ring, [])]) };
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldRealms, layer: None, id: realm, content: ObjectContent::new("Kingdom", Payload::Realm(shape)) })?;
    let scale = tx.allocate()?;
    let bar = Decoration::ScaleBar(ScaleBar { at: p(-4096, -4096), length_mu: 100.0, divisions: 4, style: ref_id("bar.plain") });
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldFinish, layer: None, id: scale, content: ObjectContent::new("Scale bar", Payload::Decoration(bar)) })?;
    for (name, id) in [("river", river), ("named", named), ("label", label), ("realm", realm), ("scale", scale)] {
        tx.report_id(name, id)?;
    }
    Ok(Outcome::value(Value::Null))
}

/// The property edits R5 adds: the first symbol renamed and locked, the terrain layer renamed and
/// a third opaque.
const PROPERTIES: ToolSpec = ToolSpec {
    id: "layer.test_properties",
    title: "Test properties",
    summary: "Renames and locks the first placed symbol and renames the terrain layer and sets its opacity, for the durability tests.",
    beginner: "Test.",
    area: Area::Layer,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<NoParams>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::writes_map,
    run: properties,
};

fn properties(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    let map = tx.map()?;
    let tree = map.objects().iter().find(|o| matches!(o.payload(), Payload::Instance { .. })).map(|o| o.id()).ok_or(ToolError::NoMap)?;
    let terrain = map.layer(CoreKind::WorldTerrain).ok_or(ToolError::NoMap)?.insert_into;
    tx.apply(Patch::ObjectMeta { id: tree, name: "Old conifer".into(), locked: true })?;
    tx.apply(Patch::NodeRename { id: terrain, name: "Forests".into() })?;
    tx.apply(Patch::NodeOpacity { id: terrain, opacity: 33 })?;
    Ok(Outcome::value(Value::Null))
}

/// R4 K1's stored look, before any command sets it (K2b's `look.apply`, SC5's `object.restyle`):
/// a partial look and the first land's style overrides, in one transaction.
const RESTYLE: ToolSpec = ToolSpec {
    id: "layer.test_restyle",
    title: "Test restyle",
    summary: "Sets the map's colours from another look, with map overrides, and recolours the first land's ink, for the durability tests.",
    beginner: "Test.",
    area: Area::Layer,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<NoParams>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::writes_map,
    run: restyle,
};

fn item(pack: &str, look: &str) -> PackItemRef {
    PackItemRef { pack: ref_id(pack), id: ref_id(look) }
}

/// Colours from `other-kit`'s sepia, no symbols, every other group `dev-world`'s inked, with a map colour.
fn partial_look() -> MapLook {
    let look = MapLook::uniform(item("dev-world", "inked")).with_group(LookGroup::Colours, Some(item("other-kit", "sepia")));
    let look = look.with_group(LookGroup::Symbols, None);
    MapLook {
        overrides: LookOverrides {
            colours: vec![RoleColour { role: ref_id("sea"), rgba: [20, 70, 110, 255] }],
            grid_opacity: Some(50),
            outlines: vec![fantasymapcraft_doc::StyleOutline { style: ref_id("names.water"), width: Some(40), colour: Some([200, 210, 190, 255]) }],
        },
        ..look
    }
}

fn look_packs() -> Vec<PackRef> {
    ["dev-world", "other-kit"].map(|id| PackRef { id: ref_id(id), version: 1, content_hash: [3; 32], name: None }).to_vec()
}

fn land_style() -> StyleOverrides {
    StyleOverrides { colours: vec![RoleColour { role: ref_id("ink"), rgba: [140, 20, 20, 255] }] }
}

fn restyle(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    let map = tx.map()?;
    let land = map.objects().iter().find(|o| matches!(o.payload(), Payload::Painted { .. })).map(|o| o.id()).ok_or(ToolError::NoMap)?;
    tx.apply(Patch::Look { look: partial_look(), packs: look_packs() })?;
    tx.apply(Patch::ObjectStyle { id: land, style: land_style() })?;
    Ok(Outcome::value(Value::Null))
}

pub(crate) fn test_registry() -> Registry {
    let mut r = registry();
    r.register(Area::Land, &[GENERATE, GENERATE_TIPPED, TIPPED_STACK, RETIP_ENTRY, RETIP_RUN]).unwrap();
    r.register(Area::Layer, &[PROPERTIES, RESTYLE]).unwrap();
    r.register(Area::Land, &[ANNOTATE]).unwrap();
    r
}

fn id(v: &Value, name: &str) -> ObjectId {
    ObjectId::from_raw(v["ids"][name].as_u64().unwrap()).unwrap()
}

/// A transaction that derives ids and writes a symbol and a fill area commits behind another
/// pending one that derives ids (a land fill, as a stroke does): the commit before it re-keys its
/// patches, and its own commit re-keys its land entry without refusing the new kinds. A third,
/// writing a line, a label, a realm and a scale bar, commits behind both, and its commit re-keys the
/// derived id its line and realm name.
#[test]
fn a_new_payload_behind_a_pending_stroke_is_rekeyed_and_commits() {
    let r = test_registry();
    let (mut session, _) = world_session();
    let fill = json!({ "rings": [[[16.0, 16.0], [24.0, 16.0], [24.0, 24.0], [16.0, 24.0]]] });
    let first = admit(&r, &mut session, "land.fill_polygon", fill).unwrap();
    let generated = admit(&r, &mut session, "land.test_generate", json!({})).unwrap();
    let provisional = id(&generated.value, "entry");
    assert!(provisional.is_derived());
    let annotated = admit(&r, &mut session, "land.test_annotate", json!({})).unwrap();
    let named_before = id(&annotated.value, "named");
    assert!(named_before.is_derived());

    let settled = session.settle();
    assert_eq!(settled.len(), 3, "{settled:?}");
    let Settled::Committed(c1) = &settled[0] else { panic!("{settled:?}") };
    assert_eq!(c1.tx, first.tx);
    let Settled::Committed(c2) = &settled[1] else { panic!("the new kinds were refused: {settled:?}") };
    let (object, area, tree) = (id(&c2.outcome.value, "object"), id(&c2.outcome.value, "area"), id(&c2.outcome.value, "tree"));
    let entry = id(&c2.outcome.value, "entry");
    assert_eq!(entry, ObjectId::derived(object, c2.command, 0), "its own entry re-keyed at its commit");
    assert_ne!(entry, provisional);

    let map = session.map().unwrap();
    assert!(map.validate().is_ok());
    assert!(matches!(map.object(area).unwrap().payload(), Payload::FillArea(_)));
    let Payload::Instance { area: Some((named, _)), .. } = map.object(tree).unwrap().payload() else { panic!("not a symbol of an area") };
    assert_eq!(*named, area, "the symbol still names its area");
    // The patches the journal gets hold the re-keyed entry, and the new kinds as they were made.
    let inserted: Vec<&ObjectContent> =
        c2.patches.iter().filter_map(|p| if let Patch::ObjectInsert { content, .. } = p { Some(content) } else { None }).collect();
    assert_eq!(inserted.len(), 3);
    assert!(inserted[0].payload.nested_ids().all(|i| i == entry));
    assert_eq!(inserted[1..].iter().map(|c| &c.payload).collect::<Vec<_>>(), [map.object(area).unwrap().payload(), map.object(tree).unwrap().payload()]);

    let Settled::Committed(c3) = &settled[2] else { panic!("lines, labels, realms or decorations were refused: {settled:?}") };
    let river = id(&c3.outcome.value, "river");
    let rekeyed = ObjectId::derived(river, c3.command, 0);
    assert_eq!(id(&c3.outcome.value, "named"), rekeyed, "the derived id re-keyed at its commit");
    assert_ne!(rekeyed, named_before);
    let Payload::Line(line) = map.object(river).unwrap().payload() else { panic!("not a line") };
    assert_eq!(line.ends[1], LineEnd::Joins(rekeyed), "the line names the re-keyed id");
    let Payload::Realm(realm) = map.object(id(&c3.outcome.value, "realm")).unwrap().payload() else { panic!("not a realm") };
    assert_eq!(realm.parent, Some(rekeyed), "the realm names the re-keyed id");
    // What the journal gets names it too, never the provisional id.
    let journalled: Vec<ObjectId> = c3
        .patches
        .iter()
        .filter_map(|p| if let Patch::ObjectInsert { content, .. } = p { Some(content.payload.named_ids().collect::<Vec<_>>()) } else { None })
        .flatten()
        .collect();
    assert_eq!(journalled, [rekeyed, rekeyed]);
    for k in [PayloadKind::Label, PayloadKind::Decoration] {
        assert!(map.objects().iter().any(|o| o.payload().kind() == k), "{} committed", k.english());
    }
}

/// A map holding every kind R5 adds (a fill area and its symbol, a generation record, a renamed
/// layer with its opacity, a symbol renamed and locked) saves and reopens unchanged, and recovers
/// from its recovery folder unchanged, the property edits and their undo and redo included.
#[test]
fn a_map_with_every_payload_kind_recovers_from_its_recovery_folder() {
    let r = test_registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let (session, _) = world_session();
    let record = GenerationRecord {
        recipe: ref_id("world.continents"),
        recipe_version: 1,
        seed: Seed(17),
        params: vec![RecipeParam { name: ref_id("land_share"), value: 0.4 }],
        packs: Vec::new(),
        outputs: Vec::new(),
    };
    // No command writes records yet: the map starts with one, so the checkpoint holds it.
    let map = session.map().unwrap().with_records(vec![record]).unwrap();
    let mut s = Session::with_map(map, Some(look(WORLD_LOOK))).unwrap().with_packs([test_pack()]);
    s.attach(owned(&dir), options()).unwrap();

    call(&r, &mut s, "land.test_generate", json!({})).unwrap();
    s.save_to(&target(&fs), &stamp()).unwrap();
    let reopened = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&reopened), hash(&s), "saved and reopened");

    // After the save, so recovery replays them from the journal.
    call(&r, &mut s, "land.test_annotate", json!({})).unwrap();
    call(&r, &mut s, "layer.test_properties", json!({})).unwrap();
    let edited = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_ne!(hash(&s), edited, "undone");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), edited, "redone");
    let kinds: Vec<_> = s.map().unwrap().objects().iter().map(|o| o.payload().kind()).collect();
    drop(s);

    let (recovered, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(hash(&recovered), edited, "recovered from the folder");
    let map = recovered.map().unwrap();
    assert_eq!(map.records().len(), 1);
    for k in [PayloadKind::Line, PayloadKind::Label, PayloadKind::Realm, PayloadKind::Decoration] {
        assert!(kinds.contains(&k), "{} recovered", k.english());
    }
    assert_eq!(map.objects().iter().map(|o| o.payload().kind()).collect::<Vec<_>>(), kinds);
    let terrain = map.layer(CoreKind::WorldTerrain).unwrap();
    let node = terrain.node(terrain.insert_into).unwrap();
    assert_eq!((node.name.as_str(), node.opacity), ("Forests", 33));
}

/// R4 K1: a partial look (colours from another look, with map overrides) and a land's style
/// overrides, set in one transaction, are journalled; undo puts back the look as a whole and the
/// land unstyled, redo both again. Crashed after each step, rotating every commit or not, the
/// recovery folder alone gives that step's map, every group of its look as it was; saved and
/// reopened, the file gives it too.
#[test]
fn a_partial_look_and_a_restyle_survive_undo_redo_saving_and_recovery() {
    let r = test_registry();
    let script = ["layer.test_restyle", "history.undo", "history.redo"];
    let styled = |m: &Map| m.objects().iter().any(|o| o.content().style == land_style());
    let mut recovered = 0;
    for rotate_records in [options().rotate_records, 1] {
        for steps in 1..=script.len() {
            let fs = MemFs::new();
            let dir = fs.dir("recovery");
            let (mut s, plain) = world_session();
            s.attach(owned(&dir), DurableOptions { rotate_records, ..options() }).unwrap();
            for name in &script[..steps] {
                call(&r, &mut s, name, json!({})).unwrap();
            }
            let map = s.map().unwrap().clone();
            if steps == 2 {
                assert_eq!(map.semantic_hash(), plain.semantic_hash(), "undone whole");
                assert!(map.look().is_default() && !styled(&map), "undone: no look, no style");
            } else {
                assert_eq!(map.look(), &partial_look(), "after {steps} steps: every group as set");
                assert!(styled(&map), "after {steps} steps: the land is styled");
            }
            let after = hash(&s);
            drop(s);
            fs.reboot();
            let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
            assert_eq!(hash(&s), after, "after {steps} steps, rotating every {rotate_records}: the same map");
            assert_eq!(s.map().unwrap().look(), map.look());
            recovered += 1;
        }
    }
    assert_eq!(recovered, 6);

    let fs = MemFs::new();
    let (mut s, _) = world_session();
    s.attach(owned(&fs.dir("recovery")), options()).unwrap();
    call(&r, &mut s, "layer.test_restyle", json!({})).unwrap();
    s.save_to(&target(&fs), &stamp()).unwrap();
    let reopened = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&reopened), hash(&s), "saved and reopened");
    assert_eq!(reopened.map().unwrap().look(), &partial_look());
    assert!(styled(reopened.map().unwrap()));
}

/// The tip tables of `map`'s land fills, in order.
fn tip_tables(map: &Map) -> Vec<Tips> {
    map.objects()
        .iter()
        .filter_map(|o| if let Payload::Painted { painted, .. } = o.payload() { Some(painted) } else { None })
        .flat_map(|p| &p.entries)
        .filter_map(|e| if let EntryContent::Polygon(g) = &**e { g.tips.clone() } else { None })
        .collect()
}

/// R5 CO2a: a land whose fill has shore tips is journalled with its table; undo takes the land
/// away, redo puts it back with the table. Crashed after each step, rotating every commit or not,
/// the recovery folder alone gives that step's map, the table as it was; saved and reopened, the
/// file gives it too.
#[test]
fn a_tipped_entry_survives_undo_redo_saving_and_recovery() {
    let r = test_registry();
    let script = ["land.test_generate_tipped", "history.undo", "history.redo"];
    let mut recovered = 0;
    for rotate_records in [options().rotate_records, 1] {
        for steps in 1..=script.len() {
            let fs = MemFs::new();
            let dir = fs.dir("recovery");
            let (mut s, plain) = world_session();
            s.attach(owned(&dir), DurableOptions { rotate_records, ..options() }).unwrap();
            for name in &script[..steps] {
                call(&r, &mut s, name, json!({})).unwrap();
            }
            let map = s.map().unwrap().clone();
            if steps == 2 {
                assert_eq!(map.semantic_hash(), plain.semantic_hash(), "undone whole");
                assert!(tip_tables(&map).is_empty(), "undone: no tips");
            } else {
                assert_eq!(tip_tables(&map), [shore_tips()], "after {steps} steps: the table");
            }
            let after = hash(&s);
            drop(s);
            fs.reboot();
            let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
            assert_eq!(hash(&s), after, "after {steps} steps, rotating every {rotate_records}: the same map");
            assert_eq!(tip_tables(s.map().unwrap()), tip_tables(&map), "after {steps} steps, rotating every {rotate_records}: the tables");
            recovered += 1;
        }
    }
    assert_eq!(recovered, 6);

    let fs = MemFs::new();
    let (mut s, _) = world_session();
    s.attach(owned(&fs.dir("recovery")), options()).unwrap();
    call(&r, &mut s, "land.test_generate_tipped", json!({})).unwrap();
    s.save_to(&target(&fs), &stamp()).unwrap();
    let reopened = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&reopened), hash(&s), "saved and reopened");
    assert_eq!(tip_tables(reopened.map().unwrap()), [shore_tips()]);
}

/// The tipped land's tables: each entry's (id, table) and each settled run's (id, table, segments).
type TipState = (Vec<(ObjectId, Option<Tips>)>, Vec<(ObjectId, Option<Tips>, u64)>);

fn tip_state(map: &Map) -> TipState {
    let Some((_, p)) = tipped_land(map) else { return Default::default() };
    let entries = p.entries.iter().map(|e| (e.id(), if let EntryContent::Polygon(g) = &**e { g.tips.clone() } else { None })).collect();
    let runs = p
        .base
        .iter()
        .flat_map(|b| &b.runs)
        .map(|r| (r.id, r.settled.as_ref().and_then(|s| s.tips.clone()), r.settled.as_ref().map_or(0, |s| s.segments)))
        .collect();
    (entries, runs)
}

/// R5 CO2a (a3 review): tip tables through a deep edit, a settle and a replace of the settled
/// run's table, then undo and redo of the last two: each step journalled, so crashed after any
/// step, rotating every commit or not, the recovery folder alone gives that step's map, its fills'
/// and settled runs' tables and segment counts as they were (and as each step should leave them);
/// saved and reopened at the end, the file gives it too.
#[test]
fn tip_tables_survive_a_deep_edit_a_settle_and_a_replace_with_their_undo_redo_and_recovery() {
    let r = test_registry();
    let script: [(&str, Value); 8] = [
        ("land.test_tipped_stack", json!({})),
        ("land.test_retip_entry", json!({})),
        ("painted.settle", Value::Null),
        ("land.test_retip_run", json!({})),
        ("history.undo", json!({})),
        ("history.undo", json!({})),
        ("history.redo", json!({})),
        ("history.redo", json!({})),
    ];
    let run = |s: &mut Session, steps: usize| -> Vec<String> {
        let mut written = Vec::new();
        for (name, params) in &script[..steps] {
            let params = if params.is_null() {
                let (object, _) = tipped_land(s.map().unwrap()).unwrap();
                json!({ "object": object.raw(), "keep_latest": 1 })
            } else {
                params.clone()
            };
            let out = call(&r, s, name, params).unwrap();
            if let Some(w) = out.value.get("written").and_then(Value::as_str) {
                written.push(w.to_owned());
            }
        }
        written
    };
    // What each step should leave: the lower fill (or its run) and the upper fill.
    let expected = |steps: usize, ids: &[ObjectId]| -> TipState {
        let (lower, upper) = (ids[0], ids[1]);
        let fills = |t: Tips| (vec![(lower, Some(t)), (upper, Some(upper_table()))], Vec::new());
        let settled = |t: Tips| (vec![(upper, Some(upper_table()))], vec![(lower, Some(t), 4)]);
        match steps {
            1 => fills(lower_table()),
            2 | 6 => fills(retipped_entry()),
            3 | 5 | 7 => settled(retipped_entry()),
            _ => settled(retipped_run()),
        }
    };
    let mut recovered = 0;
    let mut writes = Vec::new();
    for rotate_records in [options().rotate_records, 1] {
        for steps in 1..=script.len() {
            let fs = MemFs::new();
            let dir = fs.dir("recovery");
            let (mut s, _) = world_session();
            s.attach(owned(&dir), DurableOptions { rotate_records, ..options() }).unwrap();
            writes = run(&mut s, steps);
            let map = s.map().unwrap().clone();
            // The lower fill's id and the upper's (allocated in that order), however they are held.
            let (_, p) = tipped_land(&map).unwrap();
            let mut ids: Vec<ObjectId> = p.entries.iter().map(Entry::id).chain(p.base.iter().flat_map(|b| &b.runs).map(|r| r.id)).collect();
            ids.sort();
            assert_eq!(tip_state(&map), expected(steps, &ids), "after {steps} steps");
            let after = hash(&s);
            drop(s);
            fs.reboot();
            let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
            assert_eq!(hash(&s), after, "after {steps} steps, rotating every {rotate_records}: the same map");
            assert_eq!(tip_state(s.map().unwrap()), tip_state(&map), "after {steps} steps, rotating every {rotate_records}: the tables and segments");
            recovered += 1;
        }
    }
    assert_eq!(recovered, 2 * script.len());
    assert_eq!(writes, ["entry edit", "chunk patch"], "the deep edit as an entry edit, the run's table by its change");

    let fs = MemFs::new();
    let (mut s, _) = world_session();
    s.attach(owned(&fs.dir("recovery")), options()).unwrap();
    run(&mut s, script.len());
    s.save_to(&target(&fs), &stamp()).unwrap();
    let reopened = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&reopened), hash(&s), "saved and reopened");
    assert_eq!(tip_state(reopened.map().unwrap()), tip_state(s.map().unwrap()));
}
