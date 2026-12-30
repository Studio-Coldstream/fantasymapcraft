//! Edit, Crop to the map (D340): what lies outside goes, once a person has seen how much that is.
//!
//! What goes is worked out on a copy of the map beside the window ([`super::beside`]), as the page is drawn twice for it, while the
//! question stands and says so; then the question has the numbers. Taken, `map.crop` does what was shown, by the plan it made; Escape at
//! any time leaves the map as it was.

use egui::Context;
use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::NoProgress;
use fantasymapcraft_engine::{Authority, Caller, Session};
use serde_json::{Value, json};

use super::beside::{Kind, NotNow};
use super::{Editor, Focus, Prompt};
use crate::i18n::{message, tr};
use crate::jobs::Worker;

/// What the question knows.
#[derive(Clone, Debug, PartialEq)]
pub enum Cropping {
    Looking,
    /// How many things go and are trimmed, what stays by kind, and the plan the command takes.
    Found {
        gone: u64,
        trimmed: u64,
        stays: Vec<String>,
        plan: Value,
    },
    Failed(String),
}

impl Cropping {
    /// The question's words.
    pub(crate) fn told(&self) -> String {
        match self {
            Cropping::Looking => tr("Looking at what lies outside the map…").to_owned(),
            Cropping::Failed(why) => why.clone(),
            Cropping::Found { gone: 0, trimmed: 0, stays, .. } if stays.is_empty() => tr("Nothing lies outside the map.").to_owned(),
            Cropping::Found { gone: 0, trimmed: 0, .. } => tr("Nothing to take away.").to_owned(),
            Cropping::Found { gone, trimmed, .. } => {
                let counted = |n: u64, one: &'static str, many: &'static str| message(&fantasymapcraft_base::Message::plural(one, many, n));
                let goes = (*gone > 0).then(|| counted(*gone, "{n} thing wholly outside the map goes.", "{n} things wholly outside the map go."));
                let cut = (*trimmed > 0).then(|| {
                    counted(
                        *trimmed,
                        "{n} that reaches far out is trimmed, a little way outside the edge.",
                        "{n} that reach far out are trimmed, a little way outside the edge.",
                    )
                });
                let same = tr("What the map shows stays as it is.").to_owned();
                [goes, cut, Some(same)].into_iter().flatten().collect::<Vec<_>>().join(" ")
            }
        }
    }
}

impl Editor {
    /// Asks, and looks at what would go.
    pub(crate) fn ask_crop(&mut self) {
        if self.session.map().is_none() {
            return;
        }
        self.lift_pen();
        self.crop_asked = true;
        self.prompt = Some(Prompt::Crop(Cropping::Looking));
    }

    /// Once a frame: starts looking where that is asked for, and takes what was found.
    pub(crate) fn settle_crop(&mut self, ctx: &Context) {
        let asks = matches!(self.prompt, Some(Prompt::Crop(_)));
        if !asks {
            self.crop_asked = false;
            // Let go of; what it reserved is held until it has ended.
            if let Some(worker) = self.cropping.take() {
                worker.cancel();
            }
            return;
        }
        // Of another map, or of this one before an edit (an agent's may come while the question stands): it is looked at anew.
        let of = (self.adoptions, self.session.view().1);
        if !self.crop_asked && self.crop_of.replace(of) != Some(of) {
            if let Some(worker) = self.cropping.take() {
                worker.cancel();
            }
            self.crop_asked = true;
            self.prompt = Some(Prompt::Crop(Cropping::Looking));
        }
        if let Some(done) = self.cropping.as_ref().and_then(Worker::poll) {
            self.cropping = None;
            let found = done.and_then(|d| d).unwrap_or_else(Cropping::Failed);
            // The words change under the focus: a screen reader has them from the status line, and the focus goes to the answer.
            let stays = if let Cropping::Found { stays, .. } = &found { stays.as_slice() } else { &[] };
            self.say([found.told()].iter().chain(stays).map(String::as_str).collect::<Vec<_>>().join(" "));
            self.crop_found = true;
            self.prompt = Some(Prompt::Crop(found));
        }
        // What is still being drawn is waited for: it is of the map too.
        if !self.crop_asked || self.session.pending().next().is_some() {
            return;
        }
        let Some(map) = self.session.map().cloned() else { return };
        self.crop_of = Some(of);
        let work = match self.reserve_beside(Kind::Crop, &map, fantasymapcraft_tools::crop::ROOM_BYTES) {
            Ok(work) => work,
            Err(NotNow::Waits) => return,
            Err(NotNow::NoRoom) => {
                self.crop_asked = false;
                self.prompt = Some(Prompt::Crop(Cropping::Failed(tr("There is not enough memory left to look at what lies outside.").to_owned())));
                return;
            }
        };
        self.crop_asked = false;
        let failed = |e: &dyn Explain| message(&e.message());
        let (packs, not_offered) = (self.session.packs().to_vec(), self.session.not_offered().clone());
        let session = Session::with_map(map, self.session.look().cloned())
            .map_err(|e| failed(&e))
            .and_then(|s| s.with_fonts(self.host.fonts).with_packs(packs).with_memory_limits(self.host.memory).map_err(|e| failed(&e)))
            .map(|mut s| {
                s.set_not_offered(not_offered);
                s
            });
        let registry = std::sync::Arc::clone(&self.registry);
        let started = session.and_then(|mut s| {
            Worker::start_waking("crop", ctx.clone(), move |cancel| {
                let _held = work;
                let authority = Authority::without_files(Caller::Ui);
                let outcome = registry.invoke(&mut s, "map.crop", json!({}), &authority, cancel, &NoProgress).map_err(|r| message(&r.message()))?;
                let count = |k: &str| outcome.value[k].as_u64().unwrap_or(0);
                Ok(Cropping::Found {
                    gone: count("gone"),
                    trimmed: count("trimmed"),
                    stays: fantasymapcraft_tools::crop::stays(&outcome.value).iter().map(message).collect(),
                    plan: outcome.value["plan"].clone(),
                })
            })
        });
        match started {
            Ok(worker) => self.cropping = Some(worker),
            Err(why) => self.prompt = Some(Prompt::Crop(Cropping::Failed(why))),
        }
    }

    /// Answers the question.
    pub(crate) fn answer_crop(&mut self, crop: bool) {
        let Some(Prompt::Crop(found)) = self.prompt.take_if(|p| matches!(p, Prompt::Crop(_))) else { return };
        self.focus = Some(Focus::Canvas);
        let Cropping::Found { plan, .. } = found else {
            return self.say(tr("The map is as it was."));
        };
        if !crop {
            return self.say(tr("The map is as it was."));
        }
        if self.edit("map.crop", json!({ "plan": plan })).is_some() {
            self.say_edit(tr("Cropped to the map. Undo brings it back."));
        }
    }

    /// What is told, once for a map, of an edit whose result lies wholly outside it: it is no mistake, but no picture or
    /// export has it (the canvas may draw it: a battle map's rooms are seen out there).
    pub(super) fn outside_told(&mut self, value: &Value, patches: &[fantasymapcraft_format::Patch]) -> Option<String> {
        use fantasymapcraft_format::Patch;
        if self.told_outside == Some(self.adoptions) {
            return None;
        }
        let map = self.session.map()?;
        let of = |p: &Patch| match p {
            Patch::ObjectInsert { id, .. } | Patch::ObjectReplace { id, .. } | Patch::PaintedMove { id, .. } => Some(*id),
            _ => None,
        };
        let mut ids = patches.iter().filter_map(of).peekable();
        let outside = ids.peek().is_some() && ids.all(|id| fantasymapcraft_tools::crop::lies_outside(map, id));
        if !outside && !fantasymapcraft_tools::crop::drew_outside(map, value) {
            return None;
        }
        self.told_outside = Some(self.adoptions);
        Some(tr("Outside the map: it is kept, but not exported.").to_owned())
    }
}
