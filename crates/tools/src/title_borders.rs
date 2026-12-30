//! `finish.borders`: the borders a title box can have (D364), the program's own and those of the packages that are shown, each in the version the map
//! uses, else the newest shown, as symbols and looks are listed. A package that is named is listed whether it is shown or not.
use std::collections::BTreeSet;

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_doc::{Map, MapKind, PackItemRef};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Loaded, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{Border, ItemId, Mode, Pack, PackId};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "finish.borders",
    title: "Title borders",
    summary: "Lists the built-in title borders and those of the packages shown in Asset packages, with their pack and id for finish.title's drawn_as. An explicit pack lists that loaded package even when hidden. The map's pinned version is preferred; otherwise the newest offered version is used. Package rows count borders, symbols, looks and papers. This does not change the map.",
    beginner: "Find a border for the map's title box.",
    area: Area::Finish,
    modes: ModeSet::WITH_PAPER,
    effects: Effects::READ_ONLY,
    params: Params::of::<ListBorders>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: list,
}];

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListBorders {
    /// A loaded package id. Left out, lists only packages whose Show tick is on.
    #[serde(default)]
    pub pack: Option<String>,
}
impl ParamType for ListBorders {
    fn check(&self) -> Result<(), ToolError> {
        if let Some(id) = &self.pack {
            PackId::new(id).map_err(|_| fantasymapcraft_engine::invalid!("pack", "is not a package id"))?;
        }
        Ok(())
    }
}

fn mode(map: &Map) -> Mode {
    match map.kind() {
        MapKind::World => Mode::World,
        MapKind::City => Mode::City,
        MapKind::Battle => Mode::Battle,
    }
}

/// A border and the package it is of.
pub struct Offered<'a> {
    pub pack: &'a Pack,
    pub border: &'a Border,
}
impl Offered<'_> {
    pub fn reference(&self) -> Result<PackItemRef, ToolError> {
        Ok(PackItemRef { pack: crate::symbol::listed_ref(self.pack)?.id, id: crate::symbol::item_ref(&self.border.id)? })
    }
}

/// The borders of packages that a list offers for `map`, by package and id ([`Loaded::offered`]).
pub fn offered<'a>(map: &Map, loaded: Loaded<'a>) -> Vec<Offered<'a>> {
    let ids: BTreeSet<_> = loaded.packs.iter().map(|p| p.manifest().id.as_str()).collect();
    ids.into_iter()
        .filter_map(|id| loaded.offered(map.packs(), id))
        .filter(|p| p.manifest().modes.contains(&mode(map)))
        .flat_map(|p| p.borders().map(move |border| Offered { pack: p, border }))
        .collect()
}

fn selected<'a>(map: &Map, loaded: Loaded<'a>, id: &str) -> Result<&'a Pack, ToolError> {
    loaded
        .choose(map.packs(), id)
        .filter(|p| p.manifest().modes.contains(&mode(map)))
        .map(|p| &**p)
        .ok_or_else(|| ToolError::Failed(Message::new("Package {pack} is not loaded for this kind of map.").with("pack", Arg::Literal(id.to_owned()))))
}

/// Lists in the map the very package that `item`, a border chosen now, is of; refused where that has no such border. What to say where the map
/// named another version of it.
pub(crate) fn pin(tx: &mut Tx<'_>, item: &PackItemRef) -> Result<Option<Message>, ToolError> {
    let map = tx.map()?;
    let pack = selected(map, tx.loaded(), item.pack.as_str())?;
    let id = ItemId::new(item.id.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("drawn_as.id", "is not a border id"))?;
    if pack.border(&id).is_none() {
        return Err(fantasymapcraft_engine::invalid!("drawn_as.id", "is not a title border of that package"));
    }
    let reference = crate::symbol::listed_ref(pack)?;
    let mut packs = map.packs().to_vec();
    let mut said = None;
    match packs.binary_search_by(|p| p.id.cmp(&reference.id)) {
        Ok(at) => {
            let was = packs.get_mut(at).map(|listed| std::mem::replace(listed, reference.clone())).filter(|was| *was != reference);
            said = was.map(|was| crate::look::names_another(&was, &reference, pack.manifest().name.clone()));
        }
        Err(at) => packs.insert(at, reference),
    }
    if packs != map.packs() {
        let look = map.look().clone();
        tx.apply(Patch::Look { look, packs })?;
    }
    Ok(said)
}

fn list(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ListBorders>(params)?;
    let map = tx.map()?;
    let rows = match &p.pack {
        Some(id) => {
            let pack = selected(map, tx.loaded(), id)?;
            pack.borders().map(|border| Offered { pack, border }).collect()
        }
        None => offered(map, tx.loaded()),
    };
    let mut packages = BTreeSet::new();
    let mut counts = Vec::new();
    let mut borders = Vec::new();
    for row in rows {
        let reference = row.reference()?;
        let m = row.pack.manifest();
        borders.push(json!({"pack": reference.pack.as_str(), "id": reference.id.as_str(), "name": row.border.name, "package": m.name, "version": m.version}));
        if packages.insert(m.id.as_str()) {
            counts.push(json!({"id": m.id.as_str(), "name": m.name, "version": m.version, "counts": row.pack.counts()}));
        }
    }
    Ok(Outcome::value(json!({
        "built_in": [{"id":"plain","name":"One line"},{"id":"double","name":"Double line"},{"id":"notched","name":"Cut corners"},{"id":"banner","name":"Banner"}],
        "borders": borders, "packs": counts,
    })))
}
