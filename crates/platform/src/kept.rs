//! The folders a page in a browser keeps in the browser's own storage: what stands in for the recovery folders
//! ([`crate::authority`]'s `AppPrivate`) where there are no files.
//!
//! The browser's storage answers later, never at once, and a [`DirCap`] answers at once. So the folders are held in the page
//! whole, and each change that is synced is handed over ([`Keep`]) **in the order it was made**, to be kept in that order. What a
//! closed page leaves is then all the changes up to some point, which is what a journal recovers from. A sync that says `Ok`
//! says no more than that the change was handed over: the browser has it at the next moment the page is idle.
//!
//! When the browser refuses one, the host says so ([`PageFolders::stop`]), and nothing is kept from then on, as that would be
//! behind a gap. The folders go on in the page, so a full storage does not stop the work; the app asks
//! [`PageFolders::stopped`] and tells the person.
//!
//! Written data that was never synced, and the temporary files of atomic writes, are not handed over: a crash may lose them.
//! One page holds a folder, so its locks are kept here; the host sees to it that no two pages are given the same (`site::open` in a browser).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};

use fantasymapcraft_base::io::{Access, DirCap, Entry, EntryKind, IoRefusal, LockGuard, Name, OwnedDir, RefusalKind, Sink, Source, TempName};

/// A change to what is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change<'a> {
    /// More of a file, behind its pieces before `number`; the first makes the file.
    Piece {
        folder: &'a Name,
        file: &'a Name,
        number: u32,
        bytes: &'a [u8],
    },
    /// The file is these bytes alone, as its piece 0: those it had go.
    Whole {
        folder: &'a Name,
        file: &'a Name,
        bytes: &'a [u8],
    },
    Gone {
        folder: &'a Name,
        file: &'a Name,
    },
}

/// Takes changes to keep behind those it was given before, those of one call together or not at all.
pub type Keep = Arc<dyn Fn(&[Change<'_>]) + Send + Sync>;

/// A file as it was kept: its pieces by number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFile {
    pub folder: Name,
    pub file: Name,
    pub pieces: BTreeMap<u32, Vec<u8>>,
}

/// The browser's storage for the site.
#[cfg(target_arch = "wasm32")]
pub mod site;

/// The journal's file that says a folder holds a map.
const HEAD: &str = "HEAD";

struct File {
    bytes: Vec<u8>,
    /// How much of it was handed over, in how many pieces.
    sent: usize,
    pieces: u32,
    /// Where it is, while it is there: one that was removed or replaced is handed over no more.
    at: Option<(Name, Name)>,
}

type Shared = Arc<RwLock<File>>;

#[derive(Default)]
struct Held {
    folders: BTreeMap<Name, BTreeMap<Name, Shared>>,
    locks: BTreeSet<(Name, Name)>,
    stopped: Option<IoRefusal>,
}

/// The page's folders (see the [module](self) docs).
#[derive(Clone)]
pub struct PageFolders {
    held: Arc<RwLock<Held>>,
    /// Held from a change to its handing over, before any other lock: no change of another thread comes between.
    order: Arc<RwLock<()>>,
    keep: Keep,
}

fn lock<T>(of: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    of.write().unwrap_or_else(PoisonError::into_inner)
}

impl PageFolders {
    /// The folders as `found`, changes to them handed to `keep`. A file goes up to its first missing piece.
    pub fn new(found: Vec<KeptFile>, keep: Keep) -> PageFolders {
        let mut held = Held::default();
        for KeptFile { folder, file, pieces } in found {
            let whole: Vec<Vec<u8>> = (0u32..).zip(pieces).take_while(|(n, (number, _))| n == number).map(|(_, (_, bytes))| bytes).collect();
            let Ok(pieces) = u32::try_from(whole.len()) else { continue };
            if pieces == 0 {
                continue;
            }
            let bytes = whole.concat();
            let kept = File { sent: bytes.len(), bytes, pieces, at: Some((folder.clone(), file.clone())) };
            held.folders.entry(folder).or_default().insert(file, Arc::new(RwLock::new(kept)));
        }
        PageFolders { held: Arc::new(RwLock::new(held)), order: Arc::default(), keep }
    }

    /// Changes were not kept, and no more will be.
    pub fn stop(&self, why: IoRefusal) {
        lock(&self.held).stopped.get_or_insert(why);
    }

    /// Why nothing is kept any more, if so: what was kept before stays.
    pub fn stopped(&self) -> Option<IoRefusal> {
        lock(&self.held).stopped.clone()
    }

    /// The folder `name`, empty if there is none.
    pub fn folder(&self, name: &Name) -> OwnedDir {
        OwnedDir::new(Box::new(Folder { of: self.clone(), name: name.clone() }))
    }

    /// The folders that hold a map, by name.
    pub fn recoverable(&self) -> Vec<Name> {
        lock(&self.held).folders.iter().filter(|(_, files)| files.keys().any(|f| f.as_str() == HEAD)).map(|(name, _)| name.clone()).collect()
    }

    /// Removes the folders `spent` is true of, each under its lock `lock_name`, so one that is held stays. They need no rest
    /// before it, as those of an `AppPrivate` do: no other page has them.
    pub fn clear_spent(&self, lock_name: &Name, spent: &dyn Fn(&dyn DirCap) -> bool) {
        let all: Vec<Name> = lock(&self.held).folders.keys().cloned().collect();
        for folder in all.into_iter().map(|name| Folder { of: self.clone(), name }) {
            if let Ok(_held) = folder.try_lock(lock_name)
                && spent(&folder)
                && let Ok(files) = folder.list()
            {
                for file in files {
                    // It cannot fail: the file was there, and no one else has the folder.
                    let _ = folder.remove(&file.name);
                }
            }
        }
    }

    fn hand_over(&self, changes: &[Change<'_>]) {
        if self.stopped().is_none() {
            (self.keep)(changes);
        }
    }
}

struct Folder {
    of: PageFolders,
    name: Name,
}

impl Folder {
    fn get(&self, name: &Name) -> Result<Shared, IoRefusal> {
        let held = lock(&self.of.held);
        held.folders
            .get(&self.name)
            .and_then(|files| files.get(name))
            .cloned()
            .ok_or_else(|| IoRefusal::new(RefusalKind::NotFound, format!("{name}: no such file in the browser's storage")))
    }

    fn create(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        let mut held = lock(&self.of.held);
        let files = held.folders.entry(self.name.clone()).or_default();
        if files.contains_key(name) {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("create {name}: it exists")));
        }
        let file = Arc::new(RwLock::new(File { bytes: Vec::new(), sent: 0, pieces: 0, at: Some((self.name.clone(), name.clone())) }));
        files.insert(name.clone(), Arc::clone(&file));
        Ok(Box::new(Writer { of: self.of.clone(), file }))
    }
}

impl DirCap for Folder {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        let held = lock(&self.of.held);
        let names = held.folders.get(&self.name).into_iter().flat_map(BTreeMap::keys);
        Ok(names.map(|name| Entry { name: name.clone(), kind: EntryKind::File }).collect())
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        Ok(Box::new(Reader { file: self.get(name)?, at: 0 }))
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        self.create(name)
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.create(temp.as_name())
    }

    fn admit(&self, _: &TempName, _: &Name) -> Access {
        Access::AsBefore
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        Ok(Box::new(Writer { of: self.of.clone(), file: self.get(name)? }))
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        name.ensure_unreserved()?;
        let _order = lock(&self.of.order);
        let moved = self.get(temp)?;
        if temp == name {
            return Ok(());
        }
        let mut file = lock(&moved);
        let whole = Change::Whole { folder: &self.name, file: name, bytes: &file.bytes };
        if temp.is_reserved() || file.pieces == 0 {
            self.of.hand_over(&[whole]);
        } else {
            self.of.hand_over(&[whole, Change::Gone { folder: &self.name, file: temp }]);
        }
        (file.sent, file.pieces, file.at) = (file.bytes.len(), 1, Some((self.name.clone(), name.clone())));
        drop(file);
        let before = {
            let mut held = lock(&self.of.held);
            let files = held.folders.entry(self.name.clone()).or_default();
            files.remove(temp);
            files.insert(name.clone(), moved)
        };
        if let Some(before) = before {
            lock(&before).at = None;
        }
        Ok(())
    }

    /// The folders are this page's own: nobody else puts a file there between the look and the rename.
    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        if self.get(name).is_ok() {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("rename {temp} to {name}: it exists")));
        }
        self.replace(temp, name).map(|()| true)
    }

    fn move_new(&self, from: &Name, to: &Name) -> Result<bool, IoRefusal> {
        self.publish_new(from, to)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        let _order = lock(&self.of.order);
        let file = self.get(name)?;
        {
            let mut file = lock(&file);
            if file.pieces > 0 {
                self.of.hand_over(&[Change::Gone { folder: &self.name, file: name }]);
            }
            file.at = None;
        }
        let mut held = lock(&self.of.held);
        if let Some(files) = held.folders.get_mut(&self.name) {
            files.remove(name);
        }
        held.folders.retain(|_, files| !files.is_empty());
        Ok(())
    }

    /// Hands over the names of files that were never synced, empty as a crash may leave them; everything else went as it was
    /// made.
    fn sync(&self) -> Result<(), IoRefusal> {
        let _order = lock(&self.of.order);
        let files: Vec<(Name, Shared)> = {
            let held = lock(&self.of.held);
            held.folders.get(&self.name).into_iter().flatten().filter(|(n, _)| !n.is_reserved()).map(|(n, f)| (n.clone(), Arc::clone(f))).collect()
        };
        for (name, file) in files {
            let mut file = lock(&file);
            if file.pieces == 0 {
                self.of.hand_over(&[Change::Piece { folder: &self.name, file: &name, number: 0, bytes: &[] }]);
                file.pieces = 1;
            }
        }
        Ok(())
    }

    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        name.ensure_unreserved()?;
        let lock_of = (self.name.clone(), name.clone());
        if !lock(&self.of.held).locks.insert(lock_of.clone()) {
            return Err(IoRefusal::new(RefusalKind::Locked, format!("lock {name}: this page holds it")));
        }
        Ok(Box::new(Guard { of: self.of.clone(), lock_of }))
    }
}

struct Guard {
    of: PageFolders,
    lock_of: (Name, Name),
}

impl LockGuard for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        lock(&self.of.held).locks.remove(&self.lock_of);
    }
}

struct Writer {
    of: PageFolders,
    file: Shared,
}

impl Sink for Writer {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        let mut file = lock(&self.file);
        file.bytes.try_reserve(bytes.len()).map_err(|_| IoRefusal::new(RefusalKind::StorageFull, "the page has no memory left for this file"))?;
        file.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        let _order = lock(&self.of.order);
        let mut file = lock(&self.file);
        let File { bytes, sent, pieces, at } = &mut *file;
        if let Some((folder, name)) = at
            && !name.is_reserved()
            && (*sent < bytes.len() || *pieces == 0)
        {
            self.of.hand_over(&[Change::Piece { folder, file: name, number: *pieces, bytes: bytes.get(*sent..).unwrap_or_default() }]);
            (*sent, *pieces) = (bytes.len(), pieces.saturating_add(1));
        }
        Ok(())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        self.sync_data()
    }
}

struct Reader {
    file: Shared,
    at: usize,
}

impl Source for Reader {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        Ok(lock(&self.file).bytes.len() as u64)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        let file = lock(&self.file);
        let rest = file.bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..n), rest.get(..n)) {
            to.copy_from_slice(from);
        }
        self.at += n;
        Ok(n)
    }
}
