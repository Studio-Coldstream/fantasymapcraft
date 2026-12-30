//! The copy that was unpacked from a `.tar.gz`: a new folder is made whole beside it, and the two change names in one step.
//!
//! **Only a folder that holds nothing but our own files** is ever exchanged ([`ours`]): each file in it is on the list that came with it, with the sum it has
//! there, and there is nothing else, no folder either. So nothing of a person's is copied, moved or deleted. Anything else shows the page. That is looked at
//! before the offer, again right before the exchange, and once more in the folder that was put aside: what came in that moment is brought back.
//!
//! 1. A folder with a name nobody else has is made beside the folder of the program, and a record of it in this person's data folder ([`Record`]). The new
//!    version is unpacked there, compared with its own list, started once to say its version, and synced.
//! 2. The two folders change names (`renameat2`, [`folders::swap`]), and that is synced. **This is the one switch**: killed or without power at any moment,
//!    under the program's name is all of the old version or all of the new one.
//! 3. The old version stays beside it until the new one itself, by its version and by where it runs from, has shown its first pictures ([`shown`]). Should
//!    the new one end before that with a failure, the script that started it starts the old one from there, which changes the names back ([`put_back`]).
//!
//! What is left of an update that was cut off is told by its record, and goes at the next start or before the next update: the files of the two lists, one by
//! one, and the folders that are empty then. What is in no record is not touched, whatever it is called. All of this is done under the lock of the folder both
//! are in.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use craft_update::version::{self, Version};
use craft_update::{Stop, process};
use fantasymapcraft_platform::{about, folders};
use serde_json::{Value, json};

use crate::signed;
use crate::updates::shared::Held;

const PROGRAM: &str = "bin/fantasymapcraft";
/// Which version a folder is (`packaging/linux/package.sh`).
const RELEASE: &str = "share/fantasymapcraft/release.txt";
/// The list of all other files of the version, as `sha256sum` writes it.
pub const LIST: &str = "share/fantasymapcraft/files.txt";
/// More files than a version has, and more than it unpacks to.
const MOST_FILES: usize = 1_000;
const MOST_BYTES: u64 = 2 << 30;
/// How long the new program may take to say its version.
const ANSWERS: Duration = Duration::from_secs(20);
/// Where the records are, in `updates/`.
const RECORDS: &str = "exchanges";

/// Where an update is; tests break it off there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The new folder is there, and its record does not say which it is.
    Made,
    /// The first file of the new version is there.
    Begun,
    Staged,
    /// The folder was looked at for the last time before the switch.
    Looked,
    Switched,
}

/// Why a folder is not exchanged, or was not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Not {
    /// There is something in it that no version of ours brought, or changed.
    Ours(String),
    NoRoom,
    Other(String),
}

impl From<String> for Not {
    fn from(why: String) -> Not {
        Not::Other(why)
    }
}

/// The folder a copy lies in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// The folder it is in.
    pub parent: PathBuf,
    name: String,
}

fn at(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

/// Which folder it is, whatever its name is.
fn inode(path: &Path) -> Option<u64> {
    std::fs::symlink_metadata(path).ok().filter(std::fs::Metadata::is_dir).map(|meta| meta.ino())
}

/// The files of the version in `folder`, if there is nothing else in it: every one is on its list, and is what the list says.
pub fn ours(folder: &Path) -> Result<BTreeSet<String>, Not> {
    let not = |what: &Path| Not::Ours(what.display().to_string());
    let list = std::fs::read_to_string(folder.join(LIST)).map_err(|_| not(Path::new(LIST)))?;
    // The release-list parser accepts bare download names only; this inventory names paths inside one installation.
    let mut sums = BTreeMap::new();
    for line in list.lines() {
        let (sum, name) = line.split_once("  ").ok_or_else(|| not(Path::new(LIST)))?;
        if sum.len() != 64
            || !sum.bytes().all(|byte| byte.is_ascii_hexdigit())
            || name.is_empty()
            || !Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
            || sums.insert(name.to_owned(), Some(sum.to_ascii_lowercase())).is_some()
        {
            return Err(not(Path::new(LIST)));
        }
    }
    sums.insert(LIST.to_owned(), None);
    let mut found = BTreeSet::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(from) = folders.pop() {
        let dir = folder.join(&from);
        let mut holds = false;
        for entry in std::fs::read_dir(&dir).map_err(at(&dir))? {
            let entry = entry.map_err(at(&dir))?;
            let path = from.join(entry.file_name());
            holds = true;
            let kind = entry.file_type().map_err(at(&dir))?;
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.to_str().ok_or_else(|| not(&path))?;
            let listed = sums.get(name).filter(|_| kind.is_file()).ok_or_else(|| not(&path))?;
            if let Some(sum) = listed {
                let there = File::open(folder.join(&path)).and_then(|mut file| signed::sum(&mut file)).map_err(at(&path))?;
                if there != *sum {
                    return Err(not(&path));
                }
            }
            found.insert(name.to_owned());
        }
        if !holds {
            return Err(not(&from));
        }
    }
    match sums.keys().find(|name| !found.contains(*name)) {
        Some(missing) => Err(not(Path::new(missing))),
        None => Ok(found),
    }
}

/// Syncs `folder` and those in it, the innermost first.
fn sync_folders(folder: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(folder).map_err(at(folder))? {
        let entry = entry.map_err(at(folder))?;
        if entry.file_type().map_err(at(folder))?.is_dir() {
            sync_folders(&entry.path())?;
        }
    }
    folders::sync(folder).map_err(at(folder))
}

/// Takes the `files` out of `folder`, and then the folders in it that are empty, and it. What else is there stays, with the folders it is in. Links are not
/// followed.
fn take_away(folder: &Path, files: &BTreeSet<String>) -> Result<(), String> {
    fn inside(folder: &Path, from: &Path, files: &BTreeSet<String>) -> std::io::Result<()> {
        let dir = folder.join(from);
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = from.join(entry.file_name());
            if entry.file_type()?.is_dir() && files.iter().any(|file| Path::new(file).starts_with(&path)) {
                inside(folder, &path, files)?;
            } else if path.to_str().is_some_and(|name| files.contains(name)) {
                std::fs::remove_file(folder.join(&path))?;
            }
        }
        match std::fs::remove_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
            done => done,
        }
    }
    if inode(folder).is_none() { Ok(()) } else { inside(folder, Path::new(""), files).map_err(at(folder)) }
}

/// What this person's data folder knows of a folder that was made beside a copy of the program: nothing else is ever taken for one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    /// Its own file.
    at: PathBuf,
    folder: Folder,
    /// The name beside it, which nobody else has.
    beside: String,
    /// The folder that was made for the new version, by its number on the disk; none if the program was cut off as it was being made, and then it is empty.
    made: Option<u64>,
    /// The original directory, kept for rollback after the exchange.
    before: u64,
    to: String,
    /// The files of the version before and of the new one.
    files: BTreeSet<String>,
}

impl Record {
    fn beside(&self) -> PathBuf {
        self.folder.parent.join(&self.beside)
    }

    fn write(&self) -> Result<(), String> {
        let (parent, name) = (self.folder.parent.to_str().ok_or("a path that is no text")?, &self.folder.name);
        let text =
            json!({ "parent": parent, "name": name, "beside": self.beside, "made": self.made, "before": self.before, "to": self.to, "files": self.files })
                .to_string();
        craft_update::paths::write_atomic(&self.at, text.as_bytes())?;
        self.at.parent().map_or(Ok(()), |dir| folders::sync(dir).map_err(at(dir)))
    }

    fn read(path: &Path) -> Option<Record> {
        let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let beside = text("beside").filter(|name| name.starts_with(BESIDE) && !name.contains('/'))?;
        let files = value["files"].as_array()?.iter().map(|file| file.as_str().map(str::to_owned)).collect::<Option<_>>()?;
        let folder = Folder { parent: text("parent")?.into(), name: text("name")? };
        Some(Record { at: path.to_owned(), folder, beside, made: value["made"].as_u64(), before: value["before"].as_u64()?, to: text("to")?, files })
    }

    /// The records there are of `folder`.
    fn of(updates: &Path, folder: &Folder) -> Vec<Record> {
        let all = std::fs::read_dir(updates.join(RECORDS)).into_iter().flatten().flatten();
        all.filter_map(|entry| Record::read(&entry.path())).filter(|record| record.folder == *folder).collect()
    }

    /// Whether the names were changed: under the program's name is the folder that was made.
    fn switched(&self) -> bool {
        self.made.is_some() && inode(&self.folder.path()) == self.made
    }

    /// What is beside goes, and the record with it: a version that was never put in place file by file, the one before only if it is that and nothing else.
    /// A folder that is not the recorded one is left alone, and forgotten: no later update has to do with it.
    fn settle(&self) -> Result<(), String> {
        let beside = self.beside();
        let expected = if self.switched() { Some(self.before) } else { self.made };
        match (inode(&beside), expected) {
            (None, _) => {}
            (Some(there), Some(expected)) if there == expected => match if self.switched() { ours(&beside).map(drop) } else { Ok(()) } {
                Ok(()) => take_away(&beside, &self.files)?,
                Err(why) => log::warn!("{} is left: {why:?}", beside.display()),
            },
            // Cut off before it was written down which folder it is: then there is nothing in it, and only an empty one goes.
            (Some(_), None) if std::fs::remove_dir(&beside).is_ok() => {}
            (Some(_), _) => log::warn!("{} is not the folder that was made, and is left", beside.display()),
        }
        std::fs::remove_file(&self.at).map_err(at(&self.at))
    }
}

/// How the names of the folders beside begin.
const BESIDE: &str = ".fantasymapcraft-";

impl Folder {
    /// The folder of the program at `exe`, by its place alone.
    pub fn of(exe: &Path) -> Option<Folder> {
        let here = exe.is_absolute().then_some(exe)?.ends_with(PROGRAM).then(|| exe.parent()?.parent()).flatten()?;
        Some(Folder { parent: here.parent()?.to_owned(), name: here.file_name()?.to_str()?.to_owned() })
    }

    /// Whether another folder may take its name, as far as can be known before: it holds only our files, and the folder it is in may be changed.
    pub fn may_be_exchanged(&self) -> Result<BTreeSet<String>, Not> {
        let here = self.path();
        let device = |path: &Path| std::fs::metadata(path).map(|m| m.dev()).map_err(at(path));
        if device(&here)? != device(&self.parent)? || !folders::may_change(&self.parent) {
            return Err(Not::Other(format!("nothing may be put into {}", self.parent.display())));
        }
        ours(&here)
    }

    pub fn path(&self) -> PathBuf {
        self.parent.join(&self.name)
    }

    pub fn program(&self) -> PathBuf {
        self.path().join(PROGRAM)
    }

    /// The version that is in the folder now.
    pub fn installed(&self) -> Option<Version> {
        version_in(&self.path())
    }

    /// The right to change what is under either name: the lock of the folder they are in. `None` while another window has it.
    pub fn lock(&self) -> Result<Option<Held>, String> {
        File::open(&self.parent).and_then(Held::of).map_err(at(&self.parent))
    }

    /// The same, once who has it lets go, for which it waits a second. A program that ended in the middle of an update may just have been starting another one, and
    /// that has the lock too until it runs.
    fn lock_soon(&self) -> Result<Option<Held>, String> {
        for _ in 0..100 {
            if let Some(held) = self.lock()? {
                return Ok(Some(held));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(None)
    }

    /// The version kept beside, which takes over should the one that was put in place not start. With the lock.
    pub fn before(&self, updates: &Path) -> Option<PathBuf> {
        Record::of(updates, self)
            .iter()
            .find(|record| record.switched() && inode(&record.beside()) == Some(record.before))
            .map(|record| record.beside().join(PROGRAM))
    }

    /// Takes away what updates left that were cut off before the switch. With the lock.
    pub fn tidy(&self, updates: &Path) -> Result<(), String> {
        Record::of(updates, self).iter().filter(|record| !record.switched()).try_for_each(Record::settle)
    }

    /// Makes the folder of `version` beside this one, from `package`, a `.tar.gz` that is known to be ours. With the lock, which is held until the switch.
    pub fn stage(&self, updates: &Path, package: File, version: &str, left: u64, stop: &Stop, step: &dyn Fn(Step)) -> Result<Made, Not> {
        let before = self.may_be_exchanged()?;
        let new = Archive::read(package, version)?;
        let id = nobodys()?;
        let records = updates.join(RECORDS);
        std::fs::create_dir_all(&records).map_err(at(&records))?;
        let files = before.iter().chain(new.files.keys()).cloned().collect();
        let mut record = Record {
            at: records.join(format!("{id}.json")),
            folder: self.clone(),
            beside: format!("{BESIDE}{id}"),
            made: None,
            before: inode(&self.path()).ok_or_else(|| "the original folder went away".to_owned())?,
            to: version.to_owned(),
            files,
        };
        record.write()?;
        let made = record.beside();
        let done = (|| {
            // Refused if there is anything of that name.
            std::fs::DirBuilder::new().mode(0o700).create(&made).map_err(at(&made))?;
            step(Step::Made);
            record.made = inode(&made);
            record.write()?;
            new.unpack(&made, left, stop, step)?;
            if version_in(&made) != version::parse(version) || !made.join(PROGRAM).is_file() {
                return Err(Not::Other(format!("the package is not one of FantasyMapCraft {version}")));
            }
            // Or it could not be told from a person's files the next time.
            ours(&made).map_err(|why| match why {
                Not::Ours(file) => Not::Other(format!("the package does not have {file} as its own list says")),
                why => why,
            })?;
            answers(&made.join(PROGRAM), version)?;
            let mode = std::fs::metadata(self.path()).map_err(at(&self.path()))?.permissions();
            std::fs::set_permissions(&made, mode).map_err(at(&made))?;
            sync_folders(&made)?;
            folders::sync(&self.parent).map_err(at(&self.parent))?;
            step(Step::Staged);
            Ok(())
        })();
        done.map_or_else(
            |why| {
                record.settle()?;
                Err(why)
            },
            |()| Ok(Made(record.clone())),
        )
    }

    /// The folder and the one beside it change names, if only our files are in it; if something else came into it in that very moment, they change back.
    fn exchange(&self, beside: &Path, step: &dyn Fn(Step)) -> Result<(), Not> {
        let here = self.path();
        ours(&here)?;
        step(Step::Looked);
        let swap = || match folders::swap(&here, beside) {
            Ok(true) => Ok(()),
            Ok(false) => Err("this disk cannot put one folder in another's place in one step".to_owned()),
            Err(e) => Err(at(&here)(e)),
        };
        swap()?;
        // It is done; without this a power cut may undo it whole.
        if let Err(e) = folders::sync(&self.parent) {
            log::warn!("{}: {e}", self.parent.display());
        }
        ours(beside).map(drop).or_else(|why| {
            swap()?;
            Err(why)
        })
    }
}

/// A version that lies whole beside the one there is.
#[derive(Debug)]
pub struct Made(Record);

impl Made {
    /// The one switch.
    pub fn switch(&self, step: &dyn Fn(Step)) -> Result<(), Not> {
        self.0.folder.exchange(&self.0.beside(), step)
    }

    /// It is not wanted any more. After the switch it is the version before that lies there, and this does nothing.
    pub fn drop_it(&self) {
        if !self.0.switched()
            && let Err(e) = self.0.settle()
        {
            log::warn!("{e}");
        }
    }
}

/// The program that lay at `exe` when it started and is `this` file, of the version `running`, has shown its first pictures. If it is the one an update put in
/// place, in the very folder that was made for it, the version before goes: no other window can say so for it.
pub fn shown(updates: &Path, exe: &Path, this: &Path, running: &str) {
    let Some(folder) = Folder::of(exe) else { return };
    if Record::of(updates, &folder).is_empty() {
        return;
    }
    // While another window is making a version there, what it makes is its own; the next start looks again.
    let Ok(Some(_held)) = folder.lock_soon() else { return };
    let runs = |path: &Path| std::fs::metadata(path).map(|meta| (meta.dev(), meta.ino())).ok();
    for record in Record::of(updates, &folder) {
        let itself = record.switched() && record.to == running && runs(this).is_some_and(|this| runs(&folder.program()) == Some(this));
        if (!record.switched() || itself)
            && let Err(e) = record.settle()
        {
            log::warn!("{e}");
        }
    }
}

/// Called by the version that is kept beside, running from there: takes the folder's name back. With the version that did not start.
pub fn put_back(updates: &Path, exe: &Path) -> Result<(Folder, String), String> {
    let kept = Folder::of(exe).ok_or("this is not a version that was kept")?;
    let all = std::fs::read_dir(updates.join(RECORDS)).into_iter().flatten().flatten();
    let record = all
        .filter_map(|entry| Record::read(&entry.path()))
        .find(|record| record.beside() == kept.path() && record.switched() && inode(&record.beside()) == Some(record.before));
    let record = record.ok_or("there is no record that this version was kept")?;
    let _held = record.folder.lock_soon()?.ok_or("another window is installing a version")?;
    record.folder.exchange(&record.beside(), &|_| {}).map_err(|why| match why {
        Not::Ours(file) => format!("{file} was put into its folder since"),
        Not::NoRoom => "there is no room".to_owned(),
        Not::Other(why) => why,
    })?;
    if let Err(e) = record.settle() {
        log::warn!("{e}");
    }
    Ok((record.folder, record.to))
}

/// A name that nobody else has.
fn nobodys() -> Result<String, String> {
    let mut bytes = [0; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| "the system gives no random numbers")?;
    Ok(craft_update::http::hex(&bytes))
}

/// A package, read once: what is in it, and how long each file is.
struct Archive {
    package: File,
    top: String,
    files: BTreeMap<String, u64>,
}

impl Archive {
    fn open(&mut self) -> Result<tar::Archive<flate2::read::GzDecoder<&File>>, String> {
        self.package.rewind().map_err(|e| e.to_string())?;
        Ok(tar::Archive::new(flate2::read::GzDecoder::new(&self.package)))
    }

    fn read(package: File, version: &str) -> Result<Archive, String> {
        let mut this = Archive { package, top: format!("fantasymapcraft-{version}-linux-{}", std::env::consts::ARCH), files: BTreeMap::new() };
        let mut files = BTreeMap::new();
        let top = this.top.clone();
        for (number, entry) in this.open()?.entries().map_err(broken)?.enumerate() {
            if number >= MOST_FILES * 2 {
                return Err("the package has too many entries".to_owned());
            }
            let entry = entry.map_err(broken)?;
            let path = entry.path().map_err(broken)?.into_owned();
            let inside = path.strip_prefix(&top).ok().filter(|inside| inside.components().all(|c| matches!(c, Component::Normal(_))));
            let inside = inside.and_then(Path::to_str).ok_or_else(|| format!("the package has {}, which is not in its folder", path.display()))?;
            match entry.header().entry_type() {
                kind if kind.is_dir() => {}
                kind if kind.is_file() => {
                    if files.insert(inside.to_owned(), entry.size()).is_some() {
                        return Err("the package repeats a file".to_owned());
                    }
                    if files.len() > MOST_FILES || files.values().try_fold(0_u64, |sum, size| sum.checked_add(*size)).is_none_or(|size| size > MOST_BYTES) {
                        return Err("the package has more in it than any version".to_owned());
                    }
                }
                _ => return Err(format!("the package has {}, which is neither a file nor a folder", path.display())),
            }
        }
        this.files = files;
        Ok(this)
    }

    /// Writes every file into the empty `folder`, durable but for its name, and leaves `left` bytes on the disk at every moment.
    fn unpack(mut self, folder: &Path, left: u64, stop: &Stop, step: &dyn Fn(Step)) -> Result<(), Not> {
        let top = self.top.clone();
        let mut still: u64 = self.files.values().sum();
        let expected = self.files.clone();
        for entry in self.open()?.entries().map_err(broken)? {
            stop.check()?;
            let mut entry = entry.map_err(broken)?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            // All that is still to come, before each file: another program may be filling the disk meanwhile.
            if !signed::fits(still, left, signed::room(folder)) {
                return Err(Not::NoRoom);
            }
            still = still.saturating_sub(entry.size());
            let path = entry.path().map_err(broken)?.into_owned();
            let inside = path.strip_prefix(&top).map_err(|e| e.to_string())?;
            if !inside.components().all(|c| matches!(c, Component::Normal(_))) || inside.to_str().and_then(|name| expected.get(name)) != Some(&entry.size()) {
                return Err(Not::Other("the package changed while it was read".to_owned()));
            }
            let to = folder.join(inside);
            if let Some(parent) = to.parent() {
                std::fs::DirBuilder::new().recursive(true).mode(0o755).create(parent).map_err(at(parent))?;
            }
            let mode = if entry.header().mode().map_err(broken)? & 0o100 != 0 { 0o755 } else { 0o644 };
            let mut file = OpenOptions::new().write(true).create_new(true).mode(mode).open(&to).map_err(at(&to))?;
            std::io::copy(&mut entry, &mut file).map_err(at(&to))?;
            file.sync_all().map_err(at(&to))?;
            step(Step::Begun);
        }
        Ok(())
    }
}

fn broken(e: std::io::Error) -> String {
    format!("the package cannot be unpacked: {e}")
}

fn version_in(folder: &Path) -> Option<Version> {
    let text = std::fs::read_to_string(folder.join(RELEASE)).ok()?;
    version::parse(text.split_whitespace().nth(1)?.trim_end_matches(','))
}

/// Whether `said` is what the program of `version` answers to `--version`: its name, the version, and the commit it was built from, where it knows one.
pub fn says(said: &str, version: &str) -> bool {
    let rest = said.trim().strip_prefix("fantasymapcraft ").and_then(|rest| rest.strip_prefix(version));
    rest.is_some_and(|rest| rest.is_empty() || rest.strip_prefix(" (").and_then(|rest| rest.strip_suffix(')')).is_some_and(about::is_commit))
}

/// Has the program at `path` say its version, and refuses one that does not run here or is another.
fn answers(path: &Path, version: &str) -> Result<(), String> {
    let until = Instant::now() + ANSWERS;
    loop {
        let mut asks = process::command(path);
        match asks.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn() {
            Ok(mut child) => {
                let status = loop {
                    if let Some(status) = child.try_wait().map_err(at(path))? {
                        break status;
                    }
                    if Instant::now() > until {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("the new version does not answer on this computer".to_owned());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                };
                let mut said = String::new();
                child.stdout.take().map_or(Ok(0), |out| out.take(1 << 10).read_to_string(&mut said)).map_err(at(path))?;
                return if status.success() && says(&said, version) {
                    Ok(())
                } else {
                    Err(format!("the new version does not run on this computer, or is another: {}", said.trim()))
                };
            }
            // Another thread started a program while this one was written, which has it open until it is that program.
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(format!("the new version does not run on this computer: {e}")),
        }
    }
}
