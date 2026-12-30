//! An in-memory file system behind [`DirCap`], with a model of durability and fault injection.
//!
//! **Live and durable state.** Each file has a *live* content (what readers see) and a *durable*
//! one (what is on the disk); each directory has live and durable names. Writes and namespace
//! operations (create, replace, remove) change the live state at once and stay *pending* until
//! synced: [`Sink::sync_data`] and [`Sink::sync_all`] make a file's pending writes durable, and
//! [`DirCap::sync`] its directory's pending namespace operations. Directories themselves are always
//! durable.
//!
//! **Crash outcomes.** A reboot ([`MemFs::reboot_with`]) simulates power loss and restart; the live
//! state becomes the durable one, and each pending change's fate depends on the [`Outcome`]:
//!
//! - [`Outcome::LoseUnsynced`], the deterministic loss model ([`MemFs::reboot`]): every pending
//!   write and namespace operation is lost.
//! - [`Outcome::Seeded`]: a seeded generator decides, independently for each pending namespace
//!   operation, whether it survives, and for each pending write whether it vanishes or survives
//!   whole, as a prefix, or as some of its [`SECTOR`]-sized pieces with holes between them. Holes and
//!   gaps left by vanished writes read as zeros.
//!
//! The kill tests need both: the first shows that what was synced suffices, the second that
//! nothing un-synced is relied on, whether it survives or not.
//!
//! **What the seeded model explores, and what it assumes.** It is a selection of crash outcomes,
//! not every outcome a real file system can produce. It explores: losing any subset of pending
//! writes and namespace operations; torn writes (prefixes and holes); a rename or remove surviving
//! while the data written before it, or another operation in the same folder, is lost. It assumes,
//! and so does not explore:
//!
//! - a namespace operation is atomic: a rename leaves its file under the old name or the new one,
//!   never both or neither, and the surviving operations of a folder apply in the order they were
//!   made;
//! - a sector that reaches the disk is whole, and unwritten space reads as zeros, not as garbage or
//!   stale data from elsewhere;
//! - data and names that were synced stay intact (no bit rot, no lost flush in the drive);
//! - a file's size reaches the disk with its last surviving byte, not on its own.
//!
//! **Faults.** [`MemFs::inject`] arms a [`Fault`] at an operation index (every call on a [`DirCap`],
//! [`Sink`] or [`Source`] of this file system is one operation, counted from 0 across reboots; see
//! [`MemFs::ops`]). It fires at the first operation at or after that index to which it applies, and
//! that operation fails with an error.
//!
//! **Failed syncs** behave like Linux after a failed `fsync`: the pending changes the sync covered
//! are dropped from the disk's copy for good, and a later sync reports success without saving them.
//! A caller that retries a failed sync and trusts the retry is caught after a reboot.
//!
//! The state is shared behind a `std::sync::RwLock` (always taken for writing), because
//! `platform::sync::Mutex` does not exist yet and `std::sync::Mutex` is banned; replace it when it does.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};

use fantasymapcraft_base::io::{Access, DirCap, Entry, EntryKind, FileId, FileStamp, IoRefusal, LockGuard, Name, RefusalKind, Sink, Source, TempName};

/// The unit in which [`Outcome::Seeded`] tears a write: pieces aligned to this size in the file.
pub const SECTOR: usize = 512;

/// A fault to inject, and the operations it applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Any operation: it does not happen, and every later one fails until a reboot.
    Crash,
    /// A write: its first `keep` bytes (at most all of them) reach the disk, and then the system
    /// crashes as with [`Fault::Crash`]. Earlier pending writes meet the reboot's [`Outcome`].
    TornWrite { keep: usize },
    /// A write: the given byte ranges of it (offsets within the write, clipped to it) reach the
    /// disk, the rest does not, and then the system crashes: a torn write with holes.
    TornWriteRanges { ranges: Vec<Range<usize>> },
    /// A write: its first `keep` bytes (fewer than all) are written, as pending data, and it fails
    /// with [`RefusalKind::StorageFull`]; the file system stays up, as after a short write on a full
    /// disk.
    PartialWrite { keep: usize },
    /// A file sync or a directory sync fails, and the pending changes it covered are lost for good.
    SyncFails,
    /// A [`DirCap::replace`] fails and renames nothing.
    RenameFails,
    /// A write or a create fails with [`RefusalKind::StorageFull`] and changes nothing.
    DiskFull,
    /// A read of an open file fails; the next one does not.
    ReadFails,
}

/// What a reboot keeps of the changes that were never synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The deterministic loss model: nothing pending survives.
    LoseUnsynced,
    /// Each pending write and namespace operation survives or vanishes independently, chosen by a
    /// generator seeded with this value: the same seed gives the same outcome.
    Seeded(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    List,
    Open,
    Read,
    Create,
    Write,
    SyncFile,
    SyncDir,
    Replace,
    Remove,
}

impl Fault {
    fn applies_to(&self, op: Op) -> bool {
        match self {
            Fault::Crash => true,
            Fault::TornWrite { .. } | Fault::TornWriteRanges { .. } | Fault::PartialWrite { .. } => op == Op::Write,
            Fault::SyncFails => matches!(op, Op::SyncFile | Op::SyncDir),
            Fault::RenameFails => op == Op::Replace,
            Fault::DiskFull => matches!(op, Op::Write | Op::Create),
            Fault::ReadFails => op == Op::Read,
        }
    }
}

/// The in-memory file system. Clones share it.
#[derive(Clone, Default)]
pub struct MemFs {
    state: Arc<RwLock<State>>,
}

#[derive(Default)]
struct State {
    next_op: u64,
    crashed: bool,
    /// Bumped by every reboot; handles opened before it are stale.
    boot: u64,
    armed: Vec<(u64, Fault)>,
    fired: Vec<(u64, Fault)>,
    next_inode: u64,
    inodes: BTreeMap<u64, Inode>,
    dirs: BTreeMap<String, Dir>,
    /// Held advisory locks, by folder and name, with the token of their guard. A reboot ends the
    /// process that held them, so it releases them all.
    locks: BTreeMap<(String, Name), u64>,
    next_lock: u64,
    /// See [`MemFs::lose_rights`].
    rights_lost: bool,
}

/// A namespace operation not yet made durable.
#[derive(Clone, Debug)]
enum NsOp {
    Create {
        name: Name,
        inode: u64,
    },
    Rename {
        from: Name,
        to: Name,
        inode: u64,
    },
    /// `temp`, of file `inode`, and `name`, of file `other`, swapped.
    Swap {
        temp: Name,
        inode: u64,
        name: Name,
        other: u64,
    },
    Remove {
        name: Name,
        inode: u64,
    },
}

impl NsOp {
    /// Applies this operation to durable names. Each step checks the inode, so an operation whose
    /// predecessors vanished still keeps a file under one name at most.
    fn apply(&self, names: &mut BTreeMap<Name, u64>) {
        match self {
            NsOp::Create { name, inode } => {
                names.insert(name.clone(), *inode);
            }
            NsOp::Rename { from, to, inode } => {
                if names.get(from) == Some(inode) {
                    names.remove(from);
                }
                names.insert(to.clone(), *inode);
            }
            NsOp::Swap { temp, inode, name, other } => {
                names.insert(name.clone(), *inode);
                names.insert(temp.clone(), *other);
            }
            NsOp::Remove { name, inode } => {
                if names.get(name) == Some(inode) {
                    names.remove(name);
                }
            }
        }
    }
}

#[derive(Default)]
struct Dir {
    live: BTreeMap<Name, u64>,
    durable: BTreeMap<Name, u64>,
    pending: Vec<NsOp>,
}

#[derive(Default)]
struct Inode {
    live: Vec<u8>,
    durable: Vec<u8>,
    /// Byte ranges of `live` written but not yet durable, one per write.
    pending: Vec<Range<usize>>,
}

impl Inode {
    /// Puts `range` of the live content on the disk, extending the disk's copy with zeros if needed.
    fn persist_range(&mut self, range: Range<usize>) {
        let end = range.end.min(self.live.len());
        if self.durable.len() < end {
            self.durable.resize(end, 0);
        }
        for i in range.start..end {
            if let (Some(d), Some(l)) = (self.durable.get_mut(i), self.live.get(i)) {
                *d = *l;
            }
        }
    }

    /// A successful sync: the pending writes reach the disk, and so does the file's size. Bytes a
    /// failed sync dropped are no longer pending, so the disk keeps zeros (or its old bytes) there.
    fn sync(&mut self) {
        for range in std::mem::take(&mut self.pending) {
            self.persist_range(range);
        }
        if self.durable.len() < self.live.len() {
            self.durable.resize(self.live.len(), 0);
        }
    }
}

fn crashed() -> IoRefusal {
    IoRefusal::new(RefusalKind::Io, "simulated crash: the file system is down until reboot")
}

fn injected(what: &str) -> IoRefusal {
    IoRefusal::new(RefusalKind::Io, format!("injected fault: {what}"))
}

fn disk_full(what: &str) -> IoRefusal {
    IoRefusal::new(RefusalKind::StorageFull, format!("{what}: injected fault: disk full"))
}

impl State {
    /// Counts one operation and returns the fault that fires on it, if any.
    fn begin(&mut self, op: Op, boot: u64) -> Result<Option<Fault>, IoRefusal> {
        if self.crashed {
            return Err(crashed());
        }
        if boot != self.boot {
            return Err(IoRefusal::new(RefusalKind::Io, "a file handle opened before the last reboot"));
        }
        let index = self.next_op;
        self.next_op += 1;
        let Some(pos) = self.armed.iter().position(|(at, f)| *at <= index && f.applies_to(op)) else {
            return Ok(None);
        };
        let (_, fault) = self.armed.remove(pos);
        self.fired.push((index, fault.clone()));
        if fault == Fault::Crash {
            self.crashed = true;
            return Err(crashed());
        }
        Ok(Some(fault))
    }

    fn dir(&mut self, dir: &str) -> Result<&mut Dir, IoRefusal> {
        self.dirs.get_mut(dir).ok_or_else(|| IoRefusal::new(RefusalKind::NotFound, format!("folder {dir:?} does not exist")))
    }

    fn inode(&mut self, id: u64) -> Result<&mut Inode, IoRefusal> {
        self.inodes.get_mut(&id).ok_or_else(|| IoRefusal::new(RefusalKind::Io, "the file is gone"))
    }
}

fn not_found(name: &Name) -> IoRefusal {
    IoRefusal::new(RefusalKind::NotFound, format!("{name}: no such file"))
}

/// SplitMix64: a small, well-mixed generator, enough to pick crash outcomes reproducibly.
struct Coin(u64);

impl Coin {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn flip(&mut self) -> bool {
        self.next() & 1 == 1
    }

    /// A number below `n` (which is not 0).
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }

    /// The parts of a pending write that survive a crash: none, all, a prefix, or some sectors.
    fn surviving(&mut self, range: Range<usize>) -> Vec<Range<usize>> {
        if !self.flip() {
            return Vec::new();
        }
        let len = range.end.saturating_sub(range.start);
        match self.below(3) {
            1 if len > 1 => std::iter::once(range.start..range.start + 1 + self.below(len - 1)).collect(),
            2 => {
                let mut pieces = Vec::new();
                let mut at = range.start;
                while at < range.end {
                    let end = ((at / SECTOR + 1) * SECTOR).min(range.end);
                    if self.flip() {
                        pieces.push(at..end);
                    }
                    at = end;
                }
                pieces
            }
            _ => std::iter::once(range).collect(),
        }
    }
}

impl MemFs {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// The directory called `name`, created (durably) if it does not exist.
    pub fn dir(&self, name: &str) -> MemDir {
        self.lock().dirs.entry(name.to_string()).or_default();
        MemDir { fs: self.clone(), dir: name.to_string() }
    }

    /// Arms `fault` to fire at the first operation, at index `at` or later, that it applies to.
    pub fn inject(&self, at: u64, fault: Fault) {
        self.lock().armed.push((at, fault));
    }

    /// Takes back the faults that did not fire.
    pub fn disarm(&self) {
        self.lock().armed.clear();
    }

    /// From now on the rights others have to a file cannot be kept when it is written anew: it is its owner's alone.
    pub fn lose_rights(&self) {
        self.lock().rights_lost = true;
    }

    /// The number of operations so far: the index the next one gets.
    pub fn ops(&self) -> u64 {
        self.lock().next_op
    }

    /// The faults that fired, with the index of the operation each fired on.
    pub fn fired(&self) -> Vec<(u64, Fault)> {
        self.lock().fired.clone()
    }

    /// Whether the file system is down after a crash, until a reboot.
    pub fn is_crashed(&self) -> bool {
        self.lock().crashed
    }

    /// Puts a file with `bytes` in directory `dir`, durably, as another program would: it bypasses
    /// the capability, so it can make reserved names, and counts as no operation.
    pub fn plant(&self, dir: &str, name: &Name, bytes: &[u8]) {
        let mut s = self.lock();
        let inode = s.next_inode;
        s.next_inode += 1;
        s.inodes.insert(inode, Inode { live: bytes.to_vec(), durable: bytes.to_vec(), pending: Vec::new() });
        let dir = s.dirs.entry(dir.to_string()).or_default();
        dir.live.insert(name.clone(), inode);
        dir.durable.insert(name.clone(), inode);
    }

    /// A reboot with the deterministic loss model, [`Outcome::LoseUnsynced`].
    pub fn reboot(&self) {
        self.reboot_with(Outcome::LoseUnsynced);
    }

    /// Simulates power loss and restart: settles every pending change by `outcome`, keeps only the
    /// durable state, makes every open file handle stale, disarms the faults that did not fire and
    /// brings the file system back up.
    pub fn reboot_with(&self, outcome: Outcome) {
        let mut s = self.lock();
        let mut coin = match outcome {
            Outcome::LoseUnsynced => None,
            Outcome::Seeded(seed) => Some(Coin(seed)),
        };
        let mut kept = BTreeSet::new();
        for dir in s.dirs.values_mut() {
            for op in std::mem::take(&mut dir.pending) {
                if coin.as_mut().is_some_and(Coin::flip) {
                    op.apply(&mut dir.durable);
                }
            }
            dir.live = dir.durable.clone();
            kept.extend(dir.durable.values().copied());
        }
        s.inodes.retain(|id, _| kept.contains(id));
        for inode in s.inodes.values_mut() {
            for range in std::mem::take(&mut inode.pending) {
                for piece in coin.as_mut().map(|c| c.surviving(range)).unwrap_or_default() {
                    inode.persist_range(piece);
                }
            }
            inode.live = inode.durable.clone();
        }
        s.armed.clear();
        s.locks.clear();
        s.crashed = false;
        s.boot += 1;
    }
}

/// A held lock of a [`MemDir`]; dropping it releases the lock, unless a reboot already did (and
/// another holder may have it now).
struct MemLock {
    fs: MemFs,
    key: (String, Name),
    token: u64,
}

impl LockGuard for MemLock {}

impl Drop for MemLock {
    fn drop(&mut self) {
        let mut s = self.fs.lock();
        if s.locks.get(&self.key) == Some(&self.token) {
            s.locks.remove(&self.key);
        }
    }
}

/// A directory of a [`MemFs`]. It stays usable across reboots, like a path opened again.
#[derive(Clone)]
pub struct MemDir {
    fs: MemFs,
    dir: String,
}

impl MemDir {
    /// The file system this directory is in.
    pub fn fs(&self) -> &MemFs {
        &self.fs
    }

    fn file(&self, inode: u64, boot: u64) -> Box<MemFile> {
        Box::new(MemFile { fs: self.fs.clone(), inode, boot, pos: 0 })
    }

    fn create_exclusive(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        if s.begin(Op::Create, boot)? == Some(Fault::DiskFull) {
            return Err(disk_full(&format!("create {name}")));
        }
        let inode = s.next_inode;
        let dir = s.dir(&self.dir)?;
        if dir.live.contains_key(name) {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("create {name}: it exists")));
        }
        dir.live.insert(name.clone(), inode);
        dir.pending.push(NsOp::Create { name: name.clone(), inode });
        s.next_inode += 1;
        s.inodes.insert(inode, Inode::default());
        Ok(self.file(inode, boot))
    }
}

impl DirCap for MemDir {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        s.begin(Op::List, boot)?;
        Ok(s.dir(&self.dir)?.live.keys().map(|name| Entry { name: name.clone(), kind: EntryKind::File }).collect())
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        s.begin(Op::Open, boot)?;
        let inode = *s.dir(&self.dir)?.live.get(name).ok_or_else(|| not_found(name))?;
        Ok(self.file(inode, boot))
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        self.create_exclusive(name)
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.create_exclusive(temp.as_name())
    }

    fn admit(&self, _: &TempName, _: &Name) -> Access {
        if self.fs.lock().rights_lost { Access::OwnerOnly } else { Access::AsBefore }
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        let mut s = self.fs.lock();
        let boot = s.boot;
        s.begin(Op::Open, boot)?;
        let inode = *s.dir(&self.dir)?.live.get(name).ok_or_else(|| not_found(name))?;
        Ok(self.file(inode, boot))
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        name.ensure_unreserved()?;
        let mut s = self.fs.lock();
        let boot = s.boot;
        if s.begin(Op::Replace, boot)? == Some(Fault::RenameFails) {
            return Err(injected(&format!("rename {temp} to {name} failed")));
        }
        let dir = s.dir(&self.dir)?;
        let inode = dir.live.remove(temp).ok_or_else(|| not_found(temp))?;
        dir.live.insert(name.clone(), inode);
        dir.pending.push(NsOp::Rename { from: temp.clone(), to: name.clone(), inode });
        Ok(())
    }

    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        let mut s = self.fs.lock();
        let boot = s.boot;
        if s.begin(Op::Replace, boot)? == Some(Fault::RenameFails) {
            return Err(injected(&format!("rename {temp} to {name} failed")));
        }
        let dir = s.dir(&self.dir)?;
        if dir.live.contains_key(name) {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("rename {temp} to {name}: it exists")));
        }
        let inode = dir.live.remove(temp).ok_or_else(|| not_found(temp))?;
        dir.live.insert(name.clone(), inode);
        dir.pending.push(NsOp::Rename { from: temp.clone(), to: name.clone(), inode });
        Ok(true)
    }

    fn move_new(&self, from: &Name, to: &Name) -> Result<bool, IoRefusal> {
        self.publish_new(from, to)
    }

    fn exchange(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        let mut s = self.fs.lock();
        let boot = s.boot;
        if s.begin(Op::Replace, boot)? == Some(Fault::RenameFails) {
            return Err(injected(&format!("swap of {temp} and {name} failed")));
        }
        let dir = s.dir(&self.dir)?;
        let inode = *dir.live.get(temp).ok_or_else(|| not_found(temp))?;
        let other = *dir.live.get(name).ok_or_else(|| not_found(name))?;
        dir.live.insert(name.clone(), inode);
        dir.live.insert(temp.clone(), other);
        dir.pending.push(NsOp::Swap { temp: temp.clone(), inode, name: name.clone(), other });
        Ok(true)
    }

    fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
        self.publish_new(name, aside)
    }

    /// The time is always the same, as on a file system whose clock is too coarse to tell two writes apart.
    fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        s.begin(Op::Open, boot)?;
        let inode = *s.dir(&self.dir)?.live.get(name).ok_or_else(|| not_found(name))?;
        let len = s.inode(inode)?.live.len() as u64;
        Ok(Some((FileId::new(0, u128::from(inode)), FileStamp { len, written: 0 })))
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        s.begin(Op::Remove, boot)?;
        let dir = s.dir(&self.dir)?;
        let inode = dir.live.remove(name).ok_or_else(|| not_found(name))?;
        dir.pending.push(NsOp::Remove { name: name.clone(), inode });
        Ok(())
    }

    fn sync(&self) -> Result<(), IoRefusal> {
        let mut s = self.fs.lock();
        let boot = s.boot;
        let fault = s.begin(Op::SyncDir, boot)?;
        let dir = s.dir(&self.dir)?;
        let pending = std::mem::take(&mut dir.pending);
        if fault == Some(Fault::SyncFails) {
            return Err(injected(&format!("sync of folder {:?} failed", self.dir)));
        }
        for op in &pending {
            op.apply(&mut dir.durable);
        }
        Ok(())
    }

    /// Held in memory, not in a file, and counted as no operation: it takes no part in crashes,
    /// but a reboot (the end of the process that held it) releases it.
    fn try_lock(&self, name: &Name) -> Result<Box<dyn LockGuard>, IoRefusal> {
        let mut s = self.fs.lock();
        let key = (self.dir.clone(), name.clone());
        if s.locks.contains_key(&key) {
            return Err(IoRefusal::new(RefusalKind::Locked, format!("lock {name} in {:?}: another holder has it", self.dir)));
        }
        let token = s.next_lock;
        s.next_lock += 1;
        s.locks.insert(key.clone(), token);
        Ok(Box::new(MemLock { fs: self.fs.clone(), key, token }))
    }
}

/// An open file of a [`MemFs`]: a [`Sink`] writing at its end, or a [`Source`] reading from `pos`.
struct MemFile {
    fs: MemFs,
    inode: u64,
    boot: u64,
    pos: usize,
}

impl Source for MemFile {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        let mut s = self.fs.lock();
        Ok(s.inode(self.inode)?.live.len() as u64)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        let mut s = self.fs.lock();
        if s.begin(Op::Read, self.boot)? == Some(Fault::ReadFails) {
            return Err(injected("a read failed"));
        }
        let rest = s.inode(self.inode)?.live.get(self.pos..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..n), rest.get(..n)) {
            to.copy_from_slice(from);
        }
        self.pos += n;
        Ok(n)
    }
}

impl Sink for MemFile {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        let mut s = self.fs.lock();
        let fault = s.begin(Op::Write, self.boot)?;
        let inode = s.inode(self.inode)?;
        let start = inode.live.len();
        let torn = match fault {
            Some(Fault::DiskFull) => return Err(disk_full("write")),
            Some(Fault::PartialWrite { keep }) => {
                let keep = keep.min(bytes.len().saturating_sub(1));
                inode.live.extend_from_slice(bytes.get(..keep).unwrap_or_default());
                inode.pending.push(start..start + keep);
                return Err(disk_full(&format!("write (after {keep} of {} bytes)", bytes.len())));
            }
            Some(Fault::TornWrite { keep }) => std::iter::once(0..keep).collect(),
            Some(Fault::TornWriteRanges { ranges }) => ranges,
            _ => {
                inode.live.extend_from_slice(bytes);
                inode.pending.push(start..inode.live.len());
                return Ok(());
            }
        };
        inode.live.extend_from_slice(bytes);
        for range in torn {
            let (from, to) = (range.start.min(bytes.len()), range.end.min(bytes.len()));
            inode.persist_range(start + from..start + to);
        }
        s.crashed = true;
        Err(crashed())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        self.sync_all()
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        let mut s = self.fs.lock();
        let fault = s.begin(Op::SyncFile, self.boot)?;
        let inode = s.inode(self.inode)?;
        if fault == Some(Fault::SyncFails) {
            inode.pending.clear();
            return Err(injected("file sync failed"));
        }
        inode.sync();
        Ok(())
    }
}
