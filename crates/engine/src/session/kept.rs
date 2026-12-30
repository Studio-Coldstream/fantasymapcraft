//! The invocation ledger kept after a clean close (architecture §3.2): the deduplication lifetime is
//! the life of the recovery folder **plus 24 hours after a clean close**. Before the close removes
//! the map from its recovery folder, the journal's ledger (with the still-unexpired entries of an
//! earlier close) is written durably to [`KEPT_NAME`] in that folder, the map's app-private
//! folder, which the journal never retires. Opening the map again into that folder (or recovering
//! it) reads the file back; a retry of a committed invocation then returns its original result,
//! until its entry is [`KEEP_MS`] old by the host's wall clock.
//!
//! **Bound to its map.** The file names the map whose ledger it is ([`MapId`]); a session of
//! another map ignores it (and says so), so one map's requests are never answered with another's.
//!
//! **Expiry by wall clock, never undone.** An entry expires [`KEEP_MS`] after its close by the
//! host's wall clock. A session judges expiry by the latest time it has seen, so setting the clock
//! back does not bring an expired entry back; expired entries are dropped when the file is read,
//! and the file rewritten without them. Setting the clock back before a close extends retention
//! (the entry is kept until 24 hours after its close's time).
//!
//! **What a clean close did not return.** The close's own commits are delivered only when the
//! close returns; if the process dies after the map left its journal, their evidence would be gone.
//! So the file also lists the commits whose outcomes had not been returned (command and
//! transaction, invocation or not): opening the map again reports them as unconfirmed, and the
//! next write after that report rewrites the file without them.
//!
//! **Revival after a restart is accepted.** A later process whose clock is set back before an
//! entry's expiry, and that reads the file before any session dropped the entry, answers it again.
//! The contract is "deduplicate for at least 24 hours"; a revived entry only makes a retry return
//! its original outcome instead of applying again, which is the conservative side.
//!
//! The file is format-0-style development data: `FMKL`, a version, the map id, the entries, and a
//! BLAKE3 digest of everything before it. It is read within [`MAX_FILE`] bytes and every field is bounded and
//! checked; a file that fails any check is not used (and the caller says so).

use std::collections::BTreeMap;

use fantasymapcraft_base::MapId;
use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::io::{DirCap, EntryKind, IoRefusal, Name, RefusalKind, write_durable};
use fantasymapcraft_journal as journal;
use fantasymapcraft_journal::ledger::{MAX_FINGERPRINT, MAX_INVOCATION_ID, MAX_LEDGER_ENTRIES, MAX_RETAINED_OUTCOME};
use fantasymapcraft_journal::{LedgerEntry, Outcome, Seq};

/// The file's name in the recovery folder.
pub const KEPT_NAME: &str = "ledger.fmk";
/// How long an entry is kept after the close that wrote it: 24 hours, in milliseconds.
pub const KEEP_MS: i64 = 24 * 60 * 60 * 1000;

const MAGIC: &[u8; 4] = b"FMKL";
const VERSION: u32 = 2;
/// The most undelivered commits a kept ledger lists.
const MAX_UNDELIVERED: usize = 65_536;
/// The most bytes one entry takes.
const MAX_ENTRY: usize = 1 + MAX_INVOCATION_ID + 1 + MAX_FINGERPRINT + 8 + 8 + 1 + 2 + MAX_RETAINED_OUTCOME;
/// The largest file read.
pub const MAX_FILE: usize = 4 + 4 + 16 + 4 + MAX_LEDGER_ENTRIES * MAX_ENTRY + 4 + MAX_UNDELIVERED * 16 + 32;

/// One kept invocation: its ledger entry and when its map was closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptEntry {
    pub entry: LedgerEntry,
    pub closed_ms: i64,
}

/// The kept ledger, by invocation id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    map: MapId,
    entries: BTreeMap<Vec<u8>, KeptEntry>,
    /// Commits whose outcomes the close had not returned, by command, with their transactions.
    undelivered: Vec<(u64, u64)>,
}

fn expired(closed_ms: i64, now_ms: i64) -> bool {
    now_ms.saturating_sub(closed_ms) >= KEEP_MS
}

impl Kept {
    /// The journal's `ledger`, closed at `now_ms`, over the unexpired entries of `earlier`; at most
    /// [`MAX_LEDGER_ENTRIES`], the oldest closes dropped first.
    /// Only `map`'s: an earlier ledger of another map is not carried over.
    /// `undelivered`: the commits whose outcomes the close has not returned (at most
    /// [`MAX_UNDELIVERED`], the rest dropped — never expected, as fewer can be pending).
    pub(crate) fn closing(map: MapId, ledger: &journal::Ledger, earlier: Option<&Kept>, now_ms: i64, mut undelivered: Vec<(u64, u64)>) -> Kept {
        undelivered.truncate(MAX_UNDELIVERED);
        let mut entries: BTreeMap<Vec<u8>, KeptEntry> = earlier
            .filter(|k| k.map == map)
            .map(|k| k.entries.iter().filter(|(_, e)| !expired(e.closed_ms, now_ms)).map(|(id, e)| (id.clone(), e.clone())).collect())
            .unwrap_or_default();
        for (id, entry) in ledger.iter() {
            entries.insert(id.as_bytes().to_vec(), KeptEntry { entry: entry.clone(), closed_ms: now_ms });
        }
        while entries.len() > MAX_LEDGER_ENTRIES {
            let oldest = entries.iter().min_by_key(|(_, e)| (e.closed_ms, e.entry.command)).map(|(id, _)| id.clone());
            match oldest {
                Some(id) => entries.remove(&id),
                None => break,
            };
        }
        Kept { map, entries, undelivered }
    }

    /// The commits whose outcomes were not returned before the close: command, transaction.
    pub(crate) fn undelivered(&self) -> &[(u64, u64)] {
        &self.undelivered
    }

    /// Forgets them: they were reported.
    pub(crate) fn clear_undelivered(&mut self) {
        self.undelivered.clear();
    }

    /// The invocation id of the entry of `command`, if one has it.
    pub(crate) fn id_of(&self, command: u64) -> Option<&[u8]> {
        self.entries.iter().find(|(_, e)| e.entry.command.get() == command).map(|(id, _)| id.as_slice())
    }

    /// The map whose ledger this is.
    pub(crate) fn map(&self) -> MapId {
        self.map
    }

    /// The entry of `id` in `map`'s ledger, unless it has expired at `now_ms`.
    pub(crate) fn get(&self, map: MapId, id: &[u8], now_ms: i64) -> Option<&LedgerEntry> {
        if map != self.map {
            return None;
        }
        self.entries.get(id).filter(|e| !expired(e.closed_ms, now_ms)).map(|e| &e.entry)
    }

    /// Drops the entries expired at `now_ms`; whether it dropped any.
    pub(crate) fn prune(&mut self, now_ms: i64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, e| !expired(e.closed_ms, now_ms));
        self.entries.len() != before
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(self.map.as_bytes());
        out.extend_from_slice(&u32::try_from(self.entries.len()).unwrap_or(u32::MAX).to_le_bytes());
        for (id, e) in &self.entries {
            out.push(u8::try_from(id.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(id);
            out.push(u8::try_from(e.entry.fingerprint.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(&e.entry.fingerprint);
            out.extend_from_slice(&e.entry.command.get().to_le_bytes());
            out.extend_from_slice(&e.closed_ms.to_le_bytes());
            match &e.entry.outcome {
                Outcome::Retained(bytes) => {
                    out.push(0);
                    out.extend_from_slice(&u16::try_from(bytes.len()).unwrap_or(u16::MAX).to_le_bytes());
                    out.extend_from_slice(bytes);
                }
                Outcome::Elided { len, digest } => {
                    out.push(1);
                    out.extend_from_slice(&len.to_le_bytes());
                    out.extend_from_slice(&digest.to_le_bytes());
                }
            }
        }
        out.extend_from_slice(&u32::try_from(self.undelivered.len()).unwrap_or(u32::MAX).to_le_bytes());
        for (command, tx) in &self.undelivered {
            out.extend_from_slice(&command.to_le_bytes());
            out.extend_from_slice(&tx.to_le_bytes());
        }
        let digest = Hasher::new().update(&out).finalize();
        out.extend_from_slice(&digest);
        out
    }

    /// Reads a kept ledger back; `None` unless every check passes: magic, version, digest, every
    /// bound, ids in strictly increasing order, no bytes left over.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Kept> {
        if bytes.len() > MAX_FILE {
            return None;
        }
        let (body, digest) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        if Hasher::new().update(body).finalize().as_slice() != digest {
            return None;
        }
        let mut r = Reader(body);
        if r.take(4)? != MAGIC || u32::from_le_bytes(r.array()?) != VERSION {
            return None;
        }
        let map = MapId::from_bytes(r.array()?);
        let count = usize::try_from(u32::from_le_bytes(r.array()?)).ok().filter(|&n| n <= MAX_LEDGER_ENTRIES)?;
        let mut entries = BTreeMap::new();
        let mut last: Option<Vec<u8>> = None;
        for _ in 0..count {
            let id_len = usize::from(r.byte()?);
            let id = r.take(id_len)?.to_vec();
            if id.is_empty() || id.len() > MAX_INVOCATION_ID || last.as_ref().is_some_and(|l| *l >= id) {
                return None;
            }
            let fp_len = usize::from(r.byte()?);
            if fp_len > MAX_FINGERPRINT {
                return None;
            }
            let fingerprint = r.take(fp_len)?.to_vec();
            let command = Seq::new(u64::from_le_bytes(r.array()?));
            let closed_ms = i64::from_le_bytes(r.array()?);
            let outcome = match r.byte()? {
                0 => {
                    let len = usize::from(u16::from_le_bytes(r.array()?));
                    if len > MAX_RETAINED_OUTCOME {
                        return None;
                    }
                    Outcome::Retained(r.take(len)?.to_vec())
                }
                1 => Outcome::Elided { len: u64::from_le_bytes(r.array()?), digest: u32::from_le_bytes(r.array()?) },
                _ => return None,
            };
            last = Some(id.clone());
            entries.insert(id, KeptEntry { entry: LedgerEntry { command, tx: None, fingerprint, outcome }, closed_ms });
        }
        let n = usize::try_from(u32::from_le_bytes(r.array()?)).ok().filter(|&n| n <= MAX_UNDELIVERED)?;
        let mut undelivered = Vec::new();
        for _ in 0..n {
            undelivered.push((u64::from_le_bytes(r.array()?), u64::from_le_bytes(r.array()?)));
        }
        r.0.is_empty().then_some(Kept { map, entries, undelivered })
    }

    /// Reads the kept ledger of `dir`: `Ok(None)` without one, `Err` with why it is not used.
    pub(crate) fn read(dir: &dyn DirCap) -> Result<Option<Kept>, String> {
        let name = Name::new(KEPT_NAME).map_err(|e| e.to_string())?;
        let mut source = match dir.open_read(&name) {
            Ok(s) => s,
            Err(e) if e.kind() == RefusalKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let mut bytes = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let n = source.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if bytes.len().saturating_add(n) > MAX_FILE {
                return Err("the kept invocation ledger is over its size limit".into());
            }
            bytes.extend_from_slice(chunk.get(..n).unwrap_or_default());
        }
        Kept::decode(&bytes).map(Some).ok_or_else(|| "the kept invocation ledger is damaged or of another version".into())
    }

    /// Writes it durably into `dir`.
    pub(crate) fn write(&self, dir: &dyn DirCap) -> Result<(), IoRefusal> {
        write_durable(dir, &Name::new(KEPT_NAME)?, &self.encode()).map(drop)
    }
}

/// Whether the recovery folder `dir` keeps nothing at `now_ms`: nothing but the files of its lock and a kept
/// ledger whose entries have all expired and which lists no commit still to be reported. A folder
/// that cannot be read, or whose ledger is damaged, is not spent.
pub fn folder_is_spent(dir: &dyn DirCap, now_ms: i64) -> bool {
    let known = |name: &Name| name.as_str() == KEPT_NAME || name.as_str() == super::LOCK_NAME;
    let only_known = dir.list().is_ok_and(|all| all.iter().all(|e| e.kind == EntryKind::File && known(&e.name)));
    only_known
        && match Kept::read(dir) {
            Ok(None) => true,
            Ok(Some(kept)) => kept.undelivered.is_empty() && kept.entries.values().all(|e| expired(e.closed_ms, now_ms)),
            Err(_) => false,
        }
}

/// A bounded reader of the file's body.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kept ledger reads back as written, and any change to its bytes (a flipped bit, a cut) is
    /// refused rather than used.
    #[test]
    fn a_kept_ledger_round_trips_and_damage_is_refused() {
        let mut entries = BTreeMap::new();
        for (i, outcome) in [Outcome::Retained(b"{\"a\":1}".to_vec()), Outcome::Elided { len: 900, digest: 7 }].into_iter().enumerate() {
            let entry = LedgerEntry { command: Seq::new(10 + i as u64), tx: None, fingerprint: vec![i as u8; 32], outcome };
            entries.insert(format!("id-{i}").into_bytes(), KeptEntry { entry, closed_ms: 1_000 });
        }
        let kept = Kept { map: MapId::from_bytes([3; 16]), entries, undelivered: vec![(10, 4), (11, 5)] };
        let bytes = kept.encode();
        assert_eq!(Kept::decode(&bytes), Some(kept.clone()));
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 0x10;
            assert_eq!(Kept::decode(&bad), None, "a flipped bit at {i} is refused");
        }
        assert_eq!(Kept::decode(&bytes[..bytes.len() - 1]), None);
        let map = kept.map;
        assert!(kept.get(map, b"id-0", 1_000 + KEEP_MS - 1).is_some() && kept.get(map, b"id-0", 1_000 + KEEP_MS).is_none(), "an entry expires after 24 hours");
        assert!(kept.get(MapId::from_bytes([4; 16]), b"id-0", 1_000).is_none(), "another map's session does not see it");
    }
}
