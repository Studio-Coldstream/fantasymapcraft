//! Packages to download, for the editor's Asset packages ([`fantasymapcraft_ui_egui::Downloads`]): lists on the web and folders on this computer are looked at,
//! and one package at a time is fetched into memory. When, and what is said of it, is the editor's.
//!
//! **What is trusted.** Our own list, only as one of the program's keys signs it ([`vouches`], the keys of the updates); without a key in the
//! program it is not asked for. The SHA-256 of each file in it is signed with it, so its files may lie anywhere. Whatever is at a person's own address
//! is a stranger's word: such a list leads to files on its own host and to GitHub's releases alone, nothing but a host the person typed may lie in their own
//! network (`near`), a file of a folder is one in it (`platform::chosen`), and what comes is read as any stranger's package is, within the limits of `format::fmpack`.
//!
//! **An old list.** Ours has a number that only rises: one with a lower number than the highest seen is not taken. That number, the list and its signature are one
//! record, written in one step under a lock all windows share, and the number holds also where the list beside it cannot be read any more. A list whose number cannot
//! be kept is not taken, and a record that is there and cannot be read is no first use: both are said, and nothing is shown for the newest.
//!
//! **Where it writes**: `downloads/` in the app's data folder, which automation clients cannot reach: our list as it was signed, and when it was last asked for. Nothing
//! of a person's own addresses, and no package.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use craft_update::paths::write_atomic;
use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_pack::Sha256;
use fantasymapcraft_pack::list::{Address, Entry, MAX_LIST_BYTES, MAX_PACKAGE_BYTES, NotAList, PackageFile, PackageList, host};
use fantasymapcraft_platform::about;
use fantasymapcraft_platform::chosen::{self, Chosen};
use fantasymapcraft_ui_egui::{Downloads, FetchState, Listing, LookState, NoListing, NotFetched, Offer, Place, Wanted};

use crate::keys;
use crate::updates::shared;

mod near;
#[cfg(test)]
mod tests;
mod web;

use web::{Ask, Bounds, Leads, NotGot, Web};

/// Our list as it is kept, held while it is read and written anew, and when it was last asked for.
const LIST: &str = "ours.json";
const LOCK: &str = "ours.lock";
const ASKED: &str = "asked.txt";
const SIGNATURE_BYTES: u64 = 64;
/// The most packages of a folder that are read, and the most names in it that are looked at to find them.
const MAX_FILES: usize = 256;
const MAX_NAMES: usize = 20_000;
/// Room for a list with every letter written as six.
const MAX_RECORD_BYTES: u64 = 8 * MAX_LIST_BYTES;
/// The packages of a folder that stay in memory, so that their drawings can be shown, are at most so many bytes.
const MAX_HELD: u64 = 64 << 20;

type Wake = Arc<dyn Fn() + Send + Sync>;
/// What there is at a place, and where it lies.
type Looked = Result<(Arc<Listing>, Lies), NoListing>;

/// Where a list was found.
#[derive(Clone, Default)]
struct Lies {
    /// In the person's own network, where its files may lie too.
    near: bool,
    /// The address within its host that it led on to: its files lie beside that one.
    led_to: Option<Address>,
}

/// The desktop app's [`Downloads`].
pub struct Fetcher {
    /// `downloads/` in the app's data folder; without one our list is not taken, as its number could not be kept.
    dir: Option<PathBuf>,
    keys: Arc<Vec<Vec<u8>>>,
    /// Where our list is.
    ours: Address,
    web: Web,
    looks: BTreeMap<Place, Look>,
    fetching: Option<Beside<Told>>,
    state: FetchState,
}

/// What is known of a place.
#[derive(Default)]
struct Look {
    asked: Option<i64>,
    state: LookState,
    lies: Lies,
    run: Option<Beside<Looked>>,
}

/// Work on a thread of its own. It is given up as this is let go: it ends as soon as it hears of that.
struct Beside<T> {
    tells: Receiver<T>,
    stop: Arc<AtomicBool>,
}

impl<T> Drop for Beside<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn beside<T: Send + 'static>(wake: Wake, work: impl FnOnce(&AtomicBool, &dyn Fn(T)) + Send + 'static) -> std::io::Result<Beside<T>> {
    let (tell, tells) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let run = Beside { tells, stop: Arc::clone(&stop) };
    std::thread::Builder::new().name("packages to download".into()).spawn(move || {
        work(&stop, &|told| {
            // Nobody listens once it is given up.
            let _ = tell.send(told);
            wake();
        });
    })?;
    Ok(run)
}

enum Told {
    Progress(u64, u64),
    End(Result<Vec<u8>, NotFetched>),
}

const BROKE_OFF: &str = "it stopped unexpectedly";

impl Fetcher {
    /// `data`: the app's data folder.
    pub fn new(data: Option<&Path>) -> Fetcher {
        Fetcher {
            dir: data.map(|data| data.join("downloads")),
            keys: Arc::new(keys::keys(keys::KEYS)),
            ours: Address::List(about::PACKAGE_LIST.to_owned()),
            web: Web::default(),
            looks: BTreeMap::new(),
            fetching: None,
            state: FetchState::Idle,
        }
    }
}

impl Downloads for Fetcher {
    fn knows_a_key(&self) -> bool {
        !self.keys.is_empty()
    }

    fn asked_ms(&self, place: &Place) -> Option<i64> {
        let here = self.looks.get(place).and_then(|look| look.asked);
        // Another window may have asked since.
        let kept = self.dir.as_ref().filter(|_| *place == Place::Ours).and_then(|dir| std::fs::read_to_string(dir.join(ASKED)).ok()?.trim().parse().ok());
        here.max(kept)
    }

    fn look(&mut self, place: &Place, now: Option<i64>, wake: Wake) {
        let look = self.looks.entry(place.clone()).or_default();
        look.run = None;
        look.asked = now.or(look.asked);
        let web = self.web;
        let run = match place {
            Place::Ours => {
                if let (Some(dir), Some(now)) = (&self.dir, now)
                    && let Err(e) =
                        std::fs::create_dir_all(dir).map_err(|e| e.to_string()).and_then(|()| write_atomic(&dir.join(ASKED), now.to_string().as_bytes()))
                {
                    log::warn!("when the list of packages was asked for was not written down: {e}");
                }
                let ours = Ours { dir: self.dir.clone(), keys: Arc::clone(&self.keys), at: self.ours.clone(), web };
                beside(wake, move |stop, tell| {
                    let found = if now.is_some() { ours.ask(stop) } else { ours.kept().ok_or(NoListing::NotThere) };
                    tell(found.map(|list| (Arc::new(listing(list)), Lies::default())));
                })
            }
            Place::Theirs(address) => {
                if address.is_on_the_web() && now.is_none() {
                    // What is known of it is what it has said since the program began.
                    if !matches!(look.state, LookState::Here(_) | LookState::Failed(_)) {
                        look.state = LookState::Unasked;
                    }
                    return;
                }
                let address = address.clone();
                beside(wake, move |stop, tell| tell(theirs(web, &address, stop).map(|(listing, lies)| (Arc::new(listing), lies))))
            }
        };
        (look.run, look.state) = match run {
            Ok(run) => (Some(run), LookState::Looking),
            Err(e) => (None, LookState::Failed(NoListing::Unread(e.to_string()))),
        };
        // What is kept of ours is looked at in passing: that there is nothing is no failure.
        if now.is_none() && *place == Place::Ours {
            look.state = LookState::Unasked;
        }
    }

    fn looked(&mut self, place: &Place) -> LookState {
        let Some(look) = self.looks.get_mut(place) else { return LookState::Unasked };
        let told = look.run.as_ref().and_then(|run| match run.tells.try_recv() {
            Ok(found) => Some(found),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(NoListing::Unread(BROKE_OFF.to_owned()))),
        });
        if let Some(found) = told {
            look.run = None;
            look.state = match found {
                Ok((listing, lies)) => {
                    look.lies = lies;
                    LookState::Here(listing)
                }
                Err(_) if matches!(look.state, LookState::Unasked) => LookState::Unasked,
                Err(why) => LookState::Failed(why),
            };
        }
        look.state.clone()
    }

    fn forget(&mut self, place: &Place) {
        if let Some(look) = self.looks.get_mut(place) {
            (look.run, look.state) = (None, LookState::Unasked);
        }
    }

    fn fetch(&mut self, wanted: &Wanted, wake: Wake) {
        let (web, wanted, ours) = (self.web, wanted.clone(), self.ours.clone());
        let lies = if let Wanted::Offer(place, _) = &wanted { self.looks.get(place).map(|look| look.lies.clone()) } else { None }.unwrap_or_default();
        let total = if let Wanted::Offer(_, entry) = &wanted { entry.bytes } else { 0 };
        let run = beside(wake, move |stop, tell| {
            let came = fetch(web, (&ours, &lies), &wanted, stop, &mut |done, all| tell(Told::Progress(done, all)));
            tell(Told::End(came));
        });
        (self.fetching, self.state) = match run {
            Ok(run) => (Some(run), FetchState::Fetching { done: 0, total }),
            Err(e) => (None, FetchState::Failed(NotFetched::Unread(e.to_string()))),
        };
    }

    fn fetched(&mut self) -> FetchState {
        while let Some(run) = &self.fetching {
            self.state = match run.tells.try_recv() {
                Ok(Told::Progress(done, total)) => FetchState::Fetching { done, total },
                Ok(Told::End(Ok(bytes))) => FetchState::Here(bytes.into()),
                Ok(Told::End(Err(why))) => FetchState::Failed(why),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => FetchState::Failed(NotFetched::Unread(BROKE_OFF.to_owned())),
            };
            if !matches!(self.state, FetchState::Fetching { .. }) {
                self.fetching = None;
            }
        }
        match self.state {
            FetchState::Idle | FetchState::Fetching { .. } => self.state.clone(),
            FetchState::Here(_) | FetchState::Failed(_) => std::mem::take(&mut self.state),
        }
    }

    fn stop(&mut self) {
        // At once, whatever its thread waits for.
        if self.fetching.take().is_some() {
            self.state = FetchState::Failed(NotFetched::Stopped);
        }
    }
}

const LIST_BOUNDS: Bounds = Bounds { bytes: MAX_LIST_BYTES, time: Duration::from_secs(60) };
const PACKAGE_TIME: Duration = Duration::from_secs(15 * 60);

/// Our own list.
struct Ours {
    dir: Option<PathBuf>,
    keys: Arc<Vec<Vec<u8>>>,
    at: Address,
    web: Web,
}

impl Ours {
    /// The list in `text`, if one of our keys signed it.
    fn vouched(&self, text: &[u8], signature: &[u8]) -> Result<PackageList, NoListing> {
        if vouches(text, signature, &self.keys) { read_list(text) } else { Err(NoListing::NotVouched) }
    }

    /// The one that was fetched last, signed as it was, and the highest number seen: 0 only where nothing was ever kept.
    fn record(&self, dir: &Path) -> Result<(Option<PackageList>, u32), NoListing> {
        let at = dir.join(LIST);
        let spoilt = |why: String| NoListing::Spoilt { file: at.display().to_string(), why };
        let file = match chosen::file(&at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, 0)),
            file => file.map_err(|e| spoilt(e.to_string()))?,
        };
        let bytes = web::read(file, MAX_RECORD_BYTES, &AtomicBool::new(false), &mut |_| {}).map_err(|why| spoilt(format!("{why:?}")))?;
        let record: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| spoilt(e.to_string()))?;
        let number = record["number"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| spoilt("it has no number".to_owned()))?;
        let signature = record["signature"].as_array().map(|all| all.iter().filter_map(|b| u8::try_from(b.as_u64()?).ok()).collect::<Vec<u8>>());
        let list = record["list"].as_str().zip(signature).and_then(|(text, signature)| self.vouched(text.as_bytes(), &signature).ok());
        let highest = list.as_ref().map_or(number, |list| list.number.max(number));
        Ok((list, highest))
    }

    fn kept(&self) -> Option<PackageList> {
        self.record(self.dir.as_ref()?).ok()?.0
    }

    fn ask(&self, stop: &AtomicBool) -> Result<PackageList, NoListing> {
        let get = |address: &str, bounds| {
            let ask = Ask { address, leads: Leads::Anywhere, typed: false, bounds };
            self.web.get(ask, stop, &mut |_, _| {}).map(|got| got.bytes).map_err(no_listing)
        };
        let text = get(self.at.text(), LIST_BOUNDS)?;
        let signature = get(&format!("{}.sig", self.at.text()), Bounds { bytes: SIGNATURE_BYTES, ..LIST_BOUNDS });
        let signature = signature.map_err(|why| if matches!(why, NoListing::NotThere | NoListing::NoList(_)) { NoListing::NotVouched } else { why })?;
        let list = self.vouched(&text, &signature)?;
        // Compared and written while no other window does. One whose number is not kept is not taken: an older one could follow it.
        let dir = self.dir.as_ref().ok_or_else(|| NoListing::NotKept("the program has no data folder".to_owned()))?;
        let _held = shared::wait(dir, LOCK).map_err(NoListing::NotKept)?;
        let (kept, highest) = self.record(dir)?;
        if list.number < highest {
            return kept.ok_or_else(|| NoListing::NoList("it is older than one that was here before".to_owned()));
        }
        if kept.as_ref() != Some(&list) {
            let record = serde_json::json!({ "number": list.number, "signature": signature, "list": String::from_utf8_lossy(&text) });
            write_atomic(&dir.join(LIST), record.to_string().as_bytes()).map_err(|e| NoListing::NotKept(e.to_string()))?;
        }
        Ok(list)
    }
}

/// What is signed of the list `text`, as `packaging/sign.sh packages` signs it: a line of ours with its sum, and none of its own text. Others write in the list, and
/// the same keys sign the checksums of releases: signed as it is, a line somebody added to it could be shown to a program as the checksum of an update.
fn signed_as(text: &[u8]) -> String {
    format!("fantasymapcraft-package-list sha256 {}\n", sum(text))
}

/// Whether one of `known` signed the list `text`.
pub fn vouches(text: &[u8], signature: &[u8], known: &[Vec<u8>]) -> bool {
    keys::vouched(signed_as(text).as_bytes(), signature, known)
}

fn no_listing(why: NotGot) -> NoListing {
    match why {
        // Nobody waits for it any more.
        NotGot::Stopped => NoListing::Unread("stopped".to_owned()),
        NotGot::NotThere => NoListing::NotThere,
        NotGot::Elsewhere(to) => NoListing::Elsewhere(host(&to).to_owned()),
        NotGot::Insecure => NoListing::Insecure,
        NotGot::Near => NoListing::Near,
        NotGot::ByProxy(host) => NoListing::ByProxy(host),
        NotGot::Socks => NoListing::Socks,
        NotGot::TooSlow => NoListing::TooSlow,
        NotGot::TooLarge => NoListing::NoList("it is larger than a list can be".to_owned()),
        NotGot::NoAnswer(why) => NoListing::NoAnswer(why),
    }
}

fn read_list(text: &[u8]) -> Result<PackageList, NoListing> {
    PackageList::read(text).map_err(|why| match why {
        NotAList::Other(why) => NoListing::NoList(why),
        NotAList::Newer => NoListing::Newer,
    })
}

fn listing(list: PackageList) -> Listing {
    let offers = list.entries.into_iter().map(|entry| Offer { entry: Arc::new(entry), pack: None }).collect();
    Listing { offers, no_packages: Vec::new(), left_out: list.left_out, more: list.more }
}

/// What there is at an address of the person's, and where it lies.
fn theirs(web: Web, address: &Address, stop: &AtomicBool) -> Result<(Listing, Lies), NoListing> {
    let (text, lies) = match address {
        Address::List(at) => {
            let got = web.get(Ask { address: at, leads: Leads::OnePlace, typed: true, bounds: LIST_BOUNDS }, stop, &mut |_, _| {}).map_err(no_listing)?;
            // Where GitHub keeps the files of a release nothing lies beside them: there the address that was given counts.
            let led_to = (got.at != *at && host(&got.at).eq_ignore_ascii_case(host(at))).then(|| list_at(&got.at));
            (got.bytes, Lies { near: got.near, led_to })
        }
        Address::Package(_) => return Err(NoListing::NoList("it is one package".to_owned())),
        Address::Here(path) => {
            let path = Path::new(path);
            if std::fs::metadata(path).map_err(|e| unread(&e))?.is_dir() {
                return folder(&Chosen::folder(path).map_err(|e| unread(&e))?, stop).map(|listing| (listing, Lies::default()));
            }
            let text = all_of(chosen::file(path), MAX_LIST_BYTES, stop, &mut |_| {}).map_err(|why| match why {
                NotFetched::NotThere => NoListing::NotThere,
                NotFetched::TooLarge => NoListing::NoList("it is larger than a list can be".to_owned()),
                NotFetched::Unread(why) => NoListing::Unread(why),
                _ => NoListing::Unread("stopped".to_owned()),
            })?;
            (text, Lies::default())
        }
    };
    read_list(&text).map(|list| (listing(list), lies))
}

/// The list found at `at`, without its query, its host in lower case as `Address::read` has one. One that ends in its host gets the path it was asked for, `/`:
/// else a name beside it would stand in the host's place.
fn list_at(at: &str) -> Address {
    let at = at.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = at.split_once("://").unwrap_or(("https", at));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    Address::List(format!("{scheme}://{}{}", host.to_ascii_lowercase(), if path.is_empty() { "/" } else { path }))
}

fn unread(e: &std::io::Error) -> NoListing {
    if e.kind() == std::io::ErrorKind::NotFound { NoListing::NotThere } else { NoListing::Unread(e.to_string()) }
}

/// The packages in a folder by the names of their files: the first [`MAX_FILES`] of them, and whether there are more than are looked at. However many
/// names there are, no more are held than are given.
fn names(all: impl Iterator<Item = std::io::Result<std::ffi::OsString>>, stop: &AtomicBool) -> Result<(BTreeSet<String>, bool), NoListing> {
    let (mut first, mut more) = (BTreeSet::new(), false);
    for (n, name) in all.enumerate() {
        if stop.load(Ordering::Relaxed) {
            return Err(NoListing::Unread("stopped".to_owned()));
        }
        if n >= MAX_NAMES {
            return Ok((first, true));
        }
        // A name that is no text is none a list could have.
        let name = name.map_err(|e| unread(&e))?;
        if let Some(name) = name.to_str().filter(|name| matches!(PackageFile::read(name), Some(PackageFile::Beside(_)))) {
            first.insert(name.to_owned());
            if first.len() > MAX_FILES {
                first.pop_last();
                more = true;
            }
        }
    }
    Ok((first, more))
}

/// Every package in a folder.
fn folder(of: &Chosen, stop: &AtomicBool) -> Result<Listing, NoListing> {
    let (names, more) = names(of.names().map_err(|e| unread(&e))?, stop)?;
    let mut found = Listing { more, ..Listing::default() };
    let mut held = 0u64;
    for name in names {
        let Some(PackageFile::Beside(at)) = PackageFile::read(&name) else { continue };
        let why = match all_of(of.file(&at), MAX_PACKAGE_BYTES, stop, &mut |_| {}) {
            Ok(bytes) => match fantasymapcraft_tools::shelf::read(&bytes, &[], &mut || !stop.load(Ordering::Relaxed)) {
                Ok(pack) => {
                    if let Some(entry) = Entry::of(&pack, PackageFile::Beside(at), bytes.len() as u64, sum(&bytes)) {
                        held = held.saturating_add(pack.bytes());
                        let pack = (held <= MAX_HELD).then(|| Arc::new(pack));
                        found.offers.push(Offer { entry: Arc::new(entry), pack });
                    }
                    continue;
                }
                Err(e) => e.message(),
            },
            Err(NotFetched::TooLarge) => Message::new("It is too large for a package. Ask its maker for a smaller one."),
            Err(NotFetched::Unread(why)) => Message::new("The file cannot be read: {why}").with("why", Arg::Literal(why)),
            // Gone since the folder was read.
            Err(_) => continue,
        };
        if stop.load(Ordering::Relaxed) {
            return Err(NoListing::Unread("stopped".to_owned()));
        }
        found.no_packages.push((name, why));
    }
    Ok(found)
}

/// All of the file that was `opened`, at most `most` bytes.
fn all_of(opened: std::io::Result<File>, most: u64, stop: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Vec<u8>, NotFetched> {
    use std::io::ErrorKind::{InvalidInput, NotFound};
    // A folder or a pipe by that name is as good as nothing.
    let unread = |e: std::io::Error| if matches!(e.kind(), NotFound | InvalidInput) { NotFetched::NotThere } else { NotFetched::Unread(e.to_string()) };
    let file = opened.map_err(unread)?;
    if file.metadata().map_err(unread)?.len() > most {
        return Err(NotFetched::TooLarge);
    }
    web::read(file, most, stop, progress).map_err(|why| match why {
        NotGot::NoAnswer(why) => NotFetched::Unread(why),
        other => not_fetched(other),
    })
}

fn not_fetched(why: NotGot) -> NotFetched {
    match why {
        NotGot::Stopped => NotFetched::Stopped,
        NotGot::NotThere => NotFetched::NotThere,
        NotGot::Elsewhere(to) => NotFetched::Elsewhere(host(&to).to_owned()),
        NotGot::Insecure => NotFetched::Insecure,
        NotGot::Near => NotFetched::Near,
        NotGot::ByProxy(host) => NotFetched::ByProxy(host),
        NotGot::Socks => NotFetched::Socks,
        NotGot::TooSlow => NotFetched::TooSlow,
        NotGot::TooLarge => NotFetched::TooLarge,
        NotGot::NoAnswer(why) => NotFetched::NoAnswer(why),
    }
}

fn sum(bytes: &[u8]) -> Sha256 {
    let mut sum = [0; 32];
    sum.copy_from_slice(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref());
    Sha256(sum)
}

/// The bytes of what is wanted: of an offer, only those its list tells of. `lies`: where the offer's list was found.
fn fetch(web: Web, (ours, lies): (&Address, &Lies), wanted: &Wanted, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, NotFetched> {
    let bounds = |bytes| Bounds { bytes, time: PACKAGE_TIME };
    let (place, entry) = match wanted {
        Wanted::Offer(place, entry) => (place, entry),
        Wanted::Link { typed, on } => {
            let mut told = |done, all: Option<u64>| progress(done, all.unwrap_or_default());
            let ask = Ask { address: on.as_deref().unwrap_or(typed.text()), leads: Leads::OnePlace, typed: on.is_none(), bounds: bounds(MAX_PACKAGE_BYTES) };
            return web.get(ask, stop, &mut told).map(|got| got.bytes).map_err(|why| match why {
                // The person is asked.
                NotGot::Elsewhere(to) => NotFetched::LeadsOn(to),
                why => not_fetched(why),
            });
        }
    };
    let total = entry.bytes;
    let elsewhere = || NotFetched::Elsewhere(host(&entry.file.to_string()).to_owned());
    let (list, leads) = match place {
        Place::Ours => (ours, Leads::Anywhere),
        Place::Theirs(address) => (lies.led_to.as_ref().unwrap_or(address), Leads::OnePlace),
    };
    let came = if let Address::Here(path) = list {
        let path = Path::new(path);
        let PackageFile::Beside(parts) = &entry.file else { return Err(elsewhere()) };
        let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        all_of(Chosen::folder(folder).and_then(|folder| folder.file(parts)), total, stop, &mut |done| progress(done, total))
    } else {
        let at = list.file(&entry.file, leads == Leads::Anywhere).ok_or_else(elsewhere)?;
        let ask = Ask { address: &at, leads, typed: lies.near && host(&at) == host(list.text()), bounds: bounds(total) };
        web.get(ask, stop, &mut |done, _| progress(done, total)).map(|got| got.bytes).map_err(not_fetched)
    };
    match came {
        Ok(bytes) if bytes.len() as u64 == total && sum(&bytes) == entry.sha256 => Ok(bytes),
        // Longer than the list says, or another.
        Ok(_) | Err(NotFetched::TooLarge) => Err(NotFetched::Changed),
        Err(why) => Err(why),
    }
}
