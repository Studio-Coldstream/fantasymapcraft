//! What of a map is not drawn as it was made because a pack it names is not here (D328): neither its very content nor another
//! version that may speak for it (`build/looks.rs`).
//!
//! No other pack draws in its place. A symbol picked from it by its drawing is a marked placeholder, and so is one by a slot
//! that no pack asked before it has: whether it had that slot nobody can know. A name whose text style is so missing is in the
//! program's own plain letters; a title box whose border is of it has the one stored beside that. The list says it once for each such pack ([`Notice::PackNotHere`]).
//!
//! **Over the whole map**, whatever part of it the list draws and whatever it leaves out ([`super::LeaveOut`]): a canvas draws a
//! map in many lists and tells each notice once, and a part that looks as it was made says nothing of the rest. Hidden layers
//! are not counted. The walk is made only for a map that names a pack that is not here.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_doc::{Decoration, PackRef, Payload, RefId, SymbolChoice};

use super::instances::Resolver;
use super::plumbing::{Cx, mode_of};
use super::{Content, Notice, finish, labels, looks, wall_plans};
use crate::{DeriveError, Work};

/// What is wanted of one pack that is not here.
#[derive(Default)]
struct Wanted {
    symbols: u64,
    of: BTreeSet<String>,
    names: u64,
    border: bool,
}

impl Wanted {
    fn symbol(&mut self, of: &RefId, n: u64) {
        self.symbols = self.symbols.saturating_add(n);
        if !self.of.contains(of.as_str()) {
            self.of.insert(of.as_str().to_owned());
        }
    }
}

/// What the packs that end the asking for symbols and for letters are wanted for, with which slots and text styles those before
/// them have not.
struct Gap<'c, 'a, 'b> {
    cx: &'c Cx<'a, 'b>,
    slots: BTreeMap<RefId, bool>,
    styles: BTreeMap<RefId, bool>,
    wanted: Wanted,
}

impl Gap<'_, '_, '_> {
    /// `n` symbols by the slot `slot`.
    fn slot(&mut self, resolver: &mut Resolver, slot: &RefId, n: u64, work: &mut Work<'_>) -> Result<(), DeriveError> {
        if self.cx.symbols.gap.is_none() {
            return Ok(());
        }
        let missing = match self.slots.get(slot) {
            Some(missing) => *missing,
            None => {
                let found = resolver.variants(self.cx.packs, mode_of(self.cx.map.kind()), slot, work)?;
                *self.slots.entry(slot.clone()).or_insert(found.is_none())
            }
        };
        if missing {
            self.wanted.symbol(slot, n);
        }
        Ok(())
    }

    /// A name, or something else set in letters, in the text style `style`.
    fn name(&mut self, style: &RefId) {
        let missing = match self.styles.get(style) {
            Some(missing) => *missing,
            None => *self.styles.entry(style.clone()).or_insert(labels::wants_a_pack(self.cx, style.as_str())),
        };
        if missing {
            self.wanted.names = self.wanted.names.saturating_add(1);
        }
    }
}

/// [`Notice::PackNotHere`] for each pack that is not here and that something shown on the map is wanted from. `boxed`: the list
/// has a placeholder for want of a pack.
pub(super) fn notices(cx: &Cx<'_, '_>, resolver: &mut Resolver, boxed: bool, work: &mut Work<'_>) -> Result<Vec<Notice>, DeriveError> {
    let map = cx.map;
    if cx.symbols.gap.is_none() && cx.texts.gap.is_none() && !boxed && map.packs().iter().all(|r| looks::stood_for(cx.packs, r)) {
        return Ok(Vec::new());
    }
    let mut gap = Gap { cx, slots: BTreeMap::new(), styles: BTreeMap::new(), wanted: Wanted::default() };
    let mut picked: BTreeMap<PackKeyed, Wanted> = BTreeMap::new();
    for core in map.layers().iter().filter(|c| c.visible) {
        let mut hidden = BTreeSet::new();
        for node in &core.nodes {
            // As the list's own walk has it: parents come before their children.
            if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(node.id);
                continue;
            }
            for &id in node.objects() {
                work.spend(1)?;
                match map.object(id).map(|o| o.payload()) {
                    Some(instance @ Payload::Instance { choice, .. }) if super::draws(map, &super::LeaveOut::NOTHING, id, instance) => match choice {
                        SymbolChoice::Slot { slot, .. } => gap.slot(resolver, slot, 1, work)?,
                        SymbolChoice::Pinned { pack, symbol } if !looks::stood_for(cx.packs, pack) => {
                            picked.entry(keyed(&pack.id, Some(pack))).or_default().symbol(symbol, 1);
                        }
                        SymbolChoice::Pinned { .. } => {}
                    },
                    Some(Payload::Label(label)) => gap.name(&label.style),
                    Some(Payload::Decoration(Decoration::ScaleBar(bar))) => gap.name(&bar.style),
                    Some(Payload::Decoration(Decoration::PlaceKey(key))) => gap.name(&key.style),
                    Some(Payload::Decoration(Decoration::Title(title))) => {
                        gap.name(&title.style);
                        let of = title.drawn_as.as_ref().and_then(|item| map.packs().iter().find(|r| r.id == item.pack));
                        if let Some(pack) = of.filter(|r| !looks::stood_for(cx.packs, r)) {
                            picked.entry(keyed(&pack.id, Some(pack))).or_default().border = true;
                        }
                    }
                    Some(Payload::Decoration(Decoration::Frame(frame))) => {
                        if let Some(corners) = frame.corners.as_ref().filter(|_| finish::is_drawn(map, frame)) {
                            gap.slot(resolver, &corners.slot, 4, work)?;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if cx.symbols.gap.is_some() {
        for slot in wall_plans::opening_slots(cx) {
            work.spend(1)?;
            if let Ok(slot) = RefId::new(slot) {
                gap.slot(resolver, &slot, 1, work)?;
            }
        }
    }
    let wanted = std::mem::take(&mut gap.wanted);
    if let Some(gap) = &cx.symbols.gap {
        let all = picked.entry(keyed(&gap.id, gap.listed.as_ref())).or_default();
        all.symbols = all.symbols.saturating_add(wanted.symbols);
        all.of.extend(wanted.of);
    }
    if let Some(gap) = &cx.texts.gap {
        picked.entry(keyed(&gap.id, gap.listed.as_ref())).or_default().names = wanted.names;
    }
    let told = picked.into_iter().filter(|(_, w)| w.symbols > 0 || w.names > 0 || w.border).map(|((id, version), w)| Notice::PackNotHere {
        copy: cx
            .packs
            .iter()
            .map(|p| (p.manifest(), Content::of(p)))
            .any(|(m, here)| m.id.as_str() == id.as_str() && version.is_some_and(|named| named.version == here.version && named != here)),
        name: super::looks::name_of(map, &id).map(str::to_owned),
        pack: id.as_str().to_owned(),
        version,
        symbols: w.symbols,
        of: w.of.into_iter().collect(),
        names: w.names,
        border: w.border,
    });
    Ok(told.collect())
}

/// A pack the map names, by its id and the content named.
type PackKeyed = (RefId, Option<Content>);

fn keyed(id: &RefId, named: Option<&PackRef>) -> PackKeyed {
    (id.clone(), named.map(Content::of_ref))
}
