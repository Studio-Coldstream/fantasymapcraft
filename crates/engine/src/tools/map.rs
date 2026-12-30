//! `map.new`, `map.set_title`, `map.describe` and `map.save` ([`super::save`]).
//!
//! A new map's id and, when none is given, its seed come from the session's nonce and the
//! transaction ([`Tx::new_map_identity`]); the seed is returned as the resolved seed. A session
//! holds one map: `map.new` is refused while one is open.
//!
//! `map.set_title` is where a title is trimmed and checked (R5 V3b, C10): it stores the trimmed
//! title, refusing one that is empty once trimmed, and the map has no lock to refuse it. The title
//! the map already has changes nothing and says so, as `layer.rename` does.
//! `format`'s `MapTitle` records the result exactly, so undo and redo put back any stored title,
//! empty or spaced.

use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_base::{Limits, Message, Seed};
use fantasymapcraft_doc::map::MAX_TITLE;
use fantasymapcraft_doc::{CoreLayer, LayerId, LayerNode, LookGroup, Map, MapKind, MapLook, MapMeta, NodeKind, PackItemRef};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{check_name, rect_json};
use crate::error::ToolError;
use crate::looks::OwnLook;
use crate::tool::{Area, Effects, ModeSet, NoParams, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx};

/// The command that writes the map file.
pub const SAVE: &str = "map.save";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "map.new",
        title: "New map",
        summary: "Create one World, City or Battle map. World and City maps are square unless `shape` is given. `half_extent_mu` is half the longer side in map units; `upright` makes that side vertical. Battle maps default to 30 × 20 cells, each 64 map units; use `cells` to choose their size. Creating the map starts its history and cannot be undone. This tool cannot replace an open map.",
        beginner: "Start a new map.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<NewMap>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: new_map_deps,
        run: new_map,
    },
    ToolSpec {
        id: "map.set_title",
        title: "Rename map",
        summary: "Gives the open map a new title: the text given, without the spaces around it; refused when nothing is left.",
        beginner: "Rename the map.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetTitle>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: title_deps,
        run: set_title,
    },
    ToolSpec {
        id: "map.describe",
        title: "Describe map",
        summary: "Describes the open map: its kind, title, extent, seed, map and symbol scales, look, paper, core layers with their user layers and groups, object count and semantic hash. `look` is the look stored with the map, null when it names none; `drawn_look` is the look that draws it, `from` the `map`, the `host` when it names none, or `plain`, the program's own flat colours, when the look it names is not here.",
        beginner: "Show what is in the map.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: describe,
    },
    ToolSpec {
        id: SAVE,
        title: "Save map",
        summary: "Writes the whole map to a map file (.fmap), as the window's Save does: written aside and put in place in one go, so a failure leaves the file that was there. The editor opens it, and the command line works on it. Saving again to a file this session wrote replaces it; over any other map file only with `replace`, and never over a file that is not a map or a map open elsewhere.",
        beginner: "Save the map to a file.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::WRITES_FILES.union(Effects::LONG_JOB),
        params: Params::of::<super::save::SaveMap>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: super::save::through_session,
    },
];

/// The kind of a new map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    World,
    City,
    Battle,
}

/// How large a place a new City map is of: how wide the map is. A metre is as long on each, so the houses of a village are seen
/// larger on its page than those of a city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Settlement {
    Village,
    Town,
    City,
}

impl Settlement {
    pub const ALL: [Settlement; 3] = [Settlement::Village, Settlement::Town, Settlement::City];

    /// Half its map's longer side, in map units: 250 m, 500 m and 1 km across.
    pub fn half_extent_mu(self) -> u32 {
        match self {
            Settlement::Village => DEFAULT_HALF_EXTENT_MU / 4,
            Settlement::Town => DEFAULT_HALF_EXTENT_MU / 2,
            Settlement::City => DEFAULT_HALF_EXTENT_MU,
        }
    }
}

/// The shape of a new map (#789): a square, or wider than it is high as a standard paper or screen
/// is, unless it stands (`upright`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Shape {
    #[default]
    #[serde(rename = "square")]
    Square,
    /// A4 paper, and A3 and every other A size, lying down.
    #[serde(rename = "a4")]
    A4,
    /// Letter paper, 11 by 8.5 inches, lying down.
    #[serde(rename = "letter")]
    Letter,
    /// A 4:3 screen.
    #[serde(rename = "screen_4_3")]
    Screen4x3,
    /// A 16:9 screen.
    #[serde(rename = "screen_16_9")]
    Screen16x9,
    /// A 21:9 screen.
    #[serde(rename = "screen_21_9")]
    Screen21x9,
}

impl Shape {
    pub const ALL: [Shape; 6] = [Shape::Square, Shape::A4, Shape::Letter, Shape::Screen4x3, Shape::Screen16x9, Shape::Screen21x9];

    /// Its longer and shorter side, as whole numbers of one measure.
    fn sides(self) -> (i64, i64) {
        match self {
            Shape::Square => (1, 1),
            Shape::A4 => (297, 210),
            Shape::Letter => (110, 85),
            Shape::Screen4x3 => (4, 3),
            Shape::Screen16x9 => (16, 9),
            Shape::Screen21x9 => (21, 9),
        }
    }
}

/// `map.new`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewMap {
    /// Kind of map: world, city or battle. Determines its tools and core layers.
    pub kind: Kind,
    /// At most 1024 bytes; "Untitled" when left out.
    #[serde(default)]
    #[schemars(transform = super::describe_name)]
    pub title: Option<String>,
    /// The map seed; chosen for you when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// Half the drawing area's longer side in map units, 1 to 1,048,575; 1024 when left out of a World or City map. The full longer side is twice this value; `upright` makes it vertical.
    #[serde(default)]
    pub half_extent_mu: Option<u32>,
    /// How large a place a City map is of: `village`, 250 m across, `town`, 500 m, or `city`, 1 km. Its names are then of one size on the
    /// page, whatever its width; `half_extent_mu` gives it another. A City map is 1 km across when neither is given. Not for another kind
    /// of map.
    #[serde(default)]
    pub settlement: Option<Settlement>,
    /// The drawing area's shape; square when left out. Every other is wider than it is high, unless `upright`.
    #[serde(default)]
    pub shape: Option<Shape>,
    /// Stands the shape on its shorter side, higher than it is wide, as a page of a book; a square is the same either way.
    #[serde(default)]
    pub upright: bool,
    /// A Battle map's size in cells, wide then high, each 1 to 1024; its cells are the default 64 map units. 30 × 20
    /// when neither this, `half_extent_mu` nor `shape` is given (D263 6a); not with either of them or `upright`, nor on another
    /// kind of map.
    #[serde(default)]
    pub cells: Option<[u32; 2]>,
    /// What a Battle map lies on, under everything drawn: `stone`, the rock its rooms are cut from, when left out, or `grass`, for a map
    /// outdoors. Not for another kind of map; map.set_ground changes it.
    #[serde(default)]
    pub ground: Option<LiesOn>,
    /// "Map scale" (D217): sizes symbols and names together, 0.25 to 64; 1 when left out.
    #[serde(default)]
    pub map_scale: Option<f64>,
    /// "Symbol scale" (D217): sizes symbols only, 0.25 to 256; the extent's calibration when left out: 28 on a World map 2048 units
    /// across, 20 on every City map, and 64 on every Battle map, a cell's side in map units, so that a prop's size is in cells. The window
    /// shows it as a share of that, 100 % on a new map.
    #[serde(default)]
    pub symbol_scale: Option<f64>,
}

/// What a new Battle map lies on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LiesOn {
    #[default]
    Stone,
    Grass,
}

impl ParamType for NewMap {
    fn check(&self) -> Result<(), ToolError> {
        if self.ground.is_some() && self.kind != Kind::Battle {
            return Err(crate::invalid!("ground", "is for Battle maps"));
        }
        if self.settlement.is_some() && self.kind != Kind::City {
            return Err(crate::invalid!("settlement", "is for City maps"));
        }
        if let Some(t) = &self.title {
            check_name("title", t, false, MAX_TITLE)?;
        }
        if let Some(e) = self.half_extent_mu
            && !(1..=MAX_EXTENT_MU_CEILING).contains(&i64::from(e))
        {
            return Err(crate::invalid!("half_extent_mu", "must be from 1 to 1048575"));
        }
        if let Some(cells) = self.cells {
            if self.kind != Kind::Battle {
                return Err(crate::invalid!("cells", "is for Battle maps; give `half_extent_mu` and `shape`"));
            }
            if self.half_extent_mu.is_some() || self.shape.is_some() || self.upright {
                return Err(crate::invalid!("cells", "sizes the map itself; leave out `half_extent_mu`, `shape` and `upright`"));
            }
            if cells.iter().any(|n| !(1..=MAX_CELLS).contains(n)) {
                return Err(crate::invalid!("cells", "each must be from 1 to 1024"));
            }
        }
        use fantasymapcraft_doc::MapSettings;
        if self.map_scale.is_some_and(|s| !(MapSettings::SCALE_MIN..=MapSettings::SCALE_MAX).contains(&s)) {
            return Err(crate::invalid!("map_scale", "must be finite and from 0.25 to 64"));
        }
        if self.symbol_scale.is_some_and(|s| !(MapSettings::SCALE_MIN..=MapSettings::SYMBOL_SCALE_MAX).contains(&s)) {
            return Err(crate::invalid!("symbol_scale", "must be finite and from 0.25 to 256"));
        }
        Ok(())
    }
}

/// `map.set_title`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitle {
    /// At most 1024 bytes, not only spaces; the spaces around it are left out.
    #[schemars(transform = super::describe_name)]
    pub title: String,
}

impl ParamType for SetTitle {
    fn check(&self) -> Result<(), ToolError> {
        check_name("title", &self.title, false, MAX_TITLE)
    }
}

/// Half the side of a new map's drawing area when none is given, in map units.
pub const DEFAULT_HALF_EXTENT_MU: u32 = 1024;
/// A new Battle map's size in cells, wide then high, when none is given (D263 6a).
pub const DEFAULT_BATTLE_CELLS: [u32; 2] = [30, 20];
/// The most cells a Battle map's side is given.
pub const MAX_CELLS: u32 = 1024;
/// A new map's smallest feature worth keeping, in map units (provisional).
pub const DEFAULT_MIN_FEATURE_MU: f64 = 0.5;
/// A new map's title when none is given.
pub const UNTITLED: &str = "Untitled";

impl Kind {
    fn map_kind(self) -> MapKind {
        match self {
            Kind::World => MapKind::World,
            Kind::City => MapKind::City,
            Kind::Battle => MapKind::Battle,
        }
    }
}

/// A new map writes everything and takes one id per core layer of its kind.
fn new_map_deps(params: &Value, _: Option<&Map>) -> ReadWriteSet {
    let ids = parse_params::<NewMap>(params).map_or(0, |p| u32::try_from(p.kind.map_kind().first_core_kinds().len()).unwrap_or(u32::MAX));
    ReadWriteSet { reads: Keys::NONE, writes: Keys::whole_map(), ids }
}

/// The look a new map of `kind` is given as its own ([`crate::looks::NewLook`]), as a patch: in the newest loaded
/// version of its pack that has it, pinned there. `None` with no new look registered, or its pack not loaded: the map
/// names none and is drawn in the host's.
fn new_look(tx: &Tx<'_>, kind: MapKind) -> Result<Option<Patch>, ToolError> {
    let Some(OwnLook { pack, look, filled_from, brushes }) = tx.new_look.and_then(|f| f(kind)) else { return Ok(None) };
    let id = fantasymapcraft_pack::ItemId::new(look).map_err(|e| ToolError::from_explain(&e))?;
    let mode = crate::tx::mode_of(kind);
    let holds = |p: &&std::sync::Arc<fantasymapcraft_pack::Pack>| p.manifest().id.as_str() == pack && p.look(&id).is_some_and(|l| l.mode == mode);
    let Some(found) = tx.packs().iter().filter(holds).max_by_key(|p| p.manifest().version) else { return Ok(None) };
    let stored = |s: &str| fantasymapcraft_doc::RefId::new(s).map_err(|_| ToolError::internal("A new map's look has an id no map can store."));
    let reference = |p: &fantasymapcraft_pack::Pack| {
        Ok::<_, ToolError>(fantasymapcraft_doc::PackRef {
            id: stored(p.manifest().id.as_str())?,
            version: p.manifest().version,
            content_hash: p.content_hash(),
            name: crate::looks::told_name(p),
        })
    };
    let newest = |id: &str| tx.packs().iter().filter(|p| p.manifest().id.as_str() == id).max_by_key(|p| p.manifest().version);
    let mut packs = vec![reference(found)?];
    let mut filled = Vec::new();
    for id in filled_from {
        if let Some(p) = newest(id) {
            filled.push(stored(id)?);
            packs.push(reference(p)?);
        }
    }
    for p in brushes.iter().filter_map(|id| newest(id)) {
        packs.push(reference(p)?);
    }
    // The look's own first among equals: the version that has it.
    packs.sort_by(|a, b| a.id.cmp(&b.id));
    packs.dedup_by(|later, first| later.id == first.id);
    let look = MapLook { filled_from: filled, ..fantasymapcraft_derive::look_given(PackItemRef { pack: stored(pack)?, id: stored(look)? }, found, mode) };
    Ok(Some(Patch::Look { look, packs }))
}

/// The cells a Battle map has when no size is given: [`DEFAULT_BATTLE_CELLS`], turned for an upright one.
pub fn default_battle_cells(upright: bool) -> [u32; 2] {
    let [wide, high] = DEFAULT_BATTLE_CELLS;
    if upright { [high, wide] } else { [wide, high] }
}

/// A new map's drawing area, in quanta: a Battle map's whole cells (given, or [`default_battle_cells`] when no size
/// is), their corners on the map's lattice from its origin; else `half_extent_mu` and `shape` round the origin.
fn extent_of(p: &NewMap) -> Result<GridRect, ToolError> {
    let sized = p.half_extent_mu.is_some() || p.shape.is_some();
    if let Some([wide, high]) = p.cells.or((p.kind == Kind::Battle && !sized).then_some(default_battle_cells(p.upright))) {
        let side = 1i64 << fantasymapcraft_doc::map::DEFAULT_CELL_LOG2;
        // An odd count has its extra cell on the right or below, so every edge is a cell's.
        let span = |n: u32| (-(i64::from(n) / 2) * side, (i64::from(n) - i64::from(n) / 2) * side);
        let ((x0, x1), (y0, y1)) = (span(wide), span(high));
        return Ok(GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1)));
    }
    let half = i64::from(p.half_extent_mu.or(p.settlement.map(Settlement::half_extent_mu)).unwrap_or(DEFAULT_HALF_EXTENT_MU))
        .checked_mul(1 << 10)
        .ok_or(crate::invalid!("half_extent_mu", "must be from 1 to 1048575"))?;
    // To the nearest grid step: at most a tenth of a per cent off the shape on the smallest map.
    let (long, short) = p.shape.unwrap_or_default().sides();
    let half_short = (half * short + long / 2) / long;
    let (x, y) = if p.upright { (half_short, half) } else { (half, half_short) };
    Ok(GridRect::new(GridPoint::new(-x, -y), GridPoint::new(x, y)))
}

fn new_map(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<NewMap>(params)?;
    if tx.map().is_ok() {
        return Err(ToolError::MapOpen);
    }
    let (id, chosen) = tx.new_map_identity()?;
    let seed = p.seed.map_or(chosen, Seed);
    let extent = extent_of(&p)?;
    // Half the longer side, which the content scale follows.
    let half = (extent.max().x - extent.min().x).max(extent.max().y - extent.min().y) / 2;
    let meta = MapMeta {
        id,
        kind: p.kind.map_kind(),
        title: p.title.unwrap_or_else(|| UNTITLED.to_owned()),
        extent,
        seed,
        grid: None,
        min_feature_mu: DEFAULT_MIN_FEATURE_MU,
        limits: Limits::default(),
    };
    let first = tx.allocate()?;
    tx.apply(Patch::CreateMap { meta, first: LayerId(first) })?;
    let mut settings = tx.map()?.settings().clone();
    // The name calibration's anchor, which is the symbol scale too where none is stored: a World map has a size for its
    // names and one for its symbols, both stored, the others one for both, as D181 wrote it. The caller's two numbers, when
    // given, beside it (D217).
    let (kind, longer) = (p.kind.map_kind(), half as f64 / 512.0);
    let names = match p.settlement {
        Some(_) => fantasymapcraft_doc::MapSettings::town_names_for_extent(longer),
        None => fantasymapcraft_doc::MapSettings::names_for_extent(kind, longer),
    };
    settings.content_scale = Some(names);
    let symbols = Some(fantasymapcraft_doc::MapSettings::scale_for_extent(kind, longer)).filter(|symbols| kind == MapKind::World || *symbols != names);
    settings.distance = fantasymapcraft_doc::MapSettings::distance_for(p.kind.map_kind()).map(std::sync::Arc::new);
    settings.map_scale = p.map_scale;
    settings.symbol_scale = p.symbol_scale.or(symbols);
    // A town stands on grass (D256); `map.set_ground` bares the paper.
    settings.ground = (p.kind.map_kind() == MapKind::City).then_some(fantasymapcraft_doc::GroundCover::Grass);
    // A Battle map's symbols are sized in its cells (R7 B5); one made before keeps its drawing.
    settings.cell_sized = p.kind.map_kind() == MapKind::Battle;
    // So is the height on its rocks (D347).
    settings.raised_rocks = settings.cell_sized;
    // And its rooms are cut from the look's stone, which covers the ground round them (D263 6a), or it lies outdoors, on grass
    // (D338); one made before keeps its bare ground.
    if p.kind.map_kind() == MapKind::Battle {
        settings.ground = Some(match p.ground.unwrap_or_default() {
            LiesOn::Stone => fantasymapcraft_doc::GroundCover::Stone,
            LiesOn::Grass => fantasymapcraft_doc::GroundCover::Grass,
        });
    }
    tx.apply(Patch::Settings { settings })?;
    if let Some(look) = new_look(tx, p.kind.map_kind())? {
        tx.apply(look)?;
    }
    let cores: Vec<(&'static str, LayerId)> = tx.map()?.layers().iter().map(|c| (c.kind.id(), c.insert_into)).collect();
    for (core, layer) in cores {
        tx.report_id(core, layer.0)?;
    }
    tx.report_seed(seed)?;
    let map = tx.map()?;
    let scale = map.settings().symbol_product();
    let mut outcome = Outcome::value(json!({
        "map": map.meta().id.to_string(),
        "kind": kind_id(map.kind()),
        "extent": rect_json(map.meta().extent),
        "content_scale": scale,
        "map_scale": map.settings().map_scale(),
        "symbol_scale": map.settings().symbol_scale(),
    }));
    let wanted = fantasymapcraft_doc::MapSettings::scale_of(map.kind()) * (half as f64 / 512.0) / 2048.0;
    // A City or Battle map's scale does not follow its extent, so it is never held.
    if map.kind() == MapKind::World && p.symbol_scale.is_none() && !(0.25..=64.0).contains(&wanted) {
        outcome.notices.push(
            Message::new("The symbol scale was held to ×{scale}: a new map starts with one from 0.25 to 64.")
                .with("scale", fantasymapcraft_base::Arg::Literal(map.settings().symbol_scale().to_string())),
        );
    }
    Ok(outcome)
}

/// A title reads and writes only the title.
fn title_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Title]), 0)
}

fn set_title(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetTitle>(params)?;
    let title = p.title.trim();
    // The title it already has writes nothing, so it makes no undo step.
    let changed = tx.map()?.meta().title != title;
    if changed {
        tx.apply(Patch::MapTitle { title: title.to_owned() })?;
    }
    let mut outcome = Outcome::value(json!({ "title": title, "changed": changed }));
    if !changed {
        outcome.notices.push(Message::new("The map already has that title; nothing changed."));
    }
    Ok(outcome)
}

fn kind_id(kind: MapKind) -> &'static str {
    match kind {
        MapKind::World => "world",
        MapKind::City => "city",
        MapKind::Battle => "battle",
    }
}

fn item_json(r: &PackItemRef) -> Value {
    json!({ "pack": r.pack.as_str(), "id": r.id.as_str() })
}

/// Each group of the map's look (R4 K1), `null` for the app's default, or for `text` and `symbols` where the one look has none of its
/// own: `look` above is the one look only when all the groups that are there name it.
fn look_groups_json(look: &MapLook) -> Value {
    let group = |g| look.group(g).map(item_json);
    json!({
        "colours": group(LookGroup::Colours),
        "paper_frame": group(LookGroup::PaperFrame),
        "edges": group(LookGroup::Edges),
        "lines": group(LookGroup::Lines),
        "text": group(LookGroup::Text),
        "symbols": group(LookGroup::Symbols),
        "overridden": !look.overrides.is_empty(),
    })
}

fn node_json(n: &LayerNode) -> Value {
    let (kind, objects) = match &n.kind {
        NodeKind::Layer { objects } => ("layer", objects.len()),
        NodeKind::Group => ("group", 0),
    };
    json!({
        "id": n.id.0.raw(),
        "parent": n.parent.map(|p| p.0.raw()),
        "name": n.name,
        "kind": kind,
        "visible": n.visible,
        "locked": n.locked,
        "objects": objects,
        "size_multiplier": n.size_multiplier.unwrap_or(1.0),
    })
}

fn core_json(c: &CoreLayer) -> Value {
    json!({
        "id": c.kind.id(),
        "name": c.kind.english_name(),
        "visible": c.visible,
        "locked": c.locked,
        "insert_into": c.insert_into.0.raw(),
        "nodes": c.nodes.iter().map(node_json).collect::<Vec<_>>(),
    })
}

/// The description `map.describe` returns.
pub fn describe_map(map: &Map) -> Value {
    let meta = map.meta();
    json!({
        "id": meta.id.to_string(),
        "kind": kind_id(meta.kind),
        "title": meta.title,
        "extent": rect_json(meta.extent),
        "seed": meta.seed.0,
        "min_feature_mu": meta.min_feature_mu,
        "content_scale": map.settings().symbol_product(),
        "map_scale": map.settings().map_scale(),
        "symbol_scale": map.settings().symbol_scale(),
        "ground": map.settings().ground,
        "legacy_scale": map.settings().content_scale.is_none() && map.settings().map_scale.is_none() && map.settings().symbol_scale.is_none(),
        "max_extent_mu": meta.limits.max_extent_mu(),
        "look": map.look().uniform_look().map(item_json),
        "look_groups": look_groups_json(map.look()),
        "packs": map.packs().iter().map(|p| json!({ "id": p.id.as_str(), "version": p.version })).collect::<Vec<_>>(),
        "paper": map.paper().map(|p| json!({ "id": p.id.raw(), "preset": item_json(&p.preset), "seed": p.seed.0 })),
        "reference": map.reference().map(reference_json),
        "layers": map.layers().iter().map(core_json).collect::<Vec<_>>(),
        "objects": map.objects().len(),
        "semantic_hash": map.semantic_hash().to_string(),
    })
}

/// The reference picture without its file.
pub fn reference_json(p: &fantasymapcraft_doc::ReferencePicture) -> Value {
    let [width, height] = p.size_mu();
    let (x, y) = p.place.centre.to_mu();
    let degrees = f64::from(p.place.rotation) * 360.0 / f64::from(fantasymapcraft_doc::object::ROTATION_STEPS);
    json!({
        "name": p.name, "size_px": p.size_px, "x": x.0, "y": y.0, "width": width, "height": height,
        "rotation": degrees, "opacity": p.place.opacity, "visible": p.place.visible, "locked": p.place.locked,
    })
}

fn describe(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<NoParams>(params)?;
    let mut described = describe_map(tx.map()?);
    described["drawn_look"] = drawn_look_json(tx)?;
    Ok(Outcome::value(described))
}

/// The look that draws the open map (#872): the one it names, with the pack and version the map's list
/// resolves it in (`derive::map_look_pack`, as drawing does), the host's when it names none (its stored
/// `look` is then null), or the program's plain one when the one it names is not here; `from` says which. The host's look is not tied to a pack:
/// its pack and version are named only where every loaded pack that has an equal look agrees on them (the
/// pack alone where only the versions differ), null otherwise. Null with no look at all.
fn drawn_look_json(tx: &Tx<'_>) -> Result<Value, ToolError> {
    let map = tx.map()?;
    let Ok(look) = tx.look() else { return Ok(Value::Null) };
    let (pack, version, from) = match fantasymapcraft_derive::map_look_pack(map, tx.packs()) {
        Some((own, p)) if std::ptr::eq(own, look) => (Some(p.manifest().id.as_str()), Some(p.manifest().version), "map"),
        None if map.look().uniform_look().is_some() => (None, None, "plain"),
        _ => {
            let holding: std::collections::BTreeSet<(&str, u32)> =
                tx.packs().iter().filter(|p| p.look(&look.id).is_some_and(|l| l == look)).map(|p| (p.manifest().id.as_str(), p.manifest().version)).collect();
            let ids: std::collections::BTreeSet<&str> = holding.iter().map(|h| h.0).collect();
            let one = |n: usize| holding.len() == n;
            match (ids.first(), ids.len()) {
                (Some(&id), 1) => (Some(id), holding.first().filter(|_| one(1)).map(|h| h.1), "host"),
                _ => (None, None, "host"),
            }
        }
    };
    Ok(json!({ "pack": pack, "version": version, "look": look.id.as_str(), "name": look.name, "from": from }))
}
