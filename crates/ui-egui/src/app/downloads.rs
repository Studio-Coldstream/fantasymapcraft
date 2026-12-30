//! Packages to download (D357, D363): where the person looks for them, what is there, and one of them on its way. The window is
//! [`crate::panels::downloads`]; what goes to the network or into a person's folder is the host's ([`Downloads`]), and a host that gives none (a browser,
//! the command line, tests) downloads nothing.
//!
//! **When it looks.** At places on the web only once "To download" is opened, each at most once an hour, and where the switch in Help for looking for updates is
//! off only when the person asks; a folder on this computer each time that is opened. For a map that lacks a package, only what is known without
//! asking anybody is looked at.
//!
//! **Nothing is added here.** What has come is considered as a file that was chosen is, with the same card and questions.
//!
//! **Only the person** adds an address or downloads. There is no command for either, against the usual rule that every panel's act has one: a program
//! that is connected must not send this one anywhere (the owner's word, D363).

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::Context;
use fantasymapcraft_base::{MapId, Message};
use fantasymapcraft_engine::settings::MAX_PACKAGE_ADDRESSES;
use fantasymapcraft_pack::Pack;
use fantasymapcraft_pack::list::{Address, Entry, NotAnAddress, host};

use super::packages::{Adding, Ask, From};
use super::{Choice, Editor, Prompt};
use crate::canvas::Lacks;
use crate::i18n::{tr, trf, trn};

/// Where packages are looked for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The project's own list.
    Ours,
    /// An address of the person's.
    Theirs(Address),
}

/// What there is at a place.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub offers: Vec<Offer>,
    /// The files that are no packages, by their names, each with why.
    pub no_packages: Vec<(String, Message)>,
    /// How many entries of a list could not be read.
    pub left_out: usize,
    /// There is more than is looked at.
    pub more: bool,
}

/// One package there.
#[derive(Clone, Debug)]
pub struct Offer {
    pub entry: Arc<Entry>,
    /// Itself, where it was read already: a file on this computer.
    pub pack: Option<Arc<Pack>>,
}

/// What is known of a place.
#[derive(Clone, Debug, Default)]
pub enum LookState {
    #[default]
    Unasked,
    Looking,
    Here(Arc<Listing>),
    Failed(NoListing),
}

/// Why it is not known what there is at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoListing {
    NotThere,
    /// Nobody answered, or with something that is no answer; in the network's words.
    NoAnswer(String),
    TooSlow,
    /// What is there is no list; in the words of what reads it.
    NoList(String),
    /// Only a later program can read it.
    Newer,
    /// The address leads on to another host.
    Elsewhere(String),
    /// It leads on to an address without `https`.
    Insecure,
    /// It leads into this computer or its own network, where no stranger sends this program.
    Near,
    /// Only the proxy that is set could say where this host lies, so it was not asked.
    ByProxy(String),
    /// The proxy that is set is of a kind this program cannot ask.
    Socks,
    /// Our list came, and that it did could not be written down, so that an older one could follow it unnoticed; in the system's words.
    NotKept(String),
    /// What was written down of our list is there and cannot be read, so whether this one is older cannot be told.
    Spoilt {
        file: String,
        why: String,
    },
    /// Our list, without a signature by a key of this program.
    NotVouched,
    /// On this computer, in the system's words.
    Unread(String),
}

/// What is to be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Offer(Place, Arc<Entry>),
    /// A package's own address on the web, as the person gave it; `on`, where it leads on to and the person said to go.
    Link {
        typed: Address,
        on: Option<String>,
    },
}

/// How far it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FetchState {
    #[default]
    Idle,
    /// `total` 0: not known.
    Fetching { done: u64, total: u64 },
    /// All of it, with the sum its list gives. Told once.
    Here(Arc<[u8]>),
    /// Told once.
    Failed(NotFetched),
}

/// Why it was not fetched. Nothing of it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotFetched {
    Stopped,
    NotThere,
    /// In the network's words.
    NoAnswer(String),
    TooSlow,
    /// The list says it is at this host, or it leads on to it.
    Elsewhere(String),
    /// A link the person gave leads on to this address at another host: they are asked.
    LeadsOn(String),
    Insecure,
    Near,
    /// Only the proxy that is set could say where this host lies, so it was not asked.
    ByProxy(String),
    /// The proxy that is set is of a kind this program cannot ask.
    Socks,
    /// It is not what the list tells of.
    Changed,
    TooLarge,
    /// On this computer, in the system's words.
    Unread(String),
}

/// What looks and fetches: the desktop app's. Everything that waits runs beside the window; `wake` draws a frame.
pub trait Downloads {
    /// Whether this program knows a key our own list could be signed with. Without one it is not asked for.
    fn knows_a_key(&self) -> bool;
    /// When `place` was last asked, by the wall clock. Of our own list it is known between two starts too.
    fn asked_ms(&self, place: &Place) -> Option<i64>;
    /// Looks at `place`: `now`, or where that is `None` only at what is known of it without asking anybody on the web.
    fn look(&mut self, place: &Place, now: Option<i64>, wake: Wake);
    fn looked(&mut self, place: &Place) -> LookState;
    /// Stops looking at `place`, and forgets what was found.
    fn forget(&mut self, place: &Place);
    /// Fetches one package, in place of any that is on its way.
    fn fetch(&mut self, wanted: &Wanted, wake: Wake);
    fn fetched(&mut self) -> FetchState;
    fn stop(&mut self);
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// The least between two looks at a place on the web that nobody asked for.
const HOUR_MS: i64 = 3600 * 1000;

/// What is known of a place, as the window shows it.
#[derive(Default)]
pub(crate) struct Seen {
    pub state: LookState,
    /// What was there when it was last looked at, also while it is looked at again and after that failed.
    pub listing: Option<Arc<Listing>>,
}

/// A package on its way.
#[derive(Clone, Debug)]
pub(crate) struct Under {
    pub wanted: Wanted,
    /// For what the open map lacks.
    pub for_map: bool,
}

/// The editor's side of [`Downloads`].
#[derive(Default)]
pub(crate) struct Downloading {
    host: Option<Box<dyn Downloads>>,
    pub seen: BTreeMap<Place, Seen>,
    pub under: Option<Under>,
    pub progress: (u64, u64),
    /// What did not come, and why, until something else is fetched.
    pub failed: Option<(Wanted, NotFetched)>,
    /// What has come and is not looked at yet.
    here: Option<(Under, Arc<[u8]>)>,
    /// The link being typed. It stays until what is there has come.
    pub typed: String,
    /// Why the link or the folder is not used, and in the words of what failed.
    pub wrong: Option<(String, Option<String>)>,
    /// The keyboard goes to the field, or to what is asked about its link.
    pub to_field: bool,
    /// A new place, looked at for the first time: it is kept once something was found there.
    trying: Option<Place>,
    /// The map for which what is known without asking was looked at.
    known_for: Option<MapId>,
}

impl Wanted {
    pub(crate) fn name(&self) -> String {
        match self {
            Wanted::Offer(_, entry) => entry.name.clone(),
            Wanted::Link { typed, .. } => typed.text().rsplit('/').next().unwrap_or_default().to_owned(),
        }
    }

    fn from(&self) -> From {
        match self {
            Wanted::Offer(Place::Ours, _) => From::Ours,
            Wanted::Offer(Place::Theirs(address), _) | Wanted::Link { typed: address, .. } => From::Address(address.text().to_owned()),
        }
    }
}

fn waker(ctx: &Context) -> Wake {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

impl Editor {
    /// Gives the editor what looks for packages and fetches them. Without it nothing can be downloaded.
    pub fn set_downloads(&mut self, host: Box<dyn Downloads>) {
        self.downloads.host = Some(host);
    }

    /// Whether packages can be fetched and kept here.
    pub(crate) fn may_download(&self) -> bool {
        self.downloads.host.is_some() && self.packages.without.is_none()
    }

    pub(crate) fn has_our_list(&self) -> bool {
        self.downloads.host.as_ref().is_some_and(|host| host.knows_a_key())
    }

    /// Whether `place` is looked at for the first time and not kept yet.
    pub(crate) fn is_trying(&self, place: &Place) -> bool {
        self.downloads.trying.as_ref() == Some(place)
    }

    /// The places packages are looked for at: our list, then the person's own, and last one that is new.
    pub(crate) fn places(&self) -> Vec<Place> {
        let own = self.registry.settings().get().packages.addresses;
        // What no program of ours has written is no address; it stays in the settings.
        std::iter::once(Place::Ours)
            .chain(own.iter().take(MAX_PACKAGE_ADDRESSES).filter_map(|text| Address::read(text).ok()).map(Place::Theirs))
            .chain(self.downloads.trying.clone())
            .collect()
    }

    /// Looks at the places as "To download" is opened.
    pub(crate) fn look_for_downloads(&mut self, ctx: &Context) {
        let on = self.registry.settings().get().updates.at_start;
        let now = self.host.clock.unix_ms();
        for place in self.places() {
            let web = !matches!(&place, Place::Theirs(address) if !address.is_on_the_web());
            // By a clock that was set back since, it is time again.
            let due = |last: Option<i64>| last.is_none_or(|last| !(0..HOUR_MS).contains(&now.saturating_sub(last)));
            let ask = !web || on && self.downloads.host.as_ref().is_some_and(|host| due(host.asked_ms(&place)));
            let known = self.downloads.seen.get(&place).is_some_and(|seen| !matches!(seen.state, LookState::Unasked));
            if ask || !known {
                self.look_at(ctx, &place, ask.then_some(now));
            }
        }
    }

    /// Looks at `place` as the person asks.
    pub(crate) fn look_again(&mut self, ctx: &Context, place: &Place) {
        let now = self.host.clock.unix_ms();
        self.look_at(ctx, place, Some(now));
    }

    fn look_at(&mut self, ctx: &Context, place: &Place, now: Option<i64>) {
        let Some(host) = self.downloads.host.as_mut().filter(|_| self.packages.without.is_none()) else { return };
        if *place == Place::Ours && !host.knows_a_key() {
            return;
        }
        host.look(place, now, waker(ctx));
        self.downloads.seen.entry(place.clone()).or_default();
    }

    /// Gives up looking at `place`; what was there before stays.
    pub(crate) fn stop_looking(&mut self, place: &Place) {
        if let Some(host) = &mut self.downloads.host {
            host.forget(place);
        }
        if self.is_trying(place) {
            self.downloads.trying = None;
            self.downloads.seen.remove(place);
            self.downloads.to_field = true;
        }
    }

    /// Fetches a package, for the open map's lack of it or not.
    pub(crate) fn download(&mut self, ctx: &Context, wanted: Wanted, for_map: bool) {
        let Some(host) = &mut self.downloads.host else { return };
        host.fetch(&wanted, waker(ctx));
        (self.downloads.failed, self.downloads.wrong, self.downloads.here, self.downloads.progress) = (None, None, None, (0, 0));
        self.downloads.under = Some(Under { wanted, for_map });
    }

    pub(crate) fn stop_download(&mut self) {
        if let Some(host) = &mut self.downloads.host {
            host.stop();
        }
    }

    /// Fetches what the open map lacks, in the window.
    pub(crate) fn get_what_is_lacking(&mut self, ctx: &Context, wanted: Wanted) {
        self.open_packages();
        if self.prompt == Some(Prompt::Packages) {
            self.packages_window.show_downloads();
            self.download(ctx, wanted, true);
        }
    }

    /// Where the package that a map `lacks` can be fetched from, as far as that is known: the very one it names, else one that says it is that version.
    pub(crate) fn offered_for(&self, lacks: &Lacks) -> Option<Wanted> {
        let all = || {
            let listings = self.downloads.seen.iter().filter_map(|(place, seen)| Some((place, seen.listing.as_ref()?)));
            listings.flat_map(|(place, listing)| listing.offers.iter().map(move |offer| (place, offer)))
        };
        let fits = |offer: &Offer| offer.entry.withdrawn.is_none() && offer.entry.id.as_str() == lacks.pack && lacks.version == Some(offer.entry.version);
        let very = |offer: &Offer| offer.pack.as_ref().is_some_and(|pack| lacks.is(&pack.key()));
        let found = all().find(|(_, o)| very(o)).or_else(|| all().find(|(_, o)| o.pack.is_none() && fits(o)))?;
        Some(Wanted::Offer(found.0.clone(), Arc::clone(&found.1.entry)))
    }

    /// Why our list withdrew this version of a package.
    pub(crate) fn offered_no_more(&self, id: &str, version: u32) -> Option<String> {
        let listing = self.downloads.seen.get(&Place::Ours)?.listing.as_ref()?;
        listing.offers.iter().find(|o| o.entry.id.as_str() == id && o.entry.version == version)?.entry.withdrawn.clone()
    }

    /// Uses the link the person typed, or the folder they chose: goes for the package it is of, or looks at what is there, to keep it if there is something.
    pub(crate) fn use_link(&mut self, ctx: &Context, text: &str) {
        self.downloads.wrong = None;
        self.downloads.to_field = true;
        // What was said of another one is not of this.
        self.packages.told = None;
        let not = |why: &str| Some((why.to_owned(), None));
        let address = match Address::read(text) {
            Ok(address) => address,
            Err(why) => {
                self.downloads.wrong = not(match why {
                    NotAnAddress::Insecure => {
                        tr("This link begins with http://, so what comes from it could be changed on its way. Ask for one that begins with https://.")
                    }
                    NotAnAddress::Neither => {
                        tr("This is not a whole link. Copy all of it: it begins with https://. For a folder on this computer, press “Choose a folder…”.")
                    }
                });
                return;
            }
        };
        if matches!(address, Address::Package(_)) {
            self.downloads.to_field = false;
            return self.download(ctx, Wanted::Link { typed: address, on: None }, false);
        }
        if let Address::Here(path) = &address
            && path.to_ascii_lowercase().ends_with(".fmpack")
        {
            let path = path.clone();
            self.downloads.typed.clear();
            return self.take_package(&path);
        }
        let place = Place::Theirs(address);
        if self.places().contains(&place) {
            self.downloads.wrong = not(tr("This is in your list already."));
            return;
        }
        let there = self.registry.settings().get().packages.addresses.len();
        if there >= MAX_PACKAGE_ADDRESSES {
            self.downloads.wrong = Some((
                trn(
                    "There is {n} link or folder in your list already, which is the most. Remove one first.",
                    "There are {n} links and folders in your list already, which is the most. Remove one first.",
                    there as u64,
                ),
                None,
            ));
            return;
        }
        // One that is tried in its place is not waited for any more.
        if let Some(before) = self.downloads.trying.take() {
            self.stop_looking(&before);
            self.downloads.seen.remove(&before);
        }
        self.downloads.to_field = false;
        self.downloads.trying = Some(place.clone());
        self.look_again(ctx, &place);
    }

    /// A new place was looked at: it is kept, or it is said why not.
    fn hear_of_new_place(&mut self) {
        let Some(place) = self.downloads.trying.clone() else { return };
        let Place::Theirs(address) = &place else { return };
        match self.downloads.seen.get(&place).map(|seen| &seen.state) {
            Some(LookState::Here(_)) => {
                let mut all = self.registry.settings().get().packages.addresses;
                all.push(address.text().to_owned());
                self.registry.settings().set_package_addresses(all);
                self.downloads.trying = None;
                self.downloads.typed.clear();
                let said = if address.is_on_the_web() {
                    tr("The link is in your list. None of its packages is added yet.")
                } else {
                    tr("The folder is in your list. None of its packages is added yet.")
                };
                self.tell_of_packages(said.to_owned(), false);
            }
            Some(LookState::Failed(why)) => {
                self.downloads.wrong = Some((why.told(&place), why.detail().map(str::to_owned)));
                self.downloads.to_field = true;
                self.set_said(trf("Nothing was added from {place}.", &[("place", address.text())]), false);
                self.downloads.trying = None;
                self.downloads.seen.remove(&place);
            }
            _ => {}
        }
    }

    /// What is asked about a link that leads on: where to, and the whole address there.
    pub(crate) fn leads_on(&self) -> Option<(&Address, &str)> {
        let (Wanted::Link { typed, .. }, NotFetched::LeadsOn(to)) = self.downloads.failed.as_ref()? else { return None };
        Some((typed, to))
    }

    pub(crate) fn remove_address(&mut self, address: &Address) {
        let mut all = self.registry.settings().get().packages.addresses;
        all.retain(|text| Address::read(text).as_ref() != Ok(address));
        self.registry.settings().set_package_addresses(all);
        let place = Place::Theirs(address.clone());
        self.stop_looking(&place);
        self.downloads.seen.remove(&place);
        self.tell_of_packages(trf("{place} is not in your list any more. Files and packages you have added stay.", &[("place", address.text())]), false);
    }

    /// Asks for a folder of packages.
    pub(crate) fn choose_package_folder(&mut self, ctx: &Context) {
        match self.host.dialogs.open_package_folder() {
            Choice::Chosen(path) => self.use_link(ctx, &path),
            Choice::Cancelled | Choice::Later => {}
            Choice::Failed(why) => self.tell_of_packages(trf("Nothing was opened: {why}", &[("why", &why)]), true),
        }
    }

    /// Once a frame: hears what the host has come to.
    pub(crate) fn downloads_frame(&mut self, ctx: &Context) {
        if !self.may_download() {
            return;
        }
        if let Some(map) = self.session.map().map(|m| m.meta().id).filter(|map| self.downloads.known_for != Some(*map))
            && !self.lacking().is_empty()
        {
            self.downloads.known_for = Some(map);
            for place in self.places() {
                if !self.downloads.seen.contains_key(&place) {
                    self.look_at(ctx, &place, None);
                }
            }
        }
        let Some(host) = &mut self.downloads.host else { return };
        for (place, seen) in &mut self.downloads.seen {
            seen.state = host.looked(place);
            if let LookState::Here(listing) = &seen.state {
                seen.listing = Some(Arc::clone(listing));
            }
        }
        self.hear_of_new_place();
        let Some(host) = &mut self.downloads.host else { return };
        if self.downloads.under.is_some() {
            match host.fetched() {
                FetchState::Idle => {}
                FetchState::Fetching { done, total } => self.downloads.progress = (done, total),
                FetchState::Here(bytes) => {
                    if self.downloads.under.as_ref().is_some_and(|u| matches!(u.wanted, Wanted::Link { .. })) {
                        self.downloads.typed.clear();
                    }
                    self.downloads.here = self.downloads.under.take().map(|under| (under, bytes));
                    if let Some((under, _)) = self.downloads.here.as_ref().filter(|_| self.prompt != Some(Prompt::Packages)) {
                        let name = under.wanted.name();
                        self.say(trf("{name} has been downloaded. Open Asset packages to add it.", &[("name", &name)]));
                    }
                }
                FetchState::Failed(why) => {
                    if let Some(under) = self.downloads.under.take() {
                        // The window says it on its card.
                        if self.prompt != Some(Prompt::Packages) && why != NotFetched::Stopped {
                            self.warn(trf("{name} was not downloaded.", &[("name", &under.wanted.name())]));
                        }
                        if matches!(under.wanted, Wanted::Link { .. }) {
                            self.downloads.to_field = true;
                            if !matches!(why, NotFetched::LeadsOn(_)) {
                                self.downloads.wrong = Some((why.told(&under.wanted), why.detail().map(str::to_owned)));
                            }
                        }
                        self.downloads.failed = Some((under.wanted, why));
                    }
                }
            }
        }
        self.consider_downloaded();
    }

    /// Shows what has come as a file that was chosen, once the window is there for it.
    fn consider_downloaded(&mut self) {
        if self.prompt != Some(Prompt::Packages) || self.packages.adding.is_some() {
            return;
        }
        let Some((under, bytes)) = self.downloads.here.take() else { return };
        let expected = if let Wanted::Offer(_, entry) = &under.wanted { Some((entry.id.clone(), entry.version)) } else { None };
        let choice = self.packages.next_choice();
        let (file, from) = (under.wanted.name(), Some(under.wanted.from()));
        self.packages.adding = Some(Adding { file, choice, for_map: under.for_map, from, expected, ..Adding::default() });
        self.ask_packages(Ask::Weigh(choice, bytes));
        self.packages_window.ask();
    }
}

/// That `host` is not asked through the proxy.
fn by_proxy(host: &str) -> String {
    trf(
        "This computer goes online through a proxy, so FantasyMapCraft cannot check where {host} leads, and nothing was fetched. Download the package with your browser, then use “Add a package…”.",
        &[("host", host)],
    )
}

fn by_socks() -> String {
    tr("This computer goes online through a SOCKS proxy, which FantasyMapCraft cannot use, so nothing was fetched. Download the package with your browser, then use “Add a package…”.").to_owned()
}

impl NoListing {
    /// In words, of the place `place`: what is the matter and what to do.
    pub(crate) fn told(&self, place: &Place) -> String {
        let at = match place {
            Place::Ours => "GitHub",
            Place::Theirs(address) => host(address.text()),
        };
        match (self, place) {
            (NoListing::NotThere, Place::Ours) => tr("The list is not there just now. Try again later.").to_owned(),
            (NoListing::NotThere, Place::Theirs(Address::Here(_))) => tr("There is nothing there. If the folder was moved, choose it again. If its disk was taken out, put it back.").to_owned(),
            (NoListing::NotThere, _) => tr("There is no list of packages at this link. Ask whoever sent it for another.").to_owned(),
            (NoListing::NoAnswer(_), _) => trf("{host} could not be reached. Is this computer on the internet?", &[("host", at)]),
            (NoListing::TooSlow, _) => trf("{host} took too long to answer. Try again later.", &[("host", at)]),
            (NoListing::NoList(_), Place::Ours) => tr("The list could not be read. Try again later.").to_owned(),
            (NoListing::NoList(_), Place::Theirs(Address::Here(_))) => tr("This file is not a list of packages. Choose the folder that has the packages.").to_owned(),
            (NoListing::NoList(_), _) => tr("What is there is not a list of packages. Ask whoever sent the link for another.").to_owned(),
            (NoListing::Newer, _) => tr("This list is for a newer FantasyMapCraft. Update the program to see it.").to_owned(),
            (NoListing::Elsewhere(to), _) => trf("This link leads on to {host}, so it was not followed. Ask whoever sent it for a direct link.", &[("host", to)]),
            (NoListing::Insecure, _) => tr("This link leads on to one without https, so it was not followed. Ask whoever sent it for a direct link.").to_owned(),
            (NoListing::Near, _) => tr("This link leads into your own network, so it was not followed. Ask whoever sent it what it is for.").to_owned(),
            (NoListing::ByProxy(to), _) => by_proxy(to),
            (NoListing::Socks, _) => by_socks(),
            (NoListing::NotKept(_), _) => {
                tr("The list could not be saved on this computer, so it is not used: an older one could take its place unnoticed. Check that the disk has room, then try again.")
                    .to_owned()
            }
            (NoListing::Spoilt { file, .. }, _) => trf(
                "The list cannot be checked: what was saved of the last one cannot be read, so this one may be older. Try again. If it stays so, delete the file {file} and look again.",
                &[("file", file)],
            ),
            (NoListing::NotVouched, _) => {
                tr("The list could not be confirmed as coming from FantasyMapCraft's makers, so nothing is taken from it. Try again later, and if it happens again, report it.")
                    .to_owned()
            }
            (NoListing::Unread(_), _) => tr("It could not be read. Check that you may open the folder yourself, then try again.").to_owned(),
        }
    }

    /// In the words of what failed, which are English.
    pub(crate) fn detail(&self) -> Option<&str> {
        match self {
            NoListing::NoAnswer(why) | NoListing::NoList(why) | NoListing::Unread(why) | NoListing::NotKept(why) | NoListing::Spoilt { why, .. } => Some(why),
            _ => None,
        }
    }
}

impl NotFetched {
    /// In words: what is the matter and what to do.
    pub(crate) fn told(&self, wanted: &Wanted) -> String {
        let (from, link) = match wanted {
            Wanted::Offer(Place::Ours, _) => ("GitHub", false),
            Wanted::Offer(Place::Theirs(address), _) => (host(address.text()), false),
            Wanted::Link { typed, on } => (host(on.as_deref().unwrap_or(typed.text())), true),
        };
        match self {
            NotFetched::Stopped => tr("Stopped. Nothing was added.").to_owned(),
            NotFetched::NotThere if link => tr("There is no file at this link. Ask whoever sent it for another.").to_owned(),
            NotFetched::NotThere => tr("The file is not there. Press “Look again”; if it stays so, tell whoever keeps the list.").to_owned(),
            NotFetched::NoAnswer(_) => trf("{host} could not be reached, or the connection was lost. Nothing was added. Try again.", &[("host", from)]),
            NotFetched::TooSlow => trf("{host} was too slow. Nothing was added. Try again later.", &[("host", from)]),
            NotFetched::LeadsOn(to) => trf("This link leads on to {host}. Go there?", &[("host", host(to))]),
            NotFetched::Elsewhere(to) => trf(
                "This list leads on to {host} for the file, so it was not followed. Tell whoever keeps the list. If you have the file, use “Add a package…”.",
                &[("host", to)],
            ),
            NotFetched::Insecure if link => {
                tr("This link leads on to one without https, so it was not followed. Ask whoever sent it for a direct link.").to_owned()
            }
            NotFetched::Insecure => tr("This list leads on to a link without https, so it was not followed. Tell whoever keeps the list.").to_owned(),
            NotFetched::Near if link => tr("This link leads into your own network, so it was not followed. Ask whoever sent it what it is for.").to_owned(),
            NotFetched::Near => tr("This list leads into your own network, so it was not followed. Ask whoever keeps the list what that is for.").to_owned(),
            NotFetched::ByProxy(to) => by_proxy(to),
            NotFetched::Socks => by_socks(),
            NotFetched::Changed => {
                tr("The file is not the one the list tells of, so nothing was added. Press “Look again”: the list may have changed.").to_owned()
            }
            NotFetched::TooLarge => tr("The file is too large for a package, so nothing was added. Ask its maker for a smaller one.").to_owned(),
            NotFetched::Unread(_) => tr("The file could not be read, so nothing was added. Check that you may open it yourself, then try again.").to_owned(),
        }
    }

    /// In the words of what failed, which are English.
    pub(crate) fn detail(&self) -> Option<&str> {
        if let NotFetched::NoAnswer(why) | NotFetched::Unread(why) = self { Some(why) } else { None }
    }
}
