//! Saved-map previews (D179) share this slot with recipes: selection replaces pending work
//! and cancels running work, which remains counted until exit. A first worker reads only the
//! file's length through the file capability (the archive cap when the authority cannot tell
//! it), so admission follows the file (#435): the read is admitted at twice its length plus
//! 64 KiB, STACK and FIXED and five SIDE² RGBA copies, covering Vec growth, the read buffer
//! and retained pictures, and it reads at most that length — the archive cap stays the hard
//! limit — refusing a file that grew past it, as one that changed while it was read. A second
//! worker decodes those exact bytes, never rereading a possibly changed file. Before it
//! starts, the checked ZIP directory supplies the unpacked size without decompressing. Admission is
//! 2 * input_length + 64 * unpacked_size + STACK + FIXED + five SIDE² RGBA copies: retained input plus
//! the format's documented 16x JSON expansion with fourfold headroom for derivation/raster.
//! These are estimates with the same limitations as `bound`, not proven renderer bounds.
//! All three stages use the same room and cache accounting as recipes. The decoded session uses
//! host packs/fonts and its kind's look, never attaches, and renders the whole map at SIDE via
//! render.preview with no file authority. Only the sizing and read stages access disk; nothing is written.
//!
//! The start screen's live picture (R5 V8c; the V8 brief §2 "The picture", review rulings 3, 4
//! and 5, verify ruling 2): the screen's [`StartRecipe`] made on a throw-away session on a
//! [`Worker`] and drawn by `render.preview`, so the frame never waits for a generation.
//!
//! **One recipe** (ruling 3). The worker runs the recipe's own steps (`map.new`, then `paper.set`
//! and `world.generate` as [`StartRecipe::step`] gives them, every seed sent) through the
//! registry on `Session::new()` with the host packs, the kind's host look and the
//! host's memory limits, as Start's map gets them: the land and paper it shows are the ones Start
//! makes. The session is never attached, and its authority has no files: previewing touches no
//! disk.
//!
//! **One generation at a time** (ruling 5). The [`Slot`] holds at most one running worker and one
//! pending recipe: a change of the choices replaces the pending recipe and cancels the running
//! worker, which stays in the slot until it has exited (`Worker` does not join it, and
//! `world.generate` sees a cancel only before and after the generator), and only then does the
//! newest pending recipe start. Each picture carries the recipe it was made from, and the readout
//! comes from that request's outcome. A recipe's picture is the same at every map and symbol scale: only what lies over it for
//! size ([`super::size_samples`]) is laid there by the scales chosen, at once.
//!
//! **Memory** (verify ruling 2). Before a worker starts, [`bound`] gives a stated upper bound of
//! its bytes from the recipe (its detail and extent): the worker's peak (its stack, the session with its
//! look, map, paper and history (the packs are the program's, shared, and there whether it runs or not), the generator's field, contours and land, the display list
//! and the raster) and the pictures retained beside it (the one shown and the new one, each an
//! texture, and the texture's upload copy). With a map open behind the screen it is counted with
//! the host's caches (`Session::set_cache_bytes`), beside the canvas, until the worker has exited
//! (a cancelled one too), so the canvas's tiles give way to it; history, the GPU's surfaces and job
//! admission do not yield to it (they leave the caches out by design). A real reservation, the
//! engine's private `Reservation`, is issue #369. With no map open it must fit the host's budget beside the packs,
//! as the card states. When the room left cannot hold it, no worker starts and the screen says
//! "Preview unavailable: not enough memory"; Start still works. A picture shown with no worker
//! running is counted at its texture's exact bytes. The worker's parts of the bound are counted
//! peaks (a counting allocator, every allocation of the work: the program and its numbers are in
//! the plan, `plan/jobs/r5-v8c-memory/`) times more than four, not a proof: the generator, the
//! land region and the raster state no bound of their own for this. A unit test keeps the
//! session's own ledger at its most inside the bound, so gross growth is caught.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use egui::{Context, TextureHandle, TextureOptions};
use fantasymapcraft_base::Explain;
use fantasymapcraft_base::io::Authority as Files;
use fantasymapcraft_derive::{CancelToken, NoProgress, Pixels};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, Payload};
use fantasymapcraft_engine::{Authority, Caller, Loaded, MemoryLimits, NotOffered, Registry, Session};
use fantasymapcraft_format::BundleLimits;
use fantasymapcraft_pack::Pack;
use serde_json::{Value, json};

use super::Editor;
use super::start::{StartLand, StartRecipe};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The picture's longer side in pixels (C5: at most 768).
pub const SIDE: u32 = 768;

/// One picture's pixels at its largest: an image or a texture of [`SIDE`]², 4 bytes a pixel.
const PICTURE: u64 = SIDE as u64 * SIDE as u64 * 4;
/// The pictures that can be held at once while a worker runs: the one shown (its texture, and
/// egui's copy of it until uploaded) and the new one (its image, the copy egui uploads and its
/// texture).
const PICTURES: u64 = 5;
/// The worker thread's stack (`std::thread`'s default).
const STACK: u64 = 2 << 20;
/// What any picture's work holds at its peak beside the generator's land and the packs, which are the program's own and shared
/// ([`fantasymapcraft_tools::packs::host_packs`]): the look, the session, its map and paper with their history, and the display list and raster
/// of a map with no generated land. Counted at 21.2 MiB at most, over the kinds of map, the looks, the papers, the shapes and the least and
/// largest extents (an aged sheet takes the most): over twice that.
const FIXED: u64 = 48 << 20;
/// What the generator's land adds at its peak per cell of its field (`64 · detail` cells a side,
/// plus one): the field and its contours, the land made from them (at most `worldgen`'s vertex
/// cap), stored as a land object with its record, its rough edge and water line, the history step
/// and the transaction's view, and the display list and raster that draw it. Counted at 276 bytes
/// a cell at detail 10 and the default extent, at the settings that held the most of 90 generations: over three times that.
const PER_CELL: u64 = 1 << 10;
/// The extent [`PER_CELL`] was counted at: smaller maps hold more a cell (their coast's detail is
/// finer against its map units; counted at up to seven times as much at a 32-unit half side), so
/// below it the land's part grows with the square of the ratio. The start screen's recipes all
/// have it (`map.new`'s default).
const COUNTED_HALF_EXTENT: u64 = fantasymapcraft_engine::tools::map::DEFAULT_HALF_EXTENT_MU as u64;

/// The stated upper bound of a picture's bytes for `recipe` (see the [module](self) docs): what
/// is counted with the host's caches while its worker runs.
pub fn bound(recipe: &StartRecipe) -> u64 {
    let land = match &recipe.land {
        StartLand::Generated(g) => generated(g.detail, u64::from(recipe.half_extent_mu)),
        StartLand::Empty | StartLand::Page => 0,
    };
    (PICTURES * PICTURE + super::size_samples::BYTES + STACK + FIXED).saturating_add(land)
}

/// What generating land at `detail` on a map `half_extent_mu` map units to its longer side's half adds.
fn generated(detail: u32, half_extent_mu: u64) -> u64 {
    // `world.generate` refuses a detail past 10, so its field is never larger than this.
    let side = 64 * u64::from(detail.clamp(1, MAX_DETAIL)) + 1;
    let smaller = COUNTED_HALF_EXTENT.div_ceil(half_extent_mu.max(1)).max(1);
    (side * side * PER_CELL).saturating_mul(smaller.saturating_mul(smaller))
}

/// What a worker that generates land takes at its most (the Generate tool's, [`super::propose`]).
pub(crate) fn land_bound(detail: u32, half_extent_mu: u64) -> u64 {
    (STACK + FIXED).saturating_add(generated(detail, half_extent_mu))
}

/// "3 landmasses · 38 % land".
pub(crate) fn land_readout(landmasses: u64, share: f64) -> String {
    message(
        &fantasymapcraft_base::message::Message::plural("{n} landmass · {share} % land", "{n} landmasses · {share} % land", landmasses)
            .with("share", format!("{:.0}", share * 100.0)),
    )
}

/// A readout, and what the command noted as sentences after it.
pub(crate) fn with_notes(head: String, notes: &[String]) -> String {
    if notes.is_empty() { head } else { format!("{}. {}", head.trim_end_matches('.'), notes.join(" ")) }
}

/// `worldgen::MAX_DETAIL`, as `world.generate` checks it: a copy, since `worldgen` is no
/// dependency of this crate and `engine` does not export it. A larger limit there makes the bound
/// too small, and the unit test at detail 10 does not see it: change both together.
const MAX_DETAIL: u32 = 10;

/// What a worker made: the picture and what its session made, for the readout and the tests.
pub(crate) struct Drawn {
    pixels: Pixels,
    title: Option<String>,
    /// The landmasses and share made, from `world.generate`'s report (generated starts).
    report: Option<(u64, f64)>,
    /// What the steps said (a share not met, islets left out).
    notes: Vec<String>,
    land: Vec<String>,
    paper: Option<(String, String, u64)>,
    look: Option<String>,
    samples: Option<super::size_samples::Made>,
}

/// The picture shown: the recipe it was made from, its texture (the image is let go once it is
/// uploaded), and its readout.
pub(crate) struct Picture {
    recipe: StartRecipe,
    source: Option<String>,
    title: Option<String>,
    fingerprint: u64,
    size: [u32; 2],
    texture: TextureHandle,
    readout: String,
    land: Vec<String>,
    paper: Option<(String, String, u64)>,
    look: Option<String>,
    /// What shows how large things will be ([`super::size_samples`]); a saved map's has none.
    pub(crate) samples: Option<super::size_samples::Samples>,
}

impl Picture {
    /// Its exact bytes: the textures'.
    fn bytes(&self) -> u64 {
        let [w, h] = self.texture.size();
        (w * h * 4) as u64 + self.samples.as_ref().map_or(0, super::size_samples::Samples::bytes)
    }

    pub(crate) fn recipe(&self) -> &StartRecipe {
        &self.recipe
    }

    pub(crate) fn texture(&self) -> &TextureHandle {
        &self.texture
    }

    /// The saved map's title, when it has one.
    pub(crate) fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// "3 landmasses · 38 % land", and what the generation noted.
    pub(crate) fn readout(&self) -> &str {
        &self.readout
    }
}

/// What the picture shown was made from and of (tests): its recipe, the land objects' outline
/// digests (`tools::preview::land_digest`, in layer order), the paper's pack, preset and seed, the
/// id of the look the map was given (none: the host's), its size, whether its texture is loaded, and its readout.
#[derive(Clone, Debug)]
pub struct PictureFacts {
    /// Recipe facts apply when `source` is None; file pictures use `source` and `title`.
    pub recipe: StartRecipe,
    pub source: Option<String>,
    pub title: Option<String>,
    pub fingerprint: u64,
    pub land: Vec<String>,
    pub paper: Option<(String, String, u64)>,
    pub look: Option<String>,
    pub size: [u32; 2],
    pub textured: bool,
    pub readout: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Subject {
    Recipe(Box<StartRecipe>),
    File(String),
}

impl Subject {
    fn recipe(&self) -> StartRecipe {
        match self {
            Self::Recipe(r) => (**r).clone(),
            Self::File(_) => StartRecipe::empty(MapKind::World, None),
        }
    }
    fn path(&self) -> Option<String> {
        match self {
            Self::File(p) => Some(p.clone()),
            _ => None,
        }
    }
}

enum Work {
    /// The file's admitted length, for the read stage that follows (#435).
    Sized(u64),
    Read(Vec<u8>),
    Drawn(Box<Drawn>),
    /// This program does not open the file, for this reason.
    Refused(String),
}

/// A worker under way, with the recipe it makes and the bound counted for it until it exits.
struct Running {
    worker: Worker<Result<Work, String>>,
    recipe: Subject,
    bound: u64,
    cancelled: bool,
}

/// What the slot has for a recipe (ruling 4): what Start does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Its picture is shown: Start makes it now.
    Shown,
    /// Its picture is being made, or waits to be: Start waits for it.
    Coming,
    /// Its picture failed: Start makes it with empty land (a generated start).
    Failed,
    /// No picture can be made in the memory left: Start makes it now, unseen.
    Unavailable,
}

/// What a frame's poll brought, to be said.
pub(crate) enum Came {
    Drawn,
    /// A file stage ended (its length read, or its bytes read): the next stage follows.
    Read,
    Failed(String),
    Unavailable,
}

/// The picture's slot (see the [module](self) docs).
#[derive(Default)]
pub(crate) struct Slot {
    running: Option<Running>,
    pending: Option<Subject>,
    /// A file subject's admitted length (#435): what its read stage may read at most.
    sized: Option<(Subject, u64)>,
    /// Every package a map is drawn from ([`super::packages`]).
    packs: Vec<Arc<Pack>>,
    /// Those whose things are not offered: a recipe names a package, and of its versions the new map takes one that is.
    not_offered: NotOffered,
    /// The newest recipe asked for.
    asked: Option<Subject>,
    shown: Option<Picture>,
    /// What failed and why; and whether it is a file this program does not open at all.
    failed: Option<(Subject, String, bool)>,
    unavailable: Option<Subject>,
    /// A result [`Slot::wait`] took, for the next poll.
    taken: Option<Result<Result<Work, String>, String>>,
    /// Holds the workers at their start while set (tests; development builds only).
    pub(crate) hold: Arc<AtomicBool>,
    /// Workers started (tests).
    started: u64,
    /// What the last picture made was made from and of, kept after it is let go (tests).
    last: Option<PictureFacts>,
    /// The bytes last reported to the ledger, so a change is measured again.
    pub(crate) counted: u64,
    /// A test's cap on the room a picture may take ([`Editor::cap_picture_room`]).
    room_cap: Option<u64>,
}

impl Slot {
    /// Draws with `packs` from now on. A recipe that names a package made by others may mean another version by it now, and is asked for again.
    pub(crate) fn draw_from(&mut self, packs: &[Arc<Pack>], not_offered: &NotOffered) {
        if self.packs.iter().map(|p| p.key()).eq(packs.iter().map(|p| p.key())) && self.not_offered == *not_offered {
            return;
        }
        self.packs = packs.to_vec();
        self.not_offered = not_offered.clone();
        let theirs = |id: &str| id.contains('.');
        let by_name = |r: &StartRecipe| r.look.as_ref().is_some_and(|l| theirs(&l.pack)) || r.paper.as_ref().is_some_and(|p| theirs(&p.pack));
        if matches!(&self.asked, Some(Subject::Recipe(r)) if by_name(r)) {
            self.asked = None;
        }
    }

    /// Asks for the picture of `recipe`: a new recipe replaces the pending one and cancels the
    /// running worker (which stays until it exits). "Unavailable" was said of other choices, or of
    /// a room that may have grown since: it is asked again.
    pub(crate) fn want(&mut self, recipe: &StartRecipe) {
        self.want_subject(Subject::Recipe(Box::new(recipe.unscaled())));
    }

    pub(crate) fn want_file(&mut self, path: &str) {
        self.want_subject(Subject::File(path.to_owned()));
    }

    fn want_subject(&mut self, recipe: Subject) {
        if self.asked.as_ref() == Some(&recipe) {
            return;
        }
        self.asked = Some(recipe.clone());
        self.unavailable = None;
        self.sized = None;
        self.pending = Some(recipe.clone());
        if let Some(r) = &mut self.running
            && !r.cancelled
        {
            r.worker.cancel();
            r.cancelled = true;
        }
    }

    /// What the slot has for `recipe`.
    pub(crate) fn answer(&self, recipe: &StartRecipe) -> Answer {
        self.answer_subject(&Subject::Recipe(Box::new(recipe.unscaled())))
    }

    pub(crate) fn file_answer(&self, path: &str) -> Answer {
        self.answer_subject(&Subject::File(path.to_owned()))
    }

    fn answer_subject(&self, recipe: &Subject) -> Answer {
        if self.shown.as_ref().is_some_and(|p| match recipe {
            Subject::Recipe(r) => p.source.is_none() && p.recipe == **r,
            Subject::File(path) => p.source.as_ref() == Some(path),
        }) {
            Answer::Shown
        } else if self.failed.as_ref().is_some_and(|(r, ..)| r == recipe) {
            Answer::Failed
        } else if self.unavailable.as_ref() == Some(recipe) {
            Answer::Unavailable
        } else {
            Answer::Coming
        }
    }

    /// The picture shown, if any.
    pub(crate) fn shown(&self) -> Option<&Picture> {
        self.shown.as_ref()
    }

    /// Why the picture of `recipe` failed, if it did.
    pub(crate) fn failure(&self, recipe: &StartRecipe) -> Option<&str> {
        self.failed.as_ref().filter(|(r, ..)| *r == Subject::Recipe(Box::new(recipe.unscaled()))).map(|(_, why, _)| why.as_str())
    }

    /// Why there is no picture of the map file at `path`, and whether this program does not open it at all.
    pub(crate) fn file_failure(&self, path: &str) -> Option<(&str, bool)> {
        self.failed.as_ref().filter(|(r, ..)| *r == Subject::File(path.to_owned())).map(|(_, why, refused)| (why.as_str(), *refused))
    }

    /// Whether a worker is still running (a cancelled one too): frames are asked for to see it end.
    pub(crate) fn busy(&self) -> bool {
        self.running.is_some() || self.taken.is_some() || self.pending.is_some()
    }

    /// What the slot holds for the ledger: the bound while a worker runs (it covers the picture
    /// shown beside it), else the picture shown, exactly.
    pub(crate) fn counted_bytes(&self) -> u64 {
        match &self.running {
            Some(r) => r.bound,
            None => self.shown.as_ref().map_or(0, Picture::bytes),
        }
    }

    /// Back or Start: the picture shown and its texture go at once, nothing more is asked, and a
    /// worker still running is cancelled and kept (and counted) until it exits.
    pub(crate) fn release(&mut self) {
        self.shown = None;
        self.pending = None;
        self.sized = None;
        self.asked = None;
        self.failed = None;
        self.unavailable = None;
        if let Some(r) = &mut self.running {
            r.worker.cancel();
            r.cancelled = true;
        }
    }

    /// The picture shown is gone with the graphics device: unless another is on its way, it is asked for again.
    pub(crate) fn forget_picture(&mut self) {
        if self.shown.take().is_some() && self.running.is_none() && self.pending.is_none() {
            self.asked = None;
        }
    }

    /// Takes a finished worker's result: a cancelled one's is dropped; otherwise its picture is
    /// made a texture on `ctx` and shown, or its failure kept. Then the pending recipe starts
    /// when none runs and `room()` (the bytes the budget leaves for it) holds its bound.
    pub(crate) fn poll(
        &mut self,
        ctx: &Context,
        registry: &Arc<Registry>,
        limits: MemoryLimits,
        files: &Arc<dyn Files>,
        room: &mut dyn FnMut() -> u64,
    ) -> Option<Came> {
        let mut came = None;
        let mut loaded = None;
        let finished = match self.taken.take() {
            Some(done) => Some(done),
            None => self.running.as_ref().and_then(|r| r.worker.poll()),
        };
        if let Some(done) = finished
            && let Some(r) = self.running.take()
            && !r.cancelled
        {
            came = Some(match done.and_then(|d| d) {
                Ok(Work::Sized(len)) => {
                    self.sized = Some((r.recipe.clone(), len));
                    self.pending = Some(r.recipe);
                    Came::Read
                }
                Ok(Work::Read(bytes)) => {
                    loaded = Some(bytes);
                    self.pending = Some(r.recipe);
                    Came::Read
                }
                Ok(Work::Drawn(drawn)) => {
                    let drawn = *drawn;
                    let image = egui::ColorImage::from_rgba_premultiplied([drawn.pixels.width() as usize, drawn.pixels.height() as usize], drawn.pixels.rgba());
                    let texture = ctx.load_texture("start picture", image, TextureOptions::LINEAR);
                    let readout = match &r.recipe {
                        Subject::Recipe(recipe) => readout(recipe, &drawn),
                        Subject::File(_) => drawn.title.clone().unwrap_or_default(),
                    };
                    let size = [drawn.pixels.width(), drawn.pixels.height()];
                    let fingerprint = drawn.pixels.rgba().iter().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(*b)));
                    self.failed = None;
                    self.shown = Some(Picture {
                        recipe: r.recipe.recipe(),
                        source: r.recipe.path(),
                        title: drawn.title,
                        fingerprint,
                        size,
                        texture,
                        readout,
                        land: drawn.land,
                        paper: drawn.paper,
                        look: drawn.look,
                        samples: drawn.samples.map(|made| super::size_samples::Samples::of(made, ctx)),
                    });
                    self.last = self.facts();
                    Came::Drawn
                }
                Ok(Work::Refused(why)) => {
                    self.shown = None;
                    self.failed = Some((r.recipe, why.clone(), true));
                    Came::Failed(why)
                }
                Err(why) => {
                    // The picture is removed: it showed other choices (ruling 4).
                    self.shown = None;
                    self.failed = Some((r.recipe, why.clone(), false));
                    Came::Failed(why)
                }
            });
        }
        if self.running.is_none()
            && let Some(recipe) = self.pending.take()
        {
            // A file's stage (#435): its length first (admitted at the fixed parts alone),
            // then its read at twice the admitted length, then its decode at the bytes read.
            // `admitted` is the length the read stage may read at most (the archive cap when
            // the authority cannot tell the length).
            let admitted = match &recipe {
                Subject::File(_) => self.sized.as_ref().filter(|(s, _)| s == &recipe).map(|(_, len)| *len),
                Subject::Recipe(_) => None,
            };
            let need = match &recipe {
                Subject::Recipe(r) => bound(r),
                Subject::File(path) => match loaded.as_ref() {
                    Some(bytes) => match file_bound(bytes) {
                        Ok(need) => need,
                        Err(error) => {
                            let why = super::files::not_opened(path, bytes, &error.message());
                            self.shown = None;
                            self.failed = Some((recipe, why.clone(), true));
                            return Some(Came::Failed(why));
                        }
                    },
                    None => match admitted {
                        Some(len) => read_bound(len),
                        None => read_bound(0),
                    },
                },
            };
            if need > room() {
                self.shown = None;
                self.unavailable = Some(recipe);
                return Some(Came::Unavailable);
            }
            // Past the hard cap the file is refused as an oversized one, as Open refuses it
            // today — but only once the room held the admission above for it.
            if let Some(len) = admitted
                && len > BundleLimits::default().max_archive_bytes()
                && let Subject::File(path) = &recipe
            {
                let why = trf("{path} is larger than a map file can be.", &[("path", path)]);
                self.shown = None;
                self.failed = Some((recipe, why.clone(), true));
                return Some(Came::Failed(why));
            }
            let (registry, made, hold) = (Arc::clone(registry), recipe.clone(), Arc::downgrade(&self.hold));
            let (files, packs, not_offered) = (Arc::clone(files), self.packs.clone(), self.not_offered.clone());
            match Worker::start("start picture", move |cancel| {
                wait_while_held(&hold);
                if cancel.is_cancelled() {
                    return Err(tr("Preview cancelled").to_owned());
                }
                let packs = Loaded { packs: &packs, not_offered: &not_offered };
                match made {
                    Subject::Recipe(recipe) => draw(&registry, packs, &recipe, limits, cancel).map(|d| Work::Drawn(Box::new(d))),
                    Subject::File(path) => match loaded {
                        Some(bytes) => match Session::from_bundle(&bytes, None, &BundleLimits::default()) {
                            Ok(session) => draw_file(&registry, packs.packs, session, limits, cancel).map(|d| Work::Drawn(Box::new(d))),
                            Err(e) => Ok(Work::Refused(super::files::not_opened(&path, &bytes, &e.message()))),
                        },
                        None => match admitted {
                            Some(len) => super::files::read_file_limited(files.as_ref(), &path, len).map(Work::Read),
                            None => super::files::file_len(files.as_ref(), &path).map(|len| len.map_or_else(Work::Refused, Work::Sized)),
                        },
                    },
                }
            }) {
                Ok(worker) => {
                    self.unavailable = None;
                    self.started += 1;
                    self.running = Some(Running { worker, recipe, bound: need, cancelled: false });
                }
                Err(why) => {
                    self.shown = None;
                    self.failed = Some((recipe, why.clone(), false));
                    return Some(Came::Failed(why));
                }
            }
        }
        came
    }

    /// Waits at most `within` for the running worker to end, keeping its result for the next poll
    /// (tests): whether it ended.
    pub(crate) fn wait(&mut self, within: Duration) -> bool {
        if self.taken.is_some() {
            return true;
        }
        let Some(r) = &self.running else { return false };
        match r.worker.wait(within) {
            Some(done) => {
                self.taken = Some(done);
                true
            }
            None => false,
        }
    }

    /// What the picture shown was made from and of (tests).
    pub(crate) fn facts(&self) -> Option<PictureFacts> {
        self.shown.as_ref().map(|p| PictureFacts {
            recipe: p.recipe.clone(),
            source: p.source.clone(),
            title: p.title.clone(),
            fingerprint: p.fingerprint,
            land: p.land.clone(),
            paper: p.paper.clone(),
            look: p.look.clone(),
            size: p.size,
            textured: p.texture.size() == p.size.map(|s| s as usize),
            readout: p.readout.clone(),
        })
    }
}

/// Read admission (#435) covers the growing input vector (up to twice the admitted file
/// length), the read buffer, stack and retained pictures. At an admitted length of 0 it is
/// the sizing stage's admission: the fixed parts alone. Decode admission uses the actual
/// input length plus the checked directory's unpacked size: 64 times the latter for the
/// format reader's documented 16x JSON expansion with fourfold headroom for the map,
/// derivation and raster, plus twice the input length, fixed
/// host/session overhead and five picture copies.
/// Like `bound`, these are conservative estimates, not proofs of renderer allocation peaks.
fn read_bound(len: u64) -> u64 {
    len.saturating_mul(2).saturating_add(64 << 10).saturating_add(STACK + FIXED + PICTURES * PICTURE)
}

fn file_bound(bytes: &[u8]) -> Result<u64, fantasymapcraft_format::FormatError> {
    // Directory admission checks structure and declared sizes without unpacking any entry.
    let unpacked = fantasymapcraft_format::zip::unpacked_size(bytes, &BundleLimits::default())?;
    Ok((bytes.len() as u64).saturating_mul(2).saturating_add(unpacked.saturating_mul(64)).saturating_add(STACK + FIXED + PICTURES * PICTURE))
}

fn draw_file(registry: &Registry, packs: &[Arc<Pack>], session: Session, limits: MemoryLimits, cancel: &CancelToken) -> Result<Drawn, String> {
    let failed = |e: &dyn Explain| message(&e.message());
    if cancel.is_cancelled() {
        return Err(tr("Preview cancelled").to_owned());
    }
    let kind = session.map().ok_or_else(|| tr("The picture's map was not made.").to_owned())?.kind();
    let look = fantasymapcraft_tools::packs::host_look(kind).map_err(|e| failed(&e))?;
    let mut session = session
        .with_packs(packs.iter().cloned())
        .with_fonts(fantasymapcraft_tools::host_fonts())
        .with_look(look)
        .with_memory_limits(limits)
        .map_err(|e| failed(&e))?;
    let outcome = registry
        .invoke(&mut session, "render.preview", json!({"max_side": SIDE}), &Authority::without_files(Caller::Ui), cancel, &NoProgress)
        .map_err(|e| failed(&e))?;
    let pixels = outcome.image.ok_or_else(|| tr("The picture was not drawn.").to_owned())?;
    let map = session.map().ok_or_else(|| tr("The picture's map was not made.").to_owned())?;
    let title = Some(map.meta().title.clone()).filter(|t| !t.trim().is_empty());
    let paper = map.paper().map(|p| (p.preset.pack.as_str().to_owned(), p.preset.id.as_str().to_owned(), p.seed.0));
    Ok(Drawn { pixels, title, report: None, notes: Vec::new(), land: land_digests(map), paper, look: look_of(map), samples: None })
}

/// Waits while the tests hold the workers, as a long generation would: a cancel is seen once it
/// is let go, as `world.generate` sees one only between its stages, so a cancelled worker stays
/// running while held (ruling 5's test needs that). It ends when let go or when its editor is
/// gone (the slot that owns the hold dropped: no thread is left waiting). Development builds
/// only: a release build compiles no wait.
fn wait_while_held(hold: &Weak<AtomicBool>) {
    #[cfg(debug_assertions)]
    while hold.upgrade().is_some_and(|h| h.load(Ordering::Relaxed)) {
        std::thread::park_timeout(Duration::from_millis(2));
    }
    #[cfg(not(debug_assertions))]
    let _ = (hold, Ordering::Relaxed);
}

/// The readout of a picture: the land made, from its request's outcome, and what it noted.
fn readout(recipe: &StartRecipe, drawn: &Drawn) -> String {
    let head = match (&recipe.land, drawn.report) {
        (StartLand::Generated(_), Some((n, share))) => land_readout(n, share),
        (StartLand::Page, _) => tr("Land all over").to_owned(),
        _ if recipe.kind == MapKind::World => tr("Empty sea").to_owned(),
        _ if recipe.kind == MapKind::Battle && recipe.outdoors => tr("Outdoors, on grass").to_owned(),
        _ if recipe.kind == MapKind::Battle => tr("On rock").to_owned(),
        _ => tr("Empty map").to_owned(),
    };
    with_notes(head, &drawn.notes)
}

/// The id of the look the map was given; none for a map in its host's look.
fn look_of(map: &Map) -> Option<String> {
    map.look().uniform_look().map(|l| l.id.as_str().to_owned())
}

/// Each land object's outline digest, in layer order (the same for the picture's map and Start's).
pub(crate) fn land_digests(map: &Map) -> Vec<String> {
    let Some(layer) = map.layer(CoreKind::WorldLand) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|id| match map.object(*id)?.payload() {
            Payload::Painted { painted, .. } => Some(fantasymapcraft_tools::preview::land_digest(&painted.outline.to_region())),
            _ => None,
        })
        .collect()
}

/// The recipe made and drawn on a session of its own (see the [module](self) docs).
fn draw(registry: &Registry, packs: Loaded<'_>, recipe: &StartRecipe, limits: MemoryLimits, cancel: &CancelToken) -> Result<Drawn, String> {
    let (mut session, report, notes) = make(registry, packs, recipe, limits, cancel)?;
    let authority = Authority::without_files(Caller::Ui);
    let outcome =
        registry.invoke(&mut session, "render.preview", json!({ "max_side": SIDE }), &authority, cancel, &NoProgress).map_err(|r| message(&r.message()))?;
    let pixels = outcome.image.ok_or_else(|| tr("The picture was not drawn.").to_owned())?;
    let samples = super::size_samples::make(registry, &session, cancel);
    let map = session.map().ok_or_else(|| tr("The picture's map was not made.").to_owned())?;
    let paper = map.paper().map(|p| (p.preset.pack.as_str().to_owned(), p.preset.id.as_str().to_owned(), p.seed.0));
    Ok(Drawn { pixels, title: None, report, notes, land: land_digests(map), paper, look: look_of(map), samples })
}

/// A recipe made: its session, the land's report (landmasses and share made) and what the steps
/// noted.
type Made = (Session, Option<(u64, f64)>, Vec<String>);

/// The recipe's steps on a session of its own, never attached, with no files.
fn make(registry: &Registry, packs: Loaded<'_>, recipe: &StartRecipe, limits: MemoryLimits, cancel: &CancelToken) -> Result<Made, String> {
    let failed = |e: &dyn Explain| message(&e.message());
    let look = fantasymapcraft_tools::packs::host_look(recipe.kind).map_err(|e| failed(&e))?;
    let mut session = Session::new()
        .with_fonts(fantasymapcraft_tools::host_fonts())
        .with_packs(packs.packs.iter().cloned())
        .with_look(look)
        .with_memory_limits(limits)
        .map_err(|e| failed(&e))?;
    session.set_not_offered(packs.not_offered.clone());
    // No files: previewing writes nothing anywhere.
    let authority = Authority::without_files(Caller::Ui);
    let mut run = |tool: &str, params: Value| registry.invoke(&mut session, tool, params, &authority, cancel, &NoProgress).map_err(|r| message(&r.message()));
    run("map.new", recipe.map_params())?;
    let (mut report, mut notes) = (None, Vec::new());
    for step in recipe.steps() {
        let Some((tool, params)) = recipe.step(step) else { continue };
        let outcome = run(tool, params)?;
        // The session is never attached: "not saved to disk" is its nature, not news.
        notes.extend(outcome.notices.iter().map(message).filter(|n| n != fantasymapcraft_engine::session::NOT_SAVED));
        if let Some(r) = outcome.value.get("report") {
            let n = r.get("landmasses").and_then(Value::as_u64).unwrap_or(0);
            report = Some((n, r.get("land_share").and_then(Value::as_f64).unwrap_or(0.0)));
        }
    }
    Ok((session, report, notes))
}

impl Editor {
    /// The frame's poll of the picture's slot. The room the budget leaves for a picture, read only
    /// when one is to start: with a map open, the session's cache allowance less the canvas's caches
    /// and the box workers it keeps; with none, the host's budget less those (a test's cap, if set,
    /// below that).
    pub(crate) fn poll_picture(&mut self, ctx: &Context) -> Option<Came> {
        let others = self.recent_probe_bytes().saturating_add(self.proposals.counted_bytes());
        let Editor { picture, session, canvas, retired, host, registry, .. } = self;
        let cap = picture.room_cap;
        let mut room = || {
            let retired = retired.iter().map(crate::canvas::select::Boxing::bytes).fold(0u64, u64::saturating_add);
            let room = if session.map().is_some() {
                session.cache_allowance().saturating_sub(canvas.bytes()).saturating_sub(retired)
            } else {
                // The packs the picture shares are in memory (the editor read them as it began), and no session counts them here.
                host.memory.budget.saturating_sub(fantasymapcraft_tools::packs::host_packs_bytes()).saturating_sub(retired)
            };
            let room = room.saturating_sub(others);
            cap.map_or(room, |c| room.min(c))
        };
        picture.poll(ctx, registry, host.memory, &host.files, &mut room)
    }

    /// Caps the room the budget leaves for a picture, standing in for memory taken and freed
    /// elsewhere (tests); `None` lifts the cap.
    pub fn cap_picture_room(&mut self, cap: Option<u64>) {
        self.picture.room_cap = cap;
    }

    /// What the picture shown was made from and of, if one is shown (tests).
    pub fn picture(&self) -> Option<PictureFacts> {
        self.picture.facts()
    }

    /// What the last picture made was made from and of, kept after Start or Back let it go
    /// (tests).
    pub fn last_picture(&self) -> Option<PictureFacts> {
        self.picture.last.clone()
    }

    /// Holds the picture's workers at their start until released, so a pending picture can be
    /// seen (tests). Development builds only: a release build compiles no wait.
    pub fn hold_pictures(&mut self, on: bool) {
        self.picture.hold.store(on, Ordering::Relaxed);
    }

    /// How many picture workers have started (tests).
    pub fn pictures_started(&self) -> u64 {
        self.picture.started
    }

    /// Waits at most `within` for the picture's running worker to end (tests): whether none runs
    /// now. Its result is taken on the next frame.
    pub fn wait_for_picture(&mut self, within: Duration) -> bool {
        self.picture.running.is_none() || self.picture.wait(within)
    }

    /// Whether the picture's slot still has work: a worker running (a cancelled one too) or a
    /// recipe waiting to start (tests).
    pub fn picture_busy(&self) -> bool {
        self.picture.busy()
    }

    /// What the picture's slot holds for the memory ledger now (tests).
    pub fn picture_bytes(&self) -> u64 {
        self.picture.counted_bytes()
    }

    /// The stated upper bound of the picture of `recipe` (verify ruling 2).
    pub fn picture_bound(recipe: &StartRecipe) -> u64 {
        bound(recipe)
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_derive::CancelToken;
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::MemoryLimits;

    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::{MAX_DETAIL, Slot, bound, make};

    /// How many times the ledger's figure the work's counted peak may be (56 counted, at the settings below).
    const PEAK_OVER_LEDGER: u64 = 64;
    use crate::app::{StartGenerated, StartLand, StartPaper, StartRecipe};

    /// Verify ruling 2's guard: the picture's session at its most (detail 10, the settings that
    /// held most when counted), by its own ledger, stays well inside the land's part of the bound.
    /// A ledger figure, not a peak, so it catches gross growth of what is stored (the land, its
    /// region, history) or a bound cut too far, not every byte.
    #[test]
    fn the_pictures_session_at_its_most_stays_inside_the_bound() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut recipe = StartRecipe::empty(MapKind::World, None);
        recipe.paper = Some(StartPaper { pack: fantasymapcraft_engine::looks::BASICS_PACK.into(), preset: "aged".into(), seed: 7 });
        recipe.land =
            StartLand::Generated(StartGenerated { land_share: 0.6, roughness: 1.0, landmasses: 64, size_spread: 0.0, detail: MAX_DETAIL, land_seed: 17 });
        let (mut session, report, _) = make(
            &registry,
            fantasymapcraft_engine::Loaded::all(&fantasymapcraft_tools::packs::host_packs().unwrap()),
            &recipe,
            MemoryLimits::default(),
            &CancelToken::new(),
        )
        .unwrap();
        assert!(report.is_some_and(|(n, _)| n > 1), "land was made");
        let accounts = session.measure_memory().accounts;
        // The packs are no part of the land, and none of the picture's: they are the very ones every session has.
        let held = accounts.held() - accounts.packs;
        let ours = fantasymapcraft_tools::packs::host_packs().unwrap();
        assert!(session.packs().len() == ours.len() && session.packs().iter().zip(&ours).all(|(a, b)| Arc::ptr_eq(a, b)));
        // The land's part of the bound alone (an empty map's session holds a few kilobytes). The
        // work's counted peak here was 56 times this ledger figure (126 MiB against 2.3 MiB):
        // the bound must hold 64 times it, so stored land three times as large, or the land's
        // part of the bound cut to a third, fails here.
        let mut empty = recipe.clone();
        empty.land = StartLand::Empty;
        let land = bound(&recipe) - bound(&empty);
        assert!(
            held > 0 && held.saturating_mul(PEAK_OVER_LEDGER) < land,
            "the ledger's {held} bytes, times {PEAK_OVER_LEDGER}, inside the land's part of the bound, {land}"
        );
    }

    /// Nit 12: a worker held by the tests ends once the slot that owns the hold is gone (its
    /// editor dropped while held), so no thread is left waiting.
    #[test]
    fn a_held_worker_ends_when_its_slot_is_gone() {
        let registry = Arc::new(fantasymapcraft_tools::registry().unwrap());
        let mut slot = Slot::default();
        slot.hold.store(true, Ordering::Relaxed);
        slot.want(&StartRecipe::empty(MapKind::Battle, None));
        slot.poll(
            &egui::Context::default(),
            &registry,
            MemoryLimits::default(),
            &(Arc::new(fantasymapcraft_platform::authority::UserAuthority) as Arc<dyn fantasymapcraft_base::io::Authority>),
            &mut || u64::MAX,
        );
        let running = slot.running.take().unwrap();
        assert!(running.worker.wait(Duration::from_millis(50)).is_none(), "held");
        drop(slot);
        assert!(running.worker.wait(Duration::from_secs(30)).is_some(), "it ends once its slot is gone");
    }
}
