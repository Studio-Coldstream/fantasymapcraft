//! The layer one works in: of a tab with several layers of a person's own, the one what is made there goes into and is rubbed out in. Chosen
//! in Layers (a click or Enter on its row, or by adding it), one a tab, while the map is open: the map file does not have it, and a command
//! run by an agent goes by its own `layer`. Until one is chosen it is the layer the tab began with.
//!
//! **What goes there.** Every edit of a tab's tools names it ([`Editor::name_worked`]) where the tab has several, the first one too: what the
//! bar names is where it goes, and nowhere else. Locked or hidden it is refused before anything is begun ([`Editor::worked_blocked`]). The Eraser on Land goes through every layer's land, and says so; a town's houses and landmarks, a map's rooms, walls and doors, and
//! what Finish makes (one of each a map) are not of a layer of one's own.
//!
//! **Gone** (deleted, or its adding undone), the tab's first one is worked in again, and that is said ([`Editor::lost_layers`]).

use std::collections::BTreeMap;

use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, Map, MapKind, NodeKind, PayloadKind};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use super::Editor;
use crate::canvas::brush::Brush;
use crate::i18n::{tr, trf};

/// The layers chosen, by tab, each with its name as it was last seen.
#[derive(Debug, Default)]
pub(crate) struct Worked(BTreeMap<CoreKind, (LayerId, String)>);

impl Worked {
    /// The layer of `core` worked in, on the map it is of.
    pub(crate) fn within(&self, core: &CoreLayer) -> LayerId {
        self.0.get(&core.kind).map(|(id, _)| *id).filter(|id| is_layer(core, *id)).unwrap_or(core.insert_into)
    }
}

fn is_layer(core: &CoreLayer, id: LayerId) -> bool {
    core.node(id).is_some_and(|n| matches!(n.kind, NodeKind::Layer { .. }))
}

/// Whether a layer of a person's own in `core` keeps any symbol, whatever its kind: where symbols are kept at all, but for what on a Battle map
/// lies under the floors or has the rooms, where they would not be seen or found.
pub(crate) fn keeps_any_symbol(core: CoreKind) -> bool {
    match core.map_kind() {
        MapKind::Battle => matches!(core, CoreKind::BattleProps | CoreKind::BattleTerrain | CoreKind::BattleTrees),
        _ => core.accepts(PayloadKind::Instance),
    }
}

/// Whether `core` has more than one layer to work in.
pub(crate) fn several(core: &CoreLayer) -> bool {
    core.nodes.iter().filter(|n| matches!(n.kind, NodeKind::Layer { .. })).nth(1).is_some()
}

/// What `node` of `core` is called: by its own name, but the layer the tab came with, which has the tab's, is its first beside others.
pub(crate) fn layer_name(core: &CoreLayer, node: &LayerNode) -> String {
    if is_first(core, node) { tr("First layer").to_owned() } else { node.name.clone() }
}

/// Whether `node` is the layer the tab came with, beside others, and not renamed.
pub(crate) fn is_first(core: &CoreLayer, node: &LayerNode) -> bool {
    node.id == core.insert_into && node.name == core.kind.english_name() && several(core)
}

/// A layer's name as it is painted where there is little room: a long one without its middle, so two that begin alike are told apart by their
/// ends. What is read of it, and what is shown on hover, is the whole.
pub(crate) fn short(name: &str) -> String {
    /// The longest name there, in characters as they are read, an accent or a joined sign with its letter, and how many of a longer one's first and last stay.
    const LONGEST: usize = 24;
    const ENDS: [usize; 2] = [12, 11];
    let all: Vec<&str> = name.graphemes(true).collect();
    if all.len() <= LONGEST {
        return name.to_owned();
    }
    let [first, last] = [&all[..ENDS[0]], &all[all.len() - ENDS[1]..]].map(|part| part.concat());
    format!("{}…{}", first.trim_end(), last.trim_start())
}

impl Editor {
    /// The layer of `core` what is made goes into, on `map`.
    pub(crate) fn worked_on(&self, map: &Map, core: CoreKind) -> Option<LayerId> {
        map.layer(core).map(|c| self.worked.within(c))
    }

    /// As [`Editor::worked_on`], only where there are several.
    pub(crate) fn own_layer_on(&self, map: &Map, core: CoreKind) -> Option<LayerId> {
        self.worked_on(map, core).filter(|_| map.layer(core).is_some_and(several))
    }

    /// Names the layer worked in, where there are several, in `params` of a command that makes something in `core` or erases there.
    pub(crate) fn name_worked(&self, params: &mut Value, core: CoreKind) {
        if let Some(layer) = self.session.view().0.and_then(|map| self.own_layer_on(map, core)) {
            params["layer"] = json!(layer);
        }
    }

    /// The tab the symbol `slot` goes into: the open one where a layer of a person's own is worked in that keeps it, whatever its kind; else
    /// where such symbols go.
    pub(crate) fn symbol_core(&self, slot: &str, kind: MapKind) -> CoreKind {
        let active = self.active_core();
        let own = active.filter(|core| keeps_any_symbol(*core) && self.works_in_own(*core));
        own.unwrap_or_else(|| crate::panels::library::target_core(active, slot, kind))
    }

    /// The tab a mix of `slots` sprayed or filled on `tab` goes into, by the rule of a click with each ([`Editor::symbol_core`]): on a Battle
    /// map the layer of one's own worked in, else where such symbols go.
    pub(crate) fn mix_core(&self, slots: &[String], tab: CoreKind) -> CoreKind {
        let own = self.active_core().filter(|core| keeps_any_symbol(*core) && self.works_in_own(*core));
        match own {
            _ if tab.map_kind() != MapKind::Battle || slots.is_empty() => tab,
            Some(own) => own,
            None => fantasymapcraft_tools::symbol::core_of_mix(MapKind::Battle, slots.iter().map(String::as_str)),
        }
    }

    /// `said` of `count` placed in `core`, with the tab where it is not the open one.
    pub(crate) fn placed_where(&self, core: CoreKind, said: String) -> String {
        let elsewhere = core.map_kind() == MapKind::Battle && self.active_core() != Some(core);
        if elsewhere { format!("{said} {}", trf("They are on {tab}, where such symbols go.", &[("tab", tr(core.english_name()))])) } else { said }
    }

    /// Whether the layer of `core` worked in is another than the first.
    fn works_in_own(&self, core: CoreKind) -> bool {
        let layer = self.session.view().0.and_then(|map| map.layer(core));
        layer.is_some_and(|c| self.worked.within(c) != c.insert_into)
    }

    /// What of `core`'s tools goes elsewhere than into the layer worked in, said as that is chosen; `None` where all goes there.
    fn goes_elsewhere(&self, core: CoreKind) -> Option<&'static str> {
        let own = self.works_in_own(core);
        match core {
            CoreKind::BattleFloors | CoreKind::BattleWalls => {
                Some(tr("Rooms, walls and doors are of the tab, not of a layer, and symbols go to the tabs of their kinds."))
            }
            CoreKind::CityBuildings if own => Some(tr("The houses along streets and in quarters stay in its first layer.")),
            _ if own && keeps_any_symbol(core) || core.map_kind() == MapKind::World && core.accepts(PayloadKind::Instance) => None,
            _ if self.places_symbols(core) => Some(tr("Symbols go to the tabs of their kinds.")),
            _ => None,
        }
    }

    /// Whether the layer worked in is locked, itself or by what it is in.
    pub(crate) fn worked_locked(&self, core: CoreKind) -> bool {
        self.session.view().0.and_then(|map| map.layer(core)).is_some_and(|c| c.is_locked(self.worked.within(c)))
    }

    /// Whether it is hidden.
    pub(crate) fn worked_hidden(&self, core: CoreKind) -> bool {
        let layer = self.session.view().0.and_then(|map| map.layer(core));
        layer.is_some_and(|c| c.node(self.worked.within(c)).is_some_and(|node| !crate::canvas::select::shown(c, node)))
    }

    /// Why nothing is made, or rubbed out (`erase`), in the layer of `core` worked in, one of several: it is locked or hidden, itself or by
    /// what it is in. A tab with one layer goes by its tools' own words.
    pub(crate) fn worked_blocked(&self, core: CoreKind, erase: bool) -> Option<String> {
        let name = self.worked_of_several(core)?;
        let said = trf(
            match (self.worked_locked(core), self.worked_hidden(core), erase) {
                (true, _, false) => "“{name}” is locked, so nothing is made there. Unlock it in Layers, or work in another layer.",
                (true, _, true) => "“{name}” is locked, so nothing is rubbed out there. Unlock it in Layers, or work in another layer.",
                (_, true, false) => "“{name}” is hidden, so what is made there would not be seen. Show it in Layers, or work in another layer.",
                (_, true, true) => "“{name}” is hidden, so nothing is rubbed out there. Show it in Layers, or work in another layer.",
                _ => return None,
            },
            &[("name", &name)],
        );
        Some(said)
    }

    /// Whether that is so, said.
    pub(crate) fn refused_there(&mut self, core: CoreKind, erase: bool) -> bool {
        let why = self.worked_blocked(core, erase);
        let refused = why.is_some();
        if let Some(why) = why {
            self.warn(why);
        }
        refused
    }

    /// What the place things of `core` go into is called: the layer by its own name where there are several to tell it from, else the tab.
    pub(crate) fn worked_name(&self, core: CoreKind) -> String {
        self.worked_of_several(core).unwrap_or_else(|| tr(core.english_name()).to_owned())
    }

    /// Its name where there are several.
    pub(crate) fn worked_of_several(&self, core: CoreKind) -> Option<String> {
        let layer = self.session.view().0?.layer(core).filter(|c| several(c))?;
        layer.node(self.worked.within(layer)).map(|n| layer_name(layer, n))
    }

    /// What `brush`'s own Erase is called, and what it takes away here: translation keys.
    pub(crate) fn erase_words(&self, brush: Brush) -> (&'static str, &'static str) {
        let layer = self.session.view().0.and_then(|map| map.layer(brush.core()));
        crate::canvas::biome::erase_words(brush, layer.is_some_and(several))
    }

    /// Works in `id` from now on, a layer of `core`: what is said of it, or nothing where there is no other.
    pub(crate) fn work_in(&mut self, core: CoreKind, id: LayerId) -> Option<String> {
        let layer = self.session.view().0?.layer(core)?;
        let name = layer.node(id).filter(|n| matches!(n.kind, NodeKind::Layer { .. })).map(|n| layer_name(layer, n))?;
        let (alone, first) = (!several(layer), layer.insert_into == id);
        let (locked, hidden) = (layer.is_locked(id), layer.node(id).is_some_and(|n| !crate::canvas::select::shown(layer, n)));
        self.lift_pen();
        if first {
            self.worked.0.remove(&core);
        } else {
            self.worked.0.insert(core, (id, name.clone()));
        }
        if alone {
            return None;
        }
        let said = trf(
            match (locked, hidden) {
                (true, _) => "Working in “{name}” on {tab}. It is locked: unlock it to make something there.",
                (_, true) => "Working in “{name}” on {tab}. It is hidden: show it to see what you make there.",
                _ => "Working in “{name}” on {tab}: what you make goes there.",
            },
            &[("name", &name), ("tab", tr(core.english_name()))],
        );
        Some(self.goes_elsewhere(core).map_or_else(|| said.clone(), |but| format!("{said} {but}")))
    }

    /// What is said of a layer just added to `core`, which is worked in now.
    pub(crate) fn added_words(&self, core: CoreKind, name: &str, into: &str) -> String {
        let said = trf("Added “{name}” in {into}, and what you make goes there now. Type its name and press Enter.", &[("name", name), ("into", into)]);
        self.goes_elsewhere(core).map_or_else(|| said.clone(), |but| format!("{said} {but}"))
    }

    /// Lets go of the layers worked in that are gone from the map; what is said of that, `deleted` where which was is said before it.
    pub(crate) fn lost_layers(&mut self, deleted: bool) -> Option<String> {
        let map = self.session.view().0?;
        let mut said = Vec::new();
        self.worked.0.retain(|kind, (id, name)| {
            let core = map.layer(*kind);
            if let Some(node) = core.and_then(|c| c.node(*id)) {
                if node.name != *name {
                    name.clone_from(&node.name);
                }
                return true;
            }
            let first = core.and_then(|c| c.node(c.insert_into).map(|n| layer_name(c, n))).unwrap_or_else(|| tr(kind.english_name()).to_owned());
            let tab = tr(kind.english_name());
            said.push(if deleted {
                trf("What you make on {tab} goes into “{first}” again.", &[("tab", tab), ("first", &first)])
            } else {
                trf("“{name}” is gone: what you make on {tab} goes into “{first}” again.", &[("name", name), ("tab", tab), ("first", &first)])
            });
            false
        });
        (!said.is_empty()).then(|| said.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long name loses its middle between characters as they are read: no accent is parted from its letter, no joined sign taken apart, and what
    /// is short as read stays whole however many code points it has.
    #[test]
    fn names_are_cut_between_characters_as_they_are_read() {
        let accented = "e\u{301}";
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        for one in [accented, family, "\u{1f1f8}\u{1f1ea}", "ש\u{5c1}", "a"] {
            let short_as_read = one.repeat(24);
            assert_eq!(short(&short_as_read), short_as_read);
            let long = one.repeat(60);
            let cut = short(&long);
            let (first, last) = cut.split_once('…').unwrap();
            for part in [first, last] {
                assert!(!part.is_empty() && part.graphemes(true).all(|g| g == one), "{one}: {part}");
            }
            assert!(cut.graphemes(true).count() <= 24 && long.starts_with(first) && long.ends_with(last));
        }
        // Both ways of writing in one name: its own beginning and end stay.
        let mixed = format!("Ambushers {} north road", "ארבים".repeat(6));
        let cut = short(&mixed);
        assert!(cut.starts_with("Ambushers") && cut.ends_with("north road") && cut.len() < mixed.len(), "{cut}");
    }
}
