//! The packs a person added (docs/pack-format.md §8): the very files, in the app's own folder, and beside them what the person said of each.
//!
//! **What is there.** `<id>-<version>-<the first 12 digits of its hash>.fmpack` is the file that was added, byte for byte, and nothing here ever
//! writes into one. `packs.json` is what the person said: whether a pack is **shown**, its things offered in the lists, and whether it
//! **stands in** for other versions of itself. Neither is part of a pack or of a map, and showing one or not never changes how a map is
//! drawn. A file that has no word there is shown and stands in for nothing, so an adding cut short by a crash leaves a pack and no mistake.
//!
//! **Two windows** share the folder. Whoever changes it holds its lock, reads the word as it is by then and writes it whole; a file gets its
//! name only once it is all there. [`PackShelf::list`] reads what is there now, and keeps what it read while the file stays the same.
//!
//! **What somebody did to the folder** is said and never guessed about: a file whose content is not that of its name ([`Found::Changed`]), one that
//! cannot be read any more ([`Found::Refused`]), and one that is gone ([`Found::Gone`]) give no pack.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::io::{EntryKind, FileId, FileStamp, IoRefusal, LockGuard, Name, OwnedDir, RefusalKind, write_durable};
use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_engine::{NotOffered, ToolError};
use fantasymapcraft_format::{FormatError, fmpack};
use fantasymapcraft_pack::{Mode, Pack, PackError, PackId, PackKey, PackLimits, Sha256};
use serde::{Deserialize, Serialize};

/// The most packs a person can have added.
pub const MAX_PACKS: usize = 256;
/// The most bytes of memory all added packs hold together ([`Pack::bytes`]); one that would pass it is not read in ([`Found::NoRoom`]).
pub const MAX_HELD_BYTES: u64 = 256 << 20;
const RECORD: &str = "packs.json";
const FORMAT: &str = "fantasymapcraft-packs";
const VERSION: u32 = 1;
/// Room for [`MAX_PACKS`] entries, each far below a kilobyte.
const MAX_RECORD_BYTES: usize = 1 << 20;

/// A pack that was added, as the folder has it now.
#[derive(Clone, Debug)]
pub struct Added {
    pub key: PackKey,
    pub shown: bool,
    pub stands_in: bool,
    pub file: Name,
    pub found: Found,
}

impl Added {
    /// The pack, where it is there and whole.
    pub fn pack(&self) -> Option<&Arc<Pack>> {
        if let Found::Here(pack) = &self.found { Some(pack) } else { None }
    }
}

/// What the folder has under a pack's name.
#[derive(Clone, Debug)]
pub enum Found {
    Here(Arc<Pack>),
    /// No file: somebody deleted it.
    Gone,
    /// A pack, but not the one that was added.
    Changed,
    /// No pack any more, or the file cannot be read; why.
    Refused(Message),
    /// Not read, as the packs before it take the room there is ([`MAX_HELD_BYTES`]).
    NoRoom,
}

/// What [`PackShelf::list`] found.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    /// By id, then version, then hash.
    pub packs: Vec<Added>,
    /// Our own packs that are not shown.
    pub hidden: BTreeSet<PackId>,
    /// What the person said of the packs could not be read: each is as if nothing was said.
    pub forgotten: bool,
}

impl Listed {
    /// The packs a session loads: `ours`, then those added, so that ours answer first wherever a map names none.
    pub fn loaded(&self, ours: impl IntoIterator<Item = Arc<Pack>>) -> Vec<Arc<Pack>> {
        ours.into_iter().chain(self.packs.iter().filter_map(|p| p.pack().cloned())).collect()
    }

    /// The packs whose things are not offered ([`Session::set_not_offered`]): each added one by itself, its other versions are others.
    ///
    /// [`Session::set_not_offered`]: fantasymapcraft_engine::Session::set_not_offered
    pub fn not_shown(&self) -> NotOffered {
        let theirs = self.packs.iter().filter(|p| !p.shown).map(|p| p.key.clone()).collect();
        NotOffered { ours: self.hidden.clone(), theirs }
    }
}

/// A pack looked at before it is added.
#[derive(Clone, Debug)]
pub struct Considered {
    pub pack: Arc<Pack>,
    /// This very content is here already.
    pub here: bool,
    /// The other contents of its id that are here.
    pub others: Vec<Other>,
}

/// Another content of a pack that is being added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Other {
    pub version: u32,
    /// Of its drawings, how many the new pack says it has all the same, how many it has in their place, and how many there are.
    pub same: usize,
    pub in_place: usize,
    pub drawings: usize,
}

/// What `packs.json` holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hidden: BTreeSet<PackId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    packs: Vec<Said>,
}

/// What the person said of one pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    id: PackId,
    version: u32,
    content_hash: Sha256,
    shown: bool,
    stands_in: bool,
}

impl Said {
    fn is(&self, key: &PackKey) -> bool {
        self.id == key.id && self.version == key.version && self.content_hash.0 == key.content_hash
    }

    fn key(&self) -> PackKey {
        PackKey { id: self.id.clone(), version: self.version, content_hash: self.content_hash.0 }
    }
}

impl Default for Record {
    fn default() -> Self {
        Record { format: FORMAT.to_owned(), version: VERSION, hidden: BTreeSet::new(), packs: Vec::new() }
    }
}

fn failed(m: Message) -> ToolError {
    ToolError::Failed(m)
}

fn io(e: &IoRefusal) -> ToolError {
    failed(Message::new("The folder of symbol packages cannot be reached: {why}").with("why", Arg::Literal(e.message().english())))
}

/// The pack in the pack file `bytes`, as a program with the packs `here` takes one in: refused where it calls itself one of ours, which come with
/// the program. `go_on` is asked between its files.
pub fn read(bytes: &[u8], here: &[Arc<Pack>], go_on: &mut dyn FnMut() -> bool) -> Result<Pack, ToolError> {
    let pack = fmpack::read(bytes, &PackLimits::default(), go_on).map_err(|e| ToolError::from_explain(&e))?;
    if here.iter().any(|p| p.is_ours() && p.key() == pack.key()) {
        let text = Message::new("{pack} comes with the program: it is here already.");
        return Err(failed(text.with("pack", Arg::Literal(pack.manifest().id.to_string()))));
    }
    theirs(pack).map_err(failed)
}

/// `pack`, read from a file, if it is one made by others. Ours come with the program and from no file, so one that calls itself so is not.
fn theirs(pack: Pack) -> Result<Pack, Message> {
    if !pack.is_ours() {
        return Ok(pack);
    }
    let text = Message::new("{pack} calls itself one of the program's own packages, and those are never taken from a file. It is not used.");
    Err(text.with("pack", Arg::Literal(pack.manifest().id.to_string())))
}

/// The name of the file of `key`: every part of it is one a folder can have on any system.
fn file_of(key: &PackKey) -> Result<Name, ToolError> {
    let hash = Sha256(key.content_hash).to_string();
    let short = hash.get(..12).unwrap_or_default();
    Name::new(&format!("{}-{}-{short}.{}", key.id, key.version, fmpack::EXTENSION)).map_err(|e| io(&e))
}

/// Which file a name was when its pack was read, and what was read. `None` where the folder cannot tell one file from the next.
type Known = (Option<(FileId, FileStamp)>, bool, Arc<Pack>);

/// The folder of added packs.
pub struct PackShelf {
    dir: OwnedDir,
    limits: PackLimits,
    known: BTreeMap<Name, Known>,
}

impl PackShelf {
    pub fn new(dir: OwnedDir) -> PackShelf {
        PackShelf { dir, limits: PackLimits::default(), known: BTreeMap::new() }
    }

    /// The whole file `name`, at most `max` bytes of it.
    fn bytes(&self, name: &Name, max: usize) -> Result<Vec<u8>, IoRefusal> {
        let mut source = self.dir.dir().open_read(name)?;
        let (mut bytes, mut chunk) = (Vec::new(), vec![0; 64 << 10]);
        loop {
            match source.read(&mut chunk)? {
                0 => return Ok(bytes),
                n => bytes.extend_from_slice(chunk.get(..n).unwrap_or_default()),
            }
            if bytes.len() > max {
                return Err(IoRefusal::new(RefusalKind::Io, format!("{name} is larger than {max} bytes")));
            }
        }
    }

    /// What the person said, and whether it could not be read.
    fn record(&self) -> Result<(Record, bool), ToolError> {
        let name = Name::new(RECORD).map_err(|e| io(&e))?;
        let bytes = match self.bytes(&name, MAX_RECORD_BYTES) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == RefusalKind::NotFound => return Ok((Record::default(), false)),
            Err(e) => return Err(io(&e)),
        };
        #[derive(Deserialize)]
        struct Head {
            format: String,
            version: u32,
        }
        match serde_json::from_slice::<Head>(&bytes) {
            Ok(head) if head.format == FORMAT && head.version > VERSION => {
                Err(failed(Message::new("The list of added symbol packages was written by a newer FantasyMapCraft. Update the program to use them.")))
            }
            _ => Ok(serde_json::from_slice::<Record>(&bytes).map_or((Record::default(), true), |r| (r, false))),
        }
    }

    /// Changes what is said, under the folder's lock and as it is by then.
    fn say(&self, change: impl FnOnce(&mut Record)) -> Result<(), ToolError> {
        let (mut record, _) = self.record()?;
        let before = record.clone();
        change(&mut record);
        record.packs.sort_by_key(Said::key);
        if record == before {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&record).map_err(|_| failed(Message::new("The list of added symbol packages could not be written down.")))?;
        self.write(&Name::new(RECORD).map_err(|e| io(&e))?, &bytes)
    }

    fn write(&self, name: &Name, bytes: &[u8]) -> Result<(), ToolError> {
        match write_durable(self.dir.dir(), name, bytes) {
            // It is there; after a crash in this very moment it may not be.
            Err(e) if e.kind() != RefusalKind::DurabilityUnknown => Err(io(&e)),
            _ => Ok(()),
        }
    }

    fn lock(&self) -> Result<Box<dyn LockGuard>, ToolError> {
        let name = Name::new(fantasymapcraft_engine::LOCK_NAME).map_err(|e| io(&e))?;
        let held = self.dir.dir().try_lock(&name).map_err(|e| match e.kind() {
            RefusalKind::Locked => failed(Message::new("Another window or command is changing the symbol packages just now. Try again.")),
            _ => io(&e),
        })?;
        // What a write that was cut short left, now that nobody writes. It is only room.
        let _ = self.dir.sweep_temporaries();
        Ok(held)
    }

    /// The packs that were added, as the folder has them now. `go_on` is asked between files; a no is [`PackError::Stopped`]'s refusal, and what
    /// was read is kept for the next time.
    pub fn list(&mut self, go_on: &mut dyn FnMut() -> bool) -> Result<Listed, ToolError> {
        let (record, forgotten) = self.record()?;
        let ending = format!(".{}", fmpack::EXTENSION);
        let mut files: Vec<Name> = self
            .dir
            .dir()
            .list()
            .map_err(|e| io(&e))?
            .into_iter()
            .filter(|e| e.kind == EntryKind::File && e.name.as_str().ends_with(&ending))
            .map(|e| e.name)
            .collect();
        files.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        files.truncate(MAX_PACKS);
        self.known.retain(|name, _| files.contains(name));
        let mut said: BTreeMap<Name, &Said> = BTreeMap::new();
        for s in &record.packs {
            said.insert(file_of(&s.key())?, s);
        }
        let (mut packs, mut held) = (Vec::new(), 0u64);
        for file in files {
            let of = said.remove(&file);
            let stands_in = of.is_some_and(|s| s.stands_in);
            let found = self.read(&file, stands_in, &mut held, go_on)?;
            let itself = match &found {
                Found::Here(pack) if file_of(&pack.key())? == file => Some(pack.key()),
                _ => None,
            };
            // Where nobody said what it was, its name does; a file of another name is none of ours.
            let Some(key) = of.map(Said::key).or_else(|| itself.clone()).or_else(|| named(&file)) else { continue };
            let found = if matches!(found, Found::Here(_)) && itself.as_ref() != Some(&key) { Found::Changed } else { found };
            packs.push(Added { key, shown: of.is_none_or(|s| s.shown), stands_in, file, found });
        }
        packs.extend(said.into_iter().map(|(file, s)| Added { key: s.key(), shown: s.shown, stands_in: s.stands_in, file, found: Found::Gone }));
        packs.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(Listed { packs, hidden: record.hidden, forgotten })
    }

    /// What is under the name `file`, `held` being what the packs before it hold.
    fn read(&mut self, file: &Name, stands_in: bool, held: &mut u64, go_on: &mut dyn FnMut() -> bool) -> Result<Found, ToolError> {
        let mark = self.dir.dir().mark(file).ok().flatten();
        let known = self.known.get(file).filter(|(was, yes, _)| was.is_some() && *was == mark && *yes == stands_in).map(|(_, _, pack)| pack.clone());
        let pack = match known {
            Some(pack) => pack,
            None => {
                let max = usize::try_from(fmpack::MAX_FILE_BYTES).unwrap_or(usize::MAX);
                let bytes = match self.bytes(file, max) {
                    Ok(bytes) => bytes,
                    Err(e) => return Ok(Found::Refused(e.message())),
                };
                match fmpack::read(&bytes, &self.limits, go_on) {
                    // Whoever laid it there: what stands in the folder has the rules of what is added.
                    Ok(pack) => match theirs(pack) {
                        Ok(pack) => Arc::new(pack.standing_in(stands_in)),
                        Err(why) => return Ok(Found::Refused(why)),
                    },
                    Err(FormatError::Pack(PackError::Stopped)) => return Err(ToolError::from_explain(&PackError::Stopped)),
                    Err(e) => return Ok(Found::Refused(e.message())),
                }
            }
        };
        let with = held.saturating_add(pack.bytes());
        if with > MAX_HELD_BYTES {
            self.known.remove(file);
            return Ok(Found::NoRoom);
        }
        *held = with;
        self.known.insert(file.clone(), (mark, stands_in, pack.clone()));
        Ok(Found::Here(pack))
    }

    /// The pack in `bytes`, a pack file somebody chose, beside what is here of the same id. Nothing is added.
    pub fn consider(&mut self, bytes: &[u8], ours: &[Arc<Pack>], go_on: &mut dyn FnMut() -> bool) -> Result<Considered, ToolError> {
        let pack = read(bytes, ours, go_on)?;
        let key = pack.key();
        let listed = self.list(go_on)?;
        let theirs = listed.packs.iter().filter(|p| p.key.id == key.id);
        let here = theirs.clone().any(|p| p.key == key && p.pack().is_some());
        let others = theirs
            .filter(|p| p.key != key)
            .filter_map(Added::pack)
            .map(|was| {
                let count =
                    |says: fn(&Pack, &PackKey, &fantasymapcraft_pack::ItemId) -> bool| was.symbols().filter(|s| says(&pack, &was.key(), s.id())).count();
                Other { version: was.manifest().version, same: count(Pack::same_in), in_place: count(Pack::replaces_in), drawings: was.symbols().count() }
            })
            .collect();
        Ok(Considered { pack: Arc::new(pack), here, others })
    }

    /// Adds the pack file `bytes`, that very file; `stands_in` is the person's yes that it may stand in for other versions of itself. One that is here
    /// already only gets the word.
    pub fn add(&mut self, bytes: &[u8], stands_in: bool, ours: &[Arc<Pack>], go_on: &mut dyn FnMut() -> bool) -> Result<Considered, ToolError> {
        let mut new = self.consider(bytes, ours, go_on)?;
        let _held = self.lock()?;
        let key = new.pack.key();
        // As it is now that nobody else changes it: another window may have taken the pack away since, or added it.
        new.here = self.list(go_on)?.packs.iter().any(|p| p.key == key && p.pack().is_some());
        if !new.here {
            let listed = self.dir.dir().list().map_err(|e| io(&e))?;
            if listed.iter().filter(|e| e.name.as_str().ends_with(fmpack::EXTENSION)).count() >= MAX_PACKS {
                return Err(failed(Message::new("There are {max} added symbol packages already, which is the most.").with("max", Arg::Int(MAX_PACKS as i64))));
            }
            // The file first: without a word it is a pack like any other, and a word without its file is a pack that is gone.
            self.write(&file_of(&key)?, bytes)?;
        }
        self.say(|record| {
            let shown = record.packs.iter().find(|s| s.is(&key)).is_none_or(|s| s.shown);
            record.packs.retain(|s| !s.is(&key));
            record.packs.push(Said { id: key.id.clone(), version: key.version, content_hash: Sha256(key.content_hash), shown, stands_in });
        })?;
        Ok(new)
    }

    /// Takes the pack `key` away, its file and its word. Maps that use it stay as they are.
    pub fn remove(&mut self, key: &PackKey) -> Result<(), ToolError> {
        let _held = self.lock()?;
        let file = file_of(key)?;
        match self.dir.dir().remove(&file) {
            Ok(()) => self.dir.dir().sync().map_err(|e| io(&e))?,
            Err(e) if e.kind() == RefusalKind::NotFound => {}
            Err(e) => return Err(io(&e)),
        }
        self.known.remove(&file);
        self.say(|record| record.packs.retain(|s| !s.is(key)))
    }

    /// Whether the added pack `key` is shown, or stands in for other versions of itself; what is not said here stays.
    pub fn set(&mut self, key: &PackKey, shown: Option<bool>, stands_in: Option<bool>) -> Result<(), ToolError> {
        let _held = self.lock()?;
        self.say(|record| {
            let was = record.packs.iter().find(|s| s.is(key)).map(|s| (s.shown, s.stands_in)).unwrap_or((true, false));
            record.packs.retain(|s| !s.is(key));
            record.packs.push(Said {
                id: key.id.clone(),
                version: key.version,
                content_hash: Sha256(key.content_hash),
                shown: shown.unwrap_or(was.0),
                stands_in: stands_in.unwrap_or(was.1),
            });
        })
    }

    /// Shows our own pack `id` in the lists, or not. Refused where a kind of map would have no look left to begin with.
    pub fn show_ours(&mut self, id: &PackId, shown: bool, ours: &[Arc<Pack>]) -> Result<(), ToolError> {
        let _held = self.lock()?;
        let (record, _) = self.record()?;
        let mut hidden = record.hidden;
        if shown {
            hidden.remove(id)
        } else {
            hidden.insert(id.clone())
        };
        let begins = |hidden: &BTreeSet<PackId>, mode: Mode| ours.iter().any(|p| !hidden.contains(&p.manifest().id) && p.looks().any(|l| l.mode == mode));
        let all = BTreeSet::new();
        if let Some(mode) = [Mode::World, Mode::City, Mode::Battle].into_iter().find(|&m| begins(&all, m) && !begins(&hidden, m)) {
            let text = Message::new("{pack} is the last package shown with a look for {mode} maps, so it stays: a new map needs one.");
            return Err(failed(text.with("pack", Arg::Literal(id.to_string())).with("mode", Arg::Literal(mode.id().to_owned()))));
        }
        self.say(|record| record.hidden = hidden)
    }
}

/// What a file's name says it is, as far as it does: its hash is only begun there, so the rest of it is nought.
fn named(file: &Name) -> Option<PackKey> {
    let mut parts = file.as_str().strip_suffix(fmpack::EXTENSION)?.strip_suffix('.')?.rsplitn(3, '-');
    let (hash, version, id) = (parts.next()?, parts.next()?, parts.next()?);
    let mut content_hash = [0; 32];
    for (byte, digits) in content_hash.iter_mut().zip(hash.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(PackKey { id: PackId::new(id).ok()?, version: version.parse().ok()?, content_hash })
}
