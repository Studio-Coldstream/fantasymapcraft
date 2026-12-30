//! The packs a session draws with, changed while its map is open (D328).
//!
//! *Which packs a program has* is no part of the map: neither its history nor its journal nor its file knows of it. So another set
//! commits nothing. It comes between edits, when none is open, waiting or being saved, so a stroke sees one set from its first point
//! to its record. What was drawn is drawn again, as the committed map gets a new view; the revision a file is known by
//! ([`Session::committed_revision`]) stays. What the session derived is told by the packs it was derived with
//! ([`super::schedule::BrushInputs`], `StyleInputs`) and is made again. A job goes on with the packs it began with, which are
//! counted until it ends.

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_doc::PackRef;
use fantasymapcraft_pack::{Pack, PackId, PackKey};

use super::Session;
use crate::error::ToolError;

/// The packs whose things no list offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotOffered {
    /// Our own, which there is one version of.
    pub ours: BTreeSet<PackId>,
    /// Those made by others, each version and content by itself.
    pub theirs: BTreeSet<PackKey>,
}

/// Nothing kept back.
pub(crate) static NOTHING: NotOffered = NotOffered { ours: BTreeSet::new(), theirs: BTreeSet::new() };

impl NotOffered {
    pub fn offers(&self, pack: &Pack) -> bool {
        if pack.is_ours() { !self.ours.contains(&pack.manifest().id) } else { !self.theirs.contains(&pack.key()) }
    }
}

/// The packs a session has loaded, for whoever chooses among them.
#[derive(Clone, Copy, Debug)]
pub struct Loaded<'a> {
    pub packs: &'a [Arc<Pack>],
    pub not_offered: &'a NotOffered,
}

impl<'a> Loaded<'a> {
    /// `packs`, all of them offered.
    pub fn all(packs: &'a [Arc<Pack>]) -> Loaded<'a> {
        Loaded { packs, not_offered: &NOTHING }
    }

    /// The pack `id` that something new on a map which lists the packs `listed` is taken from: the very one listed while it is loaded, else the
    /// newest that is offered, else the newest.
    pub fn choose(&self, listed: &[PackRef], id: &str) -> Option<&'a Arc<Pack>> {
        fantasymapcraft_derive::listed_pack_of(listed, self.packs, id, |p| self.not_offered.offers(p)).and_then(|i| self.packs.get(i))
    }

    /// [`Loaded::choose`], if that one is offered: what a list has under `id`.
    pub fn offered(&self, listed: &[PackRef], id: &str) -> Option<&'a Arc<Pack>> {
        self.choose(listed, id).filter(|p| self.not_offered.offers(p))
    }
}

impl Session {
    /// Draws with `packs` from now on, in place of those loaded, in their order: commands find symbols, brushes and papers in
    /// them (see the [module](self) docs). The map, its history and its journal stay as they are. Previews made before are forgotten.
    /// The same packs again, with the same word on whether each may stand in for other versions of itself, change nothing.
    ///
    /// Refused, changing nothing: with [`ToolError::EditsPending`] while an edit is pending, so the host tries again, with
    /// [`ToolError::Closing`] while the map closes, and when they do not fit in the session's memory or that could not be measured
    /// ([`ToolError::MemoryUnknown`]). What a job or the host still holds is counted already, so taking it back needs no room.
    pub fn set_packs(&mut self, packs: impl IntoIterator<Item = Arc<Pack>>) -> Result<(), ToolError> {
        if self.closing {
            return Err(ToolError::Closing);
        }
        if !self.pending.is_empty() {
            return Err(ToolError::EditsPending);
        }
        let packs: Vec<Arc<Pack>> = packs.into_iter().collect();
        if packs.iter().map(|p| p.as_loaded()).eq(self.packs.iter().map(|p| p.as_loaded())) {
            return Ok(());
        }
        // As a job is, and nothing the session holds is dropped for them.
        let mut counted: Vec<*const Pack> = self.packs_counted().iter().map(Arc::as_ptr).collect();
        let mut more = 0u64;
        for p in &packs {
            if !counted.contains(&Arc::as_ptr(p)) {
                counted.push(Arc::as_ptr(p));
                more = more.saturating_add(p.bytes());
            }
        }
        if more > 0 {
            self.check_job(more).map_err(|e| match e {
                ToolError::OverBudget { budget, .. } => ToolError::Failed(
                    Message::new(
                        "These symbol packages need {needed} more bytes of memory than the map's budget of {budget} bytes leaves free. Nothing was changed.",
                    )
                    .with("needed", Arg::Literal(more.to_string()))
                    .with("budget", Arg::Literal(budget.to_string())),
                ),
                e => e,
            })?;
        }
        let view = self.fresh_view()?;
        self.packs_before.retain(|p| p.strong_count() > 0);
        self.packs_before.extend(std::mem::replace(&mut self.packs, packs).iter().map(Arc::downgrade));
        self.committed_view = view;
        self.previews.forget();
        self.work.forget_evictions();
        self.pending.blocked = None;
        self.measured = false;
        Ok(())
    }

    /// Leaves the packs `not` out of what lists offer: their looks, papers and kinds of symbols (a person's word on the packs a program has).
    /// They stay loaded, and nothing is drawn otherwise: what the map uses of them it uses. A command that names a pack by its id takes the
    /// version the map names, else the newest that is offered, else the newest ([`Loaded::choose`]).
    pub fn set_not_offered(&mut self, not: NotOffered) {
        self.not_offered = Arc::new(not);
    }

    /// The packs of [`Session::set_not_offered`].
    pub fn not_offered(&self) -> &NotOffered {
        &self.not_offered
    }

    /// The packs loaded, with which of them are offered.
    pub fn loaded(&self) -> Loaded<'_> {
        Loaded { packs: &self.packs, not_offered: &self.not_offered }
    }

    /// What the packs of [`Self::packs_counted`] hold.
    pub(super) fn packs_held(&self) -> u64 {
        self.packs_counted().iter().fold(0u64, |n, p| n.saturating_add(p.bytes()))
    }

    /// The packs loaded, and those loaded before that are still held elsewhere, each once.
    fn packs_counted(&self) -> Vec<Arc<Pack>> {
        let mut all: Vec<Arc<Pack>> = Vec::new();
        for p in self.packs.iter().cloned().chain(self.packs_before.iter().filter_map(Weak::upgrade)) {
            if !all.iter().any(|q| Arc::ptr_eq(&p, q)) {
                all.push(p);
            }
        }
        all
    }
}
