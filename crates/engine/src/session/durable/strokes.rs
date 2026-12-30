//! Sealed strokes on disk (architecture §3.5 "Sealed inputs", §3.6 "Sealed-input tail"; P1b-D1).
//!
//! **At seal** a stroke's recovery envelope (`format::StrokeRecovery`: its transaction, target and
//! reserved ids, mode, brush, device, resolved seed, the recipe's and pack's content hashes, the
//! Hand's and `brush`'s versions, its scales and its samples) is appended to the journal as the
//! transaction's sealed input, in a group commit of its own, before [`StrokeSession::seal`]
//! returns; the pen's path (`push`) writes nothing. The stroke's commit, a group of the same
//! transaction, settles it; a withdrawal (cancel, undo) or a failure appends its tombstone, synced
//! before the call that ended it returns. Rotation carries unfinished envelopes in the checkpoint's
//! books (the journal's own).
//!
//! **After a crash** the unfinished envelopes are offered ([`Session::recovered_strokes`]), never
//! applied silently (D66: Restore or Discard). [`Session::restore_stroke`] re-applies one through
//! `brush.stroke`'s route (the samples conditioned by the same Hand in one batch, staged with the
//! same code) with its own ids and seed, so the map is the one an uninterrupted run gives; it
//! commits as the transaction it was sealed as, which settles the envelope exactly once.
//! [`Session::discard_stroke`] appends its tombstone. An envelope this version cannot read, or
//! whose versions, brush or pack no longer match, is kept and reported with the reason
//! ([`RecoveredStroke::mismatch`]); it can only be discarded.
//!
//! A whole `brush.stroke` request (the CLI, MCP, an agent's batch) is sealed on arrival: its
//! envelope is journalled at its admission, under its invocation, and restored as that invocation;
//! a retry of a request whose stroke waits to be restored is refused with the reason.
//!
//! **Tombstones are owed until durable.** A withdrawal or failure whose tombstone the disk refused
//! is kept and written again once the writer restarts; until then the map says it is not saved,
//! and a close keeps the recovery folder, as it does while recovered strokes wait for a decision.
//!
//! [`StrokeSession::seal`]: crate::StrokeSession::seal

use std::sync::Arc;

use fantasymapcraft_base::blake3;
use fantasymapcraft_base::{Arg, Explain, IdAllocator, Message, Sample, TxId};
use fantasymapcraft_brush_model::{BrushRef, Recipe};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_format::{Build, RecoveryTarget, StrokeRecovery};
use fantasymapcraft_journal as journal;
use fantasymapcraft_pack::{BrushRefusal, Pack, PackKey, resolve_brush_source, resolve_brush_sources};

use super::super::{Admitted, Phase, Request, Session};
use super::apart::{Owed, not_kept};
use super::{Journal, NEEDS, app_kind, journal_detail, journal_id, journal_tx, not_saved};
use crate::error::{ToolError, echo};
use crate::ledger::InvocationKey;
use crate::stroke::{Eval, StrokeJob, StrokeStart, StrokeTarget, condition};
use crate::tx::Authority;

/// What a restored stroke's outcome says.
pub const RESTORED: &str = "Restored a stroke that was drawn before the editor stopped.";

/// A stroke a recovery found sealed and unfinished: offered with Restore or Discard (D66), never
/// applied silently.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveredStroke {
    /// The transaction it was sealed as, in the process that wrote it: what
    /// [`Session::restore_stroke`] and [`Session::discard_stroke`] take.
    pub tx: TxId,
    /// Its envelope, when this version can read it.
    pub envelope: Option<StrokeRecovery>,
    /// Why it cannot be restored as it was drawn (an envelope this version cannot read, other
    /// algorithm versions, a brush or pack not loaded or changed since): it is kept, and can only
    /// be discarded. `None` when it can be restored.
    pub mismatch: Option<Message>,
}

/// The recipe `brush` names in `packs` beside the map's `pinned` packs, and the pack it comes from
/// (`pack::resolve_brush_source`, as every consumer finds a brush), or why it is refused.
fn source<'a>(packs: &'a [Arc<Pack>], pinned: &[PackKey], brush: &BrushRef) -> Result<(&'a Recipe, &'a Pack), BrushRefusal> {
    resolve_brush_source(pinned, packs, brush)
}

/// BLAKE3 of a recipe's stored form: what a recovered stroke's recipe must still be.
fn recipe_hash(recipe: &Recipe) -> Result<[u8; 32], ToolError> {
    let bytes = serde_json::to_vec(recipe).map_err(|_| ToolError::internal("A brush recipe did not encode."))?;
    Ok(blake3::hash(&bytes))
}

/// Why `envelope` cannot be re-applied by this build with `packs` beside the map's `pinned` packs,
/// if it cannot.
fn mismatch(envelope: &StrokeRecovery, packs: &[Arc<Pack>], pinned: &[PackKey]) -> Option<Message> {
    if envelope.hand_version != fantasymapcraft_stroke::HAND_VERSION || envelope.algorithm_version != fantasymapcraft_brush::ALGORITHM_VERSION {
        return Some(Message::new("This stroke was drawn by another version of the brush engine, so it would not come back as it was drawn."));
    }
    let brush = || Arg::Literal(format!("{} {}", envelope.brush.id.as_str(), envelope.brush.version));
    // Any of today's candidates (all byte-equal) may be the pack it was drawn from: one added since
    // with the same brush file, whose key is less, does not make it another brush.
    let (recipe, sources) = match resolve_brush_sources(pinned, packs, &envelope.brush) {
        Ok(found) => found,
        Err(BrushRefusal::Missing { .. }) => {
            return Some(Message::new("The brush {brush} this stroke was drawn with is not loaded.").with("brush", brush()));
        }
        Err(conflict) => return Some(conflict.message()),
    };
    if recipe_hash(recipe).ok() != Some(envelope.recipe_hash) || !sources.iter().any(|pack| pack.content_hash() == envelope.pack_hash) {
        return Some(
            Message::new("The brush {brush} has changed since this stroke was drawn, so it would not come back as it was drawn.").with("brush", brush()),
        );
    }
    None
}

/// A withdrawal or failure of a sealed input whose tombstone is not durable yet: the transaction
/// the input was sealed as, and the failure's reason (none for a withdrawal).
#[derive(Debug)]
pub(super) struct Ending {
    pub(super) tx: journal::TxId,
    pub(super) reason: Option<Vec<u8>>,
}

/// Writes the owed tombstones, in order, each synced, and forgets each once it is durable or no
/// longer owed (its input settled, or, after a restart, never made durable). Stops at a fenced
/// writer: what is left is retried after the writer restarts. Nothing with writes apart, whose
/// tombstones wait with the rest (`apart`).
pub(super) fn flush_endings(j: &mut Journal) {
    if j.apart.is_on() {
        return;
    }
    let mut i = 0;
    while let Some(ending) = j.endings.get(i) {
        if j.writer.fenced().is_some() {
            return;
        }
        let tx = ending.tx;
        if j.writer.books().inputs().get(tx).is_none() {
            j.endings.remove(i);
            continue;
        }
        let appended = match &ending.reason {
            None => j.writer.withdraw(tx),
            Some(reason) => j.writer.fail(tx, reason.clone()),
        };
        match appended.and_then(|_| j.writer.commit()) {
            Ok(_) => {
                j.endings.remove(i);
            }
            // A failed commit fences the writer (the loop ends); a refused append keeps it owed.
            Err(_) => i += 1,
        }
    }
}

fn not_offered(tx: TxId) -> ToolError {
    ToolError::Failed(Message::new("No stroke {tx} is waiting to be restored or discarded.").with("tx", Arg::Literal(format!("t{}", tx.get()))))
}

impl Session {
    /// The recovery envelope of pending stroke `tx`, begun with `start`, drawn at `draw_scale`
    /// with `samples` (and `default_scale` for samples sent without a scale).
    fn envelope(&self, tx: TxId, start: &StrokeStart, draw_scale: f64, default_scale: Option<f64>, samples: Vec<Sample>) -> Result<StrokeRecovery, ToolError> {
        let p = self.pending.iter().find(|p| p.input.tx == tx).ok_or(ToolError::NotPending { tx: tx.get() })?;
        let (recipe, pack) = source(&self.packs, &self.pinned_packs(), &start.brush).map_err(|why| ToolError::Failed(why.message()))?;
        let seed = start.seed.or(p.result.seed).ok_or(ToolError::internal("A sealed stroke has no seed."))?;
        let target = match start.target {
            StrokeTarget::Object(id) => RecoveryTarget::Object(id),
            StrokeTarget::Through(id) => RecoveryTarget::Through(id),
            StrokeTarget::Within(id) => RecoveryTarget::Within(id),
            StrokeTarget::New { kind, core, layer } => RecoveryTarget::New { kind, core, layer },
        };
        let reserved = p.input.reserved.and_then(|(first, end)| Some((fantasymapcraft_base::ObjectId::from_raw(first)?, end)));
        Ok(StrokeRecovery {
            tx,
            invocation: p.invocation.as_ref().map(|k| k.id.clone()),
            target,
            reserved,
            mode: start.mode,
            brush: start.brush.clone(),
            device: start.device,
            seed,
            roughness: start.roughness,
            recipe_hash: recipe_hash(recipe)?,
            pack_hash: pack.content_hash(),
            hand_version: fantasymapcraft_stroke::HAND_VERSION,
            algorithm_version: fantasymapcraft_brush::ALGORITHM_VERSION,
            default_scale,
            draw_scale,
            samples,
        })
    }

    /// Journals pending stroke `tx`'s envelope (`envelope`'s result) as its sealed input, with its
    /// invocation, synced. What to warn about when it could not be kept (the stroke still commits
    /// as usual).
    fn seal_envelope(&mut self, tx: TxId, envelope: Result<StrokeRecovery, ToolError>) -> Option<Message> {
        let warn = |why: String| Some(not_kept(&why));
        let within = envelope.as_ref().is_ok_and(|e| matches!(e.target, RecoveryTarget::Within(_)));
        // What an older program must not go on from.
        let needs = match within.then(|| app_kind(NEEDS)).transpose() {
            Ok(kind) => kind,
            Err(e) => return warn(e.to_string()),
        };
        let bytes = match envelope.and_then(|e| e.encode(Build::CURRENT).map_err(|e| ToolError::from_explain(&e))) {
            Ok(bytes) => bytes,
            Err(e) => return warn(e.to_string()),
        };
        let key = match self.pending.iter().find(|p| p.input.tx == tx).and_then(|p| p.invocation.as_ref()) {
            None => None,
            Some(k) => match journal_id(&k.id) {
                Ok(id) => Some(journal::InvocationKey { id, fingerprint: k.fingerprint.to_vec() }),
                Err(e) => return warn(e.to_string()),
            },
        };
        let j = self.journal.0.as_mut()?;
        let jtx = journal_tx(tx)?;
        // With writes apart it waits, and is written after the restart.
        if let (Some(e), false) = (j.writer.fenced(), j.apart.is_on()) {
            return warn(journal_detail(e));
        }
        // From here its tombstone, if it ends uncommitted, is owed: a seal whose commit failed is
        // in doubt until the writer restarts, and may turn out durable.
        j.sealing.insert(jtx);
        // A failed commit fences the writer: the map then says it is not saved, and the next
        // commit or resolve restarts the writer (`rotate_if_due`, `resolve`).
        self.measured = false;
        j.put(Owed::seal(jtx, key, bytes, needs), 0).err().and_then(|e| warn(journal_detail(&e)))
    }

    /// Journals sealed stroke `tx`'s recovery envelope, with the samples its Hand was fed, as its
    /// sealed input, synced (see the [module](self) docs). Nothing without a recovery folder; what
    /// to warn about when it could not be kept.
    pub(crate) fn journal_seal(&mut self, tx: TxId, samples: &[Sample]) -> Option<Message> {
        if !self.journal.is_attached() {
            return None;
        }
        self.in_phase(Phase::Seal, |s| s.journal_sealed(tx, samples))
    }

    fn journal_sealed(&mut self, tx: TxId, samples: &[Sample]) -> Option<Message> {
        let job = self.pending.iter().find(|p| p.input.tx == tx).and_then(|p| p.input.stroke.as_deref());
        let envelope = match job.and_then(|j| Some((j.start.clone(), j.sealed.as_ref()?.draw_scale))) {
            Some((start, draw_scale)) => self.envelope(tx, &start, draw_scale, None, samples.to_vec()),
            None => Err(ToolError::internal("A stroke's envelope was asked of an edit that is not a sealed stroke.")),
        };
        self.seal_envelope(tx, envelope)
    }

    /// A whole `brush.stroke` request was just admitted (sealed on arrival: the CLI's, MCP's and an
    /// agent's route): its envelope is journalled as [`Session::journal_seal`] journals a drawn
    /// stroke's, under its invocation, and a warning, if it could not be, joins its outcome.
    pub(crate) fn journal_request(&mut self, tx: TxId) {
        if !self.journal.is_attached() {
            return;
        }
        let Some(p) = self.pending.iter().find(|p| p.input.tx == tx) else { return };
        if p.input.stroke.is_some() || p.input.spec.id != crate::tools::brush::STROKE {
            return;
        }
        let envelope = crate::tools::brush::recovery_input(&p.input.params).and_then(|(start, samples, default_scale)| {
            let draw_scale = samples.first().map(|s| s.scale).ok_or(crate::invalid!("input.samples", "must hold at least one sample"))?;
            self.envelope(tx, &start, draw_scale, default_scale, samples)
        });
        if let Some(warning) = self.seal_envelope(tx, envelope)
            && let Some(p) = self.pending.iter_mut().find(|p| p.input.tx == tx)
        {
            p.result.notices.push(warning);
        }
    }

    /// Transaction `tx` left the sequence without committing (withdrawn, or failed with
    /// `failure`): if its sealed input may be durable, its tombstone is owed. It is kept, with the
    /// transaction the input was sealed as (a restored stroke's is its own), until it is durable:
    /// written and synced here, or, when the disk refuses, retried once the writer restarts
    /// (`rotate_if_due`, `resolve`); meanwhile [`Session::save_state`] says it is not saved, and a
    /// close keeps the recovery folder.
    pub(crate) fn input_ended(&mut self, tx: TxId, failure: Option<&ToolError>) {
        let Some(j) = self.journal.0.as_mut() else { return };
        let Some(jtx) = j.restored.remove(&tx).or_else(|| journal_tx(tx)) else { return };
        let sealed = j.sealing.remove(&jtx) || j.writer.books().inputs().get(jtx).is_some();
        // A seal still waiting (`apart`) never reached the journal: nothing is owed.
        if !sealed || j.apart.unseal(jtx) {
            return;
        }
        let reason = failure.map(|e| {
            let mut reason = e.to_string();
            let mut cut = reason.len().min(journal::ledger::MAX_REASON);
            while !reason.is_char_boundary(cut) {
                cut -= 1;
            }
            reason.truncate(cut);
            reason.into_bytes()
        });
        let ending = Ending { tx: jtx, reason };
        if j.apart.is_on() {
            // Never refused: it only joins the list.
            let _ = j.put(Owed::Ending(ending), 0);
        } else {
            j.endings.push(ending);
            flush_endings(j);
        }
    }

    /// The strokes whose withdrawal or failure is not durable yet: the disk refused its record,
    /// which is written again once the writer restarts ([`Session::resolve`]). Until then a crash
    /// offers them again, and [`Session::close`] is refused. Each is the transaction it was sealed
    /// as (as [`Session::recovered_strokes`] names it).
    pub fn undurable_decisions(&self) -> Vec<TxId> {
        self.journal.0.as_ref().map_or_else(Vec::new, |j| j.refused_endings().filter_map(|e| TxId::new(e.tx.get())).collect())
    }

    /// The transaction `tx` was sealed as on disk: a restored stroke's original transaction,
    /// else its own. Resolved before it ends, while the restored mapping still stands.
    pub(crate) fn sealed_as(&self, tx: TxId) -> Option<journal::TxId> {
        let j = self.journal.0.as_ref()?;
        match j.restored.get(&tx) {
            Some(sealed) => Some(*sealed),
            None => journal_tx(tx),
        }
    }

    /// Whether the tombstone for the input sealed as `sealed` is still owed to the disk
    /// ([`Session::undurable_decisions`]).
    pub(crate) fn ending_owed(&self, sealed: journal::TxId) -> bool {
        self.journal.0.as_ref().is_some_and(|j| j.refused_endings().any(|e| e.tx == sealed))
    }

    /// The strokes the recovery folder holds sealed and unfinished, in the order they were sealed,
    /// each with why it cannot be restored, if it cannot (with the packs loaded now): what a
    /// recovery offers (D66, Restore or Discard). Empty without a recovery folder. Only strokes no
    /// live transaction of this session owns are listed: not one pending here (sealed, perhaps
    /// waiting behind a stroke still being drawn, or committing), not one being restored, and not
    /// one whose withdrawal or failure is owed to the disk ([`Session::undurable_decisions`]).
    /// [`Session::restore_stroke`] and [`Session::discard_stroke`] take only what is listed, so a
    /// live stroke is never painted twice or discarded under its own commit.
    pub fn recovered_strokes(&self) -> Vec<RecoveredStroke> {
        let Some(j) = self.journal.0.as_ref() else { return Vec::new() };
        let pinned = self.pinned_packs();
        let live: std::collections::BTreeSet<journal::TxId> = j
            .restored
            .values()
            .copied()
            // Sealed by this session and not ended: pending, committing or in doubt.
            .chain(j.sealing.iter().copied())
            .chain(j.undurable_endings().map(|e| e.tx))
            .collect();
        let mut out: Vec<(journal::Seq, RecoveredStroke)> = j
            .writer
            .books()
            .inputs()
            .unfinished()
            .filter(|input| !live.contains(&input.tx))
            .filter_map(|input| {
                let tx = TxId::new(input.tx.get())?;
                let stroke = match StrokeRecovery::decode(&input.input, Build::CURRENT) {
                    Ok(envelope) if envelope.tx == tx => {
                        let mismatch = mismatch(&envelope, &self.packs, &pinned);
                        RecoveredStroke { tx, envelope: Some(envelope), mismatch }
                    }
                    Ok(_) => RecoveredStroke { tx, envelope: None, mismatch: Some(Message::new("This stroke's recovery record is not its own.")) },
                    Err(e) => RecoveredStroke {
                        tx,
                        envelope: None,
                        mismatch: Some(
                            Message::new("This stroke's recovery record cannot be read by this version: {reason}")
                                .with("reason", Arg::Literal(echo(&e.to_string()))),
                        ),
                    },
                };
                Some((input.sealed, stroke))
            })
            .collect();
        out.sort_by_key(|(sealed, _)| *sealed);
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// Restores recovered stroke `tx` (D66 "Restore"): re-applied through `brush.stroke`'s route
    /// (its samples conditioned by the same Hand, staged with the same code) with the ids reserved
    /// for it and its resolved seed, admitted as a new sealed transaction behind whatever is
    /// pending, and committed in admission order as the transaction it was sealed as. Once edits
    /// written or pending before it have taken ids past those, a recovery could not give them
    /// again: it takes new ids, journalled with the alias to what it makes before this returns
    /// ([`Rekeys`](super::Rekeys)), so strokes sealed onto it or onto what it was drawn to make
    /// find it after any crash. Refused, nothing changed and the stroke still offered, when it is
    /// not offered, when it does not match this build or its packs
    /// ([`RecoveredStroke::mismatch`]), when it no longer applies (its target is gone), or when its
    /// new ids could not be journalled ([`ToolError::NotSaved`]).
    pub fn restore_stroke(&mut self, tx: TxId, authority: &Authority) -> Result<Admitted, ToolError> {
        let offered = self.recovered_strokes().into_iter().find(|s| s.tx == tx).ok_or_else(|| not_offered(tx))?;
        if let Some(why) = offered.mismatch {
            return Err(ToolError::Failed(why));
        }
        let envelope = offered.envelope.ok_or_else(|| not_offered(tx))?;
        let jtx = journal_tx(tx).ok_or_else(|| not_offered(tx))?;
        let rekeys = self.journal.0.as_ref().map(|j| j.rekeys.clone()).unwrap_or_default();
        let target = match envelope.target {
            RecoveryTarget::Object(id) => StrokeTarget::Object(rekeys.resolve(id)),
            RecoveryTarget::Through(id) => StrokeTarget::Through(rekeys.resolve(id)),
            RecoveryTarget::Within(id) => StrokeTarget::Within(rekeys.resolve(id)),
            RecoveryTarget::New { kind, core, layer } => StrokeTarget::New { kind, core, layer },
        };
        let start = StrokeStart {
            target,
            brush: envelope.brush.clone(),
            mode: envelope.mode,
            device: envelope.device,
            seed: Some(envelope.seed),
            roughness: envelope.roughness,
        };
        let limits = self.view().0.ok_or(ToolError::NoMap)?.meta().limits;
        let recipe = self.brush_recipe(&start.brush)?.clone();
        let sealed = condition(&recipe, start.device, &envelope.samples, limits)?;
        let params = crate::tools::brush::start_params(&start);
        let job = StrokeJob { start, sealed: Some(sealed), notices: vec![Message::new(RESTORED)], eval: Eval::Inline };
        // The ids it reserves (its envelope's, or the ones a restore before a crash gave it), which
        // a recovery keeps free (`recover`), while a recovery can still give them: past every id
        // the groups written since the checkpoint and the transactions committing before it
        // reserve. Otherwise it takes new ids, like any edit.
        let current = rekeys.reserved.get(&jtx).and_then(|(first, end)| Some((fantasymapcraft_base::ObjectId::from_raw(*first)?, *end))).or(envelope.reserved);
        let passed = self.journal.0.as_ref().map_or(0, |j| j.replay_floor);
        let passed = self.pending.iter().filter_map(|p| p.input.ids_end()).fold(passed, u64::max);
        let reserved = current.filter(|(first, _)| first.raw() >= passed);
        let kept = reserved.map(|(first, _)| {
            let mut at = IdAllocator::new();
            at.raise_floor(first.raw());
            std::mem::replace(&mut self.bk.ids, at)
        });
        let spec = crate::tools::brush::stroke_spec();
        let cancel = CancelToken::new();
        // A request's stroke commits as that request (the journal sealed it for it), so a retry of
        // it gets this outcome.
        let invocation = self.journal.0.as_ref().and_then(|j| j.writer.books().inputs().get(jtx)).and_then(|i| i.invocation.as_ref()).and_then(|k| {
            let id = fantasymapcraft_base::InvocationId::new(String::from_utf8(k.id.as_bytes().to_vec()).ok()?)?;
            Some(InvocationKey { id, fingerprint: k.fingerprint.as_slice().try_into().ok()? })
        });
        let request = Request { authority, invocation, cancel: &cancel, progress: &NoProgress };
        let admitted = self.admit(&spec, params, None, Some(Box::new(job)), request);
        if let Some(mut ids) = kept {
            ids.raise_floor(self.bk.ids.floor());
            self.bk.ids = ids;
        }
        let admitted = admitted?;
        if let (Some((first, _)), None) = (current, reserved) {
            // New ids: journalled, with the alias from the object it was to make, before anything
            // can be sealed onto it; if they cannot be, the restore is withdrawn (it is not yet
            // restoring `jtx`, so no tombstone is written) and the stroke stays offered.
            let new = self.pending.iter().find(|p| p.input.tx == admitted.tx).and_then(|p| p.input.reserved);
            let made = admitted.value["ids"]["object"].as_u64().and_then(fantasymapcraft_base::ObjectId::from_raw);
            let alias = matches!(envelope.target, RecoveryTarget::New { .. }).then_some(made.map(|m| (first, m))).flatten();
            let written = match (new, self.journal.0.as_mut()) {
                (Some(new), Some(j)) => j.write_rekeyed(jtx, new, alias),
                _ => Err(ToolError::internal("A restored stroke's new ids could not be found.")),
            };
            if let Err(e) = written {
                let _ = self.withdraw(admitted.tx);
                return Err(e);
            }
        }
        if let Some(j) = self.journal.0.as_mut() {
            j.restored.insert(admitted.tx, jtx);
        }
        Ok(admitted)
    }

    /// Discards recovered stroke `tx` (D66 "Discard"): its tombstone is appended and synced, and it
    /// is never offered again (`true`). Refused when it is not offered, and when the tombstone could
    /// not be written ([`ToolError::NotSaved`]; it may be offered again). With writes apart the
    /// tombstone only joins what waits (`false`): this session offers the stroke no more, but a
    /// crash before the write that takes it ([`Session::take_write`]) is given back may offer it
    /// again; until then [`Session::save_state`] says `Saving`.
    pub fn discard_stroke(&mut self, tx: TxId) -> Result<bool, ToolError> {
        if !self.recovered_strokes().iter().any(|s| s.tx == tx) {
            return Err(not_offered(tx));
        }
        let jtx = journal_tx(tx).ok_or_else(|| not_offered(tx))?;
        let j = self.journal.0.as_mut().ok_or_else(|| not_offered(tx))?;
        j.put(Owed::Ending(Ending { tx: jtx, reason: None }), 0).map_err(|e| not_saved(&e))?;
        Ok(!j.apart.is_on())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::{ObjectId, Seed, Tool};
    use fantasymapcraft_brush_model::{BrushId, Device, Mode};

    /// An envelope of the development pack's `solid-rough` as this build draws it.
    fn drawn(packs: &[Arc<Pack>]) -> StrokeRecovery {
        let brush = BrushRef { id: BrushId::new("solid-rough").unwrap(), version: 1 };
        let (recipe, pack) = source(packs, &[], &brush).unwrap();
        let sample = Sample { t_ms: 0.0, x: 1.0, y: 1.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Pen };
        StrokeRecovery {
            tx: TxId::new(3).unwrap(),
            invocation: None,
            target: RecoveryTarget::Object(ObjectId::from_raw(2).unwrap()),
            reserved: None,
            mode: Mode::Add,
            brush,
            device: Device::Pen,
            seed: Seed(1),
            roughness: None,
            recipe_hash: recipe_hash(recipe).unwrap(),
            pack_hash: pack.content_hash(),
            hand_version: fantasymapcraft_stroke::HAND_VERSION,
            algorithm_version: fantasymapcraft_brush::ALGORITHM_VERSION,
            default_scale: None,
            draw_scale: 1.0,
            samples: vec![sample],
        }
    }

    /// A recovered stroke is restorable only as it was drawn: another Hand or `brush` version, a
    /// changed recipe or a changed pack each make it a mismatch (kept, refused by Restore).
    #[test]
    fn other_versions_a_changed_recipe_or_a_changed_pack_are_mismatches() {
        let packs = vec![Arc::new(crate::looks::development_pack().unwrap())];
        assert_eq!(mismatch(&drawn(&packs), &packs, &[]), None, "as drawn");
        let changes: [fn(&mut StrokeRecovery); 4] =
            [|e| e.hand_version += 1, |e| e.algorithm_version += 1, |e| e.recipe_hash[0] ^= 1, |e| e.pack_hash[31] ^= 1];
        for change in changes {
            let mut envelope = drawn(&packs);
            change(&mut envelope);
            assert!(mismatch(&envelope, &packs, &[]).is_some(), "{envelope:?}");
        }
    }
}
