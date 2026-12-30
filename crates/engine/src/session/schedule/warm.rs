//! The warm look (#592 step 2): with wet tails on, the look of the land the last stroke painted is
//! asked for as soon as that stroke commits, so the next stroke on it is handed its edge and stays
//! local.
//!
//! **Why at the commit.** The bulk lane derives that look when the stroke's stored result is in,
//! just before the commit; but a published final is still held then, and on a large coast the look
//! does not fit beside it ([`super::LaneCounts::looks_unfit_beside_finals`]). The commit releases the
//! final. A host takes no bulk work with nothing pending or the pen down, so without this request
//! the look would stay missing until after the next stroke.
//!
//! **The job.** [`Session::take_warm_look`] takes a batch of the bulk lane whose one job is that
//! look, also while the pen is down; no other bulk work moves with it, and its finish leaves the
//! overload ladder where it is (`Session::end_warm`): it looked at no mandatory work. It waits while
//! other work comes first:
//! - with the pen up, while a stored result is waited for (the ordinary bulk take computes it, and
//!   the look after it); at any time, while a pending stroke paints that land;
//! - while the open land stroke, or a sealed stroke's final, has a local run or paints another land:
//!   the look's reservation would take its room, and would not help it;
//! - while it does not fit ([`Short`]): it evicts no pinned look, no look the host asked for with
//!   [`Session::request_looks`] and no open edge.
//!
//! **While it does not fit** no frame pays a pick for it. What it needs is kept, and the room is read
//! again only once something that room is made of changed ([`RoomRead`]: what cannot be evicted, the
//! reservations, the allowance, the host's demand, the looks held, the pins and the kept index); it
//! is picked again once the room takes it, or once its needs may be others ([`Reads`]: the view, the
//! brush inputs, the level of detail, the look drawn in, whether coasts are treated, its stale look).
//! The pick and that reading are one calculation (`Session::warm_room`), so they agree. Tail batches
//! coming and going only have the room read again.
//!
//! **A stroke begun meanwhile** whose whole run does not fit is not paused or left unmade while the
//! look is out: its open revision is skipped and its final waits ([`Session::look_on_its_way`]), and
//! both are local once the look is home.
//!
//! The request ends when a look of that land is published, refused ones included: one evicted
//! afterwards is not asked for again before the next commit, so nothing cycles.

use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{Object, PaintedKind, Payload};

use super::finals::FinalState;
use super::lanes::Lent;
use super::pins::{Pinned, Spare};
use super::{BrushInputs, Drawing, Lane, ObjectLook, OpenLand, Session, State, StyleInputs, WorkBatch, current};
use crate::session::{Pending, Phase, Staged};
use crate::tx::TxState;

/// The look asked for.
#[derive(Clone, Debug)]
pub(super) struct Warm {
    object: ObjectId,
    /// Why its last pick took nothing, when that was for room.
    short: Option<Short>,
}

/// A pick that found the room short: what the look needed, and what that and the room were read from.
#[derive(Clone, Debug)]
struct Short {
    needs: WarmNeeds,
    /// `None` until the take that picked has ended.
    read: Option<(Reads, RoomRead)>,
}

/// What a warm look needs whatever the room ([`Session::warm_room`] fits it): without a coast
/// treatment, beside its stale look and with that look given up; and with one to derive, what it
/// needs beside its stale look less the treatment replaced, and what its own treatment asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WarmNeeds {
    pub stale: u64,
    pub fresh: u64,
    pub coast: Option<(u64, u64)>,
}

/// How a warm look is admitted: what it reserves, whether its stale look stays, its treatment, and
/// what its admission evicts nothing of.
pub(super) struct WarmPlan {
    pub need: u64,
    pub stays: bool,
    pub coast: WarmCoast,
    pub spare: Spare,
}

/// A warm look's coast treatment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WarmCoast {
    /// As its style has it: none to derive.
    AsStyled,
    /// Derived in this room.
    Room(u64),
    /// Left out: no more room than when it was left out before.
    Left,
}

/// Everything the needs are read from but the room: what `Session::pick` reads for a warm look before
/// [`Session::warm_room`]. (The ladder is not read: a warm look is drawn in full.)
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reads {
    /// The object, its layer, and the map's limits, smallest feature and seed.
    view: ViewId,
    /// The packs and pins its recipes are resolved from.
    brushes: BrushInputs,
    lod: u64,
    /// The styles the map is drawn in.
    styles: StyleInputs,
    treatments: bool,
    /// Its stale look, by when it was published, and whether a local attempt from it made nothing.
    stale: (Option<u64>, bool),
}

/// What the room is read from ([`Session::warm_room`] over `Session::room`), cheap to read each frame.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RoomRead {
    /// What cannot be evicted (the open stroke, the pending ones, the finals).
    mandatory: u64,
    /// What the batches out reserved, and the mandatory part.
    reserved: (u64, u64),
    allowance: u64,
    /// The host's demand ([`Session::request_looks`]).
    demand: u64,
    /// The looks held, derived and evicted so far (and with them the treatments left out for room).
    looks: (usize, u64, u64),
    /// The kept cell index and the prefix checkpoints.
    kept: (Option<(ObjectId, u64)>, u64),
    /// What pending and open strokes pin.
    pins: Vec<Pinned>,
}

impl State {
    /// `look` is published: the request for it is met, unless it was drawn smooth (no edge).
    pub(super) fn warmed(&mut self, look: &ObjectLook) {
        if self.warm.as_ref().is_some_and(|w| w.object == look.object.id()) && !matches!(look.drawing, Drawing::Smooth { .. }) {
            self.warm = None;
        }
    }

    /// Whether `id`'s coast treatment, asking for `asked`, was left out before in no less room than
    /// `room` ([`State::coast_past_room`]): not tried again in it.
    pub(super) fn past_room(&self, id: ObjectId, room: u64, asked: u64) -> bool {
        self.coast_past_room.get(&id).is_some_and(|&(before, then)| room <= before && asked >= then)
    }

    /// The pick of the look asked for found the room short of `needs`.
    pub(super) fn warm_short(&mut self, needs: WarmNeeds) {
        if let Some(w) = self.warm.as_mut() {
            w.short = Some(Short { needs, read: None });
        }
    }
}

impl Session {
    /// Asks for the look of the land stroke `p` painted, just committed as `staged` (its ids re-keyed),
    /// in place of the last one asked for: the object the stroke reports, a new one's too, whatever
    /// became of its final. Nothing with wet tails off, for any other edit, or for anything but a land.
    pub(in crate::session) fn ask_warm_look(&mut self, p: &Pending, staged: &Staged) {
        if !self.work.wet_tails || p.input.stroke.is_none() {
            return;
        }
        let land = |o: &Arc<Object>| matches!(o.payload(), Payload::Painted { kind: PaintedKind::Region, painted } if !painted.entries.is_empty());
        let painted = staged.reported.iter().find(|(name, _)| *name == "object").map(|(_, id)| *id);
        if let Some(object) = painted.filter(|id| self.committed.as_ref().and_then(|m| m.object(*id)).is_some_and(land)) {
            self.work.warm = Some(Warm { object, short: None });
        }
    }

    /// Whether `object` has a look a warm job would not better: made of it as it stands with the
    /// brushes resolved now, drawn at this level of detail (without its water line too, when that
    /// was refused: its edge is there, #609), or refused (tried again only once the object changes).
    pub(super) fn warm_satisfied(&self, object: &Arc<Object>, inputs: BrushInputs) -> bool {
        let styles = self.style_inputs();
        self.work.looks.get(&object.id()).is_some_and(|look| {
            current(look, object)
                && look.brushes == inputs
                && look.styles == styles
                && match &look.drawing {
                    Drawing::Region { lod_bits, .. } => *lod_bits == self.work.lod.mu_per_px.to_bits(),
                    Drawing::Refused { .. } => true,
                    _ => false,
                }
        })
    }

    /// Takes the look asked for at the last land stroke's commit as a batch of the bulk lane, its
    /// only job (see the [module](super::warm) docs): what a host calls each frame, also while the
    /// pen is down, beside [`Session::take_work`]. Run and finished as any batch. `None` with wet
    /// tails off, with none asked for, while the bulk lane has a batch out, and while other work
    /// comes first or the room is short (the request stays). It evicts no look asked for with
    /// [`Session::request_looks`]; any other land's may give way.
    pub fn take_warm_look(&mut self) -> Option<WorkBatch> {
        self.work.warm.as_ref()?;
        self.in_phase(Phase::Take, Session::take_warm)
    }

    fn take_warm(&mut self) -> Option<WorkBatch> {
        self.finish_abandoned();
        if self.work.lanes.out(Lane::Bulk).is_some() {
            return None;
        }
        self.sweep_finals();
        let object = self.work.warm.as_ref()?.object;
        if !self.warm_due(object) || !self.warm_may_fit() {
            return None;
        }
        let counted = super::hold::counted_here();
        if let Some(w) = self.work.warm.as_mut() {
            w.short = None;
        }
        let batch = self.take_lanes(false, true, 1, Some(object)).1;
        if batch.is_some() {
            self.work.lanes.counts.warm_looks = self.work.lanes.counts.warm_looks.saturating_add(1);
            if let Some(out) = self.work.lanes.out_mut(Lane::Bulk) {
                out.warm = true;
            }
        } else {
            let read = self.warm_read(object);
            match self.work.warm.as_mut().and_then(|w| w.short.as_mut()) {
                Some(short) => short.read = Some(read),
                // Nothing to derive after all: its look was current once read again, or the land has
                // nothing to draw.
                None => self.work.warm = None,
            }
        }
        self.work.counted = self.work.counted.saturating_add(super::hold::counted_here().saturating_sub(counted));
        batch
    }

    fn warm_read(&self, object: ObjectId) -> (Reads, RoomRead) {
        let w = &self.work;
        let room = RoomRead {
            mandatory: self.mandatory_charge(),
            reserved: w.lanes.reserved(),
            allowance: self.derived_allowance(),
            demand: w.demand_epoch,
            looks: (w.look_held.len(), w.derivations, w.trace.evicted),
            kept: (w.kept_cells.as_ref().map(|(o, c)| (*o, c.heap_bytes())), w.ladders_charge.upper()),
            pins: self.pin_candidates(),
        };
        let reads = Reads {
            view: self.view().1,
            brushes: self.brush_inputs(),
            lod: w.lod.mu_per_px.to_bits(),
            styles: self.style_inputs(),
            treatments: w.coast_treatments,
            stale: (w.derived_at.get(&object).copied(), w.whole_next.contains(&object)),
        };
        (reads, room)
    }

    /// Whether the look asked for, due, may fit: not yet found short of room, or what it needs may be
    /// other now, or the room, read again once something it is made of changed, takes it.
    fn warm_may_fit(&mut self) -> bool {
        let Some(Warm { object, short: Some(Short { needs, read: Some((reads, room)) }) }) = &self.work.warm else { return true };
        let (object, needs) = (*object, *needs);
        let now = self.warm_read(object);
        if *reads != now.0 {
            return true;
        }
        if *room == now.1 {
            return false;
        }
        if let Some(short) = self.work.warm.as_mut().and_then(|w| w.short.as_mut()) {
            short.read = Some(now);
        }
        self.warm_fits(object, needs)
    }

    /// Whether the look of `object`, asked for, is to be taken now; the request is dropped when it
    /// is met already or the object is gone.
    fn warm_due(&mut self, object: ObjectId) -> bool {
        let now = self.view().0.and_then(|m| m.object(object).cloned());
        let inputs = self.brush_inputs();
        let Some(now) = now.filter(|o| !self.warm_satisfied(o, inputs)) else {
            self.work.warm = None;
            return false;
        };
        let pen_down = self.pending.iter().any(|p| p.state == TxState::Open);
        let mut waiting = self.pending.iter().filter_map(|p| p.result.awaiting.as_ref()).peekable();
        if (!pen_down && waiting.peek().is_some()) || waiting.any(|a| a.objects().contains(&object)) {
            return false;
        }
        // Room a land stroke could use better is left to it.
        let first = |land: &OpenLand, local: bool| local || land.setup.target != Some(object);
        let open =
            self.work.open.as_ref().is_some_and(|o| first(o, if o.lent { o.lent_local } else { self.land_local(o, Some(&now), inputs, self.work.lod).0 }));
        let finals = self
            .work
            .finals
            .map
            .values()
            .any(|f| matches!(f.state, FinalState::Due | FinalState::AwaitsOpen | FinalState::Out | FinalState::Retry) && first(&f.land, f.blocks()));
        !open && !finals
    }

    /// Whether the look whose edge `land` needs to run locally is out on the bulk lane: `land` has
    /// no worker, is not due a whole run anyway, and the look being derived is of the object beneath
    /// it under the brushes `inputs`. Only with wet tails on.
    pub(super) fn look_on_its_way(&self, land: &OpenLand, inputs: BrushInputs) -> bool {
        if !self.work.wet_tails || land.worker.is_some() || land.lent || land.whole_next {
            return false;
        }
        let Some(base) = land.base.as_ref() else { return false };
        self.work.lanes.out(Lane::Bulk).is_some_and(|out| {
            out.lent.iter().any(|l| {
                matches!(l, Lent::Look { object, brushes, .. }
                    if object.id() == base.id() && object.generation() == base.generation() && *brushes == inputs)
            })
        })
    }
}
