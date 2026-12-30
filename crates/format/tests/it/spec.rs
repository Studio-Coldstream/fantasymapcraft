//! The written specification (`docs/map-format.md`, D90) against what a bundle reads and writes: a field or a kind
//! added to the format and not to its specification fails here.
//!
//! The names come from the readers themselves. An unknown field, or an unknown kind, put anywhere in a map makes the
//! reader there refuse it and say what it expected, so fields left out when they are absent are found too. What is
//! checked is that the name stands in the document, as code: not where, and not that what is said of it is right.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_brush_model::painted::RunOutput;
use fantasymapcraft_brush_model::recipe::Curve;
use fantasymapcraft_brush_model::{BaseRun, Channel, EntryContent, Overrides, SettledRun};
use fantasymapcraft_doc::{
    BackBuildings, CellGrid, CoreKind, DashPattern, FillSource, Frame, GridUnits, GroundCover, HouseRow, HouseStyle, Junction, LayerId, LayerTarget,
    LengthUnit, Line, LineEnd, LineShape, LoadedMap, LookOverrides, Map, MapDistance, MapKind, MapLook, MapSettings, MixItem, Object, ObjectContent,
    PackItemRef, PackRef, PaperSheet, Payload, PayloadKind, Quarter, QuarterTrees, RefId, RiverBridge, RoadBridges, RoadRoom, RoleColour, RollEdges,
    RollSurface, RouteClass, RouteCurve, RouteStyle, SourceRef, SourceRole, StepJunction, StreetHouses, StreetSide, StyleOverrides, Surface, SurfaceKind,
    SymbolChoice, TownWall,
};
use fantasymapcraft_format::{BundleLimits, FormatError, bundle, zip};
use fantasymapcraft_geom::{CellSize, GridPoint};
use serde_json::{Map as Json, Value, json};

use super::*;

const SPEC: &str = include_str!("../../../../docs/map-format.md");

/// The specification and what the Linux packages tell the system name the type that a file has, where a file has it.
#[test]
fn the_type_of_a_map_is_the_same_everywhere() {
    const DESKTOP: &str = include_str!("../../../../packaging/linux/studio.coldstream.fantasymapcraft.desktop");
    const METAINFO: &str = include_str!("../../../../packaging/linux/studio.coldstream.fantasymapcraft.metainfo.xml.in");
    const MIME: &str = include_str!("../../../../packaging/linux/studio.coldstream.fantasymapcraft.mime.xml");
    let ours = bundle::MIMETYPE;
    assert!(SPEC.contains(&format!("| `mimetype` | the text `{ours}`")));
    assert!(DESKTOP.lines().any(|l| l == format!("MimeType={ours};")));
    assert!(METAINFO.contains(&format!("<mediatype>{ours}</mediatype>")));
    assert!(MIME.contains(&format!("<mime-type type=\"{ours}\">")));

    let mut bk = Bookkeeping::default();
    let file = bundle_bytes(&world(&mut bk), &bk, 1);
    let (_, magic) = MIME.split_once("<match type=\"string\" offset=\"30\" value=\"").unwrap();
    let (magic, _) = magic.split_once('"').unwrap();
    assert_eq!((&file[30..30 + magic.len()], magic), (magic.as_bytes(), format!("mimetype{ours}").as_str()));
}

fn id(s: &str) -> RefId {
    RefId::new(s).unwrap()
}

fn item(s: &str) -> PackItemRef {
    PackItemRef { pack: id("core"), id: id(s) }
}

fn painted(c: &mut ObjectContent) -> &mut Painted {
    let Payload::Painted { painted, .. } = &mut c.payload else { unreachable!() };
    painted
}

fn road(junction: ObjectId, to: i64) -> ObjectContent {
    let style = RouteStyle { casing_mu: 2.0, fill_mu: 1.0, dash: Some(DashPattern { width_mu: 0.5, on_mu: 2.0, off_mu: 1.0 }) };
    let shape = LineShape::Route { class: RouteClass::Road, style, curve: Some(RouteCurve::Smooth) };
    let steps = vec![GridPoint::new(0, 0), GridPoint::new(to, 1024)];
    let junctions = vec![StepJunction { step: 0, node: junction }];
    ObjectContent::new(
        "Road",
        Payload::Line(Line {
            shape,
            steps,
            seed: Seed(1),
            ends: [LineEnd::Free, LineEnd::Coast],
            junctions,
            houses: None,
            bridges: Some(RoadBridges { size: Some(2.0), over: vec![RiverBridge { river: junction, size: 0.0 }] }),
        }),
    )
}

/// Maps that between them write every field and every kind that holds fields. `the_specification_names…` says what is
/// missing here when the format gains one.
pub(crate) fn maps() -> Vec<(Map, Bookkeeping)> {
    let mut bk = Bookkeeping::default();
    let map = every_kind(&mut bk).with_locked(LayerTarget::Core(CoreKind::WorldPaper), false).unwrap();
    let b = &mut bk;
    let add = |m: Map, core: CoreKind, c: ObjectContent, b: &mut Bookkeeping| m.with_new_object(core, None, c, b).unwrap();

    let mut stroke = marks(b, 1);
    let EntryContent::Ribbon(mut ribbon) = painted(&mut stroke).entries[0].to_content() else { unreachable!() };
    let pressure = Some(Curve { points: vec![[0.0, 0.0], [1.0, 1.0]] });
    ribbon.overrides = Overrides { size_scale: Some(2.0), roughness: Some(0.5), softness: Some(0.5), pressure, moved: [64, 0] };
    painted(&mut stroke).entries[0] = Entry::ribbon(ribbon.clone()).unwrap();
    stroke.style = StyleOverrides { colours: vec![RoleColour { role: id("ink"), rgba: [1, 2, 3, 255] }] };
    let (map, wear) = add(map, CoreKind::WorldPaper, stroke, b);

    let mut filled = tipped_land(b, 20_000, 2048, false);
    let EntryContent::Polygon(mut fill) = painted(&mut filled).entries[0].to_content() else { unreachable!() };
    fill.tips.as_mut().unwrap().moved = [64, 0];
    painted(&mut filled).entries[0] = Entry::polygon(fill).unwrap();
    let (map, _) = add(map, CoreKind::WorldLand, filled, b);
    let mut settled = tipped_land(b, 30_000, 2048, true);
    let base = painted(&mut settled).base.as_mut().unwrap();
    let mut run = base.runs[0].to_content();
    run.overrides = ribbon.overrides;
    run.channels = vec![Channel { output: RunOutput::Roughness, samples: vec![[0.0, 1.0], [1.0, 0.5]] }];
    run.settled = Some(SettledRun { draw_scale: Some(0.5), segments: 4, tips: None });
    base.runs[0] = BaseRun::new(run).unwrap();
    let (map, _) = add(map, CoreKind::WorldLand, settled, b);

    let (map, crossing) = add(map, CoreKind::WorldPlaces, ObjectContent::new("Crossing", Payload::Junction(Junction { at: GridPoint::new(0, 0) })), b);
    let (map, _) = add(map, CoreKind::WorldPlaces, road(crossing, 4096), b);
    let mut lined = road(crossing, -4096);
    let Payload::Line(street) = &mut lined.payload else { unreachable!() };
    let style = HouseStyle {
        mix: vec![MixItem { symbol: SymbolChoice::Slot { slot: id("town.house.small"), variant_seed: Seed(0) }, weight: 1, style: Default::default() }],
        set_back_mu: 1.0,
        stagger_mu: 1.0,
        gap_mu: [0.5, 8.0],
        yards: 0.2,
        yard_mu: [6.0, 16.0],
        density: 0.9,
        variety: 0.5,
        seed: Seed(2),
        terraced: false,
    };
    street.houses = Some(StreetHouses { keys: vec![1, 2], rows: vec![HouseRow { side: StreetSide::Left, between: Some([1, 2]), style: style.clone() }] });
    let (map, _) = add(map, CoreKind::WorldPlaces, lined, b);

    let mut banked =
        map.objects().iter().find(|o| matches!(o.payload(), Payload::Line(l) if matches!(l.shape, LineShape::River { .. }))).unwrap().content().clone();
    let Payload::Line(Line { shape: LineShape::River { preset, .. }, .. }) = &mut banked.payload else { unreachable!() };
    preset.bank_mu = Some(0.4);
    let (map, _) = add(map, CoreKind::WorldWater, banked, b);

    let mut wood = fill_area(40_000, 2048);
    let Payload::FillArea(f) = &mut wood.payload else { unreachable!() };
    let square = |x: i64, side: i64| {
        Ring::new([(x, x), (x + side, x), (x + side, x + side), (x, x + side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap()
    };
    f.shape = MultiPolygon::new([Polygon::new(square(0, 4096), [square(1024, 1024)])]);
    f.sources = vec![
        FillSource { role: SourceRole::Area, of: SourceRef::Object(wear) },
        FillSource { role: SourceRole::Bound, of: SourceRef::Core(CoreKind::WorldLand) },
        FillSource { role: SourceRole::Avoid, of: SourceRef::Layer(map.layer(CoreKind::WorldWater).unwrap().insert_into) },
    ];
    f.sources.sort_unstable();
    (f.adapts, f.hidden, f.settled, f.roads, f.water, f.bank_mu, f.off_places) =
        (true, true, Some(7), Some(RoadRoom::Whole), Some(RoadRoom::Whole), Some(0.8), true);
    f.mix[0].style = StyleOverrides { colours: vec![RoleColour { role: id("foliage"), rgba: [1, 2, 3, 255] }] };
    let (map, wood) = add(map, CoreKind::WorldTerrain, wood, b);
    let mut tree = instance(41_000, Some((wood, 0)));
    let Payload::Instance { placement, .. } = &mut tree.payload else { unreachable!() };
    placement.coloured = true;
    let (map, _) = add(map, CoreKind::WorldTerrain, tree, b);

    let at_point = Label {
        text: "Hythe".into(),
        style: id("names.town"),
        anchor: LabelAnchor::Point(GridPoint::new(0, 0)),
        align: Align::Centre,
        overrides: LabelOverrides {
            size_scale: Some(1.5),
            rotation: 100,
            letter_spacing: Some(0.1),
            weight: Some(0.05),
            bare: true,
            halo: None,
            halo_colour: None,
            offset_mu: 1.0,
            flip: false,
        },
        leader: Some(crossing),
    };
    let thin =
        Label { overrides: LabelOverrides { halo: Some(0.04), halo_colour: Some([210, 200, 180, 255]), ..LabelOverrides::default() }, ..at_point.clone() };
    let (map, _) = add(map, CoreKind::WorldNames, ObjectContent::new("Hythe", Payload::Label(at_point)), b);
    let (map, _) = add(map, CoreKind::WorldNames, ObjectContent::new("Hythe again", Payload::Label(thin)), b);
    let realm = |o: &Object| matches!(o.payload(), Payload::Realm(_)).then(|| (o.id(), o.content().clone()));
    let (parent, mut province) = map.objects().iter().find_map(|o| realm(o)).unwrap();
    let Payload::Realm(r) = &mut province.payload else { unreachable!() };
    r.parent = Some(parent);
    let (map, _) = add(map, CoreKind::WorldRealms, province, b);
    let corners = fantasymapcraft_doc::FrameCorners { slot: id("ornament.corner"), variant_seed: Seed(2), size: Some(0.5) };
    let frame = Decoration::Frame(Frame {
        frame: item("frame.plain"),
        inset_mu: 4.0,
        thickness: Some(2.5),
        corners: Some(corners),
        outside: Some(fantasymapcraft_doc::FrameOutside::Paper),
    });
    let (map, _) = add(map, CoreKind::WorldFinish, ObjectContent::new("Frame", Payload::Decoration(frame)), b);
    let key = Decoration::PlaceKey(fantasymapcraft_doc::PlaceKey {
        at: GridPoint::new(0, 0),
        style: id("names.town"),
        title: Some("Key".into()),
        order: vec![crossing],
    });
    let (map, _) = add(map, CoreKind::WorldFinish, ObjectContent::new("Key", Payload::Decoration(key)), b);
    let title = Decoration::Title(fantasymapcraft_doc::TitleBox {
        at: GridPoint::new(0, 0),
        text: "The Marches".into(),
        subtitle: Some("in the year 400".into()),
        style: id("names.region"),
        border: fantasymapcraft_doc::TitleBorder::Banner,
        drawn_as: Some(item("woven")),
        size: Some(1.25),
        weight: Some(0.04),
        colour: Some([250, 240, 210, 255]),
        outline: Some(fantasymapcraft_doc::TitleOutline { width: 0.05, colour: [40, 25, 10, 255] }),
        panel: Some([220, 190, 150, 255]),
    });
    let (map, _) = add(map, CoreKind::WorldFinish, ObjectContent::new("Title", Payload::Decoration(title)), b);

    let surface = RollSurface {
        turns: 1.0,
        looseness: 0.5,
        taper: 0.0,
        skew: 0.0,
        waviness: 0.1,
        edges: RollEdges { top: true, ..RollEdges::default() },
        corner_curl: 0.2,
        end_flare: [0.1, 0.1],
        seed: Seed(3),
        whole_map: true,
    };
    let sheet = PaperSheet { surface: Some(surface), ..map.paper().unwrap().clone() };
    let mut record = map.records()[0].clone();
    record.packs = vec![PackRef { id: id("core"), version: 3, content_hash: [9; 32], name: None }];
    let look = MapLook {
        overrides: LookOverrides {
            colours: vec![RoleColour { role: id("water"), rgba: [0, 80, 160, 255] }],
            grid_opacity: Some(40),
            outlines: vec![fantasymapcraft_doc::StyleOutline { style: id("names.water"), width: Some(40), colour: Some([200, 210, 190, 255]) }],
        },
        filled_from: vec![id("core")],
        ..MapLook::uniform(item("inked"))
    };
    let distance = Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu: 0.5 }));
    let settings = MapSettings {
        content_scale: Some(40.0),
        map_scale: Some(1.5),
        symbol_scale: Some(2.0),
        distance,
        paper_marks: Some(fantasymapcraft_doc::PaperMarks { over_all: true, visible: true }),
        ground: Some(GroundCover::Grass),
        ground_drawn_as: Some(item("ground.later")),
        colours: Some(std::sync::Arc::new(vec![fantasymapcraft_doc::OwnColour { name: "Moss".into(), rgb: [0x6d, 0x7c, 0x49] }])),
        houses_settled: Some(30_843),
        houses_lacking: Some(0x9d3f_52c1_7ab0_44e6),
        travel_grid: Some(fantasymapcraft_doc::TravelGrid {
            shape: fantasymapcraft_doc::GridShape::HexPointed,
            cell_mu: 60.0,
            numbers: true,
            opacity: 45,
            offset_mu: Some([12.0, 30.0]),
        }),
        ..map.settings().clone()
    };
    let terrain: LayerId = map.layer(CoreKind::WorldTerrain).unwrap().insert_into;
    let map = map
        .with_paper(Some(sheet))
        .and_then(|m| m.with_records(vec![record]))
        .and_then(|m| {
            let annas = PackRef { id: id("anna.desert"), version: 2, content_hash: [7; 32], name: Some("砂漠".into()) };
            m.with_look(look, [annas].into_iter().chain(map.packs().iter().cloned()).collect())
        })
        .and_then(|m| m.with_settings(settings))
        .and_then(|m| m.with_reference(Some(reference())))
        .and_then(|m| m.with_node_size_multiplier(terrain, Some(1.5)))
        .unwrap();

    // What the World map cannot show at once: one look for the whole map, and the kinds whose maps have a grid.
    let mut other = Bookkeeping::default();
    let plain = world(&mut other);
    let mut cells = Bookkeeping::default();
    let grid = CellGrid { size: CellSize::new(10).unwrap(), units: Some(GridUnits { amount: 5.0, unit: LengthUnit::Feet }) };
    let battle = Map::new(MapMeta { grid: Some(grid), ..meta(MapKind::Battle) }, &mut cells).unwrap();
    let battle = battle.with_settings(fantasymapcraft_doc::MapSettings { cell_sized: true, raised_rocks: true, ..battle.settings().clone() }).unwrap();
    let battle = battle.with_look(Default::default(), vec![PackRef { id: id("core"), version: 3, content_hash: [9; 32], name: None }]).unwrap();
    let mut plan = wall_plan();
    plan.walls[0].drawn_as = Some(item("wall.later"));
    plan.rooms[0].drawn_as = Some(item("floor.later"));
    let (battle, _) = add(battle, CoreKind::BattleWalls, ObjectContent::new("Rooms and walls", Payload::WallPlan(plan)), &mut cells);
    // With every layer its kind has.
    let mut layer = |map: Map, core| map.with_core(core, fantasymapcraft_doc::LayerId(cells.ids.allocate().unwrap())).unwrap();
    let battle = [CoreKind::BattleWater, CoreKind::BattleTerrain, CoreKind::BattleTrees].into_iter().fold(battle, &mut layer);
    let rock = Surface {
        drawn_as: Some(item("surface.later")),
        water_through: true,
        ..Surface::new(SurfaceKind::Rock, MultiPolygon::new([Polygon::new(square(0, 4096), [])]))
    };
    let (battle, _) = add(battle, CoreKind::BattleTerrain, ObjectContent::new("Cliff", Payload::Surface(rock)), &mut cells);
    let mut lanes = Bookkeeping::default();
    let town = Map::new(meta(MapKind::City), &mut lanes).unwrap();
    let mix = || vec![MixItem { symbol: SymbolChoice::Slot { slot: id("town.tree"), variant_seed: Seed(0) }, weight: 1, style: Default::default() }];
    let quarter = Quarter {
        area: MultiPolygon::new([Polygon::new(square(0, 4096), [])]),
        style: HouseStyle { terraced: true, ..style },
        backs: BackBuildings { mix: mix(), yard_mu: [2.0, 6.0], full: 0.5 },
        trees: QuarterTrees { mix: mix(), share: 0.25 },
    };
    let (town, _) = add(town, CoreKind::CityBuildings, ObjectContent::new("Old Town", Payload::Quarter(quarter)), &mut lanes);
    let wall = TownWall {
        steps: vec![GridPoint::new(0, 0), GridPoint::new(8192, 0), GridPoint::new(8192, 8192)],
        keys: vec![1, 2, 3],
        closed: true,
        width_mu: 4.0,
        spacing_mu: 80.0,
        tower: SymbolChoice::Slot { slot: id("town.tower"), variant_seed: Seed(0) },
        gate: SymbolChoice::Slot { slot: id("town.gate"), variant_seed: Seed(0) },
        body: MultiPolygon::new([Polygon::new(square(0, 4096), [])]),
    };
    let (town, _) = add(town, CoreKind::CityWalls, ObjectContent::new("Town wall", Payload::Wall(wall)), &mut lanes);
    vec![(map, bk), (plain, other), (battle, cells), (town, lanes)]
}

/// A wall plan with every field: two rooms sharing a wall (a wall with a room on each side and walls with one), a
/// freestanding wall that does not block, and a door on the shared wall, turned to its right.
pub(crate) fn wall_plan() -> fantasymapcraft_doc::WallPlan {
    use fantasymapcraft_battle::{OpeningKind, Plan, Side, Style, ops, stored};
    let rect = |x0, y0, x1, y1| [GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)];
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(0, 0, 64, 64), Style(0), 0).unwrap();
    let (plan, _, _) = ops::draw_room(&plan, &rect(64, 0, 128, 64), Style(1), 1).unwrap();
    let (plan, _) = ops::draw_wall_as(&plan, &[GridPoint::new(0, 96), GridPoint::new(128, 96)], Style(0), false).unwrap();
    let shared = plan.walls().iter().find(|(_, w)| w.left.is_some() && w.right.is_some()).map(|(id, _)| *id).unwrap();
    let (plan, _) = ops::place_opening(&plan, shared, 16, 16, OpeningKind::Door).unwrap();
    let door = *plan.openings().keys().next().unwrap();
    let (plan, _) = ops::face_opening(&plan, door, Side::Right).unwrap();
    stored::write(&plan, 16).unwrap()
}

/// The names the reader gives in "unknown field `x`, expected one of `a`, `b`".
fn expected(error: &str) -> Option<BTreeSet<String>> {
    let (_, names) = error.split_once(", expected ")?;
    let names = names.rsplit_once(" at line").map_or(names, |(n, _)| n);
    Some(names.split('`').skip(1).step_by(2).map(str::to_owned).collect())
}

/// A change to one place of a document, tried with [`LoadedMap`]'s reader.
struct Probe<'a> {
    document: Value,
    seen: BTreeSet<String>,
    said: &'a mut dyn FnMut(&str, &str, BTreeSet<String>),
}

impl Probe<'_> {
    fn error(&self, path: &str, value: Value) -> String {
        let mut changed = self.document.clone();
        *changed.pointer_mut(path).unwrap() = value;
        serde_json::from_str::<LoadedMap>(&changed.to_string()).err().map(|e| e.to_string()).unwrap_or_default()
    }

    /// Every object and every text below `path`, once for each place in the schema: a list's items are one place, told
    /// apart only by what they hold.
    fn walk(&mut self, path: &str, shape: &str, value: &Value) {
        match value {
            Value::Object(fields) => {
                let shape = format!("{shape}{:?}", fields.keys().collect::<Vec<_>>());
                if self.seen.insert(shape.clone()) {
                    let mut more = fields.clone();
                    more.insert("zz".into(), json!(0));
                    let mut error = self.error(path, Value::Object(more));
                    if !error.starts_with("unknown field") && fields.len() == 1 {
                        error = self.error(path, Value::Object(Json::from_iter([("zz".to_owned(), json!(0))])));
                    }
                    let names = expected(&error).unwrap_or_else(|| panic!("{path}: an unknown field is not refused: {error}"));
                    (self.said)(path, "holds", names);
                }
                for (k, v) in fields {
                    self.walk(&format!("{path}/{k}"), &format!("{shape}/{k}"), v);
                }
            }
            Value::Array(items) => items.iter().enumerate().for_each(|(i, v)| self.walk(&format!("{path}/{i}"), shape, v)),
            Value::String(_) if self.seen.insert(shape.to_owned()) => {
                let error = self.error(path, json!("zz"));
                if error.starts_with("unknown variant") {
                    (self.said)(path, "is one of", expected(&error).unwrap());
                }
            }
            _ => {}
        }
    }
}

/// The fields `meta.json`'s reader knows: what it says it expected, given `meta`, which has one it does not know.
fn meta_fields(entries: &[zip::Entry<'_>], meta: &Value) -> BTreeSet<String> {
    let meta = meta.to_string();
    let changed: Vec<_> = entries.iter().map(|e| if e.name == "meta.json" { zip::Entry::stored(e.name, meta.as_bytes()) } else { e.clone() }).collect();
    let bytes = zip::write(&changed, &BundleLimits::default()).unwrap();
    let error = fantasymapcraft_format::bundle::read(&bytes, &BundleLimits::default(), Build::Development, &mut Bookkeeping::default()).unwrap_err();
    let FormatError::Parse { detail, .. } = error else { panic!("an unknown field in meta.json is not refused: {error:?}") };
    assert!(detail.contains(" at line"), "the message is cut short: {detail}");
    expected(&detail).unwrap()
}

fn names_in(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => fields.iter().for_each(|(k, v)| {
            out.insert(k.clone());
            names_in(v, out);
        }),
        Value::Array(items) => items.iter().for_each(|v| names_in(v, out)),
        Value::String(s) => _ = out.insert(s.clone()),
        _ => {}
    }
}

/// Every field and every kind the reader knows, wherever it stands in a map, is named in the specification; nothing in a
/// map takes a field it does not know without refusing it.
#[test]
fn the_specification_names_every_field_and_kind_of_a_map() {
    let (mut written, mut held, mut known) = (BTreeSet::new(), BTreeMap::new(), BTreeMap::new());
    for (map, bk) in maps() {
        let bytes = bundle_bytes(&map, &bk, 5);
        let entries = zip::read(&bytes, &BundleLimits::default()).unwrap();
        let [_, meta, document] = entries.as_slice() else { unreachable!() };
        let meta: Value = serde_json::from_slice(&meta.data).unwrap();
        names_in(&meta, &mut written);
        let mut more = meta.as_object().unwrap().clone();
        more.insert("zz".into(), json!(0));
        for field in meta_fields(&entries, &Value::Object(more)) {
            held.insert(field.clone(), "meta.json".into());
            known.insert(field, "meta.json holds it".into());
        }
        let document: Value = serde_json::from_slice(&document.data).unwrap();
        names_in(&document, &mut written);
        let mut said = |path: &str, how: &str, names: BTreeSet<String>| {
            for name in names {
                if how == "holds" {
                    held.insert(name.clone(), path.to_owned());
                }
                known.entry(name).or_insert_with(|| format!("{path} {how} it"));
            }
        };
        Probe { document: document.clone(), seen: BTreeSet::new(), said: &mut said }.walk("", "", &document);
    }
    // Only a draft's files have the first two, and nothing writes the second any more; `uses` is of features newer than the first
    // release, written with the first map that has one.
    written.extend(["unstable", "min_reader", "uses"].map(str::to_owned));
    // Else a field inside one that no map here has would go unseen.
    held.retain(|name, _| !written.contains(name));
    assert!(held.is_empty(), "no map here writes these; add them to `maps`: {held:#?}");
    let specified: BTreeSet<&str> =
        SPEC.split('`').skip(1).step_by(2).flat_map(|code| code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))).collect();
    let unspecified: Vec<_> = known.iter().filter(|(name, _)| !specified.contains(name.as_str())).collect();
    assert!(unspecified.is_empty(), "not in docs/map-format.md: {unspecified:#?}");
}

/// The specification's table of what each core layer takes is what the map accepts.
#[test]
fn the_specification_says_what_each_core_layer_takes() {
    use PayloadKind as K;
    let names = [
        (K::PaintedRegion, "region"),
        (K::PaintedMarks, "mark_group"),
        (K::Instance, "instance"),
        (K::FillArea, "fill_area"),
        (K::Line, "line"),
        (K::Label, "label"),
        (K::Realm, "realm"),
        (K::Decoration, "decoration"),
        (K::Junction, "junction"),
        (K::Biome, "biome"),
        (K::Surface, "surface"),
        (K::Quarter, "quarter"),
        (K::Wall, "wall"),
        (K::WallPlan, "wall_plan"),
    ];
    let (_, table) = SPEC.split_once("| Core layer | Takes |").unwrap();
    for core in CoreKind::ALL {
        let row = table.lines().take_while(|l| l.is_empty() || l.starts_with('|')).find(|l| l.contains(&format!("`{}`", core.id()))).unwrap();
        let takes: BTreeSet<&str> = row.split('|').nth(2).unwrap().split('`').skip(1).step_by(2).collect();
        let accepts = names.iter().filter(|(kind, _)| core.accepts(*kind)).map(|&(_, name)| name).collect();
        assert_eq!(takes, accepts, "{}", core.id());
    }
}
