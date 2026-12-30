//! `paper.set`: the map's paper sheet from a paper preset of a pack the session has loaded.
//!
//! The pack is the one the map records under that id (exactly, by version and content hash) while
//! that is loaded, otherwise the newest version the session has. The preset's parameters and roll
//! are copied into the map, where `doc` checks them again. The sheet's seed is the one given or the
//! transaction's (returned as the resolved seed); the roll's seed is the map's.

use std::sync::Arc;

use fantasymapcraft_doc::{Folds, Map, PackItemRef, PaperParams, PaperSheet, RefId, RollEdges, RollSurface};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{ItemId, Pack, PaperPreset};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::ToolError;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx};

pub const SPECS: &[ToolSpec] = &[SET, LIST];

const SET: ToolSpec = ToolSpec {
    id: "paper.set",
    title: "Set paper",
    summary: "Gives the map a paper sheet from a pack's paper preset (paper.list names them), with an optional seed for its texture.",
    beginner: "Choose the paper the map is drawn on.",
    area: Area::Paper,
    modes: ModeSet::WITH_PAPER,
    effects: Effects::EDITS,
    params: Params::of::<SetPaper>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: paper_deps,
    run: set_paper,
};

const LIST: ToolSpec = ToolSpec {
    id: "paper.list",
    title: "Papers",
    summary: "Lists the paper presets the loaded packs have, by pack and id as paper.set takes them, each with its name and whether its sheet is rolled up at an edge (`rolled`); `current` is the one the map's sheet was made from, or null.",
    beginner: "See which papers the map can be drawn on.",
    area: Area::Paper,
    modes: ModeSet::WITH_PAPER,
    effects: Effects::READ_ONLY,
    params: Params::of::<ListPapers>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: list,
};

/// `paper.list`'s parameters: none.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPapers {}

impl ParamType for ListPapers {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<ListPapers>(params)?;
    let map = tx.map()?;
    let mut seen = std::collections::BTreeSet::new();
    let ids = tx.packs().iter().map(|p| p.manifest().id.as_str()).filter(|id| !crate::looks::left_behind(map, id) && seen.insert(*id));
    // Each pack in the version paper.set would take it from.
    let papers: Vec<Value> = ids
        .filter_map(|id| tx.loaded().offered(map.packs(), id))
        .flat_map(|pack| pack.papers().map(move |p| (pack, p)))
        .map(|(pack, p)| json!({ "pack": pack.manifest().id.as_str(), "preset": p.id.as_str(), "name": p.name, "rolled": p.roll.is_some() }))
        .collect();
    let current = map.paper().map(|s| json!({ "pack": s.preset.pack.as_str(), "preset": s.preset.id.as_str() }));
    Ok(Outcome::value(json!({ "papers": papers, "current": current })))
}

/// `paper.set`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPaper {
    /// The pack's id.
    pub pack: String,
    /// The paper preset's id in that pack.
    pub preset: String,
    /// The paper's seed; derived from the map seed and the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl ParamType for SetPaper {
    fn check(&self) -> Result<(), ToolError> {
        RefId::new(self.pack.as_str()).map_err(|_| crate::invalid!("pack", "is not a pack id"))?;
        RefId::new(self.preset.as_str()).map_err(|_| crate::invalid!("preset", "is not a paper preset id"))?;
        Ok(())
    }
}

/// Reads and writes the paper; takes the sheet's id.
fn paper_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Paper]), 1)
}

/// The pack `id` for `map`: the very one the map records while it is loaded, else the session's newest version. The
/// preset's values are copied into the map, so another version changes nothing the map holds already.
fn find_pack<'a>(map: &Map, packs: crate::Loaded<'a>, id: &str) -> Result<&'a Pack, ToolError> {
    if crate::looks::left_behind(map, id) {
        return Err(crate::invalid!("pack", "is one from development, for maps that name it: this map's papers are in the pack basics"));
    }
    packs.choose(map.packs(), id).map(Arc::as_ref).ok_or(crate::invalid!("pack", "is not loaded in this session"))
}

fn sheet_params(p: &PaperPreset) -> PaperParams {
    let q = &p.params;
    PaperParams {
        age: q.age,
        edge_jaggedness: q.edge_jaggedness,
        edge_wear: q.edge_wear,
        stains: q.stains,
        foxing: q.foxing,
        folds: Folds { cols: q.folds.cols, rows: q.folds.rows },
        burn: q.burn,
        tint: q.tint,
        grain: q.grain,
    }
}

fn set_paper(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetPaper>(params)?;
    let map = tx.map()?;
    let pack = find_pack(map, tx.loaded(), &p.pack)?;
    let item = ItemId::new(p.preset.as_str()).map_err(|_| crate::invalid!("preset", "is not a paper preset id"))?;
    let preset = pack.paper(&item).ok_or(crate::invalid!("preset", "is not a paper preset of that pack"))?;
    let map_seed = map.meta().seed;
    let surface = preset.roll.as_ref().map(|r| RollSurface {
        turns: r.turns,
        looseness: r.looseness,
        taper: r.taper,
        skew: r.skew,
        waviness: r.waviness,
        edges: RollEdges { top: r.edges.top, bottom: r.edges.bottom, left: r.edges.left, right: r.edges.right },
        corner_curl: r.corner_curl,
        end_flare: r.end_flare,
        seed: map_seed,
        // The whole map in sight, as on a scroll held open; a map that ran into its rolls goes on doing so.
        whole_map: map.paper().and_then(|p| p.surface.as_ref()).is_none_or(|s| s.whole_map),
    });
    let preset_ref = PackItemRef {
        pack: RefId::new(p.pack.as_str()).map_err(|e| ToolError::from_explain(&e))?,
        id: RefId::new(p.preset.as_str()).map_err(|e| ToolError::from_explain(&e))?,
    };
    let (recipe_version, params) = (preset.recipe_version, sheet_params(preset));
    let seed = match p.seed {
        Some(s) => fantasymapcraft_base::Seed(s),
        None => tx.transaction_seed()?,
    };
    let id = tx.allocate()?;
    let sheet = PaperSheet { id, preset: preset_ref, recipe_version, params, seed, surface };
    tx.apply(Patch::Paper { sheet: Some(sheet) })?;
    tx.report_id("paper", id)?;
    tx.report_seed(seed)?;
    Ok(Outcome::value(json!({ "pack": p.pack, "preset": p.preset })))
}
