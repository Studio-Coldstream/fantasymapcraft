//! The object store with structural sharing (architecture §3.4).
//!
//! An `Arc` root of [`CHUNKS`] `Arc` chunks, each an ordered map from id to `Arc<Object>`; an id's
//! chunk is picked by a hash of the id. Cloning the store copies one pointer. An edit of k objects
//! copies the root (256 pointers) once and at most k chunks (their pointers to objects, never the
//! objects); every other chunk stays shared with the version before, which is never changed.
//!
//! Persistent, written in our own code (the MPL crates `im` and `imbl` are avoided as a repository
//! choice, `deny.toml`). Whether this earns its keep against `imbl` is measured later (§3.4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::ObjectId;

use crate::Object;

/// The number of chunks.
pub const CHUNKS: usize = 256;

pub(crate) type Chunk = BTreeMap<ObjectId, Arc<Object>>;

/// The objects of one map version, by id.
#[derive(Clone, Debug)]
pub struct ObjectStore {
    root: Arc<[Arc<Chunk>; CHUNKS]>,
    len: usize,
}

impl Default for ObjectStore {
    fn default() -> Self {
        let empty = Arc::new(Chunk::new());
        Self { root: Arc::new(std::array::from_fn(|_| Arc::clone(&empty))), len: 0 }
    }
}

/// An id's chunk: the top byte of a 64-bit mix of the id (SplitMix64's finaliser), so consecutive
/// allocated ids spread over the chunks.
fn chunk_of(id: ObjectId) -> usize {
    let mut z = id.raw();
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // The top 8 bits: always below CHUNKS.
    usize::from((z >> 56) as u8)
}

impl ObjectStore {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn chunk(&self, id: ObjectId) -> Option<&Chunk> {
        self.root.get(chunk_of(id)).map(|c| &**c)
    }

    pub fn get(&self, id: ObjectId) -> Option<&Arc<Object>> {
        self.chunk(id).and_then(|c| c.get(&id))
    }

    pub fn contains(&self, id: ObjectId) -> bool {
        self.get(id).is_some()
    }

    /// Unshares the root and the chunk of `id` and returns that chunk for writing, adding to `work`
    /// the pointers copied to unshare them (none when this store already holds them alone).
    fn chunk_mut(&mut self, id: ObjectId, work: &mut u64) -> Option<&mut Chunk> {
        if Arc::get_mut(&mut self.root).is_none() {
            *work = work.saturating_add(CHUNKS as u64);
        }
        let chunk = Arc::make_mut(&mut self.root).get_mut(chunk_of(id))?;
        if Arc::get_mut(chunk).is_none() {
            *work = work.saturating_add(chunk.len() as u64);
        }
        Some(Arc::make_mut(chunk))
    }

    /// Puts `object` in under its id, replacing what was there; returns the object replaced.
    pub(crate) fn insert(&mut self, object: Arc<Object>) -> Option<Arc<Object>> {
        self.insert_counting(object, &mut 0)
    }

    /// [`ObjectStore::insert`], adding to `work` the pointers it copied and one for the insert.
    /// Inserts into one clone unshare each chunk at most once, however many go in.
    pub(crate) fn insert_counting(&mut self, object: Arc<Object>, work: &mut u64) -> Option<Arc<Object>> {
        *work = work.saturating_add(1);
        let old = self.chunk_mut(object.id(), work)?.insert(object.id(), object);
        if old.is_none() {
            self.len += 1;
        }
        old
    }

    /// Takes the object with this id out; unshares nothing when there is none.
    pub(crate) fn remove(&mut self, id: ObjectId) -> Option<Arc<Object>> {
        if !self.contains(id) {
            return None;
        }
        let old = self.chunk_mut(id, &mut 0)?.remove(&id);
        if old.is_some() {
            self.len -= 1;
        }
        old
    }

    /// Whether any object, in no particular order, satisfies `f`: a walk that sorts nothing.
    pub(crate) fn any(&self, mut f: impl FnMut(&Object) -> bool) -> bool {
        self.root.iter().flat_map(|c| c.values()).any(|o| f(o))
    }

    /// Every object, in id order (the canonical order: it does not depend on the chunking).
    pub fn iter(&self) -> impl Iterator<Item = &Arc<Object>> {
        let mut all: Vec<&Arc<Object>> = self.root.iter().flat_map(|c| c.values()).collect();
        all.sort_unstable_by_key(|o| o.id());
        all.into_iter()
    }

    /// The root, for the memory walk ([`crate::memory`]).
    pub(crate) fn root(&self) -> &Arc<[Arc<Chunk>; CHUNKS]> {
        &self.root
    }

    /// The ids whose object differs between this store and `other` (present in one only, or a
    /// different allocation in each), in id order. Shared chunks are skipped without looking
    /// inside, so the cost follows the chunks an edit unshared, not the store's size.
    pub fn changed_ids(&self, other: &ObjectStore) -> BTreeSet<ObjectId> {
        self.changed_ids_counting(other, &mut 0)
    }

    /// [`ObjectStore::changed_ids`], adding to `work` the chunk pairs compared and the entries
    /// visited (each with one lookup in the other chunk).
    pub fn changed_ids_counting(&self, other: &ObjectStore, work: &mut u64) -> BTreeSet<ObjectId> {
        let mut out = BTreeSet::new();
        *work = work.saturating_add(1);
        if Arc::ptr_eq(&self.root, &other.root) {
            return out;
        }
        for (a, b) in self.root.iter().zip(other.root.iter()) {
            *work = work.saturating_add(1);
            if Arc::ptr_eq(a, b) {
                continue;
            }
            let entries = u64::try_from(a.len().saturating_add(b.len())).unwrap_or(u64::MAX);
            *work = work.saturating_add(entries);
            out.extend(a.iter().filter(|(id, o)| b.get(id).is_none_or(|p| !Arc::ptr_eq(o, p))).map(|(id, _)| *id));
            out.extend(b.keys().filter(|id| !a.contains_key(id)).copied());
        }
        out
    }

    /// What [`ObjectStore::changed_ids_counting`] with `other` will count, worked out first in
    /// at most [`CHUNKS`] pointer comparisons, without looking inside a chunk: so a caller can
    /// charge the scan before it is made.
    pub fn changed_cost(&self, other: &ObjectStore) -> u64 {
        if Arc::ptr_eq(&self.root, &other.root) {
            return 1;
        }
        self.root.iter().zip(other.root.iter()).fold(1u64, |work, (a, b)| {
            let entries = if Arc::ptr_eq(a, b) { 0 } else { u64::try_from(a.len().saturating_add(b.len())).unwrap_or(u64::MAX) };
            work.saturating_add(1).saturating_add(entries)
        })
    }

    /// How many chunks this store shares with `other` (the same allocation, not equal content):
    /// what structural sharing keeps.
    pub fn shared_chunks(&self, other: &ObjectStore) -> usize {
        self.root.iter().zip(other.root.iter()).filter(|(a, b)| Arc::ptr_eq(a, b)).count()
    }
}
