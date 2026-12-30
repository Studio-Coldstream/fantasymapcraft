//! The tile lane (#328 PR 2, plan §2.4): the canvas's display lists are built and its tiles
//! rendered here, on a thread of their own, never on the frame. The frame sends a [`Batch`]: an
//! owned snapshot of the view drawn (a map shares its parts, so a clone is cheap), the coast
//! treatments given, the generation and the tiles wanted (each whole or split at the land layer),
//! and the navigator's picture if it is wanted. The lane builds the list of the tiles on screen
//! once (or takes the one the canvas keeps), renders each tile from it in the order asked and
//! hands each back as soon as it is drawn, tagged with its generation; the frame uploads what is
//! still current and drops the rest ([`super::tiles`]).
//!
//! **One batch at a time.** A batch of a generation a change has left behind is cancelled; it
//! stops at its next check, and the next batch starts once it has ended, so one lane thread runs
//! at a time. Its thread is let go when it ends; what it drew after the cancel comes back stale
//! and is dropped.
//!
//! **What it takes** is counted while it takes it: the lists it makes ([`super::list_room`]) and, of a batch cancelled, the drawings
//! its threads have in hand (#536), until it has ended. Those are told with what others may not have ([`Lane::making`]), not with the
//! room of the canvas's own tiles ([`Lane::reserved`]), or a quick pan would drop tiles for memory that comes back at once.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_base::{ObjectId, Parallel};
use fantasymapcraft_derive::{CancelToken, LeaveOut, Pixels, ViewId};
use fantasymapcraft_doc::Map;
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_pack::{Look, Pack};

use super::list_room::{NotMade, Room};
use super::tiles::{LandLayer, Listed, OverviewDrawn, overview_given};
use super::{Scene, TileKey, gpu};
use crate::i18n::tr;
use crate::threads;

/// The most tiles one batch draws: a batch of a slow map's tiles ends soon enough for the next to
/// take what the frame wants first (a tile a stroke crosses, the tiles a pan brought).
pub(super) const MAX_BATCH: usize = 16;

/// How a tile is drawn: whole, or split at the land layer strokes paint into (while a stroke is
/// wet over it), and then whether a land's coast groups are drawn out of it (the live coast's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Form {
    pub split: bool,
    pub out: bool,
}

impl Form {
    pub const WHOLE: Form = Form { split: false, out: false };
}

/// A tile drawn: its parts (each with its part's key: [`gpu::WHOLE`] and the others), how it was
/// split, if it was, and what its drawing does not show as asked.
pub(super) struct Pieces {
    pub parts: Vec<(u32, Pixels)>,
    pub split: Option<gpu::Split>,
    pub notices: Vec<super::Told>,
}

impl Pieces {
    /// The bytes its pixels hold.
    pub fn bytes(&self) -> u64 {
        self.parts.iter().map(|(_, p)| u64::try_from(p.rgba().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add)
    }
}

/// What the frame asks the lane to draw.
pub(super) enum Job {
    /// Tile `key` over `area`, in `form` (split at `layer`, its land `out`'s coast groups drawn
    /// out, when the form says so).
    Tile { key: TileKey, area: GridRect, form: Form, layer: Option<LandLayer>, out: Option<ObjectId> },
    /// The navigator's picture of the whole map, `width × height`, and, when the navigator found
    /// room for them, each core layer's alone, `picture` pixels (R5 V3g): from the list when the
    /// tiles on screen cover the map, else built for the map alone.
    Overview { width: u32, height: u32, covers: bool, picture: Option<[u32; 2]> },
}

/// The view a batch draws, owned (the frame's [`Scene`] borrows).
pub(super) struct Owned {
    pub map: Map,
    pub view: ViewId,
    pub look: Look,
    pub packs: Vec<Arc<Pack>>,
    pub fonts: &'static fantasymapcraft_derive::Fonts,
}

impl Owned {
    pub fn of(scene: Scene<'_>) -> Owned {
        Owned { map: scene.map.clone(), view: scene.view, look: scene.look.clone(), packs: scene.packs.to_vec(), fonts: scene.fonts }
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene { map: &self.map, view: self.view, look: &self.look, packs: &self.packs, fonts: self.fonts, gpu: None }
    }
}

/// One batch of work for the lane.
pub(super) struct Batch {
    pub scene: Owned,
    pub given: super::tiles::Given,
    /// Objects left out of the tile list (never of the navigator's overview, #676).
    pub leave: LeaveOut,
    /// The other layers stepped back in the tile list (R5 V3h; never in the navigator's).
    pub dim: Option<super::tiles::Dim>,
    /// The coast treatments' and the lands' redraw counts the tiles are drawn at, and the
    /// navigator's (`Canvas::redraws`).
    pub coasts: u64,
    pub lands: u64,
    pub redraws: u64,
    pub generation: u64,
    /// The area the tiles on screen cover: the list is built for it.
    pub covered: GridRect,
    /// The tiles' quanta a pixel.
    pub pixel: fantasymapcraft_base::Quanta,
    /// The list the canvas keeps, when it serves this batch (same view and treatments, an area
    /// holding every tile asked).
    pub listed: Option<Arc<Listed>>,
    /// What its lists may take while they are made.
    pub room: Arc<Room>,
    pub jobs: Vec<Job>,
}

impl Batch {
    /// Whether the navigator's picture `job` is of cannot be made from the tiles' list: it never leaves anything out (#676) or dims
    /// a layer (V3h), and shows the whole map.
    fn apart(&self, job: &Job) -> bool {
        matches!(job, Job::Overview { covers, .. } if !covers || !self.leave.objects().is_empty() || self.dim.is_some())
    }

    /// Whether it makes any list: the tiles' own, one where that could not be made, or the navigator's.
    fn makes_lists(&self) -> bool {
        self.listed.as_ref().is_none_or(|l| l.failed()) || self.jobs.iter().any(|j| self.apart(j))
    }
}

/// What the lane hands back.
pub(super) enum Done {
    /// The list it built: the canvas keeps it for later batches if it fits.
    Listed(Arc<Listed>),
    /// A tile drawn, or why it could not be.
    Tile { key: TileKey, area: GridRect, generation: u64, view: ViewId, form: Form, drawn: Result<Pieces, NotMade> },
    /// The navigator's picture and the layers'.
    Overview { view: ViewId, redraws: u64, drawn: Result<OverviewDrawn, NotMade> },
}

/// Tests: the lane holds each drawing before handing it over while `on` is set (development
/// builds only); `holding` says it holds one. While `fail` is set, a batch's thread stops before
/// its next tile as a panic would stop it; `delay_ms` makes the lane wait before each drawing, as
/// a slow or busy machine's would.
#[derive(Default)]
pub(crate) struct Hold {
    pub on: AtomicBool,
    pub holding: AtomicBool,
    pub fail: AtomicBool,
    pub delay_ms: AtomicU64,
    /// Tests: while `fail_east` is set, each tile reaching east of `fail_east_of` quanta is
    /// handed back failed.
    pub fail_east: AtomicBool,
    pub fail_east_of: std::sync::atomic::AtomicI64,
    /// Tests: while it is not 0, each tile is handed back as one whose list lacks so many bytes.
    pub short_of: AtomicU64,
    /// Tests: the lane waits before it makes a list while this is set.
    pub lists: AtomicBool,
}

impl Hold {
    /// Held until let go, cancelled or not, so a test can make a change while a drawing of the
    /// generation before is held (a batch cancelled meanwhile still hands it back, to be dropped).
    #[cfg(debug_assertions)]
    fn wait(&self) {
        while self.on.load(Ordering::Relaxed) {
            self.holding.store(true, Ordering::Relaxed);
            std::thread::park_timeout(Duration::from_millis(2));
        }
        self.holding.store(false, Ordering::Relaxed);
    }

    #[cfg(not(debug_assertions))]
    fn wait(&self) {}

    /// Tests: waits before a list is made.
    #[cfg(debug_assertions)]
    fn wait_for_list(&self, cancel: &CancelToken) {
        while self.lists.load(Ordering::Relaxed) && !cancel.is_cancelled() {
            std::thread::park_timeout(Duration::from_millis(2));
        }
    }

    #[cfg(not(debug_assertions))]
    fn wait_for_list(&self, _: &CancelToken) {}

    /// Tests: unwinds the lane's thread, as a panic in a drawing would.
    #[cfg(debug_assertions)]
    fn fail(&self) {
        if self.fail.load(Ordering::Relaxed) {
            std::panic::resume_unwind(Box::new("the tile lane was made to stop (a test)"));
        }
    }

    #[cfg(not(debug_assertions))]
    fn fail(&self) {}

    /// Tests: why the tile at `area` is to be handed back not drawn, if it is.
    fn fails(&self, area: GridRect, room: &Room) -> Option<NotMade> {
        let east = self.fail_east.load(Ordering::Relaxed) && area.max().x > self.fail_east_of.load(Ordering::Relaxed);
        match self.short_of.load(Ordering::Relaxed) {
            _ if east => Some(NotMade::Said("a test failed the tile".to_owned())),
            0 => None,
            missing => Some(NotMade::NoRoom(room.lacking(missing))),
        }
    }

    /// Tests: waits `delay_ms` before a drawing.
    #[cfg(debug_assertions)]
    fn slow(&self) {
        let ms = self.delay_ms.load(Ordering::Relaxed);
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    #[cfg(not(debug_assertions))]
    fn slow(&self) {}
}

/// A tile a batch was asked for and has not handed back yet: where, in which form, and the bytes
/// its drawing will hold (reserved within the canvas's allowance until it arrives).
#[derive(Clone, Copy)]
struct Asked {
    area: GridRect,
    form: Form,
    bytes: u64,
}

/// A batch under way: its generation, what it was asked and has not handed back yet, and what it
/// hands back.
pub(super) struct Running {
    pub generation: u64,
    view: ViewId,
    /// The navigator's redraw count the batch draws at (`Canvas::redraws`).
    coasts: u64,
    pending: BTreeMap<TileKey, Asked>,
    /// Whether it was asked the navigator's picture and has not handed it back yet (not reserved:
    /// the navigator asks it only within its share of the allowance).
    overview: bool,
    /// What its lists take, what the canvas had free for them as it started, and what was given out beside them then
    /// ([`Lane::leave`]).
    room: Arc<Room>,
    free: (u64, i128),
    cancel: CancelToken,
    recv: Receiver<Done>,
}

impl Running {
    /// The tiles asked and not handed back yet.
    pub fn tiles(&self) -> impl Iterator<Item = &TileKey> {
        self.pending.keys()
    }

    /// Whether it still draws the navigator's picture.
    pub fn draws_overview(&self) -> bool {
        self.overview
    }

    /// The bytes its drawings not handed back yet will hold.
    fn reserved(&self) -> u64 {
        self.pending.values().map(|a| a.bytes).fold(0, u64::saturating_add)
    }

    /// Notes `d` handed back: its reservation moves to what the canvas holds.
    fn arrived(&mut self, d: &Done) {
        match d {
            Done::Tile { key, .. } => {
                self.pending.remove(key);
            }
            Done::Overview { .. } => self.overview = false,
            Done::Listed(_) => {}
        }
    }

    /// Cancels it: nothing it has not begun is drawn, so of its drawings not more are left than it has threads.
    fn let_go(&mut self, dropped: &mut Vec<Done>) {
        self.cancel.cancel();
        self.drain(dropped);
        let mut left: Vec<(TileKey, u64)> = self.pending.iter().map(|(key, a)| (*key, a.bytes)).collect();
        left.sort_unstable_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        for (key, _) in left.into_iter().skip(THREADS) {
            self.pending.remove(&key);
        }
    }

    /// Takes what it handed back into `out`; whether it is still under way.
    fn drain(&mut self, out: &mut Vec<Done>) -> bool {
        let from = out.len();
        let going = drain(&self.recv, out);
        for d in out.get(from..).unwrap_or_default() {
            self.arrived(d);
        }
        going
    }

    /// What a batch let go still takes: its lists, and the drawings in hand; of the one tile that is drawn however little there is, what
    /// there is.
    fn ending(&self) -> u64 {
        self.room.counted().saturating_add(self.reserved().min(self.room.free()))
    }

    /// The batch's thread ended without handing back everything asked (it stopped: a panic in a
    /// drawing): each tile and picture not handed back comes back failed, said, and not asked
    /// again in this generation.
    fn stopped(&mut self, out: &mut Vec<Done>) {
        let why = || NotMade::Said(tr("The tile lane stopped.").to_owned());
        for (key, a) in std::mem::take(&mut self.pending) {
            out.push(Done::Tile { key, area: a.area, generation: self.generation, view: self.view, form: a.form, drawn: Err(why()) });
        }
        if std::mem::take(&mut self.overview) {
            out.push(Done::Overview { view: self.view, redraws: self.coasts, drawn: Err(why()) });
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// What [`Lane::take`] gives: what the batch under way handed back, and how many drawings of
/// cancelled batches were dropped.
#[derive(Default)]
pub(super) struct Taken {
    pub done: Vec<Done>,
    pub dropped: u64,
}

/// The lane: the batch under way, and those cancelled that have not ended yet.
#[derive(Default)]
pub(super) struct Lane {
    pub running: Option<Running>,
    stopping: Vec<Running>,
    /// Those of maps closed since, each with what its map takes, which no session counts.
    closed: Vec<(Running, u64)>,
    /// What [`Lane::wait`] took, handed back by the next [`Lane::take`].
    waited: Taken,
    pub hold: Arc<Hold>,
    /// Display lists built (each works out the whole view), the lane's and the frame's.
    pub builds: Arc<AtomicU64>,
    /// Batches started.
    pub batches: u64,
    /// Whether a frame runs ([`Lane::pin`]).
    pinned: bool,
}

impl Lane {
    /// Whether a batch is under way or a cancelled one has not ended, a closed map's too.
    pub fn busy(&self) -> bool {
        !self.idle() || !self.closed.is_empty()
    }

    /// Whether a batch that has not ended, cancelled or not, draws `view`: it holds that view's map.
    pub fn draws(&self, view: ViewId) -> bool {
        self.running.iter().chain(&self.stopping).any(|r| r.view == view)
    }

    /// Whether a new batch may start: none of this map under way, none still ending.
    pub fn idle(&self) -> bool {
        self.running.is_none() && self.stopping.is_empty()
    }

    /// The bytes the drawings of the batch under way will hold until handed back. (Not a cancelled
    /// batch's: [`Lane::making`] has them.)
    pub fn reserved(&self) -> u64 {
        self.running.as_ref().map_or(0, Running::reserved)
    }

    /// The bytes the lists of the batches that have not ended take while they are made, cancelled or not, the drawings the cancelled
    /// ones have in hand, and the closed maps they read: counted with the caches.
    pub fn making(&self) -> u64 {
        let running = self.running.iter().map(|r| r.room.counted());
        running.chain(self.stopping.iter().map(Running::ending)).fold(self.closed_bytes(), u64::saturating_add)
    }

    /// Every batch that has not ended.
    fn all(&self) -> impl Iterator<Item = &Running> {
        self.running.iter().chain(&self.stopping).chain(self.closed.iter().map(|(r, _)| r))
    }

    /// Whether a frame runs: until it has ended, no list takes more than it has.
    pub fn pin(&mut self, on: bool) {
        self.pinned = on;
        self.all().for_each(|r| r.room.pin(on));
    }

    /// The canvas leaves `beside` of its allowance for tiles and lists: this map's have as much less than as their batch started, or more.
    pub fn leave(&self, beside: i128) {
        for r in self.running.iter().chain(&self.stopping) {
            let free = i128::from(r.free.0) + beside - r.free.1;
            r.room.leave(u64::try_from(free.max(0)).unwrap_or(u64::MAX));
        }
    }

    /// What the batches of closed maps take that have not ended.
    pub fn closed_bytes(&self) -> u64 {
        self.closed.iter().map(|(r, map)| r.ending().saturating_add(*map)).fold(0, u64::saturating_add)
    }

    /// The lane of the next map's canvas: its batch cancelled, with this map, of `map` bytes, closed. Each batch that has not
    /// ended is counted until it has.
    pub fn retire(&mut self, map: u64) -> Lane {
        self.cancel_all();
        let mut closed = std::mem::take(&mut self.closed);
        closed.extend(std::mem::take(&mut self.stopping).into_iter().map(|r| (r, map)));
        Lane { closed, hold: Arc::clone(&self.hold), pinned: self.pinned, ..Lane::default() }
    }

    /// The canvas keeps the list the batch under way made, and counts it.
    pub fn list_kept(&self) {
        if let Some(r) = &self.running {
            r.room.keep();
        }
    }

    /// Cancels the batch under way when `stale` says so of it: it ends at its next check (a
    /// drawing under way stops at its renderer's), and what it hands back is dropped.
    pub fn cancel_if(&mut self, stale: impl FnOnce(&Running) -> bool) {
        if self.running.as_ref().is_some_and(stale)
            && let Some(mut r) = self.running.take()
        {
            let mut dropped = Vec::new();
            r.let_go(&mut dropped);
            self.waited.dropped += count_drawings(&dropped);
            self.stopping.push(r);
        }
    }

    /// Cancels everything under way.
    pub fn cancel_all(&mut self) {
        self.cancel_if(|_| true);
    }

    /// Starts `batch` on a thread of its own (the lane is idle), reserving `bytes` for each tile
    /// (by its form). `free`: what its room has, and what the canvas leaves beside its tiles as it does ([`Lane::leave`]).
    pub fn start(&mut self, batch: Batch, free: (u64, i128), bytes: impl Fn(Form) -> u64) -> Result<(), String> {
        let (send, recv) = channel();
        let cancel = CancelToken::new();
        let pending = batch
            .jobs
            .iter()
            .filter_map(|j| match j {
                Job::Tile { key, area, form, .. } => Some((*key, Asked { area: *area, form: *form, bytes: bytes(*form) })),
                Job::Overview { .. } => None,
            })
            .collect();
        let asked_overview = batch.jobs.iter().any(|j| matches!(j, Job::Overview { .. }));
        let (generation, view, coasts) = (batch.generation, batch.scene.view, batch.redraws);
        let room = Arc::clone(&batch.room);
        let apart = batch.jobs.iter().any(|j| batch.apart(j));
        if batch.makes_lists() {
            room.expect();
        }
        room.pin(self.pinned);
        let (c, hold, builds) = (cancel.clone(), Arc::clone(&self.hold), Arc::clone(&self.builds));
        threads::start("canvas tiles", move || in_turns(batch, apart, c, send, hold, builds)).map_err(|e| format!("{} {e}", tr("The job could not start:")))?;
        self.batches += 1;
        self.running = Some(Running { generation, view, coasts, pending, overview: asked_overview, room, free, cancel, recv });
        Ok(())
    }

    /// What the lane handed back since the last call, the batches that ended let go. A cancelled
    /// batch's drawings are dropped (counted); a batch that ended without handing back everything
    /// asked hands back the rest failed ([`Running::stopped`]).
    pub fn take(&mut self) -> Taken {
        let mut taken = std::mem::take(&mut self.waited);
        let mut dropped = Vec::new();
        self.stopping.retain_mut(|r| r.drain(&mut dropped));
        self.closed.retain_mut(|(r, _)| r.drain(&mut dropped));
        if let Some(r) = &mut self.running {
            let mut got = Vec::new();
            let going = r.drain(&mut got);
            taken.done.extend(got);
            if !going {
                r.stopped(&mut taken.done);
                self.running = None;
            }
        }
        taken.dropped += count_drawings(&dropped);
        taken
    }

    /// Tests: waits at most `within` for every batch under way to end, keeping what the batch
    /// under way drew for the next [`Lane::take`]; whether they ended.
    pub fn wait(&mut self, within: Duration) -> bool {
        let mut dropped = Vec::new();
        for r in std::mem::take(&mut self.closed).into_iter().map(|(r, _)| r).chain(std::mem::take(&mut self.stopping)) {
            if !receive_all(&r.recv, within, &mut dropped) {
                return false;
            }
        }
        self.waited.dropped += count_drawings(&dropped);
        if let Some(mut r) = self.running.take() {
            let mut got = Vec::new();
            let ended = receive_all(&r.recv, within, &mut got);
            for d in &got {
                r.arrived(d);
            }
            self.waited.done.extend(got);
            if !ended {
                self.running = Some(r);
                return false;
            }
            r.stopped(&mut self.waited.done);
        }
        true
    }

    /// Tests: waits at most `within` until the lane holds a drawing.
    pub fn wait_until_held(&self, within: Duration) -> bool {
        let step = Duration::from_millis(1);
        let mut waited = Duration::ZERO;
        while !self.hold.holding.load(Ordering::Relaxed) {
            if waited >= within {
                return false;
            }
            std::thread::sleep(step);
            waited += step;
        }
        true
    }
}

/// The tiles and pictures among `done` (lists aside).
fn count_drawings(done: &[Done]) -> u64 {
    done.iter().filter(|d| !matches!(d, Done::Listed(_))).count() as u64
}

/// Receives everything `recv` hands back until its batch ends, at most `within` for each; whether
/// it ended.
fn receive_all(recv: &Receiver<Done>, within: Duration, out: &mut Vec<Done>) -> bool {
    loop {
        match threads::receive(recv, within) {
            Ok(d) => out.push(d),
            Err(RecvTimeoutError::Disconnected) => return true,
            Err(RecvTimeoutError::Timeout) => return false,
        }
    }
}

/// Takes what `recv` holds into `out`; whether its batch is still under way.
fn drain(recv: &Receiver<Done>, out: &mut Vec<Done>) -> bool {
    loop {
        match recv.try_recv() {
            Ok(d) => out.push(d),
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => return false,
        }
    }
}

/// The most threads a batch's tiles are drawn on, the lane's own among them.
const THREADS: usize = 4;

/// Runs `batch`; where no thread runs beside the frames, a job at a time, each behind what else waits.
fn in_turns(mut batch: Batch, apart: bool, cancel: CancelToken, send: Sender<Done>, hold: Arc<Hold>, builds: Arc<AtomicU64>) {
    let rest = if threads::none_beside() { batch.jobs.split_off(batch.jobs.len().min(1)) } else { Vec::new() };
    run(&mut batch, apart, &cancel, &send, &hold, &builds);
    if !rest.is_empty() && !cancel.is_cancelled() {
        batch.jobs = rest;
        // Always queued: only a thread can fail to start.
        let _ = threads::start("canvas tiles", move || in_turns(batch, apart, cancel, send, hold, builds));
    }
}

/// The lane's thread: the list built when a job needs it and none was given, then the jobs in
/// order, each handed back as it is drawn, until the batch is cancelled. Tiles that follow one
/// another are drawn several at once, on at most [`THREADS`] threads and one fewer than the
/// computer runs at once: each is a function of the list and its place. `apart`: the batch, of which these may not be all the jobs,
/// has a navigator's picture that takes a list of its own.
fn run(batch: &mut Batch, apart: bool, cancel: &CancelToken, send: &Sender<Done>, hold: &Hold, builds: &AtomicU64) {
    let (coasts, lands, redraws, generation, covered, pixel) = (batch.coasts, batch.lands, batch.redraws, batch.generation, batch.covered, batch.pixel);
    let Batch { scene: owned, given, leave, dim, listed, room, jobs, .. } = batch;
    let (given, leave, dim, room) = (&*given, &*leave, *dim, &**room);
    let scene = owned.scene();
    let view = scene.view;
    let threads = Threads::up_to(THREADS + 1);
    let threads = Threads(threads.0.saturating_sub(1).max(1));
    // The list, built once when a job needs it; `None` once cancelled (a list cut short is
    // neither used nor handed back).
    let list = |listed: &mut Option<Arc<Listed>>| -> Option<Arc<Listed>> {
        if let Some(l) = listed {
            return Some(Arc::clone(l));
        }
        hold.wait_for_list(cancel);
        builds.fetch_add(1, Ordering::Relaxed);
        let l = Arc::new(Listed::new(scene, (given, coasts, lands), (leave.clone(), dim), covered, pixel, room, cancel));
        if cancel.is_cancelled() {
            return None;
        }
        if !l.failed() && !apart {
            room.all_made();
        }
        // The frame may have gone: nobody to tell.
        let _ = send.send(Done::Listed(Arc::clone(&l)));
        *listed = Some(Arc::clone(&l));
        Some(l)
    };
    for together in jobs.chunk_by(|a, b| matches!((a, b), (Job::Tile { .. }, Job::Tile { .. }))) {
        if cancel.is_cancelled() {
            return;
        }
        if let [Job::Overview { width, height, picture, .. }] = together {
            hold.fail();
            hold.slow();
            let extent = scene.map.meta().extent;
            let (width, height) = (*width, *height);
            // From the tiles' list where that will do ([`Batch::apart`]). The layers' pictures are cut from the same list.
            let drawn = if !apart {
                let Some(l) = list(listed) else { return };
                if l.failed() {
                    builds.fetch_add(1, Ordering::Relaxed);
                }
                l.overview(scene, extent, (width, height), *picture, room, cancel)
            } else {
                builds.fetch_add(1, Ordering::Relaxed);
                overview_given(scene, given, (&LeaveOut::NOTHING, None), extent, (width, height), *picture, (room, cancel))
            };
            hold.wait();
            if send.send(Done::Overview { view, redraws, drawn }).is_err() {
                return;
            }
            continue;
        }
        let Some(l) = list(listed) else { return };
        // Where each makes a list of its own, one at a time: what one takes is all there is room for.
        let threads = if l.failed() { Threads(1) } else { threads };
        threads.for_each_index(together.len(), &|i| {
            let Some(Job::Tile { key, area, form, layer, out }) = together.get(i) else { return };
            if cancel.is_cancelled() {
                return;
            }
            hold.fail();
            hold.slow();
            let (key, area, form) = (*key, *area, *form);
            let split = layer.as_ref().filter(|_| form.split).map(|layer| (layer, out.filter(|_| form.out)));
            let (drawn, drawings) = l.draw_tile(scene, area, split, room, cancel);
            let drawn = hold.fails(area, room).map_or(drawn, Err);
            if l.failed() {
                builds.fetch_add(drawings, Ordering::Relaxed);
            }
            hold.wait();
            // The frame may have gone: nobody to tell.
            let _ = send.send(Done::Tile { key, area, generation, view, form, drawn });
        });
    }
}
