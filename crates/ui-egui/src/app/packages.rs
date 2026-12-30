//! The packages of symbols, papers and looks a person has (D357): the program's own, and those they added
//! ([`fantasymapcraft_tools::shelf::PackShelf`]). Their window is [`crate::panels::packages`].
//!
//! **Beside the window.** The folder is read and changed on a thread of its own, one [`Ask`] after another; what it has then comes back whole
//! ([`Listed`]). A chosen file is read there too, and no further once nobody waits for it. A tick is taken at once and written down after. Until the folder is read the first time, a map is drawn with the program's own.
//!
//! **What a session gets.** Every package there is, shown or not, so that a map is drawn the same whatever is ticked ([`Editor::loaded_packs`]); and
//! which of them the lists leave out, each version by itself (`Session::set_not_offered`). Another set goes to the open map once no edit is
//! under way (`Session::set_packs`). **Which version** a list shows is the engine's rule and no other, the one its commands take a package by:
//! `Loaded::offered`, of what the open map lists, and of nothing where there is no map yet.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use egui::Context;
use fantasymapcraft_base::io::{Authority as Files, IoRefusal, PathRequest};
use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_doc::{MapKind, PackRef};
use fantasymapcraft_engine::{Loaded, NotOffered, ToolError};
use fantasymapcraft_format::fmpack;
use fantasymapcraft_pack::{Mode, Pack, PackId, PackKey};
use fantasymapcraft_tools::shelf::{Considered, Listed, PackShelf};

use super::{Choice, Editor, Prompt};
use crate::i18n::{message, tr, tr_text, trf};
use crate::jobs::Worker;

/// What the folder of packages is asked.
#[derive(Clone, Debug)]
pub(crate) enum Ask {
    List,
    /// What the file at a path has in it, before anything is added; with the number of the choice.
    Consider(u64, String),
    /// The same of a file that was fetched and is all here.
    Weigh(u64, Arc<[u8]>),
    Add {
        bytes: Arc<[u8]>,
        /// It may stand in for the person's other versions of it.
        stands_in: bool,
        name: String,
    },
    Remove(PackKey, String),
    Show(PackKey, bool),
    ShowOurs(PackId, bool),
}

/// What came of one.
enum Answer {
    Listed(Listed),
    /// With the file's bytes, which are what is added.
    Considered(Box<Considered>, Arc<[u8]>),
}

type Done = (PackShelf, Result<Answer, ToolError>);

/// A package that is about to be added.
#[derive(Debug, Default)]
pub(crate) struct Adding {
    /// The file it was chosen as.
    pub file: String,
    /// Which choice of a file it is, of all since the program began.
    pub choice: u64,
    /// The file, once it is read.
    pub bytes: Arc<[u8]>,
    /// What is in it, once it is read.
    pub what: Option<Considered>,
    /// Whether it may be used for maps made with another version that is not here: the person's word, no until they say yes.
    pub instead: bool,
    /// It was chosen for what the open map lacks.
    pub for_map: bool,
    /// Why it cannot be added.
    pub refused: Option<Refusal>,
    /// Where it was fetched from, if it was.
    pub from: Option<From>,
    /// The package and version the list there said it is.
    pub expected: Option<(PackId, u32)>,
}

/// Where a package was fetched from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum From {
    /// Our own list, which is signed.
    Ours,
    /// An address of the person's.
    Address(String),
}

/// Why a file cannot be added as a package.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// It is none, or is damaged.
    NoPackage,
    /// In words.
    Why(String),
}

#[derive(Default)]
pub(crate) struct Packages {
    /// The folder, but while it is being read or changed.
    shelf: Option<PackShelf>,
    /// Why packages cannot be added here.
    pub without: Option<String>,
    pub listed: Listed,
    /// Every package there is, ours first.
    loaded: Vec<Arc<Pack>>,
    work: Option<(Ask, Worker<Done>)>,
    asks: VecDeque<Ask>,
    pub adding: Option<Adding>,
    /// How many files were chosen so far.
    choices: u64,
    /// What was done last, or went wrong (`true`): said in the window, over which the status line is not read.
    pub told: Option<(String, bool)>,
    /// The open map is not drawn with `loaded` yet.
    due: bool,
    /// The folder was read once, or there is none: what a map lacks is known.
    read: bool,
    /// The map and the packages it lacks that the person was told of and let be.
    let_be: Option<(fantasymapcraft_base::MapId, BTreeSet<String>)>,
    /// Those whose things the lists do not offer.
    not_shown: NotOffered,
}

impl Packages {
    /// Whether the folder is being read or changed.
    pub(crate) fn working(&self) -> bool {
        self.work.is_some() || !self.asks.is_empty()
    }

    pub(crate) fn not_shown(&self) -> &NotOffered {
        &self.not_shown
    }

    /// The number of another choice of a file.
    pub(crate) fn next_choice(&mut self) -> u64 {
        self.choices += 1;
        self.choices
    }

    /// Whether `ask` is about a file that is no longer looked at: the person cancelled, or chose another.
    fn passed(&self, ask: &Ask) -> bool {
        matches!(ask, Ask::Consider(choice, _) | Ask::Weigh(choice, _) if self.adding.as_ref().is_none_or(|a| a.choice != *choice))
    }
}

/// The package's file at `path`, at most as large as one can be; `go_on` is asked between two parts of it.
fn read_package(files: &dyn Files, path: &str, go_on: &mut dyn FnMut() -> bool) -> Result<Vec<u8>, Message> {
    let unread = |e: IoRefusal| Message::new("The file cannot be read: {why}").with("why", Arg::Literal(e.message().english()));
    let mut source = files.open_read(&PathRequest::new(path).map_err(unread)?).map_err(unread)?;
    let (mut bytes, mut part) = (Vec::new(), vec![0u8; 64 << 10]);
    while go_on() {
        let read = source.read(&mut part).map_err(unread)?;
        let Some(read) = part.get(..read).filter(|r| !r.is_empty()) else { return Ok(bytes) };
        if (bytes.len() + read.len()) as u64 > fmpack::MAX_FILE_BYTES {
            // What only a later program can read may be larger, and its start says so.
            let newer = fmpack::needs_newer(&bytes).map(|e| e.message());
            return Err(newer.unwrap_or_else(|| Message::new("The file is larger than a package can be.")));
        }
        bytes.extend_from_slice(read);
    }
    Err(Message::new("Reading the file was stopped."))
}

fn run(shelf: &mut PackShelf, files: &dyn Files, ask: &Ask, ours: &[Arc<Pack>], go_on: &mut dyn FnMut() -> bool) -> Result<Answer, ToolError> {
    match ask {
        Ask::List => {}
        Ask::Consider(_, path) => {
            let bytes: Arc<[u8]> = read_package(files, path, go_on).map_err(ToolError::Failed)?.into();
            return shelf.consider(&bytes, ours, go_on).map(|c| Answer::Considered(Box::new(c), bytes));
        }
        Ask::Weigh(_, bytes) => return shelf.consider(bytes, ours, go_on).map(|c| Answer::Considered(Box::new(c), Arc::clone(bytes))),
        Ask::Add { bytes, stands_in, .. } => drop(shelf.add(bytes, *stands_in, ours, go_on)?),
        Ask::Remove(key, _) => shelf.remove(key)?,
        Ask::Show(key, shown) => shelf.set(key, Some(*shown), None)?,
        Ask::ShowOurs(id, shown) => shelf.show_ours(id, *shown, ours)?,
    }
    shelf.list(go_on).map(Answer::Listed)
}

/// Every package that comes with the program, the ones it keeps for tests and old maps too.
pub(crate) fn own_packs() -> Vec<Arc<Pack>> {
    fantasymapcraft_tools::packs::host_packs().map(|all| all.to_vec()).unwrap_or_default()
}

/// What the lists call the paper `preset` of `pack`: one of the program's own by its preset alone, another's with its package before it.
pub(crate) fn paper_key(pack: &str, preset: &str) -> String {
    if pack.contains('.') { format!("{pack}/{preset}") } else { preset.to_owned() }
}

/// The package and the preset of the paper that is called `key` in the lists ([`paper_key`]).
pub(crate) fn paper_of(key: &str) -> (&str, &str) {
    key.split_once('/').unwrap_or((fantasymapcraft_engine::looks::BASICS_PACK, key))
}

/// The papers of `packs` that are offered on a map that lists the packages `listed`, each with its name: the program's own first.
pub(crate) fn papers_of(packs: Loaded<'_>, listed: &[PackRef]) -> Vec<(String, String)> {
    let ours = fantasymapcraft_engine::looks::BASICS_PACK;
    let theirs: BTreeSet<&str> = packs.packs.iter().filter(|p| !p.is_ours()).map(|p| p.manifest().id.as_str()).collect();
    let shown = std::iter::once(ours).chain(theirs).filter_map(|id| packs.offered(listed, id));
    shown.flat_map(|p| p.papers().map(|paper| (paper_key(p.manifest().id.as_str(), paper.id.as_str()), paper.name.clone()))).collect()
}

/// The packages that come with the program and are told of: not those it keeps for itself, for tests and for old maps.
pub(crate) const OURS: [&str; 6] = ["world-parchment", "world-pencil", "world-marker", "city-market-town", "battle-stone-and-timber", "basics"];

impl Editor {
    /// Opens the folder of packages, which is read from the next frame on.
    pub(super) fn begin_packages(&mut self) {
        self.packages.loaded = own_packs();
        self.picture.draw_from(&self.packages.loaded, &self.packages.not_shown);
        let folder = self.host.app.as_ref().map(|app| app.packs());
        match folder {
            Some(Ok(Some(dir))) => {
                self.packages.shelf = Some(PackShelf::new(dir));
                self.packages.asks.push_back(Ask::List);
            }
            Some(Err(e)) => self.packages.without = Some(trf("Packages cannot be added: {why}", &[("why", &message(&e.message()))])),
            // A page keeps none.
            _ if cfg!(target_arch = "wasm32") => {
                self.packages.without = Some(tr("Packages can't be kept in the browser. Install FantasyMapCraft on your computer to use them.").to_owned());
            }
            _ => self.packages.without = Some(tr("Packages cannot be added here: there is no folder to keep them in.").to_owned()),
        }
    }

    /// Every package a map is drawn from: the program's own, then those added.
    pub(crate) fn loaded_packs(&self) -> Vec<Arc<Pack>> {
        self.packages.loaded.clone()
    }

    /// The same, for choosing among them where no map is open.
    fn packages_here(&self) -> Loaded<'_> {
        Loaded { packs: &self.packages.loaded, not_offered: &self.packages.not_shown }
    }

    /// The papers offered on the open map, each with its name.
    pub(crate) fn map_papers(&self) -> Vec<(String, String)> {
        self.session.view().0.map(|map| papers_of(self.session.loaded(), map.packs())).unwrap_or_default()
    }

    /// What the paper `preset` of `pack` on the open map is called, offered or not; what the map calls it where its package is not here.
    pub(crate) fn paper_name(&self, pack: &str, preset: &str) -> String {
        let listed = self.session.view().0.map(|m| m.packs()).unwrap_or_default();
        let paper = self.session.loaded().choose(listed, pack).and_then(|p| p.papers().find(|paper| paper.id.as_str() == preset));
        paper.map_or_else(|| preset.to_owned(), |paper| tr_text(&paper.name))
    }

    pub(crate) fn ask_packages(&mut self, ask: Ask) {
        self.packages.asks.push_back(ask);
    }

    /// Reads the folder again: another window may have changed it, or a person.
    pub(crate) fn look_for_packages(&mut self) {
        if self.packages.without.is_none() && !self.packages.asks.iter().any(|a| matches!(a, Ask::List)) {
            self.ask_packages(Ask::List);
        }
    }

    /// Once a frame: takes what the folder was asked, asks the next, and gives the open map its packages.
    pub(crate) fn packages_frame(&mut self, ctx: &Context) {
        self.packages_window.rest();
        if let Some(done) = self.packages.work.as_ref().and_then(|(_, w)| w.poll()) {
            let ask = self.packages.work.take().map(|(ask, _)| ask);
            match done {
                Ok((shelf, answer)) => {
                    self.packages.shelf = Some(shelf);
                    if let Some(ask) = ask {
                        self.packages_answer(ask, answer);
                    }
                }
                // Its thread ended without giving the folder back: it is opened anew.
                Err(why) => {
                    self.tell_of_packages(why, true);
                    if let Some(Ok(Some(dir))) = self.host.app.as_ref().map(|app| app.packs()) {
                        self.packages.shelf = Some(PackShelf::new(dir));
                    }
                }
            }
        }
        // A file nobody waits for any more is read no further.
        if let Some((ask, work)) = &self.packages.work
            && self.packages.passed(ask)
        {
            work.cancel();
        }
        let mut asks = std::mem::take(&mut self.packages.asks);
        asks.retain(|ask| !self.packages.passed(ask));
        self.packages.asks = asks;
        if self.packages.work.is_none()
            && let Some(ask) = self.packages.asks.pop_front()
            && let Some(mut shelf) = self.packages.shelf.take()
        {
            let (of, files) = (ask.clone(), Arc::clone(&self.host.files));
            let work = move |cancel: &fantasymapcraft_derive::CancelToken| {
                let answer = run(&mut shelf, files.as_ref(), &of, &own_packs(), &mut || !cancel.is_cancelled());
                (shelf, answer)
            };
            match Worker::start_waking("the folder of packages", ctx.clone(), work) {
                Ok(w) => self.packages.work = Some((ask, w)),
                Err(why) => self.tell_of_packages(why, true),
            }
        }
        self.downloads_frame(ctx);
        if self.packages.due {
            self.give_packages();
        }
        // Another map's session is told too.
        if *self.session.not_offered() != self.packages.not_shown {
            self.session.set_not_offered(self.packages.not_shown.clone());
        }
    }

    fn packages_answer(&mut self, ask: Ask, answer: Result<Answer, ToolError>) {
        match (ask, answer) {
            (Ask::Consider(choice, _) | Ask::Weigh(choice, _), answer) => {
                // Another file was chosen since, or none is any more.
                let Some(adding) = self.packages.adding.as_mut().filter(|a| a.choice == choice) else { return };
                match answer {
                    Ok(Answer::Considered(what, _))
                        if adding.expected.as_ref().is_some_and(|(id, version)| {
                            let is = what.pack.manifest();
                            (&is.id, is.version) != (id, *version)
                        }) =>
                    {
                        adding.refused = Some(Refusal::Why(tr("It is not the package its list tells of. Tell whoever keeps the list.").to_owned()));
                    }
                    Ok(Answer::Considered(what, bytes)) => (adding.what, adding.bytes) = (Some(*what), bytes),
                    Ok(Answer::Listed(_)) => {}
                    Err(e) => adding.refused = Some(refusal(&e.message())),
                }
            }
            (ask, Ok(Answer::Listed(listed))) => {
                self.packages.listed = listed;
                self.packages.read = true;
                self.packages.due = true;
                let said = match ask {
                    Ask::Add { name, stands_in, .. } => {
                        let adding = self.packages.adding.take();
                        let added = adding.as_ref().and_then(|a| a.what.as_ref()).map(|c| c.pack.key());
                        let mut said = trf("{name} is added: its things are offered in the lists.", &[("name", &name)]);
                        if let Some(key) = added.as_ref().filter(|_| adding.as_ref().is_some_and(|a| a.for_map)) {
                            let does = |l: &crate::canvas::Lacks| l.is(key) || stands_in && l.pack == key.id.as_str();
                            let still: Vec<String> = self.lacking().iter().filter(|l| !does(l)).map(|l| format!("“{}”", l.name())).collect();
                            if !still.is_empty() {
                                said = format!("{said} {}", trf("This map still needs {names}.", &[("names", &still.join(", "))]));
                            }
                        }
                        // Of what was fetched, the list it is from is gone on with.
                        if adding.is_some_and(|a| a.from.is_some()) {
                            self.packages_window.ask();
                        } else {
                            self.packages_window.to = added;
                        }
                        said
                    }
                    Ask::Remove(_, name) => trf("{name} is removed. Maps that use it show it again once its file is added again.", &[("name", &name)]),
                    _ => return,
                };
                self.tell_of_packages(said, false);
            }
            (_, Ok(Answer::Considered(..))) => {}
            (ask, Err(e)) => {
                let why = message(&e.message());
                if let (Ask::Add { .. }, Some(adding)) = (&ask, &mut self.packages.adding) {
                    adding.refused = Some(refusal(&e.message()));
                }
                self.tell_of_packages(why, true);
                // What the lists show may not be what is written down.
                if !matches!(ask, Ask::List) {
                    self.look_for_packages();
                }
            }
        }
    }

    /// Gives the open map every package there is, and the lists what is shown; once no edit is under way.
    fn give_packages(&mut self) {
        self.packages.loaded = self.packages.listed.loaded(own_packs());
        match self.session.set_packs(self.packages.loaded.iter().cloned()) {
            Ok(()) => {}
            Err(ToolError::EditsPending | ToolError::Closing) => return,
            Err(e) => {
                // The map goes on with what it had.
                let why = message(&e.message());
                self.tell_of_packages(why, true);
            }
        }
        self.packages.due = false;
        self.offer_packages();
    }

    /// The packages made by others that the map on the canvas uses and that are not here.
    pub(crate) fn lacking(&self) -> Vec<crate::canvas::Lacks> {
        if !self.packages.read && self.packages.without.is_none() {
            return Vec::new();
        }
        self.canvas.notices.iter().filter_map(|told| told.lacks.clone()).collect()
    }

    /// The same, but for those the person let be.
    pub(crate) fn lacking_to_tell(&self) -> Vec<crate::canvas::Lacks> {
        let mut lacking = self.lacking();
        if let (Some(map), Some((of, let_be))) = (self.session.map(), &self.packages.let_be) {
            lacking.retain(|l| *of != map.meta().id || !let_be.contains(&l.pack));
        }
        lacking
    }

    /// The person was told what the map lacks, and goes on without it.
    pub(crate) fn let_it_lack(&mut self) {
        let lacking = self.lacking().into_iter().map(|l| l.pack).collect();
        self.packages.let_be = self.session.map().map(|m| (m.meta().id, lacking));
    }

    /// What was done with the packages, or went wrong (`bad`): in their window, and on the status line for when it is closed.
    pub(crate) fn tell_of_packages(&mut self, said: String, bad: bool) {
        self.packages.told = Some((said.clone(), bad));
        self.set_said(said, bad);
    }

    /// Messages call every package there is, and those the open map keeps a name of, by its name.
    fn name_packages(&self) {
        let of_map = self.session.map().into_iter().flat_map(|m| m.packs()).filter_map(|r| Some((r.id.as_str().to_owned(), r.name.clone()?)));
        let here = self.packages.loaded.iter().map(|p| (p.manifest().id.as_str().to_owned(), p.manifest().name.clone()));
        crate::i18n::name_packages(of_map.chain(here));
    }

    /// The names of those of `packs` of which nothing is offered on a map that lists the packages `listed`, and that `lacks` says this list
    /// would be longer with.
    fn hidden_from(packs: Loaded<'_>, listed: &[PackRef], lacks: impl Fn(&Pack) -> bool) -> Vec<String> {
        let told = |p: &&Arc<Pack>| !p.is_ours() || OURS.contains(&p.manifest().id.as_str());
        let hidden = packs.packs.iter().filter(told).filter(|p| lacks(p) && packs.offered(listed, p.manifest().id.as_str()).is_none());
        let names: BTreeSet<String> = hidden.map(|p| tr_text(&p.manifest().name)).collect();
        names.into_iter().collect()
    }

    /// Those whose papers a list of papers is without.
    pub(crate) fn papers_not_shown(&self) -> Vec<String> {
        let listed = self.session.view().0.map(|m| m.packs()).unwrap_or_default();
        Self::hidden_from(self.session.loaded(), listed, |p| p.papers().next().is_some())
    }

    /// Those whose looks a list of looks for maps of `kind` is without.
    pub(crate) fn looks_not_shown(&self, kind: MapKind) -> Vec<String> {
        let mode = crate::panels::library::mode_of(kind);
        let own = self.session.look();
        let listed = self.session.view().0.map(|m| m.packs()).unwrap_or_default();
        Self::hidden_from(self.session.loaded(), listed, |p| p.looks().any(|l| l.mode == mode && Some(l) != own))
    }

    /// Those whose title borders the list of them is without.
    pub(crate) fn borders_not_shown(&self) -> Vec<String> {
        let Some(map) = self.session.view().0 else { return Vec::new() };
        let mode = crate::panels::library::mode_of(map.kind());
        Self::hidden_from(self.session.loaded(), map.packs(), |p| p.manifest().modes.contains(&mode) && p.borders().next().is_some())
    }

    /// Those the start screen's looks and papers for a map of `kind` are without.
    pub(crate) fn not_shown_at_start(&self, kind: MapKind) -> Vec<String> {
        let mode = crate::panels::library::mode_of(kind);
        Self::hidden_from(self.packages_here(), &[], |p| p.looks().any(|l| l.mode == mode) || kind != MapKind::Battle && p.papers().next().is_some())
    }

    /// The lists take up what is shown.
    pub(super) fn offer_packages(&mut self) {
        self.packages.not_shown = self.packages.listed.not_shown();
        self.session.set_not_offered(self.packages.not_shown.clone());
        self.picture.draw_from(&self.packages.loaded, &self.packages.not_shown);
        crate::panels::library::name_symbols_by(&self.packages.loaded);
        self.name_packages();
        self.papers = papers_of(self.packages_here(), &[]);
        if let Ok(looks) = super::start::start_looks(self.packages_here()) {
            self.start_looks = looks;
        }
        self.screen_takes_what_is_offered();
    }

    /// Ticks the package `id` to be shown in the lists, or not: at once, and written down after.
    pub(crate) fn show_package(&mut self, key: &PackKey, ours: bool, name: &str, on: bool) {
        let listed = &mut self.packages.listed;
        if ours {
            if on {
                listed.hidden.remove(&key.id)
            } else {
                listed.hidden.insert(key.id.clone())
            };
            self.ask_packages(Ask::ShowOurs(key.id.clone(), on));
        } else {
            for p in listed.packs.iter_mut().filter(|p| p.key == *key) {
                p.shown = on;
            }
            self.ask_packages(Ask::Show(key.clone(), on));
        }
        self.offer_packages();
        let said =
            trf(if on { "{name} is shown in the lists." } else { "{name} is not shown in the lists. Maps that use it look the same." }, &[("name", name)]);
        self.tell_of_packages(said, false);
    }

    /// Asks for a package's file and shows what is in it; `for_map`: for what the open map lacks.
    pub(crate) fn choose_package(&mut self, for_map: bool) {
        match self.host.dialogs.open_package() {
            Choice::Chosen(path) => {
                self.take_package(&path);
                if let Some(adding) = &mut self.packages.adding {
                    adding.for_map = for_map;
                }
            }
            Choice::Cancelled | Choice::Later => {}
            Choice::Failed(why) => self.warn(trf("Nothing was opened: {why}", &[("why", &why)])),
        }
    }

    /// Shows what the package file at `path` has in it, to be added or not.
    pub fn take_package(&mut self, path: &str) {
        self.open_packages();
        if self.packages.without.is_some() || self.prompt != Some(Prompt::Packages) {
            return;
        }
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
        let choice = self.packages.next_choice();
        self.packages.adding = Some(Adding { file, choice, ..Adding::default() });
        self.ask_packages(Ask::Consider(choice, path.to_owned()));
        self.packages_window.enter();
    }

    /// A package's file let go over the window is looked at as one that was chosen.
    pub(crate) fn packages_dropped(&mut self, ctx: &Context) {
        let ending = format!(".{}", fantasymapcraft_format::fmpack::EXTENSION);
        let dropped = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        let package = dropped.iter().map(|file| file.path().to_string_lossy().into_owned()).find(|path| path.to_ascii_lowercase().ends_with(&ending));
        if let Some(path) = package {
            self.take_package(&path);
        }
    }

    /// Whether the folder of packages is being read or changed (tests).
    #[doc(hidden)]
    pub fn packages_at_work(&self) -> bool {
        self.packages.working() || self.packages.due
    }

    /// Whether drawings of packages are being made, and how many there are (tests).
    #[doc(hidden)]
    pub fn package_drawings(&self) -> (bool, usize) {
        self.packages_window.drawn()
    }

    /// The package the open map lacks (tests).
    #[doc(hidden)]
    pub fn lacks(&self) -> Option<crate::canvas::Lacks> {
        self.lacking().into_iter().next()
    }

    /// Opens the window of packages.
    pub fn open_packages(&mut self) {
        if self.prompt.is_none() {
            self.prompt = Some(Prompt::Packages);
            self.packages_window.enter();
            self.packages.told = None;
            self.look_for_packages();
        }
    }
}

/// Why a file cannot be added, of what the program says of it.
fn refusal(why: &fantasymapcraft_base::Message) -> Refusal {
    if why.key().starts_with("This is not a FantasyMapCraft pack") { Refusal::NoPackage } else { Refusal::Why(message(why)) }
}

/// The kinds of map that would have no look, or no paper, to begin with were the program's own package `id` not shown.
pub(crate) fn needed_for(listed: &Listed, id: &str) -> Option<Need> {
    let ours = own_packs();
    let told = |p: &&Arc<Pack>| OURS.contains(&p.manifest().id.as_str());
    let of = ours.iter().find(|p| p.manifest().id.as_str() == id)?;
    let others = || ours.iter().filter(told).filter(|p| p.manifest().id.as_str() != id && !listed.hidden.contains(&p.manifest().id));
    let modes = [Mode::World, Mode::City, Mode::Battle];
    let look = |mode: &Mode| of.looks().any(|l| l.mode == *mode) && !others().any(|p| p.looks().any(|l| l.mode == *mode));
    if let Some(mode) = modes.into_iter().find(look) {
        return Some(Need::Look(mode));
    }
    (of.papers().next().is_some() && !others().any(|p| p.papers().next().is_some())).then_some(Need::Paper)
}

/// What a map would lack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    Look(Mode),
    Paper,
}
