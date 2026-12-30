//! Settling a land stack (P1b-O6, CONCEPT B.5, D22): the oldest entries folded into the base, as
//! base runs that keep their owners' look.
//!
//! **The new base is the prefix fold.** `settle(obj, N)` makes the base the stored outline after the
//! first `N` operations, as the replay of a deep edit computes it ([`crate::deep_edit`]): the base
//! and `e_1 … e_N` folded in order by the stack rule, later entries ignored. Under D124 every later
//! edit is an exact ordered replay from the base or a prefix checkpoint, so an append, a deletion
//! or a replacement after settling gives, bit for bit in geometry, what it gives without settling:
//! the fold of `e_(N+1) …` over the new base is the fold over the old base from step `N` on. The
//! stack rule never orders by owner, so renaming owners commutes with it, and B.5's invariant 2
//! (same topology, the same owners per run, boundaries within two quanta) holds exactly.
//!
//! **Base runs.** One run per settled entry that owns coast in the new base, hidden coast included
//! (the runs come from the new base's owners, not the stored outline's), with **the entry's id**:
//! ids are unique across entries and runs, and a settled entry leaves the stack. The run's
//! parameter is the entry's own body boundary, so every span keeps its segment and interval and only
//! its owner changes, `Entry(e)` to `BaseRun(e)`: that is the provenance (B.5: the entry, source
//! segment and interval each span came from). A run carries its entry's brush, seed and overrides,
//! [`SettledRun`] (the ribbon's draw scale, the body's segment count) and the edge program's
//! channels: a rough brush's edge reads one input along a run, its roughness (a `Roughness` map is
//! refused on a region), written as a `Roughness` channel of two samples. [`crate::edge_styles`]
//! gives such a run its entry's edge. Old runs that own nothing in the new base are dropped: the
//! settled entries covered their coast for good. An old run made otherwise than by settling (its
//! spans name the old base outline's edges) keeps that source's bound across the settle, as a
//! [`SettledRun`] with no draw scale (smooth, as before) and the old outline's edge count.
//!
//! **The settle-time check (B.5.3), a heuristic guard.** A candidate `N` is refused when a piece of the stored outline
//! that a settled entry owns is not coast of the new base: no piece of the base owned by that entry
//! and segment lies within [`SLIVER_TOLERANCE`] of its two ends and its middle. After settling the
//! base would own coast it does not have (B.4: an edge with `top` 0 on both sides is the base's).
//! A fold never fails it: a settled entry's pieces of the stored outline are kept pieces of its base
//! edges, each later cut moving a kept piece by under a quantum. An outline stored otherwise than
//! its stack folds can (another version of the body code, a hand-made file): there it is a sliver
//! at the scale of the quantum between the stored coast and the base's. The next smaller candidate
//! is then tried, at most [`SETTLE_TRIES`] in all, and each refusal is reported. Three points per
//! piece are checked, not its whole length: a piece bridging a gap between base pieces near those
//! points passes, and topology is not checked. The guard refuses visible disagreement only; the
//! prefix fold, not the guard, is what makes later edits equal to the stack never settled. Its scan
//! is near-linear (each segment's base pieces indexed by where they lie along it), counted
//! ([`Settled::checked`]), and asks `progress` between candidates and every [`CHECK_STRIDE`]
//! pieces, so it can be cancelled.
//!
//! **What does not change.** The stored outline's vertices, bit for bit (renamed owners only:
//! `Outline::with_owners`), every span of an entry not settled and of an old run, the entries above
//! `N`. Undo is the host's: the object before is the undo (T4).
//!
//! **Across a settle** (O5's keys, checkpoints and addresses): stack keys chain from the base's key,
//! which hashes its region and spans, so no checkpoint of the old stack is used over the new base;
//! [`Settled::checkpoints`] is a new set over it. An address `(Entry(e), s, t)` becomes
//! `(BaseRun(e), s, t)` with its stamp ([`Settled::address`]): the same body, segment and
//! parameter. A settled run is never deleted or replaced by a deep edit (D22).
//!
//! **When** ([`settle_advice`]): nothing below [`SETTLE_WARNING_DEPTH`] entries; from there a
//! warning with "Settle all but the latest 64"; at the stack's budget (`MAX_ENTRIES`, 4,096)
//! automatically, all but the latest [`SETTLE_KEEP`], announced ([`Settled::announcement`]).
//!
//! **Cost.** The fold from the best checkpoint at or below the lowest candidate (one whole-ring
//! application per step, as a deep edit's), then per candidate one index of the base's pieces by
//! owner, segment and place along it, and three searches per settled span of the stored outline
//! (`O(n log n)`), and the renaming
//! (linear). The candidates' outlines share chunks.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Explain, Limits, Message, ObjectId};
use fantasymapcraft_brush_model::painted::MAX_ENTRIES;
use fantasymapcraft_brush_model::recipe::EdgeTerm;
use fantasymapcraft_brush_model::{Base, BaseRun, BaseRunContent, BrushModelError, BrushRef, Entry, EntryContent, Outline, Owner, Painted, Recipe, SettledRun};
use fantasymapcraft_geom::GridPoint;

use crate::address::CoastAddress;
use crate::replay::{Checkpoint, Checkpoints, Flow, Fold, Folded, OpKey, Progress, ReplayError, ReplayWork, SettleOps, StackOp, replay};
use crate::stack::SNAP_TOLERANCES;

/// The most candidates one settle tries: `N`, then each smaller prefix, down to `N − 15`.
pub const SETTLE_TRIES: usize = 16;

/// How far, in quanta, a settled entry's piece of the stored outline may lie from that entry's
/// coast in the new base: the stack rule's widest snap tolerance, its own measure of "came from
/// that source" ([`SNAP_TOLERANCES`]).
pub const SLIVER_TOLERANCE: f64 = SNAP_TOLERANCES[SNAP_TOLERANCES.len() - 1] as f64;

/// From this many entries a stack warns that it is deep, with "Settle all but the latest 64".
pub const SETTLE_WARNING_DEPTH: usize = 256;

/// The entries a suggested or automatic settle leaves in the stack.
pub const SETTLE_KEEP: usize = 64;

/// What a stack of a given depth calls for (D22: settling is automatic only at the budget).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettleAdvice {
    /// Nothing.
    None,
    /// The depth warning: settling the oldest `settle` entries is offered.
    Warn { settle: usize },
    /// The stack is at its budget: the oldest `settle` entries are settled before the next one, and
    /// that is announced.
    Automatic { settle: usize },
}

/// What a stack of `entries` entries calls for.
pub fn settle_advice(entries: usize) -> SettleAdvice {
    let settle = entries.saturating_sub(SETTLE_KEEP);
    if entries as u64 >= MAX_ENTRIES {
        SettleAdvice::Automatic { settle }
    } else if entries >= SETTLE_WARNING_DEPTH {
        SettleAdvice::Warn { settle }
    } else {
        SettleAdvice::None
    }
}

impl SettleAdvice {
    /// What a person is told, if anything.
    pub fn message(&self) -> Option<Message> {
        match *self {
            SettleAdvice::None => None,
            SettleAdvice::Warn { .. } => Some(Message::new(
                "This coast is built from many strokes, so editing the oldest ones gets slower. Settling the older strokes keeps their look and makes edits quick again.",
            )),
            SettleAdvice::Automatic { settle } => Some(Message::plural(
                "This coast reached its stroke limit, so its oldest stroke will be settled: its edge keeps its look, and Undo brings it back.",
                "This coast reached its stroke limit, so its oldest {n} strokes will be settled: their edges keep their look, and Undo brings them back.",
                settle as u64,
            )),
        }
    }

    /// The action offered with the warning.
    pub fn action(&self) -> Option<Message> {
        match self {
            SettleAdvice::Warn { .. } => Some(Message::new("Settle all but the latest 64")),
            _ => None,
        }
    }
}

/// A candidate prefix the settle-time check refused: a piece of the stored outline its entry owns
/// that is not coast of the base it would make.
#[derive(Clone, Debug, PartialEq)]
pub struct SettleRefusal {
    /// The prefix refused.
    pub len: usize,
    /// The settled entry owning the piece.
    pub entry: ObjectId,
    /// The piece of the stored outline.
    pub piece: [GridPoint; 2],
    /// How far its farthest checked point lies from that entry's coast of the same segment in the
    /// base, in quanta (infinite when the base has none near that place along the segment).
    pub distance: f64,
}

/// Why nothing was settled. The object and the checkpoints are as they were.
#[derive(Clone, Debug, PartialEq)]
pub enum SettleError {
    /// A prefix of no entry, or longer than the stack.
    NoPrefix { len: usize, entries: usize },
    /// The operations are not the object's entries, one each in order.
    NotTheStack { index: usize },
    /// The fold refused an operation (its index), or was cancelled after `step` operations.
    Replay(ReplayError),
    /// Every candidate was refused by the settle-time check.
    Refused(Vec<SettleRefusal>),
    /// The settled object does not read back (a limit of `brush-model`, such as the runs a base holds).
    Invalid(BrushModelError),
}

impl Explain for SettleError {
    fn message(&self) -> Message {
        match self {
            SettleError::NoPrefix { .. } => Message::new("There are no older strokes to settle."),
            SettleError::NotTheStack { .. } => Message::new("The strokes to settle are not this coast's strokes."),
            SettleError::Replay(ReplayError::Refused { error, .. }) => error.message(),
            SettleError::Replay(ReplayError::Cancelled { .. }) => Message::new("Settling was cancelled; nothing changed."),
            SettleError::Replay(ReplayError::NoEntry { .. } | ReplayError::NoStart { .. }) => {
                Message::new("The strokes to settle are not this coast's strokes.")
            }
            SettleError::Refused(r) => Message::plural(
                "The older strokes could not be settled: where {n} stroke owns the coast, it is not where its stroke would put it. Nothing changed.",
                "The older strokes could not be settled: where {n} strokes own the coast, it is not where their strokes would put it. Nothing changed.",
                r.iter().map(|r| r.entry).collect::<BTreeSet<_>>().len() as u64,
            ),
            SettleError::Invalid(e) => e.message(),
        }
    }
}

/// The result of [`settle`].
#[derive(Clone, Debug)]
pub struct Settled {
    /// The object after settling: the new base, the entries above it, the stored outline with the
    /// settled owners renamed.
    pub painted: Painted,
    /// The entries settled (the prefix's length).
    pub settled: usize,
    /// The larger candidates refused first, largest first (B.5.3: reported).
    pub refused: Vec<SettleRefusal>,
    /// A new checkpoint set over the new base, for the host to keep in place of the old one.
    pub checkpoints: Checkpoints,
    /// What the fold did.
    pub work: ReplayWork,
    /// What the settle-time check read, over every candidate: the pieces indexed, the searches'
    /// steps and the pieces looked at (a deterministic count; near-linear in the settled coast).
    pub checked: u64,
    renamed: BTreeSet<ObjectId>,
}

impl Settled {
    /// `addr` across the settle: an address on a settled entry is the same point of its run.
    pub fn address(&self, addr: &CoastAddress) -> CoastAddress {
        match addr.owner {
            Owner::Entry(id) if self.renamed.contains(&id) => CoastAddress { owner: Owner::BaseRun(id), ..*addr },
            _ => *addr,
        }
    }

    /// Whether `id` was an entry settled here.
    pub fn was_settled(&self, id: ObjectId) -> bool {
        self.renamed.contains(&id)
    }

    /// What a person is told (D22: settling is announced and can be undone).
    pub fn announcement(&self) -> Message {
        Message::plural(
            "{n} stroke was settled into the coast: its edge keeps its look, but it can no longer be edited on its own. Undo brings it back.",
            "{n} strokes were settled into the coast: their edges keep their look, but they can no longer be edited one by one. Undo brings them back.",
            self.settled as u64,
        )
    }
}

/// Settles the first `len` entries of `painted` into its base (see the [module](self) docs).
/// `ops` are its entries' stack operations, one each in order (as for a deep edit); `checkpoints`
/// its prefix checkpoints (a set over another base is not used); `recipe` gives brushes, for the
/// channels a run carries (a brush it does not give leaves a run without channels, drawn smooth as
/// its entry was). `progress` is told after each operation folded and may cancel.
///
/// Refused, changing nothing: a prefix of no entry or past the stack, operations that are not the
/// entries', an operation the stack rule refuses, a cancellation, every candidate refused by the
/// settle-time check, and an object that does not read back.
pub fn settle<'r>(
    painted: &Painted,
    ops: &[StackOp<'_>],
    len: usize,
    checkpoints: &Checkpoints,
    recipe: impl Fn(&BrushRef) -> Option<&'r Recipe>,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Settled, SettleError> {
    let entries = &painted.entries;
    if len == 0 || len > entries.len() {
        return Err(SettleError::NoPrefix { len, entries: entries.len() });
    }
    if ops.len() != entries.len() {
        return Err(SettleError::NotTheStack { index: ops.len().min(entries.len()) });
    }
    let keys: Vec<OpKey> = ops.iter().map(StackOp::key).collect();
    settle_keyed(painted, SettleOps { keys: &keys, ops }, len, checkpoints, recipe, limits, progress)
}

/// [`settle`] of a stack whose host keys its operations ([`OpKey`], D146 PR 3), given the
/// operations of at least the prefix to settle and their keys (those above it are not read).
///
/// Refused as [`settle`]; [`SettleError::NotTheStack`] also when fewer operations or keys are
/// given than the prefix holds.
pub fn settle_keyed<'r>(
    painted: &Painted,
    stack: SettleOps<'_>,
    len: usize,
    checkpoints: &Checkpoints,
    recipe: impl Fn(&BrushRef) -> Option<&'r Recipe>,
    limits: &Limits,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Settled, SettleError> {
    let SettleOps { keys, ops } = stack;
    let entries = &painted.entries;
    if len == 0 || len > entries.len() {
        return Err(SettleError::NoPrefix { len, entries: entries.len() });
    }
    if ops.len() < len || keys.len() < len {
        return Err(SettleError::NotTheStack { index: ops.len().min(keys.len()) });
    }
    if let Some(index) = ops.iter().zip(entries).position(|(op, e)| op.owner() != e.id()) {
        return Err(SettleError::NotTheStack { index });
    }
    let base = painted.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
    let lo = len.saturating_sub(SETTLE_TRIES - 1).max(1);
    let key0 = checkpoints.key_of(&base);
    let start = checkpoints.best_over(&key0, lo);
    let prefix = ops.get(..len).unwrap_or(ops);
    let prefix_keys = keys.get(..len).unwrap_or(keys);
    // The fold's last `held` (P1b-T3), so the progress told again during the check keeps charging it.
    let mut held = 0u64;
    let Folded { outline: top, work, made, .. } = replay(
        &base,
        Fold { keys: prefix_keys, from: 0, ops: prefix, keep_from: lo },
        start,
        key0,
        limits,
        &mut |p: Progress| {
            held = p.held;
            progress(p)
        },
        (None, u64::MAX),
    )
    .map_err(SettleError::Replay)?;
    // The prefix outline of every candidate: the fold's, or the checkpoint it started from.
    let mut at: BTreeMap<usize, Outline> = made.into_iter().filter(|c| c.len >= lo).map(|c| (c.len, c.outline)).collect();
    if let Some(Checkpoint { len: n, outline, .. }) = start.filter(|c| c.len >= lo && work.from == c.len) {
        at.entry(*n).or_insert_with(|| outline.clone());
    }
    at.insert(len, top);
    let mut refused = Vec::new();
    let mut checked = 0u64;
    // The fold's last progress, told again while the check runs, between candidates and inside it.
    let last = Progress { done: work.steps, total: work.steps, held };
    for n in (lo..=len).rev() {
        let Some(prefix) = at.get(&n) else { continue };
        if progress(last) == Flow::Cancel {
            return Err(SettleError::Replay(ReplayError::Cancelled { step: len }));
        }
        let settled: BTreeSet<ObjectId> = entries.iter().take(n).map(Entry::id).collect();
        let slivers = slivers(&painted.outline, prefix, &settled, n, last, &mut checked, progress)?;
        if !slivers.is_empty() {
            refused.extend(slivers);
            continue;
        }
        let done = settled_object(painted, ops, n, prefix, &settled, &recipe, limits)?;
        let checkpoints = Checkpoints::new(done.base.as_ref().map_or(&base, |b| &b.outline));
        return Ok(Settled { painted: done, settled: n, refused, checkpoints, work, checked, renamed: settled });
    }
    Err(SettleError::Refused(refused))
}

/// How many settled pieces the check reads between two calls of the caller's `progress` (each
/// call may cancel).
pub const CHECK_STRIDE: usize = 1024;

/// A piece of coast a settled entry owns: its source segment, its interval of it and its ends.
struct Owned {
    key: (ObjectId, u32),
    t: [f64; 2],
    a: GridPoint,
    b: GridPoint,
}

/// The pieces of `o` the `settled` entries own, `poll` asked after every [`CHECK_STRIDE`] spans
/// read (the outline is read whole, its other owners' spans too).
fn owned(o: &Outline, settled: &BTreeSet<ObjectId>, poll: &mut dyn FnMut() -> Result<(), SettleError>) -> Result<Vec<Owned>, SettleError> {
    let mut out = Vec::new();
    let mut read = 0usize;
    for ring in o.rings() {
        for (_, b, spans) in ring.edge_spans() {
            for (i, s) in spans.iter().enumerate() {
                read += 1;
                if read.is_multiple_of(CHECK_STRIDE) {
                    poll()?;
                }
                if let Owner::Entry(id) = s.interval.owner
                    && settled.contains(&id)
                {
                    let end = spans.get(i + 1).map_or(b, |n| n.from);
                    out.push(Owned { key: (id, s.interval.segment), t: s.interval.t, a: s.from, b: end });
                }
            }
        }
    }
    Ok(out)
}

/// `v` sorted by `before`, a bottom-up merge sort that asks `poll` after sorting each stretch of
/// [`CHECK_STRIDE`] items and after merging each [`CHECK_STRIDE`] items of a pass, so no stretch of
/// its work longer than that goes without a poll.
fn sort_polled<T: Clone>(
    mut v: Vec<T>,
    before: impl Fn(&T, &T) -> std::cmp::Ordering,
    poll: &mut dyn FnMut() -> Result<(), SettleError>,
) -> Result<Vec<T>, SettleError> {
    for chunk in v.chunks_mut(CHECK_STRIDE) {
        chunk.sort_by(&before);
        poll()?;
    }
    let mut width = CHECK_STRIDE;
    while width < v.len() {
        let mut out = Vec::with_capacity(v.len());
        for pair in v.chunks(2 * width) {
            let (left, right) = pair.split_at(width.min(pair.len()));
            let (mut i, mut j) = (0, 0);
            while i < left.len() || j < right.len() {
                let take_left = match (left.get(i), right.get(j)) {
                    (Some(a), Some(b)) => before(b, a) != std::cmp::Ordering::Less,
                    (Some(_), None) => true,
                    _ => false,
                };
                let next = if take_left { left.get(i) } else { right.get(j) };
                if take_left {
                    i += 1;
                } else {
                    j += 1;
                }
                out.extend(next.cloned());
                if out.len().is_multiple_of(CHECK_STRIDE) {
                    poll()?;
                }
            }
        }
        v = out;
        width = width.saturating_mul(2);
    }
    Ok(v)
}

/// A piece of the new base along its source segment: its widened interval `(lo, hi)` and its ends.
type Fragment = (f64, f64, GridPoint, GridPoint);

/// One source segment's pieces in the new base, by where they lie along it: each piece's interval
/// widened by [`SLIVER_TOLERANCE`] (as a part of the segment, from the piece's own length per unit
/// of interval), sorted by its low end, with the running highest high end, so the pieces near a
/// point of the segment are found by a binary search and a walk back over the pieces that still
/// reach it (one or two where the pieces do not overlap, as a fold's do not).
struct Fragments {
    /// By `lo`.
    pieces: Vec<Fragment>,
    /// The highest `hi` up to each piece.
    reach: Vec<f64>,
}

impl Fragments {
    /// From `pieces` sorted by `lo`.
    fn sorted(pieces: Vec<Fragment>) -> Self {
        let mut top = f64::NEG_INFINITY;
        let reach = pieces.iter().map(|p| {
            top = top.max(p.1);
            top
        });
        let reach = reach.collect();
        Self { pieces, reach }
    }

    /// The distance from `x` to the nearest piece whose widened interval holds `t` (infinite with
    /// none), counting each piece read and the search in `work`.
    fn nearest(&self, t: f64, x: [f64; 2], work: &mut u64) -> f64 {
        let mut i = self.pieces.partition_point(|p| p.0 <= t);
        *work = work.saturating_add(u64::from(usize::BITS - self.pieces.len().leading_zeros()).max(1));
        let mut best = f64::INFINITY;
        while i > 0 && self.reach.get(i - 1).is_some_and(|&r| r >= t) {
            i -= 1;
            if let Some(&(_, hi, a, b)) = self.pieces.get(i) {
                *work = work.saturating_add(1);
                if hi >= t {
                    best = best.min(distance(x, a, b));
                }
            }
        }
        best
    }
}

/// The pieces of `stored` a settled entry owns that are not its coast in the new base `prefix`.
///
/// **A heuristic guard, not a proof.** Each stored piece is checked at three points (its ends and
/// its middle): each must lie within [`SLIVER_TOLERANCE`] of a piece of the base with the same
/// owner and segment near the same place along that segment. Pieces of the base around the three
/// points can pass a stored piece that bridges a gap between them, and nothing here checks
/// topology. What makes later edits equal to the stack never settled is the prefix fold (see the
/// [module](self) docs); this only refuses a stored outline that visibly disagrees with its fold.
///
/// Its work, counted in `work`, is near-linear: one sort of the base's pieces, then a binary search
/// and the pieces still reaching each point. `progress` is asked (with the fold's last `at`) every
/// [`CHECK_STRIDE`] spans read, items sorted or merged, pieces indexed and pieces checked, and once
/// the index is built, so it may cancel in every phase, also when no stored piece is checked.
fn slivers(
    stored: &Outline,
    prefix: &Outline,
    settled: &BTreeSet<ObjectId>,
    len: usize,
    at: Progress,
    work: &mut u64,
    progress: &mut dyn FnMut(Progress) -> Flow,
) -> Result<Vec<SettleRefusal>, SettleError> {
    let mut poll = || if progress(at) == Flow::Cancel { Err(SettleError::Replay(ReplayError::Cancelled { step: len })) } else { Ok(()) };
    let mut all: Vec<((ObjectId, u32), Fragment)> = Vec::new();
    for p in owned(prefix, settled, &mut poll)? {
        let (lo, hi) = (p.t[0].min(p.t[1]), p.t[0].max(p.t[1]));
        let length = distance([p.a.x as f64, p.a.y as f64], p.b, p.b);
        // The tolerance as a part of the segment, from this piece's quanta per unit of interval.
        let slack = if length > 0.0 { SLIVER_TOLERANCE * (hi - lo) / length } else { 0.0 } + 1e-12;
        all.push((p.key, (lo - slack, hi + slack, p.a, p.b)));
        *work = work.saturating_add(1);
    }
    let all = sort_polled(all, |x, y| x.0.cmp(&y.0).then(x.1.0.total_cmp(&y.1.0)), &mut poll)?;
    let mut coast: BTreeMap<(ObjectId, u32), Fragments> = BTreeMap::new();
    let mut group: Vec<Fragment> = Vec::new();
    let mut key = None;
    for (n, (k, f)) in all.into_iter().enumerate() {
        if n > 0 && n.is_multiple_of(CHECK_STRIDE) {
            poll()?;
        }
        if key != Some(k) {
            if let Some(done) = key {
                coast.insert(done, Fragments::sorted(std::mem::take(&mut group)));
            }
            key = Some(k);
        }
        group.push(f);
    }
    if let Some(done) = key {
        coast.insert(done, Fragments::sorted(group));
    }
    // Once the index is built, even when no stored piece will be looked up.
    poll()?;
    let empty = Fragments { pieces: Vec::new(), reach: Vec::new() };
    let mut out = Vec::new();
    for (k, p) in owned(stored, settled, &mut poll)?.into_iter().enumerate() {
        if k > 0 && k.is_multiple_of(CHECK_STRIDE) {
            poll()?;
        }
        let near = coast.get(&p.key).unwrap_or(&empty);
        let mid = [(p.a.x as f64 + p.b.x as f64) / 2.0, (p.a.y as f64 + p.b.y as f64) / 2.0];
        let samples = [(p.t[0], [p.a.x as f64, p.a.y as f64]), ((p.t[0] + p.t[1]) / 2.0, mid), (p.t[1], [p.b.x as f64, p.b.y as f64])];
        let far = samples.iter().map(|&(t, x)| near.nearest(t, x, work)).fold(0.0, f64::max);
        if far > SLIVER_TOLERANCE {
            out.push(SettleRefusal { len, entry: p.key.0, piece: [p.a, p.b], distance: far });
        }
    }
    Ok(out)
}

/// The distance from `x` to the segment `a → b`, in quanta.
fn distance(x: [f64; 2], a: GridPoint, b: GridPoint) -> f64 {
    let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((x[0] - ax) * dx + (x[1] - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (px, py) = (ax + t * dx - x[0], ay + t * dy - x[1]);
    (px * px + py * py).sqrt()
}

/// The object with its first `n` entries settled into `prefix`, their fold.
fn settled_object<'r>(
    painted: &Painted,
    ops: &[StackOp<'_>],
    n: usize,
    prefix: &Outline,
    settled: &BTreeSet<ObjectId>,
    recipe: &impl Fn(&BrushRef) -> Option<&'r Recipe>,
    limits: &Limits,
) -> Result<Painted, SettleError> {
    let rename = |o: Owner| match o {
        Owner::Entry(id) if settled.contains(&id) => Owner::BaseRun(id),
        o => o,
    };
    let base_outline = prefix.with_owners(&rename);
    let owners: BTreeSet<Owner> = base_outline.owners().collect();
    // An old run made otherwise than by settling names the edges of the old base's outline: it
    // keeps that source's bound (the old outline's edges, or more if it names more), which the new
    // base's outline no longer gives.
    let old_edges = painted.base.as_ref().map_or(0, |b| b.outline.vertex_count() as u64);
    let mut named: BTreeMap<ObjectId, u64> = BTreeMap::new();
    if painted.base.as_ref().is_some_and(|b| b.runs.iter().any(|r| r.settled.is_none())) {
        for o in painted.base.iter().map(|b| &b.outline).chain([&painted.outline]) {
            for ring in o.rings() {
                for s in ring.spans() {
                    if let Owner::BaseRun(id) = s.interval.owner {
                        let most = named.entry(id).or_insert(0);
                        *most = (*most).max(u64::from(s.interval.segment) + 1);
                    }
                }
            }
        }
    }
    let named = |id: ObjectId| named.get(&id).copied().unwrap_or(0);
    let mut runs: Vec<BaseRun> = painted
        .base
        .iter()
        .flat_map(|b| &b.runs)
        .filter(|r| owners.contains(&Owner::BaseRun(r.id)))
        .map(|r| match r.settled {
            Some(_) => Ok(r.clone()),
            None => BaseRun::new(BaseRunContent {
                settled: Some(SettledRun { draw_scale: None, segments: old_edges.max(named(r.id)).max(1), tips: None }),
                ..r.to_content()
            }),
        })
        .collect::<Result<_, _>>()
        .map_err(SettleError::Invalid)?;
    for (entry, op) in painted.entries.iter().zip(ops).take(n) {
        if !owners.contains(&Owner::BaseRun(entry.id())) {
            continue;
        }
        let brush = match entry.content() {
            EntryContent::Ribbon(r) => &r.brush,
            EntryContent::Polygon(p) => &p.brush,
        };
        let rough = recipe(brush).is_some_and(|found| found.edge.iter().any(|t| matches!(t, EdgeTerm::Rough { .. })));
        runs.push(BaseRun::of_entry(entry, op.vertices(), rough).map_err(SettleError::Invalid)?);
    }
    let done = Painted {
        base: Some(Base { outline: base_outline, runs }),
        entries: painted.entries.iter().skip(n).cloned().collect(),
        outline: painted.outline.with_owners(&rename),
    };
    done.validate(limits).map_err(SettleError::Invalid)?;
    Ok(done)
}
