//! A run's working memory, counted as it grows (#673): what a run of operations (a coast
//! treatment, say) holds, charged before each of its buffers grows, refused past a cap of bytes.
//!
//! The bounds of [`crate::budget`] are checked against one operation at a time
//! ([`crate::BooleanBudget::max_bytes`]); an [`Account`] is held across a run of them, so that
//! what the run keeps between operations (their results, the caller's own buffers) counts beside
//! what each operation needs while it runs. The counted operations ([`crate::boolean_counted`],
//! [`crate::MultiPolygon::from_loops_counted`], [`crate::grow_counted`]) charge, before each
//! allocation that grows with their input: the counting before the engine (a fixed size per edge),
//! then the engine's working memory by its bound (counted on the engine's own segments, before it
//! runs), then their own conversions of the engine's output as its size is known. When the
//! operation has ended, refused or not, all of that goes, and only its result stays charged, by its
//! heap bytes ([`crate::MultiPolygon::heap_bytes`]): the caller holds it, and releases it when it
//! lets it go.
//!
//! **Estimates.** [`crate::boolean_bound`], [`crate::loops_bound`] and
//! [`crate::grow_vertex_estimate`] count nothing in an account: a caller that reserves an
//! operation's result from its estimate under an account calls the `*_reserving` form of the
//! operation instead ([`crate::boolean_counted_reserving`],
//! [`crate::MultiPolygon::from_loops_counted_reserving`], [`crate::grow_counted_reserving`]),
//! which counts the estimate inside the account, as part of its own checks, and tells it before
//! its engine runs: the same number, counted once.
//!
//! **What is counted, not measured.** The engine (`i_overlay`) allocates inside itself, where no
//! check can reach: its part is charged by the bound its working memory is counted to before it
//! runs (the module docs of `budget`; for a grow's outline, [`crate::grow_counted`]'s own bound,
//! far tighter than [`crate::grow_bound`]). So the account is at least what the run allocates, by
//! that bound's argument and the measurements behind its constants, and a few times it at most: on
//! the memory corpus (`testkit`'s `geom_memory`) the account's peak is checked against the
//! allocator's.
//!
//! A refusal ([`crate::GeomError::TooMuchMemory`], with what the run would have held and the cap)
//! comes before the buffer it was for is made, with nothing of the refused operation left counted,
//! the same clean refusal as the vertex and pair caps'. Counting never changes a result: the
//! engine is called as without an account, so an operation within the cap gives the same bits.

use crate::GeomError;

/// What a run holds, in bytes, against a cap (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Account {
    cap: u64,
    held: u64,
    peak: u64,
}

impl Account {
    /// An account holding nothing, refusing past `cap` bytes (`u64::MAX`: never, though
    /// everything is still counted).
    pub fn new(cap: u64) -> Account {
        Account { cap, held: 0, peak: 0 }
    }

    /// The cap.
    pub fn cap(&self) -> u64 {
        self.cap
    }

    /// What is held now.
    pub fn held(&self) -> u64 {
        self.held
    }

    /// The most held at once since the account was made.
    pub fn peak(&self) -> u64 {
        self.peak
    }

    /// What can still be charged before the cap.
    pub fn room(&self) -> u64 {
        self.cap.saturating_sub(self.held)
    }

    /// Charges `bytes`, before what holds them is made. Refused, with nothing charged, when that
    /// would take what is held past the cap.
    pub fn charge(&mut self, bytes: u64) -> Result<(), GeomError> {
        let needed = self.held.saturating_add(bytes);
        if needed > self.cap {
            return Err(GeomError::TooMuchMemory { needed, cap: self.cap });
        }
        self.held = needed;
        self.peak = self.peak.max(needed);
        Ok(())
    }

    /// Releases `bytes` that were charged and are no longer held (never below nothing).
    pub fn release(&mut self, bytes: u64) {
        self.held = self.held.saturating_sub(bytes);
    }

    /// Back to holding `held` (what it held before an operation that has ended).
    pub(crate) fn back_to(&mut self, held: u64) {
        self.held = self.held.min(held);
    }
}

/// What a counted operation tells its caller's reservation once its working memory is charged and
/// before its engine runs (`*_reserving`): the estimate of the vertices it gives; `false` refuses it
/// there.
pub(crate) type Reserve<'a> = &'a mut dyn FnMut(u64) -> bool;

/// What the operations return, inside the crate, when the caller's reservation refused them; never
/// seen outside: [`reserving`] gives the caller's own refusal instead.
pub(crate) const RESERVATION_REFUSED: GeomError = GeomError::TooMuchMemory { needed: 0, cap: 0 };

/// `op`, given a [`Reserve`] that calls `reserve` once with the operation's estimate: refused with
/// `reserve`'s own error where it refuses, else with `op`'s, converted.
pub(crate) fn reserving<E: From<GeomError>>(
    reserve: impl FnOnce(u64) -> Result<(), E>,
    op: impl FnOnce(Reserve<'_>) -> Result<crate::MultiPolygon, GeomError>,
) -> Result<crate::MultiPolygon, E> {
    let (mut reserve, mut refused) = (Some(reserve), None);
    let out = op(&mut |estimate| match reserve.take().map(|r| r(estimate)) {
        Some(Err(e)) => {
            refused = Some(e);
            false
        }
        _ => true,
    });
    match refused {
        Some(e) => Err(e),
        None => out.map_err(E::from),
    }
}

/// A [`Reserve`] that never refuses, for the operations no caller reserves for.
pub(crate) fn no_reserve(_estimate: u64) -> bool {
    true
}

/// `op` on `account`: whatever it charged goes once it has ended, refused or not, and its result
/// (a region the caller now holds) is charged by its heap bytes.
pub(crate) fn kept(account: &mut Account, op: impl FnOnce(&mut Account) -> Result<crate::MultiPolygon, GeomError>) -> Result<crate::MultiPolygon, GeomError> {
    let before = account.held;
    let out = op(account);
    account.back_to(before);
    let out = out?;
    account.charge(out.heap_bytes().unwrap_or(u64::MAX))?;
    Ok(out)
}
