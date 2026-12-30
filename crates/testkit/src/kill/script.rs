//! The random actions of the kill tests, and a session that takes them: the same code drives the
//! in-memory harness, the child process of the native one, and the parent's replay of that child.

use std::sync::Arc;

use fantasymapcraft_journal::{Seq, open};

use super::toy::{BarrierStep, Folders, Model, Toy, UserFile, clear_leftovers};
use super::{Error, Rng, Violation};

/// What an observer is told about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// A group commit that acknowledged groups.
    Commit,
    /// A close that removed the recovery folder's `HEAD`, durably.
    Closed,
}

/// An event, after it happened: the last acknowledged `Seq` and the document's hash then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub durable: Seq,
    pub hash: u64,
}

/// Watches a toy's commits and closes. The process harness's child reports each event to its
/// parent; the parent's replay stops right before the first event the child did not report.
pub trait Observer: Send {
    /// Called before the event's first write; an error stops the toy there, as if the process
    /// had died at that point, with a commit's groups in doubt.
    fn before(&mut self, kind: EventKind) -> Result<(), Error>;
    fn after(&mut self, event: Event);

    /// A step of a close's barrier, when it is taken ([`Toy::close`]).
    fn barrier(&mut self, _step: BarrierStep) {}
}

/// One random action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    /// A command: a new invocation, a retry, a seal or a stroke's end (no I/O until a commit).
    Command,
    Commit,
    Rollover,
    Rotate,
    Save,
    /// Close the map and open it again for editing.
    Close,
}

impl Action {
    pub fn choose(rng: &mut Rng) -> Action {
        match rng.below(1000) {
            0..650 => Action::Command,
            650..900 => Action::Commit,
            900..930 => Action::Rollover,
            930..960 => Action::Rotate,
            960..993 => Action::Save,
            _ => Action::Close,
        }
    }
}

/// How a close finds the map, and how the user ends the stroke whose pen is down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClosePlan {
    /// A stroke's pen is down when the close begins.
    pub stroke: bool,
    /// Commands admitted behind that stroke, waiting for it.
    pub behind: usize,
    /// The user chooses "Close anyway" for it, rather than lifting the pen.
    pub anyway: bool,
}

impl ClosePlan {
    pub fn random(rng: &mut Rng) -> ClosePlan {
        let stroke = rng.below(2) == 0;
        let behind = if stroke { rng.below(3) as usize } else { 0 };
        ClosePlan { stroke, behind, anyway: rng.below(2) == 0 }
    }
}

/// A map being edited, across closes: a toy while the map is open, the model while it is not.
pub struct Session {
    pub folders: Arc<dyn Folders>,
    pub toy: Option<Toy>,
    /// The model while no toy holds it (after a failure, or a close).
    pub model: Model,
    pub observer: Option<Box<dyn Observer>>,
    /// The segment size at which commits roll over, small so rollovers happen often.
    pub segment_limit: u64,
}

impl Session {
    pub fn new(folders: Arc<dyn Folders>, segment_limit: u64) -> Self {
        Self { folders, toy: None, model: Model::default(), observer: None, segment_limit }
    }

    /// Takes `toy` as the open map, with the observer and the segment limit.
    pub fn install(&mut self, mut toy: Toy) {
        toy.writer.set_segment_limit(self.segment_limit);
        toy.observer = self.observer.take();
        self.toy = Some(toy);
    }

    /// Ends the open map as a crash does: the toy is dropped, its model kept.
    pub fn drop_toy(&mut self) {
        if let Some(toy) = self.toy.take() {
            self.model = toy.model;
            self.observer = toy.observer;
        }
    }

    pub fn model(&self) -> &Model {
        self.toy.as_ref().map_or(&self.model, |t| &t.model)
    }

    pub fn model_mut(&mut self) -> &mut Model {
        match &mut self.toy {
            Some(toy) => &mut toy.model,
            None => &mut self.model,
        }
    }

    pub fn toy(&mut self) -> Result<&mut Toy, Error> {
        self.toy.as_mut().ok_or_else(|| Error::Violation(Violation::new("no map is open")))
    }

    /// Starts on whatever the folders hold, as a new process does, knowing nothing else: resumes
    /// the recovery folder's map, or opens the user's file for editing, or creates a map.
    pub fn begin(&mut self) -> Result<(), Error> {
        match open(&self.folders.recovery())? {
            Some(opened) => {
                let model = Model::adopt(&opened)?;
                let (toy, _) = Toy::resume_in(self.folders.clone(), model)?;
                self.install(toy);
            }
            None => match UserFile::read(self.folders.as_ref())? {
                Some(user) => {
                    clear_leftovers(self.folders.as_ref())?;
                    self.model = Model::from_user(&user);
                    self.open_for_editing()?;
                }
                None => {
                    clear_leftovers(self.folders.as_ref())?;
                    self.create()?;
                }
            },
        }
        Ok(())
    }

    /// Creates a new, empty map (§3.5 "create").
    pub fn create(&mut self) -> Result<(), Error> {
        let toy = Toy::create_in(self.folders.clone(), Model::default())?;
        self.install(toy);
        Ok(())
    }

    /// Opens the user's file for editing (§3.5 "open for editing"), with the session's model.
    pub fn open_for_editing(&mut self) -> Result<(), Error> {
        let toy = Toy::open_for_editing(self.folders.clone(), self.model.clone())?;
        self.install(toy);
        Ok(())
    }

    /// Closes the open map as `plan` says: puts a pen down and admits commands behind it if it
    /// says so (no I/O), then the barrier, the final save and the folder's removal.
    pub fn close(&mut self, plan: ClosePlan, rng: &mut Rng) -> Result<(), Error> {
        if plan.stroke {
            let toy = self.toy()?;
            toy.pen_down(rng)?;
            for _ in 0..plan.behind {
                toy.command_behind(rng)?;
            }
        }
        let toy = self.toy.take().ok_or_else(|| Error::Violation(Violation::new("no map is open")))?;
        let (model, observer, result) = toy.close(plan.anyway);
        self.model = model;
        self.observer = observer;
        result
    }

    /// Begins a close as `plan` says (a pen down, commands behind it) and cancels it while it
    /// waits for pen-up: editing resumes with the pen still down ([`Toy::cancel_close`]).
    pub fn cancel_close(&mut self, plan: ClosePlan, rng: &mut Rng) -> Result<(), Error> {
        let toy = self.toy()?;
        if plan.stroke {
            toy.pen_down(rng)?;
            for _ in 0..plan.behind {
                toy.command_behind(rng)?;
            }
        }
        toy.cancel_close()
    }

    /// Takes `action`.
    pub fn act(&mut self, rng: &mut Rng, action: Action) -> Result<(), Error> {
        match action {
            Action::Command => self.toy()?.command(rng),
            Action::Commit => self.toy()?.commit(),
            Action::Rollover => self.toy()?.rollover(),
            Action::Rotate => self.toy()?.checkpoint(),
            Action::Save => self.toy()?.save(),
            Action::Close => {
                let plan = ClosePlan::random(rng);
                self.close(plan, rng)?;
                self.open_for_editing()
            }
        }
    }
}
