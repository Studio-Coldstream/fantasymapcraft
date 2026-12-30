//! What an action was shown for, carried from the moment it is shown to the moment it is done.
//!
//! **What is shown is what is acted on.** Some things are decided at one moment and done at a later one: a stroke of the eraser marks
//! symbols while the pen is down and takes them as it is lifted; a menu names an object and an entry is chosen after; a click waits for
//! the map's objects to be found, and a key pressed after it waits for the click. Meanwhile an undo, or another program that edits the
//! same map, may have changed it. So what is to be done carries what it was shown for, and that is looked at again as it is done:
//!
//! - [`Shown`], where the objects are known: the very objects, in the map they were seen in. One that is no longer there as it was, or that
//!   was hidden, locked or laid otherwise with its layer, a group or its fill though nothing of it changed ([`Editor::became_of`]), is not
//!   acted on.
//! - [`Moment`], where they are not known yet (a click that waits): the map, and how often it was changed by an undo, a redo, another
//!   program or an edit that failed. A later one than it was asked at calls it off. The person's own edits on their way do not: they
//!   were asked for before, and the click with them in mind.
//!
//! Where it is not certain, nothing is done, and the status line says so.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, Map, Object, Payload};

use super::Editor;
use crate::i18n::tr;

/// The map as it is at one moment: see the [module](self) docs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Moment {
    adoption: u64,
    turns: u64,
}

/// The objects an action is for, as they were when it was shown, and where they lay: see the [module](self) docs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shown {
    adoption: u64,
    objects: BTreeMap<ObjectId, (Arc<Object>, LayerId)>,
    /// The layers they lie in.
    layers: BTreeMap<LayerId, Lies>,
}

/// How a layer lies on the map, down from the core layer: whether it and each group it is in are seen and locked, how opaque and how
/// large. What is in it is seen, and may be changed, by all of these.
#[derive(Clone, Debug, PartialEq)]
struct Lies {
    core: (CoreKind, bool, bool),
    nodes: Vec<(LayerId, bool, bool, u8, Option<f64>)>,
}

impl Lies {
    fn of(core: &CoreLayer, node: &LayerNode) -> Lies {
        let mut nodes = Vec::new();
        let mut at = Some(node);
        // Parents come before children, so this ends; the bound only keeps it so.
        while let Some(n) = at.filter(|_| nodes.len() <= core.nodes.len()) {
            nodes.push((n.id, n.visible, n.locked, n.opacity, n.size_multiplier));
            at = n.parent.and_then(|p| core.node(p));
        }
        Lies { core: (core.kind, core.visible, core.locked), nodes }
    }

    fn seen(&self) -> bool {
        self.core.1 && self.nodes.iter().all(|(_, visible, _, opacity, _)| *visible && *opacity > 0)
    }

    fn locked(&self) -> bool {
        self.core.2 || self.nodes.iter().any(|(_, _, locked, ..)| *locked)
    }
}

/// What became of an object since it was shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Became {
    Gone,
    Changed,
    Hidden,
    Locked,
    /// In another layer, or in one of another size or opacity.
    Moved,
}

impl Became {
    /// Said after its name.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Became::Gone => tr("is no longer on the map"),
            Became::Changed => tr("was changed"),
            Became::Hidden => tr("was hidden"),
            Became::Locked => tr("was locked"),
            Became::Moved => tr("lies otherwise, as its layer was changed"),
        }
    }
}

impl Shown {
    pub(crate) fn len(&self) -> usize {
        self.objects.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub(crate) fn ids(&self) -> Vec<ObjectId> {
        self.objects.keys().copied().collect()
    }

    /// Puts `ids` with them, as they are on `map`; those that were not among them.
    pub(crate) fn add(&mut self, map: &Map, ids: impl IntoIterator<Item = ObjectId>) -> BTreeSet<ObjectId> {
        let new: BTreeSet<ObjectId> = ids.into_iter().filter(|id| !self.objects.contains_key(id)).collect();
        for (id, (core, node)) in places(map, &new) {
            let Some(object) = map.object(id) else { continue };
            self.objects.insert(id, (Arc::clone(object), node.id));
            self.layers.entry(node.id).or_insert_with(|| Lies::of(core, node));
        }
        new.into_iter().filter(|id| self.objects.contains_key(id)).collect()
    }

    /// Those of them that are not on `map` as they were, and what became of each: one pass over the map's layers, however many they are.
    fn became(&self, map: &Map) -> BTreeMap<ObjectId, Became> {
        let now = places(map, &self.objects.keys().copied().collect());
        let mut lies: BTreeMap<LayerId, Lies> = BTreeMap::new();
        let of = |(id, (was, layer)): (&ObjectId, &(Arc<Object>, LayerId))| {
            let Some((object, (core, node))) = map.object(*id).zip(now.get(id)) else { return Some((*id, Became::Gone)) };
            let same = Arc::ptr_eq(object, was) || object == was;
            let fill = |o: &Object| if let Payload::Instance { area: Some((fill, _)), .. } = o.payload() { map.object(*fill) } else { None };
            // A symbol of a fill is seen and locked as the fill is.
            let hidden = fill(object).is_some_and(|f| matches!(f.payload(), Payload::FillArea(f) if f.hidden));
            let (before, after) = (self.layers.get(layer), lies.entry(node.id).or_insert_with(|| Lies::of(core, node)));
            let (seen, locked) = (before.is_some_and(Lies::seen), before.is_some_and(Lies::locked) || was.locked());
            let became = if seen && !after.seen() || hidden {
                Became::Hidden
            } else if !locked && (after.locked() || object.locked() || fill(object).is_some_and(|f| f.locked())) {
                Became::Locked
            } else if !same {
                Became::Changed
            } else if before != Some(after) {
                Became::Moved
            } else {
                return None;
            };
            Some((*id, became))
        };
        self.objects.iter().filter_map(of).collect()
    }

    /// Lets go of those that are no longer on `map` as they were; which.
    pub(crate) fn let_go_changed(&mut self, map: &Map) -> BTreeSet<ObjectId> {
        let gone: BTreeSet<ObjectId> = self.became(map).into_keys().collect();
        self.objects.retain(|id, _| !gone.contains(id));
        gone
    }
}

/// The core layer and the user layer each of `ids` is in.
fn places<'a>(map: &'a Map, ids: &BTreeSet<ObjectId>) -> BTreeMap<ObjectId, (&'a CoreLayer, &'a LayerNode)> {
    let mut found = BTreeMap::new();
    for core in map.layers() {
        for node in &core.nodes {
            if found.len() == ids.len() {
                return found;
            }
            found.extend(node.objects().iter().filter(|id| ids.contains(id)).map(|id| (*id, (core, node))));
        }
    }
    found
}

impl Editor {
    /// The map as it is now.
    pub(crate) fn moment(&self) -> Moment {
        Moment { adoption: self.adoptions, turns: self.turns }
    }

    /// `ids` as they are shown on `map`, the one an action is offered on.
    pub(crate) fn shown_on(&self, map: &Map, ids: impl IntoIterator<Item = ObjectId>) -> Shown {
        let mut shown = Shown { adoption: self.adoptions, ..Shown::default() };
        shown.add(map, ids);
        shown
    }

    /// Whether the map open is the one `shown` was seen in.
    pub(crate) fn is_map_shown(&self, shown: &Shown) -> bool {
        shown.adoption == self.adoptions && self.session.map().is_some()
    }

    /// Why what `shown` was shown for is not to be done: what became of the first of its objects that is not as it was, still seen, still
    /// free to change and in the same place, with the edits still on their way.
    pub(crate) fn became_of(&self, shown: &Shown) -> Option<Became> {
        if !self.is_map_shown(shown) {
            return Some(Became::Gone);
        }
        self.session.view().0.map_or(Some(Became::Gone), |map| shown.became(map).into_values().next())
    }
}
