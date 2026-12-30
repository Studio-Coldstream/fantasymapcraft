//! Where an object is on the map, for the object commands' `bounds`: of a symbol, a name and what finishes the map (its title,
//! key and scale bar) the box round what is drawn, which only a drawing knows; of anything else the box round what it stores
//! (its outline, or its steps, without the width a line is drawn with).
//!
//! What is drawn is read from a display list of each core layer that holds such an object, one after the other, everything else
//! of the map put aside: a list of a map's names draws no coast and no paper. One that is not drawn (a hidden layer, no fonts) has no bounds.
//!
//! **Memory.** A query makes these lists within the memory its session has free ([`Tx::drawing_budget`]). A command that edits and
//! tells where one thing went makes one for that alone, near it, within the usual budget.
//!
//! **Not worked out** is another answer than not drawn: where a layer's list was refused, its objects are told as unknown and
//! why ([`Boxes::unknown`]), and the other layers' have their bounds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{
    Budget, DeriveError, DisplayList, InOrder, Item, LeaveOut, Lod, Notice, Partition, SymbolDef, View, Work, build_display_list_leaving_out,
};
use fantasymapcraft_doc::{CoreKind, Decoration, LayerTarget, Map, Object, Payload};
use fantasymapcraft_engine::{NO_ROOM, ToolError, Tx};
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::interact::select::{Inputs, MAX_TOLERANCE_MU, payload_extent};

/// The boxes round what some objects draw.
#[derive(Default)]
pub(crate) struct Boxes {
    found: BTreeMap<ObjectId, GridRect>,
    /// The objects whose layer could not be drawn, and why.
    unknown: BTreeMap<ObjectId, Message>,
    /// Those not drawn as they are, for the pack or the letters they are of are not here: a stand-in is seen in their place.
    stand_ins: BTreeSet<ObjectId>,
    /// See [`Boxes::of_borders`].
    borders: Vec<Message>,
}

/// Whether only a drawing knows how large `object` is.
fn is_drawn(object: &Object) -> bool {
    match object.payload() {
        Payload::Instance { placement, .. } => !placement.tombstone,
        Payload::Label(_) => true,
        Payload::Decoration(d) => !matches!(d, Decoration::Frame(_)),
        _ => false,
    }
}

impl Boxes {
    /// Those of `objects`, by the core layer each is in. Only a cancelled drawing is an error.
    pub(crate) fn of<'m>(tx: &Tx<'_>, map: &'m Map, objects: impl Iterator<Item = (CoreKind, &'m Arc<Object>)>) -> Result<Boxes, ToolError> {
        Boxes::in_room(tx, map, objects, None)
    }

    /// As [`Boxes::of`], each layer's list held to `room` bytes, if given: one that needs more is [`Boxes::unknown`].
    pub(crate) fn in_room<'m>(
        tx: &Tx<'_>,
        map: &'m Map,
        objects: impl Iterator<Item = (CoreKind, &'m Arc<Object>)>,
        room: Option<u64>,
    ) -> Result<Boxes, ToolError> {
        let mut layers: BTreeMap<CoreKind, (GridRect, BTreeSet<ObjectId>)> = BTreeMap::new();
        for (core, object) in objects.filter(|(_, o)| is_drawn(o)) {
            let Some(at) = payload_extent(object.payload()) else { continue };
            // A name may be drawn some way off its anchor.
            let off = if let Payload::Label(l) = object.payload() { l.overrides.offset_mu.abs() } else { 0.0 };
            let at = grown(at, off + MAX_TOLERANCE_MU);
            let (reach, wanted) = layers.entry(core).or_insert_with(|| (at, BTreeSet::new()));
            *reach = reach.union(at);
            wanted.insert(object.id());
        }
        let mut boxes = Boxes::default();
        if layers.is_empty() {
            return Ok(boxes);
        }
        let (inputs, budget) = (Inputs::of_tx(tx), tx.drawing_budget());
        for (core, (reach, wanted)) in layers {
            let built = budget.clone().and_then(|budget| {
                let inputs = inputs.as_ref().map_err(Clone::clone)?;
                let only = alone(map, core)?;
                let view = View { id: inputs.view, map: &only, packs: inputs.packs, fonts: inputs.fonts, workers: &InOrder };
                let work = Work::new(budget, tx.cancel(), tx.progress());
                let mut work = if let Some(room) = room { work.in_room(room) } else { work };
                build_display_list_leaving_out(view, inputs.look(), LeaveOut::PICKING, Lod::FULL, reach, &Partition::none(), &mut work).map_err(|e| match e {
                    DeriveError::Cancelled => ToolError::Cancelled,
                    DeriveError::OutOfRoom { .. } => ToolError::Failed(Message::new(NO_ROOM)),
                    DeriveError::OverBudget { .. } if budget < Budget::default() => ToolError::Failed(Message::new(NO_ROOM)),
                    e => ToolError::from_explain(&e),
                })
            });
            match built {
                Ok(built) => {
                    boxes.read(&built.list, built.list.items(), None, (map, &wanted), &mut BTreeMap::new());
                    // Which names are in plain letters for want of their pack the list does not say: any of them may be.
                    let plain = built.notices.iter().any(|n| matches!(n, Notice::PackNotHere { names, .. } if *names > 0));
                    let is_name = |id: &ObjectId| map.object(*id).is_some_and(|o| matches!(o.payload(), Payload::Label(_)));
                    let names = wanted.iter().copied().filter(|id| plain && is_name(id));
                    boxes.stand_ins.extend(names);
                    let of_a_border = built.notices.iter().filter(|n| {
                        matches!(
                            n,
                            Notice::MissingTitleBorder { .. }
                                | Notice::TitleBorderTooMuch { .. }
                                | Notice::PackNotHere { border: true, .. }
                                | Notice::OtherPackVersion { .. }
                        )
                    });
                    boxes.borders.extend(of_a_border.map(Notice::message));
                }
                Err(ToolError::Cancelled) => return Err(ToolError::Cancelled),
                Err(e) => boxes.unknown.extend(wanted.into_iter().map(|id| (id, e.message()))),
            }
        }
        Ok(boxes)
    }

    fn read(&mut self, list: &DisplayList, items: &[Item], owner: Option<ObjectId>, of: (&Map, &BTreeSet<ObjectId>), art: &mut BTreeMap<usize, GridRect>) {
        let mut last = None;
        for item in items {
            // Of a symbol drawn in pieces, all at one place, the first is the whole.
            if item.clips_as_one() {
                continue;
            }
            if let Item::Instance { xform, .. } = item {
                if last == Some(*xform) {
                    continue;
                }
                last = Some(*xform);
            }
            let mark = match item {
                Item::Group { consequence: true, .. } => continue,
                Item::Group { object, items, .. } => {
                    self.read(list, items, object.or(owner), of, art);
                    continue;
                }
                _ if !owner.is_some_and(|o| of.1.contains(&o)) => continue,
                Item::Glyphs { run } => run.ink().bounds(),
                // A name is its letters, without its halo and its pointer line.
                Item::Path { .. } if owner.and_then(|o| of.0.object(o)).is_some_and(|o| matches!(o.payload(), Payload::Label(_))) => None,
                Item::Path { geom, .. } => geom.bounds(),
                Item::Instance { symbol, xform, .. } => list.defs().symbol(*symbol).map(|def| {
                    let part = *art.entry(symbol.index()).or_insert_with(|| match def {
                        SymbolDef::Art(s) => crate::symbol_list::drawn_box(s),
                        SymbolDef::Placeholder(p) => GridRect::new(GridPoint::new(0, 0), p.size()),
                    });
                    turned(part, xform)
                }),
            };
            if let (Item::Instance { symbol, .. }, Some(owner)) = (item, owner)
                && matches!(list.defs().symbol(*symbol), Some(SymbolDef::Placeholder(_)))
            {
                self.stand_ins.insert(owner);
            }
            if let (Some(mark), Some(owner)) = (mark, owner) {
                self.found.entry(owner).and_modify(|b| *b = b.union(mark)).or_insert(mark);
            }
        }
    }

    /// Whether something else is drawn in the place of `object`, whose pack or letters are not here: how large it is is not known.
    pub(crate) fn is_stand_in(&self, object: ObjectId) -> bool {
        self.stand_ins.contains(&object)
    }

    /// What there is to say of a title box whose border is of a pack: that another is drawn in its place, or that it is of another version.
    pub(crate) fn of_borders(&self) -> &[Message] {
        &self.borders
    }

    /// Why where `object` is could not be worked out.
    pub(crate) fn unknown(&self, object: ObjectId) -> Option<&Message> {
        self.unknown.get(&object)
    }

    /// What a query says of all it could not work out, each reason once.
    pub(crate) fn notices(&self) -> Vec<Message> {
        let mut why: Vec<(String, u64)> = Vec::new();
        for said in self.unknown.values().map(Message::english) {
            match why.iter_mut().find(|(w, _)| *w == said) {
                Some((_, n)) => *n += 1,
                None => why.push((said, 1)),
            }
        }
        let of = |(why, n): (String, u64)| {
            Message::plural(
                "Where {n} object is on the map could not be worked out: {why}",
                "Where {n} objects are on the map could not be worked out: {why}",
                n,
            )
            .with("why", Arg::Literal(why))
        };
        why.into_iter().map(of).collect()
    }

    /// Where `object` of `map` is; `None` when it is not drawn, or that is [`Boxes::unknown`].
    pub(crate) fn bounds(&self, map: &Map, object: &Object) -> Option<GridRect> {
        match object.payload() {
            Payload::Instance { placement, .. } if placement.tombstone => None,
            Payload::Decoration(Decoration::Frame(f)) => Some(grown(map.meta().extent, -f.inset_mu)),
            _ if is_drawn(object) => self.found.get(&object.id()).copied(),
            payload => payload_extent(payload),
        }
    }
}

/// `map` with nothing shown but the core layer `core`, and no paper.
fn alone(map: &Map, core: CoreKind) -> Result<Map, ToolError> {
    let mut only = map.with_paper(None).map_err(|e| ToolError::from_explain(&e))?;
    for other in map.layers().iter().filter(|c| c.visible && c.kind != core) {
        only = only.with_visible(LayerTarget::Core(other.kind), false).map_err(|e| ToolError::from_explain(&e))?;
    }
    Ok(only)
}

pub(crate) fn grown(r: GridRect, mu: f64) -> GridRect {
    let by = Quanta((mu * QUANTA_PER_MU as f64).round() as i64).0;
    let (lo, hi) = (r.min(), r.max());
    GridRect::new(
        GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)),
        GridPoint::new(hi.x.saturating_add(by).max(lo.x), hi.y.saturating_add(by).max(lo.y)),
    )
}

/// The box round `part` of a symbol's own box as `xform` puts it on the map.
fn turned(part: GridRect, xform: &fantasymapcraft_derive::Xform) -> GridRect {
    let (lo, hi) = (part.min(), part.max());
    let corners = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|(x, y)| xform.apply(x as f64, y as f64));
    let least = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::INFINITY, f64::min).floor() as i64;
    let most = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
    GridRect::new(GridPoint::new(least(0), least(1)), GridPoint::new(most(0), most(1)))
}
