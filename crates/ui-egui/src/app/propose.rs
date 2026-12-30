//! Land shown on the map before it is kept (R5 V8d; U4, D163): an edit made on a copy of the open
//! map, drawn by the canvas's own tiles, and sent as the registered command only when the user
//! keeps it.
//!
//! **What is shown is what Keep makes.** A worker runs the same command with the same parameters
//! and seed on a session of its own holding a copy of the drawn map (a map shares its parts, so the
//! copy is cheap), sharing the editor's packs, with its look and limits, no files and no folder, and hands back
//! the map it made. The canvas draws its tiles from that map ([`super::draft::Candidate`]), so the
//! land, its coast and what adapts to it look as they will. The document has not changed: hit
//! testing, saving and History see the stored map.
//!
//! **One at a time, the newest wins.** The [`Slot`] runs one worker and wants one [`Ask`]: the
//! command, its parameters and the view of the map it is for. Another ask, or a change of the map,
//! cancels the worker, which stays (and is counted) until it has ended, and then the newest starts.
//! The proposal shown stays until the next is made, while it is still of the map on screen.
//!
//! **Keep** sends the command with the proposal's stamp (r5-plan §3.4), checked as it is admitted and
//! again as it commits: land changed meanwhile by anyone, or still waiting to be drawn, refuses it
//! (`base_changed`), and the map changed is proposed on again. Only the newest ask's proposal, and
//! only once the canvas has drawn it, can be kept ([`Editor::proposal_shown`]).
//!
//! **Memory.** A worker starts only when its stated bound ([`Ask::bound`]) fits the room the budget
//! leaves beside the canvas, else the tool says there is not enough memory; it is counted with the
//! host's caches until it has ended, and the proposal shown at what its session grew by, so the
//! canvas's tiles give way to both. A proposal shown that leaves no room for the next is let go; it stays counted
//! until no batch of tiles, which holds its map, is being drawn from it, and the next waits for that.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use egui::Context;
use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::{CancelToken, NoProgress, ViewId};
use fantasymapcraft_doc::Map;
use fantasymapcraft_engine::{Authority, Caller, Session};
use serde_json::Value;

use super::Editor;
use crate::i18n::{message, tr};
use crate::jobs::Worker;

/// What to propose: the registered command `tool` run with `params` (its seed among them) on the
/// map as it is in `view`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ask {
    pub(crate) tool: &'static str,
    pub(crate) params: Value,
    pub(crate) view: ViewId,
    /// The most bytes its worker takes, besides a copy of what the map holds.
    pub(crate) bound: u64,
    /// Whether it takes moments: a worker is let finish though another is asked for, and what it made is shown until
    /// the next, so the map follows a drag.
    pub(crate) quick: bool,
}

/// An ask made: the map it makes, what the command said of it, and what it holds.
pub(crate) struct Proposal {
    pub(crate) map: Map,
    pub(crate) value: Value,
    pub(crate) notes: Vec<String>,
    /// What there is of an outlined shape's sides away from the coast made of it, in map units (`land.outline`).
    pub(crate) sides: Vec<[[f64; 2]; 2]>,
    /// Where the name being typed is drawn, its outline with it (`label.add`).
    pub(crate) letters: Option<fantasymapcraft_geom::GridRect>,
    /// What Keep sends with the command, so it commits this land or is refused.
    stamp: Value,
    bytes: u64,
}

struct Running {
    worker: Worker<Result<Proposal, String>>,
    ask: Ask,
    bound: u64,
}

/// What a frame's poll brought.
pub(crate) enum Came {
    Made,
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Slot {
    running: Option<Running>,
    /// The newest proposal made, and what it was asked as.
    made: Option<(Ask, Proposal)>,
    failed: Option<(Ask, String)>,
    /// Proposals shown before, by the view the canvas drew them as, and what they held: until no batch draws that.
    leaving: Vec<(ViewId, u64)>,
    /// A result [`Editor::wait_for_proposal`] took, for the next poll (tests).
    taken: Option<Result<Result<Proposal, String>, String>>,
    /// Holds the workers at their start while set (tests; development builds only).
    hold: Arc<AtomicBool>,
    /// Keep was pressed for what this tool proposes, before the map showed the newest of it ([`Editor::keep_when_shown`]).
    keep: Option<&'static str>,
}

impl Slot {
    /// What the slot holds for the ledger: a worker's bound while one runs, and the proposal shown.
    pub(crate) fn counted_bytes(&self) -> u64 {
        self.running.as_ref().map_or(0, |r| r.bound).saturating_add(self.made.as_ref().map_or(0, |m| m.1.bytes)).saturating_add(self.leaving())
    }

    fn leaving(&self) -> u64 {
        self.leaving.iter().map(|l| l.1).fold(0, u64::saturating_add)
    }

    /// The newest proposal and its ask, of whatever view.
    pub(crate) fn made(&self) -> Option<(&Ask, &Proposal)> {
        self.made.as_ref().map(|(a, p)| (a, p))
    }

    /// The proposal of `ask`, once it is made.
    pub(crate) fn of(&self, ask: &Ask) -> Option<&Proposal> {
        self.made.as_ref().filter(|(a, _)| a == ask).map(|(_, p)| p)
    }

    /// Why `ask` could not be made, if it could not.
    pub(crate) fn failure(&self, ask: &Ask) -> Option<&str> {
        self.failed.as_ref().filter(|(a, _)| a == ask).map(|(_, why)| why.as_str())
    }

    /// The tool was put away: nothing is wanted; a worker still running is cancelled and kept (and
    /// counted) until it ends.
    pub(crate) fn release(&mut self) {
        (self.made, self.failed, self.keep) = (None, None, None);
        if let Some(r) = &self.running {
            r.worker.cancel();
        }
    }

    /// The map was replaced: [`Slot::release`], and what still runs is no answer on the next map, whose views have the same
    /// numbers.
    pub(crate) fn forget_map(&mut self) {
        self.release();
        if let Some(r) = &mut self.running {
            r.ask.view = ViewId(0);
        }
    }
}

/// Waits while a test holds the workers, or until this one is cancelled. Development builds only.
fn wait_while_held(hold: &AtomicBool, cancel: &CancelToken) {
    #[cfg(debug_assertions)]
    while hold.load(Ordering::Relaxed) && !cancel.is_cancelled() {
        std::thread::sleep(Duration::from_millis(1));
    }
    #[cfg(not(debug_assertions))]
    let _ = (hold, cancel);
}

/// `ask` made on a copy of `map` (see the [module](self) docs).
fn propose(mut session: Session, registry: &fantasymapcraft_engine::Registry, ask: &Ask, cancel: &CancelToken) -> Result<Proposal, String> {
    let before = session.measure_memory().accounts.held();
    let refused = |e: fantasymapcraft_engine::ToolError| message(&e.message());
    let base = session.map().ok_or_else(|| tr("The proposal's map was not made.").to_owned())?;
    // A name preview is never kept by a stamped proposal: Enter sends label.add itself.
    let stamp = if ask.tool == "label.add" {
        Value::Null
    } else {
        let stamp = match ask.tool {
            "world.dress" => fantasymapcraft_tools::dress::stamp_for(base, session.packs(), session.look(), &ask.params),
            "land.outline" => fantasymapcraft_tools::land::stamp_for(base, session.packs(), &ask.params),
            _ => fantasymapcraft_tools::world::stamp_for(base, session.packs(), &ask.params),
        }
        .map_err(refused)?;
        serde_json::to_value(&stamp).map_err(|e| e.to_string())?
    };
    // No files: proposing writes nothing anywhere.
    let authority = Authority::without_files(Caller::Ui);
    let outcome = registry.invoke(&mut session, ask.tool, ask.params.clone(), &authority, cancel, &NoProgress).map_err(|r| message(&r.message()))?;
    let bytes = session.measure_memory().accounts.held().saturating_sub(before);
    let map = session.map().cloned().ok_or_else(|| tr("The proposal's map was not made.").to_owned())?;
    // The session has no folder: "not saved to disk" is its nature, not news.
    let notes = outcome.notices.iter().map(message).filter(|n| n != fantasymapcraft_engine::session::NOT_SAVED).collect();
    let sides = if ask.tool == "land.outline" { sides(&map, &outcome.value, &ask.params) } else { Vec::new() };
    let letters = if ask.tool == "label.add" { letters(&session, &map, &outcome.value, cancel) } else { None };
    Ok(Proposal { map, value: outcome.value, notes, sides, letters, stamp, bytes })
}

/// Where the label `made` names on `map` is drawn; `None` where nothing of it is.
fn letters(session: &Session, map: &Map, made: &Value, cancel: &CancelToken) -> Option<fantasymapcraft_geom::GridRect> {
    use fantasymapcraft_derive::{Budget, InOrder, View, Work, labels_list};
    let id = label_made(made)?;
    let view = View { id: session.view().1, map, packs: session.packs(), fonts: session.fonts().ok()?, workers: &InOrder };
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    labels_list(view, session.look()?, &[id], &mut work).ok().flatten().map(|(_, covers)| covers)
}

/// The label `label.add` says it made.
fn label_made(made: &Value) -> Option<fantasymapcraft_base::ObjectId> {
    made["ids"]["object"].as_u64().and_then(fantasymapcraft_base::ObjectId::from_raw)
}

/// The most places along a shape's sides that are looked at, and the most points of a coast they are measured to.
const PLACES: usize = 1000;
const COAST_POINTS: usize = 20_000;

/// The stretches of the closed shape `params` was asked with that lie a quarter of its band or more from the coast of the
/// object `made` names on `map`: drawn over the coast, a straight side would hide what the coast is like.
fn sides(map: &Map, made: &Value, params: &Value) -> Vec<[[f64; 2]; 2]> {
    let sketch: Vec<[f64; 2]> = serde_json::from_value(params["sketch"].clone()).unwrap_or_default();
    let object = made["object"].as_u64().and_then(fantasymapcraft_base::ObjectId::from_raw).and_then(|id| map.object(id));
    let (Some(fantasymapcraft_doc::Payload::Painted { painted, .. }), Some(band)) = (object.map(|o| o.payload()), params["band"].as_f64()) else {
        return Vec::new();
    };
    let coast: Vec<[[f64; 2]; 2]> = painted
        .outline
        .to_region()
        .rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| [a, b].map(|p| [p.to_mu().0.0, p.to_mu().1.0]))
        .take(COAST_POINTS + 1)
        .collect();
    if coast.len() > COAST_POINTS {
        return Vec::new();
    }
    let far = |a: [f64; 2], b: [f64; 2]| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
    let clear = |p: [f64; 2]| {
        coast.iter().all(|[a, b]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx * dx + dy * dy;
            let t = if len > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
            far(p, [a[0] + dx * t, a[1] + dy * t]) > band / 4.0
        })
    };
    let edges = || sketch.iter().zip(sketch.iter().cycle().skip(1)).map(|(a, b)| (*a, *b));
    let step = (edges().map(|(a, b)| far(a, b)).sum::<f64>() / PLACES as f64).max(band / 8.0);
    let mut out: Vec<[[f64; 2]; 2]> = Vec::new();
    for (a, b) in edges() {
        let n = (far(a, b) / step).ceil().max(1.0) as usize;
        let at = |k: usize| [0, 1].map(|i| a[i] + (b[i] - a[i]) * k as f64 / n as f64);
        let mut from = None;
        for k in 0..=n {
            match (clear(at(k)), from) {
                (true, None) => from = Some(k),
                (true, Some(f)) if k == n => out.push([at(f), at(k)]),
                (false, Some(f)) => {
                    if k > f + 1 {
                        out.push([at(f), at(k - 1)]);
                    }
                    from = None;
                }
                _ => {}
            }
        }
    }
    out
}

impl Editor {
    /// Brings the slot to `ask`: takes a worker that ended, and starts the newest ask when it is
    /// neither made nor refused already. `None` wants nothing (no tool that proposes is in hand).
    pub(crate) fn poll_proposal(&mut self, ctx: &Context, ask: Option<&Ask>) -> Option<Came> {
        self.proposals.leaving.retain(|(view, _)| self.canvas.draws(*view));
        let Some(ask) = ask else {
            self.release_proposal();
            if self.proposals.running.as_ref().is_some_and(|r| r.worker.poll().is_some()) || self.proposals.taken.take().is_some() {
                self.proposals.running = None;
            }
            return None;
        };
        // A Keep that waited for another tool's is not one of this.
        self.proposals.keep = self.proposals.keep.filter(|tool| *tool == ask.tool);
        let mut came = None;
        let ended = self.proposals.taken.take().or_else(|| self.proposals.running.as_ref().and_then(|r| r.worker.poll()));
        if let Some(done) = ended
            && let Some(r) = self.proposals.running.take()
            // What a worker that was told to stop comes to is no answer, even where the same is asked for again: it is made anew.
            && !r.worker.is_cancelled()
            && (r.ask == *ask || (ask.quick && r.ask.tool == ask.tool && r.ask.view == ask.view))
        {
            let newest = r.ask == *ask;
            let done = Some(match done.and_then(|d| d) {
                Ok(p) => {
                    self.let_proposal_go();
                    (self.proposals.made, self.proposals.failed) = (Some((r.ask, p)), None);
                    Came::Made
                }
                Err(why) => self.proposal_failed(r.ask, why),
            });
            came = done.filter(|_| newest);
        }
        if self.proposals.of(ask).is_some() || self.proposals.failure(ask).is_some() {
            return came;
        }
        match &self.proposals.running {
            Some(r) if r.ask == *ask || (r.ask.quick && r.ask.view == ask.view) => {}
            Some(r) => r.worker.cancel(),
            None => came = self.start_proposal(ctx, ask.clone()).err().or(came),
        }
        came
    }

    /// Putting the tool away abandons Keep immediately, even if it is reopened before another frame.
    pub(crate) fn release_proposal(&mut self) {
        self.let_proposal_go();
        self.proposals.release();
    }

    /// Everything the host holds that is counted with the session's caches: the canvas's and the lists it is making, box workers outliving an
    /// earlier canvas, pieces of work outliving an earlier map, the start picture, proposals, the probe of recent files, symbol thumbnails, the looks' pictures and the frame corners'.
    pub(crate) fn cached_bytes(&self) -> u64 {
        let retired = self.retired.iter().map(crate::canvas::select::Boxing::bytes).fold(0u64, u64::saturating_add);
        [
            self.picture.counted_bytes(),
            self.proposals.counted_bytes(),
            self.recent_probe_bytes(),
            self.library.bytes(),
            self.look_pictures.bytes(),
            self.corner_pictures.bytes(),
            self.kind_pictures.bytes(),
            self.packages_window.bytes(),
        ]
        .into_iter()
        .fold(
            self.canvas.bytes().saturating_add(self.canvas.making_bytes()).saturating_add(retired).saturating_add(self.outliving_bytes()),
            u64::saturating_add,
        )
    }

    fn proposal_failed(&mut self, ask: Ask, why: String) -> Came {
        // What was shown was of other choices.
        self.let_proposal_go();
        self.proposals.failed = Some((ask, why.clone()));
        Came::Failed(why)
    }

    /// Lets the proposal shown go, the canvas's copy of its map too; it is counted until no batch draws it.
    fn let_proposal_go(&mut self) {
        if let Some((ask, made)) = self.proposals.made.take()
            && let Some(shown) = self.canvas.candidate.take_if(|c| c.proposes(&ask))
        {
            self.proposals.leaving.push((shown.view, made.bytes));
        }
    }

    fn start_proposal(&mut self, ctx: &Context, ask: Ask) -> Result<(), Came> {
        let (Some(map), _) = self.session.drawn_view() else { return Ok(()) };
        let map = map.clone();
        let bound = ask.bound.saturating_add(self.session.memory().committed);
        let allowance = self.session.cache_allowance();
        if bound > allowance.saturating_sub(self.cached_bytes()) {
            self.let_proposal_go();
        }
        let held = self.cached_bytes();
        let room = allowance.saturating_sub(held);
        if bound > room && bound <= allowance.saturating_sub(held.saturating_sub(self.proposals.leaving())) {
            // Once no batch draws the last one.
            ctx.request_repaint();
            return Ok(());
        }
        if bound > room {
            return Err(self.proposal_failed(ask, tr("There is not enough memory to show what this would make.").to_owned()));
        }
        let failed = |e: &dyn Explain| message(&e.message());
        let (packs, not_offered) = (self.session.packs().to_vec(), self.session.not_offered().clone());
        let session = Session::with_map(map, self.session.look().cloned())
            .map_err(|e| failed(&e))
            .and_then(|s| s.with_fonts(self.host.fonts).with_packs(packs).with_memory_limits(self.host.memory).map_err(|e| failed(&e)))
            .map(|mut s| {
                s.set_not_offered(not_offered);
                s
            });
        let (registry, made) = (Arc::clone(&self.registry), ask.clone());
        let hold = Arc::clone(&self.proposals.hold);
        let started = session.and_then(|s| {
            Worker::start_waking("proposal", ctx.clone(), move |cancel| {
                wait_while_held(&hold, cancel);
                propose(s, &registry, &made, cancel)
            })
        });
        match started {
            Ok(worker) => {
                self.proposals.running = Some(Running { worker, ask, bound });
                Ok(())
            }
            Err(why) => Err(self.proposal_failed(ask, why)),
        }
    }

    /// The parameters that keep the proposal of `ask` just as it is shown: `None` until it is made and the canvas
    /// has drawn it.
    pub(crate) fn proposal_shown(&self, ask: &Ask) -> Option<Value> {
        // A pending edit may not be drawn yet. Never consume Keep with its older stamp.
        if ask.view != self.session.view().1 {
            return None;
        }
        let drawn = self.candidate_drawn() && self.canvas.candidate.as_ref().is_some_and(|c| c.proposes(ask));
        let made = self.proposals.of(ask).filter(|_| drawn)?;
        let mut params = ask.params.clone();
        params.as_object_mut()?.insert("stamp".to_owned(), made.stamp.clone());
        Some(params)
    }

    /// The uncommitted label currently proposed on the canvas (behaviour tests).
    #[doc(hidden)]
    pub fn proposed_label(&self) -> Option<fantasymapcraft_doc::Label> {
        let (ask, made) = self.proposals.made()?;
        if ask.tool != "label.add" {
            return None;
        }
        let id = label_made(&made.value)?;
        match made.map.object(id)?.payload() {
            fantasymapcraft_doc::Payload::Label(label) => Some(label.clone()),
            _ => None,
        }
    }

    /// Keep, pressed while what `ask` proposes is still being made: it waits, and what the map then shows last is kept, whatever is set
    /// meanwhile.
    pub(crate) fn keep_when_shown(&mut self, ask: &Ask) {
        self.proposals.keep = Some(ask.tool);
        self.say_that_keep_waits();
    }

    /// The one line said while a Keep waits. The keys are the map's: the button is off meanwhile, and Escape discards.
    pub(crate) fn say_that_keep_waits(&mut self) {
        self.focus = Some(super::Focus::Canvas);
        self.say(tr("It is kept as soon as the map shows it. Escape discards it."));
    }

    /// Whether Keep waits for what `ask` proposes.
    pub(crate) fn keep_waits(&self, ask: &Ask) -> bool {
        self.proposals.keep == Some(ask.tool)
    }

    /// Once a frame: whether Keep waited for `ask` and now has its answer, shown on the map or refused.
    pub(crate) fn keep_answered(&mut self, ask: &Ask) -> bool {
        let answered =
            self.keep_waits(ask) && ask.view == self.session.view().1 && (self.proposals.failure(ask).is_some() || self.proposal_shown(ask).is_some());
        if answered {
            self.proposals.keep = None;
        }
        answered
    }

    /// Holds the workers that make proposals at their start while `on` (tests; no effect in a release build).
    #[doc(hidden)]
    pub fn hold_proposals(&mut self, on: bool) {
        self.proposals.hold.store(on, Ordering::Relaxed);
    }

    /// Cancels the running proposal, including a result waiting to be taken (tests).
    #[doc(hidden)]
    pub fn cancel_proposal(&mut self) {
        if let Some(r) = &self.proposals.running {
            r.worker.cancel();
        }
    }

    /// Waits at most `within` for the worker making a proposal to end (tests): whether none runs
    /// now. Its result is taken on the next frame.
    pub fn wait_for_proposal(&mut self, within: Duration) -> bool {
        let Some(r) = &self.proposals.running else { return true };
        if self.proposals.taken.is_none() {
            self.proposals.taken = r.worker.wait(within);
        }
        self.proposals.taken.is_some()
    }
}
