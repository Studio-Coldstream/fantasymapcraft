//! Attaching a recovery folder, opening a map from a file, and recovering a folder after a crash.

use std::sync::atomic::AtomicI64;

use fantasymapcraft_base::io::OwnedDir;
use fantasymapcraft_base::{CommandId, InvocationId, Message, TxId, blake3};
use fantasymapcraft_doc::{Bookkeeping, Gathered};
use fantasymapcraft_format::bundle;
use fantasymapcraft_format::parts::{self, Assembler};
use fantasymapcraft_format::{Build, BundleLimits, Patch, StrokeRecovery, zip};
use fantasymapcraft_journal as journal;
use fantasymapcraft_journal::{Position, Seq, Writer};
use fantasymapcraft_pack::Look;
use serde_json::Value;

use super::super::kept::Kept;
use super::Session;
use super::in_file::clear_held;
use super::{
    AttachReport, Attached, DurableOptions, HEADER, Journal, LeftMap, NEEDS, NEEDS_WITHIN, PART, PATCH, REKEYED, Recovered, Rekeys, SAVED, Unconfirmed,
    checkpoint, checkpoint_size, folder_error, journal_detail, open_checkpoint, take_lock,
};
use crate::error::{ToolError, echo};

/// The longest patch that is read for a map's name: each byte of a title may take six, and the rest is small.
const NAMING_PATCH: usize = 16 * 1024;

impl Session {
    /// Starts the map's recovery folder (§3.5 "create", "open for editing"): takes its lock,
    /// writes the committed map (or, before the first map, nothing) as its first checkpoint at the
    /// last command, and publishes it. From then on every commit is durable before it is reported.
    ///
    /// Refused with pending edits, when the session already has a folder, when `folder` is locked
    /// by another session ([`ToolError::Locked`]) or already holds a map (recover it), and when the
    /// map cannot be written (release builds: §6.0).
    ///
    /// The ledger a clean close kept in the folder ([`kept`](super::super::kept)) is read back, so retries
    /// of invocations committed before that close are still answered for 24 hours; a kept ledger
    /// that cannot be read is not used, and the report's notices say so. A folder that still holds a map all of which is in the
    /// very file this session was opened from ([`Session::close_keeping`]) is cleared as that close would have, not refused. The commits that close
    /// had not returned when the process ended are reported as unconfirmed.
    pub fn attach(&mut self, folder: OwnedDir, options: DurableOptions) -> Result<AttachReport, ToolError> {
        if self.journal.is_attached() {
            return Err(folder_error("this session already has a recovery folder"));
        }
        if !self.pending.is_empty() {
            return Err(folder_error("edits are pending: commit or withdraw them first"));
        }
        // Admit the JSON, ZIP and checkpoint envelope before touching the folder.
        let peak = self.bundle_peak(options.limits.max_archive_bytes(), 3);
        let _bundle = self.reserve_bundle(peak, false)?;
        let lock = take_lock(&folder)?;
        if let Some(digest) = self.opened_digest.filter(|_| self.opened_saved == Some(self.last_command)) {
            clear_held(&folder, &digest, &options)?;
        }
        let map = self.committed.as_ref().map(|m| m.meta().id);
        let (kept, mut notices) = read_kept(&folder, map, &options);
        let unconfirmed = kept_unconfirmed(kept.as_ref());
        let at = Position { seq: Seq::new(self.last_command), tx_floor: self.next_tx.checked_sub(1).and_then(journal::TxId::new) };
        let edited_ms = options.clock.unix_ms();
        let payload = checkpoint(self.committed.as_ref(), &self.bk, (at.seq, edited_ms), None, &self.delivery(), (&Rekeys::default(), false), &options)?;
        let size = self.committed.as_ref().map(|_| checkpoint_size(&payload, &options.limits));
        let mut writer = Writer::create(folder, &payload, at).map_err(|e| folder_error(journal_detail(&e)))?;
        writer.set_segment_limit(options.segment_limit);
        self.measured = false;
        let reported = !unconfirmed.is_empty();
        self.journal = Attached(Some(Box::new(Journal {
            writer,
            seen_ms: AtomicI64::new(edited_ms),
            edited_ms,
            options,
            saved: None,
            kept,
            reported,
            rotation_refusal: None,
            restored: Default::default(),
            sealing: Default::default(),
            endings: Vec::new(),
            replay_floor: self.bk.ids.floor(),
            rekeys: Rekeys::default(),
            since_checkpoint: 0,
            apart: Default::default(),
            lock,
        })));
        // Saves taken before the attach are of the session as it was.
        self.identity = super::super::Identity::new();
        self.bundle_size = size;
        notices.append(&mut self.bundle_notices);
        Ok(AttachReport { notices, unconfirmed })
    }

    /// A session with the map of a bundle (the user's file), in memory; [`Session::attach`]
    /// gives it a recovery folder. Its commands continue after the file's `seq_high_water`.
    /// A file only a later program can read is refused ([`fantasymapcraft_format::FormatError::Newer`]).
    pub fn from_bundle(bytes: &[u8], look: Option<Look>, limits: &BundleLimits) -> Result<Session, ToolError> {
        // No session exists during decode. ZIP checks the archive and entry caps before
        // parsing; the caller owns the input slice and ZIP entries borrow it. No encoded
        // buffer is allocated or retained by the new session, so format caps alone bound it.
        let mut bk = Bookkeeping::default();
        let opened = bundle::read(bytes, limits, Build::CURRENT, &mut bk).map_err(|e| ToolError::from_explain(&e))?;
        let mut s = Session::with_map(opened.map, look).map_err(|e| ToolError::from_explain(&e))?;
        bk.ids.raise_floor(s.bk.ids.floor());
        s.bk = bk;
        s.regrouped = regrouped(&opened.gathered);
        s.last_command = opened.floors.seq_high_water.get();
        s.opened_saved = Some(s.last_command);
        s.opened_digest = Some(blake3::hash(bytes));
        s.bundle_size = zip::unpacked_size(bytes, limits).ok();
        Ok(s)
    }

    /// Which map a recovery folder holds: `None` when it holds none. It takes no lock and writes nothing, and what is damaged
    /// is only found by [`Session::recover`].
    pub fn left_in(folder: &OwnedDir, limits: &BundleLimits) -> Result<Option<LeftMap>, ToolError> {
        let Some(opened) = journal::open(folder).map_err(|e| folder_error(journal_detail(&e)))? else { return Ok(None) };
        let bundle = open_checkpoint(&opened.checkpoint.payload)?.bundle;
        let (mut named, mut edited_ms) = (None, 0);
        if !bundle.is_empty() {
            let read = bundle::read_checkpoint(bundle, limits, Build::CURRENT, &mut Bookkeeping::default()).map_err(|e| ToolError::from_explain(&e))?;
            (named, edited_ms) = (Some((read.map.meta().title.clone(), read.map.meta().kind)), read.stamp.modified_ms());
        }
        for group in &opened.recovery.groups {
            let mut assembler = Assembler::new();
            for record in group.app_records() {
                // Those that say how the map is called are small.
                let patch = match record.kind.get() {
                    HEADER => {
                        let at = serde_json::from_slice::<Value>(&record.payload).ok().and_then(|h| h["at"].as_i64());
                        edited_ms = at.map_or(edited_ms, |at| at.max(edited_ms));
                        None
                    }
                    PATCH if record.payload.len() <= NAMING_PATCH => Patch::decode(&record.payload, Build::CURRENT).ok(),
                    PART if parts::whole_len(&record.payload, Build::CURRENT).is_ok_and(|len| len <= NAMING_PATCH) => {
                        assembler.push(&record.payload, Build::CURRENT).ok().flatten()
                    }
                    _ => None,
                };
                match (patch, &mut named) {
                    (Some(Patch::CreateMap { meta, .. }), None) => named = Some((meta.title, meta.kind)),
                    (Some(Patch::MapTitle { title }), Some((named, _))) => *named = title,
                    _ => {}
                }
            }
        }
        Ok(named.map(|(title, kind)| LeftMap { title, kind, edited_ms }))
    }

    /// Recovers the map of a recovery folder (§3.5 "Recovery") and continues it: takes its lock,
    /// loads the checkpoint, replays every whole group after it in order, starts a new journal
    /// session (which seals the recovered end and checks that `HEAD` is the one read), and reports
    /// what it found. Committed invocations stay deduplicated through the journal's ledger.
    ///
    /// Refused, writing nothing, when the folder is locked, holds no map, is damaged other than at
    /// a torn tail, holds records of another version, or its map is not for `look`'s mode.
    pub fn recover(folder: OwnedDir, look: Option<Look>, options: DurableOptions) -> Result<(Session, Recovered), ToolError> {
        Session::ready(folder, look, options)?.go_on()
    }

    /// The first half of [`Session::recover`]: reads and replays the whole map, with everything that is refused for what is in the folder,
    /// and holds the folder's lock, but writes nothing. For a host that lets go of something for the map: with this in hand
    /// the map is there and nobody else can take it; dropped, its folder is as it was.
    pub fn ready(folder: OwnedDir, look: Option<Look>, options: DurableOptions) -> Result<Readied, ToolError> {
        let lock = take_lock(&folder)?;
        let opened = journal::open(&folder).map_err(|e| folder_error(journal_detail(&e)))?.ok_or_else(|| folder_error("the folder holds no map"))?;
        if !opened.is_intact() {
            return Err(folder_error(format!("the journal is damaged before its end ({:?}); it is kept as it is", opened.recovery.stop)));
        }
        let mut bk = Bookkeeping::default();
        let envelope = open_checkpoint(&opened.checkpoint.payload)?;
        let (mut saved_at, delivery, mut rekeys, bundle_bytes) = (envelope.saved, envelope.delivery, envelope.rekeys, envelope.bundle);
        let (mut delivered, mut edited_ms) = (delivery.watermark, 0);
        // Transactions of the checkpoint, then of the replay, that may not have reached a caller.
        let mut maybe: Vec<(u64, Option<TxId>)> = delivery.undelivered.iter().map(|(c, t)| (*c, Some(*t))).collect();
        let mut map = if bundle_bytes.is_empty() {
            None
        } else {
            let read = bundle::read_checkpoint(bundle_bytes, &options.limits, Build::CURRENT, &mut bk).map_err(|e| ToolError::from_explain(&e))?;
            if read.floors.seq_high_water != opened.checkpoint.at.seq {
                return Err(folder_error("the checkpoint's high water is not its watermark"));
            }
            edited_ms = read.stamp.modified_ms();
            Some(read.map)
        };
        // Recovery also decodes before a session exists: journal checkpoint and format
        // archive caps bound these bytes until the new ledger can charge their known size.
        let mut restored = 0;
        let mut since_checkpoint = 0u64;
        for group in &opened.recovery.groups {
            // A patch in parts is assembled through its group and applied once it is whole.
            let mut parts = Assembler::new();
            for record in group.app_records() {
                since_checkpoint = since_checkpoint.saturating_add(u64::try_from(record.payload.len()).unwrap_or(u64::MAX));
                if parts.is_open() && record.kind.get() != PART {
                    return Err(folder_error("a patch's parts are interrupted by another record; the journal is kept as it is"));
                }
                match record.kind.get() {
                    HEADER => {
                        restored += 1;
                        let h: Value = serde_json::from_slice(&record.payload).map_err(|_| folder_error("a transaction header is malformed"))?;
                        delivered = delivered.max(h["delivered"].as_u64().ok_or_else(|| folder_error("a transaction header is malformed"))?);
                        edited_ms = edited_ms.max(h["at"].as_i64().unwrap_or(0));
                        maybe.push((group.span().first.get(), group.tx.and_then(|t| TxId::new(t.get()))));
                    }
                    // Read from a disk, so each object it changes is checked whole (`Patch::apply`),
                    // though its base is in memory.
                    PATCH => {
                        let patch = Patch::decode(&record.payload, Build::CURRENT).map_err(|e| ToolError::from_explain(&e))?;
                        map = Some(patch.apply(map.as_ref(), &mut bk).map_err(|e| ToolError::from_explain(&e))?);
                    }
                    PART => {
                        if let Some(patch) = parts.push(&record.payload, Build::CURRENT).map_err(|e| ToolError::from_explain(&e))? {
                            map = Some(patch.apply(map.as_ref(), &mut bk).map_err(|e| ToolError::from_explain(&e))?);
                        }
                    }
                    REKEYED => rekeys.apply(&record.payload)?,
                    NEEDS if record.payload[..] == [NEEDS_WITHIN] => {}
                    SAVED => {
                        let (w, d) =
                            record.payload.split_at_checked(8).filter(|(_, d)| d.len() == 8).ok_or_else(|| folder_error("a save mark is malformed"))?;
                        let word = |b: &[u8]| b.try_into().map(u64::from_le_bytes).map_err(|_| folder_error("a save mark is malformed"));
                        saved_at = Some(word(w)?);
                        delivered = delivered.max(word(d)?);
                    }
                    _ => return Err(folder_error("the journal holds a record this version cannot replay; it is kept as it is")),
                }
            }
            // A group that ends inside a patch's parts is refused; every patch was applied whole.
            parts.finish().map_err(|e| ToolError::from_explain(&e))?;
            // Each replayed transaction leaves the road network whole (R5 LI5a), as it committed:
            // checked once per group, after its patches (assembled from their parts) are applied.
            if let Some(m) = &map {
                m.check_network().map_err(|e| ToolError::from_explain(&e))?;
            }
        }
        // A place in a town is asked of the whole map, once: a patch by itself knows no owner.
        if let Some(m) = &map {
            fantasymapcraft_format::check_places(|| m.objects().iter().map(AsRef::as_ref)).map_err(|e| ToolError::from_explain(&e))?;
        }
        // A draft's journal may leave a group's layers apart: together now that no patch names a place in the list.
        let (map, gathered) = map.map(|m| m.with_groups_together()).unzip();
        let gathered = gathered.unwrap_or_default();
        // And its edits knew a settled run by channels that are gone (docs/map-format.md §5.7): out, now that none is replayed any more.
        let former = map.as_ref().is_some_and(fantasymapcraft_doc::Map::has_former);
        let map = if former { map.map(|m| m.without_former(&mut bk)).transpose().map_err(|e| ToolError::from_explain(&e))? } else { map };
        let mut s = match map {
            Some(map) => Session::with_map(map, look).map_err(|e| ToolError::from_explain(&e))?,
            None => look.map_or_else(Session::new, |l| Session::new().with_look(l)),
        };
        bk.ids.raise_floor(s.bk.ids.floor());
        let replay_floor = bk.ids.floor();
        // Format and journal limits bound the input before the session exists;
        // decode and replay have already completed, so no recovery reservation is taken.
        s.bundle_size = zip::unpacked_size(bundle_bytes, &options.limits).ok();
        // The ids reserved for the strokes it offers (by their envelopes, or by the restore that
        // gave them new ones) stay theirs: nothing else is given them, so a restored stroke takes
        // them again (`restore_stroke`). Only the unfinished strokes' new ids are kept.
        let mut strokes = Vec::new();
        let unfinished: std::collections::BTreeSet<journal::TxId> = opened.books.inputs().unfinished().map(|i| i.tx).collect();
        rekeys.reserved.retain(|tx, _| unfinished.contains(tx));
        for input in opened.books.inputs().unfinished() {
            if let Some(tx) = TxId::new(input.tx.get()) {
                strokes.push((input.sealed, tx));
            }
            if let Ok(envelope) = StrokeRecovery::decode(&input.input, Build::CURRENT)
                && let Some((_, end)) = envelope.reserved
            {
                bk.ids.raise_floor(end);
            }
            if let Some((_, end)) = rekeys.reserved.get(&input.tx) {
                bk.ids.raise_floor(*end);
            }
        }
        strokes.sort();
        let strokes: Vec<TxId> = strokes.into_iter().map(|(_, tx)| tx).collect();
        s.bk = bk;
        let last = opened.recovery.last();
        s.last_command = last.get();
        s.next_tx = opened.recovery.tx_floor().map_or(1, |t| t.get().saturating_add(1));
        // Every committed transaction above the delivered watermark may never have reached its
        // caller: reported, conservatively, whatever marks and checkpoints came after it.
        maybe.retain(|(c, _)| *c > delivered);
        let wanted: std::collections::BTreeSet<u64> = maybe.iter().map(|(c, _)| *c).collect();
        let commands: std::collections::BTreeMap<u64, InvocationId> = opened
            .books
            .ledger()
            .iter()
            .filter(|(_, e)| wanted.contains(&e.command.get()))
            .filter_map(|(id, e)| Some((e.command.get(), InvocationId::new(String::from_utf8(id.as_bytes().to_vec()).ok()?)?)))
            .collect();
        let mut unconfirmed: Vec<Unconfirmed> = maybe
            .into_iter()
            .filter_map(|(command, tx)| Some(Unconfirmed { command: CommandId::new(command)?, tx, invocation: commands.get(&command).cloned() }))
            .collect();
        let torn_tail = matches!(opened.recovery.stop, journal::Stop::Torn { .. });
        let go_on = move || {
            let (kept, mut notices) = read_kept(&folder, s.committed.as_ref().map(|m| m.meta().id), &options);
            // What a clean close before this session had not returned, still unreported.
            let from_close = kept_unconfirmed(kept.as_ref());
            let reported = !from_close.is_empty();
            unconfirmed.splice(0..0, from_close);
            let mut writer = Writer::start(folder, &opened).map_err(|e| folder_error(journal_detail(&e)))?;
            writer.set_segment_limit(options.segment_limit);
            s.journal = Attached(Some(Box::new(Journal {
                writer,
                seen_ms: AtomicI64::new(options.clock.unix_ms()),
                edited_ms,
                options,
                saved: saved_at,
                kept,
                reported,
                rotation_refusal: None,
                restored: Default::default(),
                sealing: Default::default(),
                endings: Vec::new(),
                replay_floor,
                rekeys,
                since_checkpoint,
                apart: Default::default(),
                lock,
            })));
            s.identity = super::super::Identity::new();
            if former || !gathered.is_empty() {
                // The next edits are to the map as it is now, so nothing is written after the patches that made the old one.
                notices.extend(s.rotate_now()?);
                s.regrouped = regrouped(&gathered);
                notices.extend(s.regrouped.clone());
            }
            Ok((s, Recovered { restored, last: last.get(), unconfirmed, torn_tail, saved_at, notices, strokes }))
        };
        Ok(Readied(Box::new(go_on)))
    }
}

/// The map of a recovery folder, read whole and held ([`Session::ready`]).
pub struct Readied(Box<dyn FnOnce() -> Result<(Session, Recovered), ToolError>>);

impl Readied {
    /// Continues the map in its folder ([`Session::recover`]). Only what the disk refuses is refused still, and leaves it there.
    pub fn go_on(self) -> Result<(Session, Recovered), ToolError> {
        (self.0)()
    }
}

/// What is said of the groups of a draft's map that were put together as it was opened: nothing where the picture is what it was.
fn regrouped(gathered: &[Gathered]) -> Option<Message> {
    let names: Vec<String> = gathered.iter().filter(|g| g.seen).map(|g| format!("“{}”", g.name)).collect();
    (!names.is_empty()).then(|| {
        Message::plural(
            "The layers of the group {groups} lay apart in this map, with others between them. They are together now, so some things may be drawn over others they were under.",
            "The layers of the groups {groups} lay apart in this map, with others between them. They are together now, so some things may be drawn over others they were under.",
            u64::try_from(names.len()).unwrap_or(u64::MAX),
        )
        .with("groups", fantasymapcraft_base::Arg::Text(names.join(", ")))
    })
}

/// The commits a kept ledger says a close had not returned, as unconfirmed.
fn kept_unconfirmed(kept: Option<&Kept>) -> Vec<Unconfirmed> {
    let Some(k) = kept else { return Vec::new() };
    k.undelivered()
        .iter()
        .filter_map(|&(command, tx)| {
            let invocation = k.id_of(command).and_then(|id| InvocationId::new(String::from_utf8(id.to_vec()).ok()?));
            Some(Unconfirmed { command: CommandId::new(command)?, tx: TxId::new(tx), invocation })
        })
        .collect()
}

/// The kept ledger of `folder` for `map` (any map's, to be checked at lookup, before the session
/// has one), its expired entries dropped (and the file rewritten without them, so they never come
/// back); none, with a notice, when one is there and cannot be used or is another map's.
fn read_kept(folder: &OwnedDir, map: Option<fantasymapcraft_base::MapId>, options: &DurableOptions) -> (Option<Kept>, Vec<Message>) {
    let warn = |why: &str| {
        vec![
            Message::new("Requests committed before this map was last closed may be applied again if retried: {reason}")
                .with("reason", fantasymapcraft_base::Arg::Literal(echo(why))),
        ]
    };
    match Kept::read(folder.dir()) {
        Ok(None) => (None, Vec::new()),
        Ok(Some(kept)) if map.is_some_and(|m| m != kept.map()) => (None, warn("the folder's kept request ledger belongs to another map")),
        Ok(Some(mut kept)) => {
            if kept.prune(options.clock.unix_ms()) && kept.write(folder.dir()).is_err() {
                return (Some(kept), warn("expired requests could not be cleared from the kept request ledger"));
            }
            (Some(kept), Vec::new())
        }
        Err(why) => (None, warn(&why)),
    }
}
