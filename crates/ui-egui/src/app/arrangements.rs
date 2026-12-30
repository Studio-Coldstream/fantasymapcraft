//! Arrangements a person keeps (N-B-08): groups of things taken out of a map (`object.copy`), named, and placed again in any
//! map of the same kind (`object.paste`), in the app's own folder, one file each.
//!
//! A file is `{"format", "version", "name", "arrangement"}` as JSON, named by when it was kept: its name for a person is in it.
//! The list is read when the sheet opens; what an arrangement holds is read again when it is placed. A file that cannot be
//! read is left where it is and counted. Reads and writes are small and on the frame, as the list of recent maps is.

use fantasymapcraft_base::io::{EntryKind, IoRefusal, LockGuard, Name, OwnedDir, RefusalKind, was_called};
use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_tools::copy_paste::Arrangement;
use serde_json::{Value, json};

use super::{Editor, RecoveryFolders, Sheet};
use crate::i18n::{message, tr, trf};

const FORMAT: &str = "fantasymapcraft-arrangement";
/// How many are kept.
const MOST: usize = 200;
/// The most bytes of one's file: some thousands of things, so that the whole folder is read in a moment.
const BYTES: usize = 1 << 20;
/// The most characters of a name.
const NAME: usize = 64;

/// What a kept arrangement's file holds.
struct File {
    there: [u8; 32],
    name: String,
    arrangement: Arrangement,
}

/// One of the list.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub file: Name,
    /// What the file holds, by its hash.
    pub there: [u8; 32],
    pub name: String,
    pub map: String,
    pub things: usize,
}

/// The sheet's state.
#[derive(Default)]
pub(crate) struct Arrangements {
    /// What the folder holds, by name; read when the sheet opens.
    pub list: Vec<Kept>,
    /// How many files could not be read.
    pub unread: usize,
    /// Why there is no folder, or it could not be listed.
    pub refused: Option<String>,
    /// Those whose removal was cut short and that could not be listed again, each with its file and why.
    pub aside: Vec<String>,
    /// The name being typed for the selection.
    pub name: String,
    /// The one asked about before it is removed: its file with that content, by its hash, and no other.
    pub removing: Option<(Name, [u8; 32])>,
    /// The keyboard goes to the sheet's first control: the one it was on is gone.
    pub refocus: bool,
    /// Something was kept or removed since the editor started.
    pub changed: bool,
    /// How many times one was placed since the last other: each lands one offset further.
    placed: Option<(Name, u32)>,
}

fn folder(app: Option<&dyn RecoveryFolders>) -> Result<OwnedDir, String> {
    let none = || tr("Arrangements cannot be kept here.").to_owned();
    app.ok_or_else(none)?.arrangements().map_err(|e| cannot(&e))?.ok_or_else(none)
}

fn cannot(e: &IoRefusal) -> String {
    trf("The kept arrangements cannot be reached: {why}", &[("why", &message(&e.message()))])
}

/// Whether what was written is sure to be there after a crash; refused if it was not written at all.
fn sure<T>(written: Result<T, IoRefusal>) -> Result<bool, String> {
    match written {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == RefusalKind::DurabilityUnknown => Ok(false),
        Err(e) => Err(cannot(&e)),
    }
}

fn unsure(sure: bool) -> Option<String> {
    (!sure).then(|| tr("The disk did not confirm it: look here again if the computer stops now.").to_owned())
}

fn read(dir: &OwnedDir, file: &Name) -> Option<File> {
    let mut source = dir.dir().open_read(file).ok()?;
    let (mut bytes, mut chunk) = (Vec::new(), vec![0; 64 << 10]);
    loop {
        match source.read(&mut chunk).ok()? {
            0 => break,
            n => bytes.extend_from_slice(chunk.get(..n)?),
        }
        if bytes.len() > BYTES {
            return None;
        }
    }
    let there = fantasymapcraft_base::blake3::hash(&bytes);
    let mut file: Value = serde_json::from_slice(&bytes).ok()?;
    if file["format"] != FORMAT || file["version"] != 1 {
        return None;
    }
    let name = file["name"].as_str()?;
    if name.is_empty() || name != name.trim() || name.chars().count() > NAME || name.chars().any(fantasymapcraft_doc::unwritable) {
        return None;
    }
    let name = name.to_owned();
    Some(File { there, name, arrangement: serde_json::from_value(file["arrangement"].take()).ok()? })
}

/// The id of a kind of map, as an arrangement names it.
fn kind_id(kind: MapKind) -> &'static str {
    match kind {
        MapKind::World => "world",
        MapKind::City => "city",
        MapKind::Battle => "battle",
    }
}

impl Editor {
    /// Shows or closes the sheet, its list read again.
    pub(crate) fn toggle_arrangements(&mut self) {
        if self.sheet != Some(Sheet::Arrangements) {
            self.give_names_back();
            self.list_arrangements();
            self.arrangements.removing = None;
        }
        self.toggle_sheet(Sheet::Arrangements);
    }

    /// Gives those their names back whose removal was cut short, by a crash say: they are listed again, and that is said. Under the
    /// folder's lock, as another window may be removing one just now.
    fn give_names_back(&mut self) {
        self.arrangements.aside.clear();
        // Where there is no folder, or no list of it, the sheet says so itself.
        let Ok(dir) = folder(self.host.app.as_deref()) else { return };
        let Ok(files) = dir.dir().list() else { return };
        let aside: Vec<(Name, Name)> = files.iter().filter_map(|e| Some((e.name.clone(), was_called(&e.name)?))).collect();
        if aside.is_empty() {
            return;
        }
        let held = Name::new(fantasymapcraft_engine::LOCK_NAME).and_then(|lock| dir.dir().try_lock(&lock));
        let mut back = 0u64;
        for (aside, name) in aside {
            // Another may have its name by now: then the next that is free, as they are named by when they were kept.
            let stem = name.as_str().trim_end_matches(".json");
            let more = (2..100).filter_map(|n| Name::new(&format!("{stem}-{n}.json")).ok());
            let mut why = match &held {
                Ok(_) => IoRefusal::new(RefusalKind::AlreadyExists, name.as_str()),
                Err(e) => e.clone(),
            };
            let listed = held.is_ok()
                && std::iter::once(name.clone()).chain(more).find_map(|to| match dir.dir().move_new(&aside, &to) {
                    Ok(true) => Some(true),
                    Err(e) if e.kind() == RefusalKind::AlreadyExists => None,
                    Ok(false) => Some(false),
                    Err(e) => {
                        why = e;
                        Some(false)
                    }
                }) == Some(true);
            if listed {
                back += 1;
                continue;
            }
            let called = read(&dir, &aside).map_or_else(|| name.as_str().to_owned(), |f| f.name);
            let of = [("name", called.as_str()), ("file", aside.as_str()), ("why", &message(&why.message()))];
            self.arrangements.aside.push(trf("“{name}” is kept, but could not be put back in the list. Its file is {file}. {why}", &of));
        }
        let _ = dir.dir().sync();
        drop(held);
        if !self.arrangements.aside.is_empty() {
            self.warn(self.arrangements.aside.join(" "));
        } else if back > 0 {
            self.say(message(&Message::plural(
                "The removal of {n} arrangement was cut short: it is in the list again.",
                "The removal of {n} arrangements was cut short: they are in the list again.",
                back,
            )));
        }
    }

    fn list_arrangements(&mut self) {
        let shelf = &mut self.arrangements;
        (shelf.list, shelf.unread, shelf.refused) = (Vec::new(), 0, None);
        let dir = match folder(self.host.app.as_deref()) {
            Ok(dir) => dir,
            Err(why) => {
                shelf.refused = Some(why);
                return;
            }
        };
        let files = match dir.dir().list() {
            Ok(files) => files,
            Err(e) => {
                shelf.refused = Some(cannot(&e));
                return;
            }
        };
        for entry in files.into_iter().filter(|e| e.kind == EntryKind::File && e.name.as_str().ends_with(".json")).take(MOST) {
            match read(&dir, &entry.name) {
                Some(f) => shelf.list.push(Kept { file: entry.name, there: f.there, name: f.name, map: f.arrangement.map, things: f.arrangement.things.len() }),
                None => shelf.unread += 1,
            }
        }
        shelf.list.sort_by_cached_key(|k| (k.name.to_lowercase(), k.file.as_str().to_owned()));
    }

    /// Those that go into a map of the open one's kind, and how many are for other kinds.
    pub(crate) fn arrangements_here(&self) -> (Vec<Kept>, usize) {
        let kind = self.kind().map(kind_id);
        let here: Vec<Kept> = self.arrangements.list.iter().filter(|k| Some(k.map.as_str()) == kind).cloned().collect();
        let others = self.arrangements.list.len() - here.len();
        (here, others)
    }

    /// Keeps the selection under the name typed.
    pub(crate) fn keep_arrangement(&mut self) {
        let name = self.arrangements.name.trim().to_owned();
        if name.is_empty() {
            return self.warn(tr("Not kept: type a name for it first."));
        }
        if name.chars().count() > NAME || name.chars().any(fantasymapcraft_doc::unwritable) {
            return self.warn(trf("Not kept: a name is at most {n} characters on one line.", &[("n", &NAME.to_string())]));
        }
        let Some(copied) = self.copied(tr("Nothing selected to keep."), |why| trf("Not kept: {why}", &[("why", why)])) else { return };
        match self.write_arrangement(&name, &copied.arrangement) {
            Ok(sure) => {
                self.arrangements.name.clear();
                let said = [Some(trf("Kept as “{name}”.", &[("name", &name)])), unsure(sure), copied.left];
                self.say(said.into_iter().flatten().collect::<Vec<_>>().join(" "));
            }
            Err(why) => self.warn(trf("Not kept: {why}", &[("why", &why)])),
        }
    }

    /// Writes a new one, and whether it is sure to be there after a crash. Under the folder's lock, so that another window
    /// takes neither its name nor its file; the list is read again either way.
    fn write_arrangement(&mut self, name: &str, arrangement: &Value) -> Result<bool, String> {
        let (dir, _held) = self.hold_arrangements()?;
        if self.arrangements.list.iter().any(|k| k.name.to_lowercase() == name.to_lowercase()) {
            return Err(trf("there is already one called “{name}”.", &[("name", name)]));
        }
        if self.arrangements.list.len() + self.arrangements.unread >= MOST {
            return Err(trf("there are {n} already. Remove some first.", &[("n", &MOST.to_string())]));
        }
        let bytes = serde_json::to_vec(&json!({ "format": FORMAT, "version": 1, "name": name, "arrangement": arrangement })).map_err(|e| e.to_string())?;
        if bytes.len() > BYTES {
            return Err(tr("it is too large. Select fewer things.").to_owned());
        }
        let taken = dir.dir().list().map_err(|e| cannot(&e))?;
        // By when it was kept, so that a removed one's name is hardly used again.
        let now = self.host.clock.unix_ms().max(0);
        let free = (now..).map(|n| format!("{n}.json")).find(|n| !taken.iter().any(|t| t.name.as_str() == n)).unwrap_or_default();
        let file = Name::new(&free).map_err(|e| cannot(&e))?;
        let written = sure(fantasymapcraft_base::io::write_durable_over(dir.dir(), &file, fantasymapcraft_base::io::Found::Nothing, &bytes));
        self.arrangements.changed = true;
        self.list_arrangements();
        written
    }

    /// The folder, held against other windows, and the list as it is now.
    fn hold_arrangements(&mut self) -> Result<(OwnedDir, Box<dyn LockGuard>), String> {
        let dir = folder(self.host.app.as_deref())?;
        let held = Name::new(fantasymapcraft_engine::LOCK_NAME).and_then(|lock| dir.dir().try_lock(&lock)).map_err(|e| match e.kind() {
            RefusalKind::Locked => tr("another window is changing the arrangements. Try again.").to_owned(),
            _ => cannot(&e),
        })?;
        self.list_arrangements();
        Ok((dir, held))
    }

    /// Places a kept arrangement in the middle of the view, the same again beside the last.
    pub(crate) fn place_kept(&mut self, kept: &Kept) {
        let file = match folder(self.host.app.as_deref()) {
            Ok(dir) => read(&dir, &kept.file),
            Err(why) => return self.warn(why),
        };
        // One of another name was kept in its place by another window.
        let Some(arrangement) = file.filter(|f| f.name == kept.name).and_then(|f| serde_json::to_value(f.arrangement).ok()) else {
            self.list_arrangements();
            return self.warn(trf("“{name}” could not be read.", &[("name", &kept.name)]));
        };
        let times = self.arrangements.placed.as_ref().filter(|(of, _)| *of == kept.file).map_or(0, |p| p.1);
        let Some((_, selected)) = self.place_arrangement(arrangement, self.canvas.middle(), times) else { return };
        self.arrangements.placed = Some((kept.file.clone(), times.saturating_add(1)));
        let head = trf("“{name}” is placed in the middle of the view: drag it where it goes.", &[("name", &kept.name)]);
        self.acted_edit(format!("{head} {selected}"));
    }

    /// Removes a kept arrangement; what was placed from it stays on its maps.
    pub(crate) fn remove_kept(&mut self, kept: &Kept) {
        self.arrangements.removing = None;
        self.arrangements.refocus = true;
        let gone = self.hold_arrangements().and_then(|(dir, _held)| {
            // Another window may have removed it, and a sync program may have put another in its place.
            match fantasymapcraft_base::io::remove_looked_at(dir.dir(), &kept.file, kept.there) {
                Err(e) if e.kind() == RefusalKind::NotFound => Ok(true),
                Err(e) if e.kind() == RefusalKind::Changed => Err(tr("it was changed meanwhile. Look at it again.").to_owned()),
                // Its name was taken when it was to have it back.
                Err(e) if e.doubt().is_some() => {
                    Err(tr("another program wrote there at the same moment. It is still kept: close this sheet and open it again to see it.").to_owned())
                }
                removed => removed.map_err(|e| cannot(&e)),
            }
        });
        self.arrangements.changed = true;
        self.list_arrangements();
        match gone {
            Ok(sure) => {
                let said = trf("Removed “{name}” from your arrangements. What was placed from it stays.", &[("name", &kept.name)]);
                self.say([Some(said), unsure(sure)].into_iter().flatten().collect::<Vec<_>>().join(" "));
            }
            Err(why) => self.warn(trf("Not removed: {why}", &[("why", &why)])),
        }
    }
}
