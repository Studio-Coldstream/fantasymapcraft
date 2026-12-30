//! Moving what is selected into another layer (`object.to_layer`): the layers that can take it, offered in Properties and in the menu of a
//! thing, and a row of Layers dragged onto one; one undo step for any number.
//!
//! What can go where is the command's rule (`tools::to_layer::can_go`), but that a symbol is offered no tab of another kind of thing: on a
//! Battle map the Ground lies under the floors ([`worked::keeps_any_symbol`]). What stays (rooms, walls, fills and what stands in one) is
//! left where it is and named.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Explain, Message, ObjectId};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, NodeKind};
use fantasymapcraft_tools::to_layer::{Why, can_go, check, goes as with_theirs, movable};
use serde_json::json;

use super::actions::{cores_of, counted_ids, ids_of};
use super::worked::{keeps_any_symbol, layer_name, several, short};
use super::{Editor, NEW_LAYER};
use crate::i18n::{tr, trf};

/// Why a room, wall or door is not moved.
pub(crate) const ROOMS_STAY: &str = "Rooms, walls and doors are of the tab, not of a layer: they stay.";

/// Where things go: a layer of `core`, its one layer while the map has none there yet, or a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct To {
    pub(crate) core: CoreKind,
    pub(crate) layer: Option<LayerId>,
    pub(crate) new: bool,
}

/// One of them, with its words as painted and whole.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) to: To,
    pub(crate) painted: String,
    pub(crate) name: String,
}

/// The layers that can take the things `goes`, as they are offered, and where they all are now, if that is one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Places {
    pub(crate) all: Vec<Place>,
    pub(crate) now: Option<To>,
    /// Where they are, in words: as painted, and whole.
    pub(crate) here: [String; 2],
}

/// Those of `ids` that can go to another layer, and those that stay.
fn parted(map: &Map, ids: &[ObjectId]) -> (Vec<ObjectId>, Vec<ObjectId>) {
    ids.iter().partition(|id| map.object(**id).is_some_and(|o| movable(o.payload())))
}

/// How many `ids` are, in words.
fn counted(map: &Map, ids: &[ObjectId]) -> String {
    counted_ids(map, ids, &cores_of(map, ids).into_iter().collect())
}

/// Whether what `goes` can all go into the layers of `core`.
fn takes(map: &Map, goes: &[(ObjectId, CoreKind)], core: CoreKind) -> bool {
    goes.iter().all(|(id, from)| (*from == core || keeps_any_symbol(core)) && map.object(*id).is_some_and(|o| can_go(o.payload(), *from, core)))
}

/// What a layer is called wherever a thing's place is said: "Props › Ambushers", or the tab's name where that is its one, or none is named.
pub(crate) fn place_name(map: &Map, core: CoreKind, layer: Option<LayerId>) -> String {
    place_with(map, core, layer, str::to_owned)
}

/// The same as it is painted where there is little room, a long name shortened.
pub(crate) fn place_painted(map: &Map, core: CoreKind, layer: Option<LayerId>) -> String {
    place_with(map, core, layer, short)
}

fn place_with(map: &Map, core: CoreKind, layer: Option<LayerId>, name: fn(&str) -> String) -> String {
    let tab = tr(core.english_name());
    match map.layer(core).filter(|c| several(c)).zip(layer).and_then(|(c, id)| c.node(id).map(|n| layer_name(c, n))) {
        Some(layer) => trf("{core} › {layer}", &[("core", tab), ("layer", &name(&layer))]),
        None => tab.to_owned(),
    }
}

/// The same as a line of its own, where a tab's name alone would not say what it is, "Trees layer": as it is painted, and whole.
pub(crate) fn place_line(map: &Map, (core, layer): (CoreKind, LayerId)) -> [String; 2] {
    let names = [place_painted, place_name].map(|name| name(map, core, Some(layer)));
    if map.layer(core).is_some_and(several) { names } else { names.map(|name| trf("{layer} layer", &[("layer", &name)])) }
}

impl Editor {
    /// The layers that can take those of `ids` that can go to one, top first as in Layers, and a new one last; `None` where none can go.
    pub(crate) fn places_for(&self, ids: &[ObjectId]) -> Option<Places> {
        let map = self.session.view().0?;
        let (goes, _) = parted(map, ids);
        let wanted: BTreeSet<_> = goes.into_iter().collect();
        let (mut goes, mut here, mut together) = (Vec::with_capacity(wanted.len()), None, true);
        for (core, node) in map.layers().iter().flat_map(|c| c.nodes.iter().map(move |n| (c.kind, n))) {
            let had = goes.len();
            goes.extend(node.objects().iter().filter(|o| wanted.contains(o)).map(|o| (*o, core)));
            if goes.len() > had {
                together &= here.is_none();
                here.get_or_insert((core, node.id));
            }
        }
        let here = here?;
        let mut places = Places::default();
        for &core in map.kind().core_kinds().iter().rev().filter(|core| takes(map, &goes, **core)) {
            let Some(layers) = map.layer(core) else {
                let name = place_name(map, core, None);
                places.all.push(Place { to: To { core, layer: None, new: false }, painted: name.clone(), name });
                continue;
            };
            for node in layers.nodes.iter().rev().filter(|n| matches!(n.kind, NodeKind::Layer { .. })) {
                let mut names = [place_painted, place_name].map(|name| name(map, core, Some(node.id)));
                if layers.is_locked(node.id) {
                    names = names.map(|name| trf("{name}, locked", &[("name", &name)]));
                }
                let [painted, name] = names;
                places.all.push(Place { to: To { core, layer: Some(node.id), new: false }, painted, name });
            }
        }
        // On the tab they are on, or else on the one that is open, if that can take them.
        let one = goes.iter().all(|(_, core)| *core == here.0).then_some(here.0);
        let core = one.or(self.active_core()).filter(|core| takes(map, &goes, *core)).or(places.all.first().map(|p| p.to.core));
        if let Some(core) = core {
            let name = trf("New layer in {core}", &[("core", tr(core.english_name()))]);
            places.all.push(Place { to: To { core, layer: None, new: true }, painted: name.clone(), name });
        }
        places.now = together.then_some(To { core: here.0, layer: Some(here.1), new: false });
        places.here = [place_painted, place_name].map(|name| if together { name(map, here.0, Some(here.1)) } else { tr("Several layers").to_owned() });
        Some(places)
    }

    /// What of `ids` does not go to another layer, `stays` of them and the rooms selected with them, and why; empty where all goes.
    fn staying(&self, map: &Map, ids: &[ObjectId], stays: &[ObjectId], cores: &BTreeMap<ObjectId, CoreKind>) -> String {
        let mut said = Vec::new();
        if !stays.is_empty() {
            let what = counted_ids(map, stays, cores);
            said.push(trf("Not {what}: painted land, fills and what stands in one stay in their layers.", &[("what", &what)]));
        }
        let chosen = &self.canvas.select;
        if chosen.ids() == ids && !chosen.rooms().is_empty() {
            said.push(tr(ROOMS_STAY).to_owned());
        }
        said.join(" ")
    }

    /// Why nothing of `ids`, or of the rooms selected, can go to another layer.
    pub(crate) fn say_staying(&mut self, ids: &[ObjectId]) {
        let Some(map) = self.newest() else { return };
        let cores = cores_of(&map, ids).into_iter().collect();
        let (_, stays) = parted(&map, ids);
        let why = self.staying(&map, ids, &stays, &cores);
        self.warn(why);
    }

    /// What of `ids` could go to another layer, in words, "3 bushes", with what goes along: what is carried, and no word on whether it goes.
    pub(crate) fn what_goes(map: &Map, ids: &[ObjectId]) -> String {
        let (goes, _) = parted(map, ids);
        let goes = with_theirs(map, &goes.iter().copied().collect(), None).unwrap_or(goes);
        counted(map, &goes)
    }

    /// What moving `ids` to `to`, or to a layer not chosen yet, would do, as it is about to, by the command's own check: how many of what goes,
    /// "3 bushes"; or why it does not go.
    pub(crate) fn would_go(map: &Map, ids: &[ObjectId], to: Option<To>) -> Result<String, String> {
        let (goes, _) = parted(map, ids);
        let from = cores_of(map, &goes);
        let under = to.is_some_and(|to| {
            !takes(map, &from, to.core) && from.iter().all(|(id, core)| map.object(*id).is_some_and(|o| can_go(o.payload(), *core, to.core)))
        });
        let refused = if under {
            None
        } else {
            match check(map, &goes, to.map(|to| to.core), to.and_then(|to| to.layer)) {
                Ok(moved) => return Ok(counted(map, &moved)),
                Err(refused) => Some(refused),
            }
        };
        let place = to.map_or_else(|| tr("another layer").to_owned(), |to| place_name(map, to.core, to.layer));
        let (what, place): (&str, &str) = (&counted(map, &goes), &place);
        Err(match refused.as_ref().map(|refused| refused.why) {
            None => trf("{what} cannot go to {place}: it lies under the floors, so it keeps no symbols of other tabs.", &[("what", what), ("place", place)]),
            Some(Why::Kind) => trf(
                "{what} cannot go to {place}: only symbols go from one tab to another, and only where symbols are kept.",
                &[("what", what), ("place", place)],
            ),
            Some(Why::IntoLocked) => trf("{what} cannot go to {place}: it is locked. Unlock it in Layers.", &[("what", what), ("place", place)]),
            Some(Why::Locked(id)) => {
                trf("{what} cannot go to {place}: {one} is locked. Unlock it in Layers.", &[("what", what), ("place", place), ("one", &counted(map, &[id]))])
            }
            Some(Why::LayerLocked(core, layer)) => trf(
                "{what} cannot go to {place}: {layer} is locked. Unlock it in Layers.",
                &[("what", what), ("place", place), ("layer", &place_name(map, core, Some(layer)))],
            ),
            Some(Why::AlongLocked(id)) => trf(
                "{what} cannot go to {place}: {one} goes along, and it is locked. Unlock it in Layers.",
                &[("what", what), ("place", place), ("one", &counted(map, &[id]))],
            ),
            Some(Why::Unknown) => {
                let why = refused.map(|refused| crate::i18n::message_about(&refused.error.message(), map)).unwrap_or_default();
                trf("{what} cannot go to {place}: {why}", &[("what", what), ("place", place), ("why", &why)])
            }
        })
    }

    /// The same in a sentence: "Move 3 bushes to Props › Ambushers".
    pub(crate) fn would_move(&self, map: &Map, ids: &[ObjectId], to: To) -> Result<String, String> {
        let (goes, stays) = parted(map, ids);
        if goes.is_empty() {
            return Err(self.staying(map, ids, &stays, &cores_of(map, ids).into_iter().collect()));
        }
        let what = Self::would_go(map, ids, Some(to))?;
        let words = trf("Move {what} to {place}", &[("what", &what), ("place", &place_name(map, to.core, to.layer))]);
        Ok(match stays.len() {
            0 => words,
            n => format!("{words}. {}", crate::i18n::message(&Message::plural("{n} thing stays.", "{n} things stay.", n as u64))),
        })
    }

    /// Moves `ids` to `to`, and says what went and what stays.
    pub(crate) fn move_to_layer(&mut self, ids: &[ObjectId], to: To) {
        let Some(map) = self.newest() else { return };
        let cores: BTreeMap<_, _> = cores_of(&map, ids).into_iter().collect();
        let (goes, stays) = parted(&map, ids);
        let stays = self.staying(&map, ids, &stays, &cores);
        if goes.is_empty() {
            return self.warn(stays);
        }
        if let Err(why) = Self::would_go(&map, &goes, Some(to)) {
            return self.warn(why);
        }
        // Bottom first, as they are drawn: more than one command takes go in parts, each on top of the one before.
        let stacked: Vec<_> = cores_of(&map, &goes).into_iter().map(|(id, _)| id).collect();
        let core = map.layer(to.core);
        let name = if to.new { tr(NEW_LAYER).to_owned() } else { place_name(&map, to.core, to.layer) };
        let most = fantasymapcraft_tools::object::MAX_IDS;
        if to.new && goes.len() > most {
            return self.warn(trf(
                "Nothing moved: at most {most} things at a time go into a new layer. Add the layer in Layers, and move them there.",
                &[("most", &most.to_string())],
            ));
        }
        let params = match to.layer {
            Some(layer) => json!({ "layer": layer }),
            None if to.new => json!({ "core": to.core.id(), "new": name }),
            None => json!({ "core": to.core.id() }),
        };
        let Some(parts) = self.edit_parts("object.to_layer", &stacked, &params) else { return };
        // What went, as the command says it, not what was asked.
        let moved: Vec<ObjectId> = parts.iter().flat_map(|part| ids_of(part, "moved")).collect();
        if moved.is_empty() {
            return self.acted_edit(trf("Already in {place}", &[("place", &name)]));
        }
        let what = counted(&map, &moved);
        let mut said = if to.new {
            trf(
                "Moved {what} to “{layer}”, a new layer in {tab}: F2 on its row in Layers gives it a name.",
                &[("what", &what), ("layer", &name), ("tab", tr(to.core.english_name()))],
            )
        } else {
            trf("Moved {what} to {place}.", &[("what", &what), ("place", &name)])
        };
        if core.zip(to.layer).is_some_and(|(c, id)| c.node(id).is_some_and(|n| !crate::canvas::select::shown(c, n))) {
            said = format!("{said} {}", tr("That layer is hidden: show it in Layers to see them."));
        }
        if !stays.is_empty() {
            said = format!("{said} {stays}");
        }
        self.acted_edit(said);
    }
}
