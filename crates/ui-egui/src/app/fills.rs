//! Woods and other filled areas that an edit had no room to arrange again: the engine switches each off (D117), and a road drawn past many of them
//! may do so to several at once. The person is told in one short line how many; which they are stands in the list of notices, with one button that
//! arranges them again, one after another, in what is one step to undo: while it does, what programs ask for waits, and an edit of the person's
//! ends it, so nothing comes between.

use std::collections::VecDeque;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::{Map, Payload, SymbolChoice};
use serde_json::{Value, json};

use super::Editor;
use crate::i18n::{message, tr, trf};

/// The fills being arranged again, by a press of the button.
pub(crate) struct Arranging {
    left: VecDeque<ObjectId>,
    all: usize,
    run: u64,
    /// One is arranged, or on its way.
    begun: bool,
}

/// The most of them that are named.
const NAMED: usize = 12;

/// Whether `n` says of one fill that it was switched off as it was not arranged again: the line for all of them says it.
pub(super) fn switched_off(n: &Message) -> bool {
    n.key().starts_with("Fill {fill} was switched off")
}

/// Whether every one of `ids` is of trees alone, a wood.
fn woods(map: &Map, ids: &[ObjectId]) -> bool {
    ids.iter().all(|id| match map.object(*id).map(|o| o.payload()) {
        Some(Payload::FillArea(f)) => f.mix.iter().all(|m| matches!(&m.symbol, SymbolChoice::Slot { slot, .. } if slot.as_str().starts_with("tree."))),
        _ => false,
    })
}

impl Editor {
    /// Those of them that are still switched off on the map as it is.
    fn fills_left(&self) -> Vec<ObjectId> {
        let Some(map) = self.session.view().0 else { return Vec::new() };
        let off = |id: &ObjectId| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::FillArea(f)) if !f.adapts);
        self.left_fills.iter().copied().filter(off).collect()
    }

    /// Notes the fills the commit with `outcome` switched off; what is said of all there are now, or nothing where it switched off none.
    pub(super) fn left_fills_told(&mut self, outcome: &Value) -> Option<String> {
        let off = outcome.get("not_adapted")?.as_array()?.iter().filter(|f| !matches!(f["reason"].as_str(), Some("locked" | "pack")));
        let ids: Vec<ObjectId> = off.filter_map(|f| f["fill"].as_u64()).filter_map(ObjectId::from_raw).collect();
        if ids.is_empty() {
            return None;
        }
        self.left_fills.extend(ids);
        let left = self.fills_left();
        let map = self.session.view().0?;
        let n = left.len() as u64;
        if let [one] = left.as_slice() {
            let name = map.object(*one).map(|o| crate::i18n::object_name(o))?;
            return Some(trf("{name} was not arranged again.", &[("name", &name)]));
        }
        Some(message(&if woods(map, &left) {
            Message::plural("{n} wood was not arranged again.", "{n} woods were not arranged again.", n)
        } else {
            Message::plural("{n} filled area was not arranged again.", "{n} filled areas were not arranged again.", n)
        }))
    }

    /// The same as it stands in the list of notices: which they are, and what that means; with the words of its button.
    pub(crate) fn fills_notice(&self) -> Option<(String, &'static str)> {
        let left = self.fills_left();
        let map = self.session.view().0?;
        let names: Vec<String> = left.iter().filter_map(|id| map.object(*id)).map(|o| crate::i18n::object_name(o)).collect();
        if let [name] = names.as_slice() {
            let text = trf(
                "{name} was not arranged again: that was too much together with your last change. It does not make way for roads and rivers until you arrange it.",
                &[("name", name)],
            );
            return Some((text, tr("Arrange it again")));
        }
        let mut named = names.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
        if names.is_empty() {
            return None;
        } else if names.len() > NAMED {
            named = trf("{names} and {n} more", &[("names", &named), ("n", &crate::i18n::integer((names.len() - NAMED) as u64))]);
        }
        let text = trf(
            "{names} were not arranged again: that was too much together with your last change. They do not make way for roads and rivers until you arrange them.",
            &[("names", &named)],
        );
        Some((text, tr("Arrange them again")))
    }

    /// Arranges them again, one a frame, all in one run.
    pub(crate) fn arrange_fills(&mut self) {
        let left: VecDeque<ObjectId> = self.fills_left().into();
        if left.is_empty() {
            return;
        }
        self.nudge_run = self.nudge_run.saturating_add(1);
        self.say(message(&Message::plural("Arranging {n} filled area again…", "Arranging {n} filled areas again…", left.len() as u64)));
        self.arranging = Some(Arranging { all: left.len(), left, run: self.nudge_run, begun: false });
    }

    /// Goes on with it, once what was asked for before is kept.
    pub(crate) fn arrange_next(&mut self, ctx: &egui::Context) {
        if self.arranging.is_none() {
            return;
        }
        // They went with their map.
        if self.session.map().is_none() {
            self.arranging = None;
            return;
        }
        ctx.request_repaint();
        if !self.pending.is_empty() {
            return;
        }
        let Some(mut going) = self.arranging.take() else { return };
        // Something else was done meanwhile: what is arranged stays one step, right before it.
        if going.begun && self.session.history().undo_steps().next_back().is_none_or(|s| s.origin.run != Some(going.run)) {
            return self.arranged(going.all, true);
        }
        let there =
            |id: &ObjectId| self.session.view().0.is_some_and(|map| matches!(map.object(*id).map(|o| o.payload()), Some(Payload::FillArea(f)) if !f.adapts));
        let Some(next) = std::iter::from_fn(|| going.left.pop_front()).find(there) else {
            // The next edit by hand does not go on from it.
            self.nudge_run = self.nudge_run.saturating_add(1);
            return self.arranged(going.all, false);
        };
        let authority = self.authority().for_run(going.run);
        if self.edit_as(&authority, "scatter.adapt", json!({ "fills": [next.raw()], "on": true })).is_some() {
            going.begun = true;
            self.arranging = Some(going);
        }
    }

    /// Says how many of `all` were arranged and are left, where it came to its end or was `stopped` by another edit.
    fn arranged(&mut self, all: usize, stopped: bool) {
        let still = self.fills_left().len();
        let done = message(&Message::plural("Arranged {n} filled area again.", "Arranged {n} filled areas again.", all.saturating_sub(still) as u64));
        let still = still as u64;
        if still == 0 {
            return self.say(done);
        }
        let left = message(&if stopped {
            Message::plural("{n} is left: the map was changed meanwhile.", "{n} are left: the map was changed meanwhile.", still)
        } else {
            Message::plural("{n} is too large to arrange in one step.", "{n} are too large to arrange in one step.", still)
        });
        self.warn(format!("{done} {left}"));
    }
}

#[cfg(test)]
impl Arranging {
    /// As while fills are arranged, with none of them here.
    pub(crate) fn going() -> Arranging {
        Arranging { left: VecDeque::new(), all: 0, run: 0, begun: false }
    }
}
