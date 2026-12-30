//! Identities (architecture §2.4): objects, maps, commands, transactions and invocations, and the
//! allocator of object ids.
//!
//! An [`ObjectId`] lives in one of two namespaces, told apart by its top bit. **Allocated** ids
//! (top bit clear) come from the session's [`IdAllocator`], which never rewinds: not on undo, not
//! across sessions or crashes, because its floor is persisted and restored as the maximum seen.
//! **Derived** ids (top bit set) are a hash of what caused them: [`ObjectId::derived`]. No
//! derived id can equal an allocated one. Because [`CommandId`]s never repeat, ids derived in a
//! discarded redo branch are derived from other inputs than new ones; like any two derived ids
//! they can still collide by chance (about 2⁻⁶³ per pair), which the engine detects and refuses.

use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::blake3;
use crate::message::{Explain, Message};

/// The top bit: set for derived ids, clear for allocated ones.
const DERIVED: u64 = 1 << 63;

/// The smallest derived id, as a non-zero value to set hash bits in.
const DERIVED_FLOOR: NonZeroU64 = NonZeroU64::MIN.saturating_add(DERIVED - 1);

/// One past the largest allocated id: allocated ids are `1..ALLOCATED_END`.
const ALLOCATED_END: u64 = DERIVED;

/// The BLAKE3 key-derivation context of derived ids; changing it changes every derived id.
const DERIVED_ID_CONTEXT: &[u8; 46] = b"FantasyMapCraft 2026-11-21 derived object ids.";

/// An object's identity within its map, never reused in the map's life.
///
/// Displayed as `o:42` (allocated) or `o:#` and 16 hex digits (derived).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ObjectId(NonZeroU64);

impl ObjectId {
    /// The id with this stored value; `None` for 0, which no object has.
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    /// The stored value, namespace bit included.
    pub const fn raw(self) -> u64 {
        self.0.get()
    }

    /// Whether this id was derived ([`ObjectId::derived`]) rather than allocated.
    pub const fn is_derived(self) -> bool {
        self.raw() & DERIVED != 0
    }

    /// The id derived from `cause`, the command that derives it and the ordinal of the new object
    /// among those the command derives from `cause`, counted in canonical order (CONCEPT B.4, B.6):
    /// BLAKE3 of the three, truncated to 63 bits, in the derived namespace.
    ///
    /// Distinct inputs can collide, with probability about 2⁻⁶³ per pair; the engine fails the
    /// command with a message when one does.
    pub fn derived(cause: ObjectId, command: CommandId, ordinal: u64) -> ObjectId {
        let mut material = [0u8; 24];
        for (dst, src) in material.as_chunks_mut::<8>().0.iter_mut().zip([cause.raw(), command.get(), ordinal]) {
            *dst = src.to_le_bytes();
        }
        let hash = blake3::derive_key(DERIVED_ID_CONTEXT, &material);
        let [h0, h1, h2, h3, h4, h5, h6, h7, ..] = hash;
        let low = u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]) & !DERIVED;
        Self(DERIVED_FLOOR | low)
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_derived() { write!(f, "o:#{:016x}", self.raw() & !DERIVED) } else { write!(f, "o:{}", self.raw()) }
    }
}

/// The allocator ran out of ids: 2⁶³ − 1 have been handed out, or a restored floor claims so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdsExhausted;

impl Explain for IdsExhausted {
    fn message(&self) -> Message {
        Message::new("This map has used every object id, so no new object can be made.")
    }
}

impl fmt::Display for IdsExhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for IdsExhausted {}

/// The session's source of allocated [`ObjectId`]s: bookkeeping outside undoable content.
///
/// Its **floor** is the first id it has not handed out. The engine persists the floor on save and
/// with every journal record that allocates, and restores the allocator from the largest floor it
/// finds ([`IdAllocator::raise_floor`]); nothing lowers it, so an id is never handed out twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdAllocator {
    next: u64,
}

impl Default for IdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl IdAllocator {
    /// A new map's allocator: nothing handed out yet.
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    /// An allocator that continues from a persisted floor.
    pub fn from_floor(floor: u64) -> Self {
        let mut a = Self::new();
        a.raise_floor(floor);
        a
    }

    /// The value to persist: every id handed out so far is below it.
    pub const fn floor(&self) -> u64 {
        self.next
    }

    /// Raise the floor to `floor` if it is higher (a floor found in a journal record or a saved
    /// file); a lower one changes nothing. Floors past the allocated namespace exhaust it.
    pub fn raise_floor(&mut self, floor: u64) {
        self.next = self.next.max(floor.min(ALLOCATED_END));
    }

    /// The next id.
    pub fn allocate(&mut self) -> Result<ObjectId, IdsExhausted> {
        self.allocate_range(1).map(|r| r.first)
    }

    /// `count` consecutive ids (at least one), as for a journal record's `IdAlloc { range }`.
    pub fn allocate_range(&mut self, count: u64) -> Result<IdRange, IdsExhausted> {
        let count = count.max(1);
        let end = self.next.checked_add(count).filter(|&e| e <= ALLOCATED_END).ok_or(IdsExhausted)?;
        let first = ObjectId::from_raw(self.next).ok_or(IdsExhausted)?;
        self.next = end;
        Ok(IdRange { first, count })
    }
}

/// Consecutive allocated ids: `count` ids from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdRange {
    pub first: ObjectId,
    pub count: u64,
}

impl IdRange {
    /// The floor after this range: the value [`IdAllocator::raise_floor`] takes on recovery.
    pub fn end(&self) -> u64 {
        self.first.raw().saturating_add(self.count)
    }

    /// The ids, in order.
    pub fn iter(&self) -> impl Iterator<Item = ObjectId> + use<> {
        (self.first.raw()..self.end()).filter_map(ObjectId::from_raw)
    }
}

/// A transaction's identity: the `Seq` of the first record of its journal group, assigned when it
/// enters `Committing` (§3.2). It never repeats in a map's life. Record 0 does not exist, so
/// neither does command 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommandId(NonZeroU64);

impl CommandId {
    pub const fn new(seq: u64) -> Option<Self> {
        match NonZeroU64::new(seq) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "c{}", self.0)
    }
}

/// A transaction's admission id (§2.4): assigned at admission, in admission order, from a counter
/// that never rewinds. Failed or withdrawn transactions leave gaps. Seeds a command derives are
/// keyed by it ([`crate::Seed::for_transaction`]). There is no id 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TxId(NonZeroU64);

impl TxId {
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for TxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

/// A map's identity: 128 random bits, drawn by `platform` when a map is created or saved as a
/// copy. It names the map's recovery folder. Written as 32 lowercase hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, JsonSchema)]
#[schemars(transparent, description = "A map's own id: 32 hexadecimal digits.")]
pub struct MapId(#[schemars(with = "String", regex(pattern = "^[0-9a-fA-F]{32}$"))] [u8; 16]);

impl MapId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for MapId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// A string that is not 32 hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadMapId;

impl Explain for BadMapId {
    fn message(&self) -> Message {
        Message::new("This is not a map id: a map id is 32 hexadecimal digits.")
    }
}

impl fmt::Display for BadMapId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BadMapId {}

impl FromStr for MapId {
    type Err = BadMapId;

    fn from_str(s: &str) -> Result<Self, BadMapId> {
        let digits = s.as_bytes();
        if digits.len() != 32 {
            return Err(BadMapId);
        }
        let mut bytes = [0u8; 16];
        for (b, &[hi, lo]) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
            let hex = |d: u8| (d as char).to_digit(16).ok_or(BadMapId);
            *b = u8::try_from(hex(hi)? * 16 + hex(lo)?).map_err(|_| BadMapId)?;
        }
        Ok(Self(bytes))
    }
}

impl Serialize for MapId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for MapId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// The longest [`InvocationId`], in bytes.
pub const MAX_INVOCATION_ID: usize = 128;

/// The id a caller gives a request (§3.2): what deduplication across retries and crashes keys on
/// (a client's request id, a UUID the GUI makes). Not a document id. 1 to [`MAX_INVOCATION_ID`]
/// bytes of UTF-8.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct InvocationId(String);

impl InvocationId {
    /// The id, or `None` if it is empty or longer than [`MAX_INVOCATION_ID`] bytes.
    pub fn new(id: impl Into<String>) -> Option<Self> {
        let id = id.into();
        (1..=MAX_INVOCATION_ID).contains(&id.len()).then_some(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InvocationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for InvocationId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::new(s).ok_or_else(|| serde::de::Error::custom("an invocation id is 1 to 128 bytes"))
    }
}
