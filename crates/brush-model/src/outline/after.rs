//! What a new version of an outline adds to an older one, checked: the outline's half of the short
//! check of an edited stack. What is skipped, and why that is safe, is argued once, in
//! `src/painted/after.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::GridPoint;

use super::chunk::{OutlineChunk, TreeChildren};
use super::compare::{CompareWork, RingRun, SharedRun};
use super::{Outline, OwnerInterval, check_ring_spans};
use crate::painted::CheckWork;

impl Outline {
    /// Whether what this version holds and `older` does not passes [`Outline::validate`]'s checks,
    /// each of its spans also `owned`; reads no chunk both hold but the last of a shared run that
    /// another vertex follows now. `false` also when the two cannot be compared
    /// ([`Outline::compare`]): it says only that this does not show the outline valid.
    pub(crate) fn adds_only_valid(
        &self,
        older: &Outline,
        limits: &Limits,
        owned: &mut dyn FnMut(&OwnerInterval, &mut CheckWork) -> bool,
        work: &mut CheckWork,
    ) -> bool {
        if self.check_counts().is_err() {
            return false;
        }
        let mut read = CompareWork::default();
        let valid = self.compare(older, &mut read).is_some_and(|both| {
            // Where each shared run's last edge went in the older version: no run stands in two
            // places there, or there would be no comparison.
            let mut went: BTreeMap<usize, GridPoint> = BTreeMap::new();
            for ring in both.older_rings() {
                went.extend(followed(&both.runs(ring, &mut read)).filter(|(run, _)| matches!(run, RingRun::Shared(_))).map(|(run, next)| (run.addr(), next)));
            }
            both.newer_rings().iter().all(|ring| {
                let runs = both.runs(ring, &mut read);
                followed(&runs).all(|(run, next)| match run {
                    RingRun::Own(c) => {
                        spans_fit(c, next, work)
                            && c.points().iter().all(|p| p.check(limits).is_ok())
                            && c.spans().iter().all(|s| s.interval.validate().is_ok() && owned(&s.interval, work))
                    }
                    RingRun::Shared(_) if went.get(&run.addr()) == Some(&next) => true,
                    RingRun::Shared(run) => last_chunk(run, &mut read).is_some_and(|c| spans_fit(c, next, work)),
                })
            })
        });
        work.nodes = work.nodes.saturating_add(read.nodes);
        valid
    }
}

/// The runs of a ring, each with the vertex its last edge goes to: the next run's first, and at the
/// end the ring's.
fn followed<'r, 'a>(runs: &'r [RingRun<'a>]) -> impl Iterator<Item = (RingRun<'a>, GridPoint)> + 'r {
    runs.iter().zip(runs.iter().cycle().skip(1)).map(|(run, next)| (*run, next.sum().first))
}

/// Whether the spans of `c` follow its edges, the last of them to `next`. When each chunk's do,
/// the ring's do: its spans are its chunks' in order, and a span past an edge's end belongs to the
/// next edge.
fn spans_fit(c: &OutlineChunk, next: GridPoint, work: &mut CheckWork) -> bool {
    work.vertices = work.vertices.saturating_add(c.points().len() as u64);
    work.spans = work.spans.saturating_add(c.spans().len() as u64);
    let ends = c.points().iter().copied().skip(1).chain([next]);
    check_ring_spans(c.points().iter().copied().zip(ends), c.spans().iter()).is_ok()
}

/// The last chunk of a shared run: down the last children.
fn last_chunk<'a>(run: SharedRun<'a>, read: &mut CompareWork) -> Option<&'a Arc<OutlineChunk>> {
    let mut node = match run {
        SharedRun::Chunk(c) => return Some(c),
        SharedRun::Node(t) => t,
    };
    loop {
        read.nodes += 1;
        match node.children() {
            TreeChildren::Items(v) => return v.last(),
            TreeChildren::Nodes(v) => node = v.last()?,
        }
    }
}

#[cfg(test)]
mod tests;
