//! The document's own identities and the session bookkeeping that is not undoable content
//! (architecture §2.4, §2.6).

use std::fmt;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use fantasymapcraft_base::{IdAllocator, ObjectId};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::DocError;
use crate::check::bounded_text;

/// A user layer or group. Its ids come from the same allocator as objects', so no layer id is ever
/// an object's id, and none is reused in the map's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LayerId(pub ObjectId);

impl fmt::Display for LayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "layer {}", self.0)
    }
}

/// An object's cache identity (§2.6): every edit of an object gives it a fresh one, from a session
/// counter that never rewinds, so a version restored by undo keeps the generations it had and
/// they still name exactly its content. Not persisted, and not part of the semantic hash.
///
/// A generation belongs to the [`Generations`] source that issued it: two sources (two maps'
/// bookkeeping, a clone, a map read again) never issue equal generations, so a cache keyed by
/// generations cannot mistake one source's object for another's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation {
    session: NonZeroU64,
    n: NonZeroU64,
}

impl Generation {
    /// The count within its source.
    pub fn get(self) -> u64 {
        self.n.get()
    }

    /// The source that issued it, unique in this process.
    pub fn session(self) -> u64 {
        self.session.get()
    }
}

/// Sessions handed out so far in this process; the next one is this plus 1.
static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// A session number never handed out before in this process; `None` after 2⁶⁴ − 1 of them.
fn new_session() -> Option<NonZeroU64> {
    let mut current = SESSIONS.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match SESSIONS.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return NonZeroU64::new(next),
            Err(seen) => current = seen,
        }
    }
}

/// A source of [`Generation`]s; it never rewinds and is never persisted (loading a map gives every
/// object a fresh generation). Each source takes a session number unique in the process when it
/// first issues one. **A clone is a new source:** it continues the count under a session of its
/// own, so a source and its clone never issue the same generation.
#[derive(Debug, PartialEq, Eq)]
pub struct Generations {
    session: Option<NonZeroU64>,
    next: NonZeroU64,
}

impl Default for Generations {
    fn default() -> Self {
        Self { session: None, next: NonZeroU64::MIN }
    }
}

impl Clone for Generations {
    fn clone(&self) -> Self {
        Self { session: None, next: self.next }
    }
}

impl Generations {
    /// The next generation; [`DocError::Exhausted`] after 2⁶⁴ − 1 of them, or if the process has
    /// used up its session numbers.
    pub fn issue(&mut self) -> Result<Generation, DocError> {
        let session = match self.session {
            Some(s) => s,
            None => *self.session.insert(new_session().ok_or(DocError::Exhausted)?),
        };
        let n = self.next;
        self.next = n.checked_add(1).ok_or(DocError::Exhausted)?;
        Ok(Generation { session, n })
    }
}

impl Generations {
    /// `count` consecutive generations, all or none: refused with nothing changed unless all of
    /// them can be issued. A source that has not issued yet takes its session first (refused, with
    /// nothing changed, if the process has none left).
    pub(crate) fn issue_block(&mut self, count: u64) -> Result<impl Iterator<Item = Generation> + use<>, DocError> {
        let first = self.next.get();
        // `issue` needs `n + 1` to exist for each `n` it gives, so the block must end at or below
        // u64::MAX.
        let end = first.checked_add(count).ok_or(DocError::Exhausted)?;
        let next = NonZeroU64::new(end).ok_or(DocError::Exhausted)?;
        let session = match (count, self.session) {
            (0, _) => None,
            (_, Some(s)) => Some(s),
            (_, None) => Some(new_session().ok_or(DocError::Exhausted)?),
        };
        if let Some(s) = session {
            self.session = Some(s);
            self.next = next;
        }
        Ok(session.into_iter().flat_map(move |session| (first..end).filter_map(move |n| NonZeroU64::new(n).map(|n| Generation { session, n }))))
    }
}

/// Bookkeeping that edits draw on but that is **not** undoable content (§2.1): the id allocator
/// (never rewound by undo, its floor persisted by the engine) and the generation counter. The
/// engine owns one per open map; the mutation functions borrow it. A clone's generations are a new
/// source ([`Generations`]).
#[derive(Clone, Debug, Default)]
pub struct Bookkeeping {
    pub ids: IdAllocator,
    pub generations: Generations,
}

/// The longest [`RefId`], in bytes.
pub const MAX_REF_ID: u64 = 64;

/// An opaque id of something a pack defines (a pack, a look, a paper preset, a frame): 1 to 64
/// bytes of `a-z`, `0-9`, `.`, `_` and `-`. `doc` does not resolve it; `pack` does.
///
/// It keeps exactly its bytes, whatever buffer it was made from, so what it retains is its length,
/// which is what the memory ledger charges for it ([`crate::memory`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct RefId(#[schemars(regex(pattern = "^[a-z0-9._-]{1,64}$"))] Box<str>);

impl RefId {
    pub fn new(id: impl Into<String>) -> Result<Self, DocError> {
        let id = id.into();
        let ok = (1..=MAX_REF_ID).contains(&crate::check::len64(id.len()))
            && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if ok { Ok(Self(id.into_boxed_str())) } else { Err(DocError::BadRefId) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for RefId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(bounded_text(d, "id", MAX_REF_ID)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block that does not fit leaves the source as it was; one that fits exactly is issued
    /// whole, and the source then refuses even one more.
    #[test]
    fn a_block_of_generations_is_issued_whole_or_not_at_all() {
        let mut g = Generations { session: None, next: NonZeroU64::new(u64::MAX - 3).unwrap() };
        let before = g.clone();
        assert!(g.issue_block(4).is_err());
        assert_eq!((g.session, g.next), (None, before.next), "refused: unchanged");
        let block: Vec<Generation> = g.issue_block(3).unwrap().collect();
        assert_eq!(block.len(), 3);
        assert!(block.windows(2).all(|w| w[0] < w[1] && w[0].session() == w[1].session()));
        let after = (g.session, g.next);
        assert!(g.issue_block(1).is_err() && g.issue().is_err());
        assert_eq!((g.session, g.next), after, "refused at the end: unchanged");
        assert_eq!(g.issue_block(0).unwrap().count(), 0);
    }
}
