//! User layers and groups composed at their opacity (R5 LO1; E1.4, N-S-06).
//!
//! A user layer or group below full opacity is drawn as one [`Item::Group`] (`object: None`) at
//! its opacity, holding what its objects draw: inside it the objects composite with each other at
//! full strength, and the composed layer is then faded as a whole, so overlapping objects in a
//! half-opaque layer do not show through each other. A layer inside a translucent group is a group
//! inside the group's, so opacities multiply down the layer tree. A fully opaque node adds no
//! group, so a map whose user layers and groups are all opaque draws the list it drew before. A
//! node at 0 %, or inside a group at 0 %, draws nothing, as a hidden one does (`build.rs`); it is
//! not hidden (visibility stays its own flag) and is not reported. The paper sheet and the core
//! layers themselves are always opaque.
//!
//! **Order.** The layer tree is flat (`doc::layer`) and drawn in list order. What is in a group follows
//! it directly in every map an edit leaves or a file gives (`Map::check_groups`, #175), so a translucent
//! group is composed once, whole.
//!
//! **Inside a composed group** its route casings and label halos are placed as a core layer places
//! its own ([`compose`]): the casings of its routes under its routes' fills, its halos under its
//! labels. Its water lines are not in it: they go to the bottom of the core group with every other
//! water line, under all its land, in a group of their own at the same opacity (nested as the
//! layer is), so fading a layer to 99 % does not lift its ripples over the opaque land below it.
//!
//! **Shadows of trees** (D338; `build/instances.rs`). What the symbols of a Battle map's Trees layer cast lies as a water line does at the
//! bottom of the core group, under all its crowns. Those of one user layer are one shape at the strength of one shadow: where two fall on the
//! same ground it is no darker ([`one_shadow`], as each user layer ends). Those of two layers are two, each faded as its layer is. In another
//! layer trees lie among painted rock, rugs and tables: there their one shape lies directly beneath the first of them in the user layer, over what
//! comes before that, and is part of what the layer draws; nothing else of the layer changes.

use std::collections::BTreeMap;

use fantasymapcraft_doc::layer::{FULL_OPACITY, MAX_GROUP_DEPTH};
use fantasymapcraft_doc::{CoreLayer, LayerId};

use super::plumbing::{Layer, Notes};
use crate::list::{Item, Opacity};
use crate::{DeriveError, Work};

/// What one scope of a core layer collects as its objects are drawn: the core layer's own, or one
/// translucent user layer's or group's.
#[derive(Default)]
struct Scope {
    items: Vec<Item>,
    lines: Vec<Item>,
    casings: Vec<Item>,
    casings_at: Option<usize>,
    halos: Vec<Item>,
    halos_at: Option<usize>,
}

impl Scope {
    /// The scope `lay` is drawing into, leaving it empty.
    fn take(lay: &mut Layer) -> Scope {
        Scope {
            items: std::mem::take(&mut lay.items),
            lines: std::mem::take(&mut lay.lines),
            casings: std::mem::take(&mut lay.casings),
            casings_at: lay.casings_at.take(),
            halos: std::mem::take(&mut lay.halos),
            halos_at: lay.halos_at.take(),
        }
    }

    /// Makes `lay` draw into this scope again.
    fn put(self, lay: &mut Layer) {
        let Scope { items, lines, casings, casings_at, halos, halos_at } = self;
        (lay.items, lay.lines, lay.casings, lay.casings_at, lay.halos, lay.halos_at) = (items, lines, casings, casings_at, halos, halos_at);
    }
}

/// The items of the scope `lay` is drawing into, in order, leaving it empty: the casings where its
/// first route is and the halos where its first label is (so every casing lies below every route's
/// fill and every halo below every label's glyphs), and its water lines at the bottom.
pub(super) fn compose(lay: &mut Layer) -> Vec<Item> {
    let Scope { mut items, mut lines, casings, casings_at, halos, halos_at } = Scope::take(lay);
    // The later position first, so the earlier stays where it was.
    let mut below = [(casings_at.unwrap_or(0), casings), (halos_at.unwrap_or(0), halos)];
    below.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, under) in below {
        let at = at.min(items.len());
        items.splice(at..at, under);
    }
    if !lines.is_empty() {
        lines.append(&mut items);
        items = lines;
    }
    items
}

/// The shadows cast by the trees of one user layer, those of `lay`'s lines from the one at `from` on, each its symbol's group at
/// the strength it is drawn at: as one group for each strength there is, in it at full strength. They stay among the lines, at the bottom of
/// the core layer, or go beneath the item at `beneath`, one of this user layer's, whose first tree is there.
pub(super) fn one_shadow(lay: &mut Layer, from: usize, beneath: Option<usize>) {
    let layer = lay.kind;
    let cast = lay.lines.split_off(from.min(lay.lines.len()));
    let mut out: Vec<Item> = Vec::new();
    for mut item in cast {
        let Item::Group { opacity: own, .. } = &mut item else { continue };
        let strength = std::mem::replace(own, Opacity::OPAQUE);
        let same = out.iter_mut().find_map(|g| match g {
            Item::Group { opacity, items, .. } if *opacity == strength => Some(items),
            _ => None,
        });
        match same {
            Some(items) => items.push(item),
            None => out.push(Item::Group { layer, object: None, consequence: false, opacity: strength, clip: None, items: vec![item] }),
        }
    }
    let Some(at) = beneath.map(|at| at.min(lay.items.len())) else {
        lay.lines.append(&mut out);
        return;
    };
    for under in [&mut lay.casings_at, &mut lay.halos_at].into_iter().flatten().filter(|under| **under >= at) {
        *under = under.saturating_add(out.len());
    }
    lay.items.splice(at..at, out);
}

/// One core layer's translucent user layers and groups as its nodes are drawn.
pub(super) struct Composer {
    /// Each node's parent and opacity.
    tree: BTreeMap<LayerId, (Option<LayerId>, u8)>,
    /// The translucent nodes open now, outermost first: each with its opacity and the scope it
    /// was opened over.
    open: Vec<(LayerId, Opacity, Scope)>,
}

impl Composer {
    pub(super) fn new(core: &CoreLayer) -> Composer {
        Composer { tree: core.nodes.iter().map(|n| (n.id, (n.parent, n.opacity))).collect(), open: Vec::new() }
    }

    /// The translucent nodes `node` is in, itself included, outermost first, with their opacity.
    fn chain(&self, node: LayerId) -> Result<Vec<(LayerId, Opacity)>, DeriveError> {
        let mut chain = Vec::new();
        let mut at = Some(node);
        // A user layer is inside at most MAX_GROUP_DEPTH groups (doc checks it); the bound only
        // keeps the walk obviously finite.
        for _ in 0..=MAX_GROUP_DEPTH {
            let Some(id) = at else { break };
            let Some(&(parent, percent)) = self.tree.get(&id) else { break };
            if percent < FULL_OPACITY {
                chain.push((id, Opacity::new(f64::from(percent) / f64::from(FULL_OPACITY))?));
            }
            at = parent;
        }
        chain.reverse();
        Ok(chain)
    }

    /// Draws into user layer `node` from here on: closes the translucent nodes it is not in and
    /// opens those it is in that are not open yet.
    pub(super) fn enter(&mut self, node: LayerId, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
        let chain = self.chain(node)?;
        let keep = self.open.iter().zip(&chain).take_while(|((a, ..), (b, _))| a == b).count();
        while self.open.len() > keep {
            self.close(notes, lay, work)?;
        }
        for &(id, opacity) in chain.iter().skip(keep) {
            self.open.push((id, opacity, Scope::take(lay)));
        }
        Ok(())
    }

    /// Closes every translucent node still open.
    pub(super) fn finish(mut self, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
        while !self.open.is_empty() {
            self.close(notes, lay, work)?;
        }
        Ok(())
    }

    /// Composes the innermost open node into one group at its opacity, in the scope it was opened
    /// over; nothing when it drew nothing. Its water lines go into that scope's water lines, as a
    /// group of their own at its opacity, so they stay under the land of the layers below it.
    fn close(&mut self, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>) -> Result<(), DeriveError> {
        let Some((_, opacity, outer)) = self.open.pop() else { return Ok(()) };
        let lines = std::mem::take(&mut lay.lines);
        let items = compose(lay);
        outer.put(lay);
        if !lines.is_empty() {
            notes.count_items(1, work)?;
            lay.lines.push(Item::Group { layer: lay.kind, object: None, consequence: false, opacity, clip: None, items: lines });
        }
        if items.is_empty() {
            return Ok(());
        }
        notes.count_items(1, work)?;
        lay.items.push(Item::Group { layer: lay.kind, object: None, consequence: false, opacity, clip: None, items });
        Ok(())
    }
}
