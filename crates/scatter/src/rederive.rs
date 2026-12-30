//! Re-deriving an area: a fresh fill matched by slot against the instances the area already has
//! (HP-05 §3.2–3.3). What the user changed by hand is kept: a pinned instance as it is, a
//! deleted one stays deleted (its tombstone keeps the slot empty), a moved, scaled or swapped one
//! keeps what was changed and takes the rest from its fresh slot. An override whose slot the
//! fresh fill no longer has (the area shrank, the ground became water) is kept and reported.
//!
//! **Spacing.** Every instance that stays somewhere other than its fresh slot's place (pinned or
//! moved elsewhere, an orphan, a duplicate kept for its override) is an obstacle: no fresh place
//! within the spacing of an obstacle of another slot is used. A fresh place that is blocked is
//! left empty, its instance removed, or, when the user changed it by hand, kept as it was
//! (`held`), which makes it an obstacle too, and so on to a fixed point: no instance changed by
//! hand is ever removed. So what stands afterwards keeps the spacing, except between instances the
//! user placed or kept themselves.
//!
//! Obstacles are bucketed by lattice cell, so the work grows with the instances, not with their
//! product; the instances are bounded by [`ScatterBudget::max_existing`].

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::object::MAX_SPACING_MU;
use fantasymapcraft_doc::{PlacementOverrides, SlotKey, SymbolChoice, Xform};
use fantasymapcraft_geom::GridPoint;

use crate::error::within;
use crate::{Placed, ScatterBudget, ScatterError, Scattered};

/// An instance the area already has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Existing {
    pub id: ObjectId,
    pub slot: SlotKey,
    pub choice: SymbolChoice,
    pub xform: Xform,
    pub placement: PlacementOverrides,
}

/// What re-deriving does to an area's instances. Every existing id is in exactly one of `keep`,
/// `update` and `remove`; `orphaned`, `held` and `duplicates` repeat ids of `keep` and `remove`
/// to report them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rederived {
    /// Unchanged: the fresh slot gives the same instance, or the user's overrides keep it.
    pub keep: Vec<ObjectId>,
    /// The same slot with a new symbol or transform, the user's overrides merged in.
    pub update: Vec<(ObjectId, Placed)>,
    /// Fresh slots no instance has (tombstoned slots never are).
    pub create: Vec<Placed>,
    /// Instances whose slot the fresh fill no longer has, or whose fresh place is blocked, and
    /// nothing the user changed.
    pub remove: Vec<ObjectId>,
    /// Kept for an override although the fresh fill no longer has their slot.
    pub orphaned: Vec<ObjectId>,
    /// Kept as they were, with their override (scaled or swapped by hand), because their fresh
    /// place lies within the spacing of an instance kept elsewhere.
    pub held: Vec<ObjectId>,
    /// A second instance of a slot (only a damaged document has one): the lowest id keeps the
    /// slot, and the others are removed or, with an override, kept as orphans.
    pub duplicates: Vec<ObjectId>,
    /// Fresh places left unused because an instance kept elsewhere stands within the spacing.
    pub blocked: u64,
}

fn overridden(p: &PlacementOverrides) -> bool {
    p.any()
}

/// Instances that stand where they are, bucketed by cell of the spacing.
struct Obstacles {
    spacing: i64,
    cells: BTreeMap<(i64, i64), Vec<(SlotKey, GridPoint)>>,
}

impl Obstacles {
    fn cell(&self, p: GridPoint) -> (i64, i64) {
        (p.x.div_euclid(self.spacing), p.y.div_euclid(self.spacing))
    }

    fn add(&mut self, slot: SlotKey, at: GridPoint) {
        let c = self.cell(at);
        self.cells.entry(c).or_default().push((slot, at));
    }

    /// Whether an obstacle of another slot stands closer than the spacing to `at`.
    fn blocks(&self, slot: SlotKey, at: GridPoint) -> bool {
        let (cx, cy) = self.cell(at);
        let s2 = i128::from(self.spacing) * i128::from(self.spacing);
        (cx - 1..=cx + 1).any(|x| {
            (cy - 1..=cy + 1).any(|y| {
                self.cells.get(&(x, y)).is_some_and(|v| {
                    v.iter().any(|(o, q)| {
                        let (dx, dy) = (i128::from(q.x) - i128::from(at.x), i128::from(q.y) - i128::from(at.y));
                        *o != slot && dx * dx + dy * dy < s2
                    })
                })
            })
        })
    }
}

/// The plan for re-deriving an area whose fresh fill is `fresh` (its [`crate::fill`] at the new
/// shape, parameters or seed) and whose instances are `existing`. `spacing` is the fill's; it and
/// the counts are checked first.
pub fn rederive(fresh: &Scattered, existing: &[Existing], spacing: Mu, budget: &ScatterBudget) -> Result<Rederived, ScatterError> {
    let spacing = within("spacing", spacing.0, 1.0 / QUANTA_PER_MU as f64, MAX_SPACING_MU)?;
    for got in [existing.len(), fresh.placed.len()] {
        if got > budget.existing() {
            return Err(ScatterError::TooManyExisting { got, max: budget.existing() });
        }
    }
    // At least one quantum, at most 2³⁰.
    let s = fantasymapcraft_base::canon::to_grid(spacing * QUANTA_PER_MU as f64).unwrap_or(1).max(1);
    let mut out = Rederived::default();
    let mut by_slot: BTreeMap<SlotKey, &Existing> = BTreeMap::new();
    let mut sorted: Vec<&Existing> = existing.iter().collect();
    sorted.sort_by_key(|e| (e.slot, e.id));
    let mut extra = Vec::new();
    for e in sorted {
        match by_slot.entry(e.slot) {
            std::collections::btree_map::Entry::Occupied(_) => {
                out.duplicates.push(e.id);
                extra.push(e);
            }
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(e);
            }
        }
    }
    let fresh_slots: BTreeMap<SlotKey, &Placed> = fresh.placed.iter().map(|p| (p.slot, p)).collect();
    let mut obstacles = Obstacles { spacing: s, cells: BTreeMap::new() };

    // Pass 1: what stands where it is. Everything kept somewhere other than its fresh place is an
    // obstacle.
    for e in &extra {
        if overridden(&e.placement) {
            out.keep.push(e.id);
            out.orphaned.push(e.id);
            if !e.placement.tombstone {
                obstacles.add(e.slot, e.xform.point());
            }
        } else {
            out.remove.push(e.id);
        }
    }
    // Instances with a fresh slot and its place, their overrides merged in; decided after blocking.
    let mut plans: Vec<(&Existing, &Placed, Xform, SymbolChoice)> = Vec::new();
    for (slot, e) in &by_slot {
        let p = e.placement;
        match fresh_slots.get(slot) {
            None if overridden(&p) => {
                out.keep.push(e.id);
                out.orphaned.push(e.id);
                if !p.tombstone {
                    obstacles.add(*slot, e.xform.point());
                }
            }
            None => out.remove.push(e.id),
            Some(f) if p.pinned || p.tombstone => {
                out.keep.push(e.id);
                if p.pinned && !p.tombstone && e.xform.point() != f.xform.point() {
                    obstacles.add(*slot, e.xform.point());
                }
            }
            Some(f) => {
                let xform = Xform {
                    x: if p.moved { e.xform.x } else { f.xform.x },
                    y: if p.moved { e.xform.y } else { f.xform.y },
                    rotation: if p.scaled { e.xform.rotation } else { f.xform.rotation },
                    scale: if p.scaled { e.xform.scale } else { f.xform.scale },
                    flip: if p.scaled { e.xform.flip } else { f.xform.flip },
                };
                let choice = if p.variant { e.choice.clone() } else { f.choice.clone() };
                if p.moved && xform.point() != f.xform.point() {
                    obstacles.add(*slot, xform.point());
                }
                plans.push((e, f, xform, choice));
            }
        }
    }
    // Hand-changed instances whose fresh place is blocked stay as they were, and stand in turn,
    // which can block another one's fresh place: held to a fixed point. Each instance is held at
    // most once, and a newly held one rechecks only the fresh places within a cell of it, so the
    // work stays linear in the instances.
    let hand = |e: &Existing| !e.placement.moved && overridden(&e.placement);
    let mut near: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, (e, f, ..)) in plans.iter().enumerate() {
        if hand(e) {
            near.entry(obstacles.cell(f.xform.point())).or_default().push(i);
        }
    }
    let mut held: BTreeSet<ObjectId> = BTreeSet::new();
    let mut queue: Vec<usize> = (0..plans.len()).collect();
    while let Some(i) = queue.pop() {
        let Some((e, f, ..)) = plans.get(i) else { continue };
        if !hand(e) || held.contains(&e.id) || !obstacles.blocks(e.slot, f.xform.point()) {
            continue;
        }
        held.insert(e.id);
        let at = e.xform.point();
        obstacles.add(e.slot, at);
        let (cx, cy) = obstacles.cell(at);
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                queue.extend(near.get(&(x, y)).into_iter().flatten().copied());
            }
        }
    }

    // Pass 2: fresh places, unless blocked.
    for (e, f, xform, choice) in plans {
        if held.contains(&e.id) {
            out.blocked += 1;
            out.keep.push(e.id);
            out.held.push(e.id);
        } else if !e.placement.moved && obstacles.blocks(e.slot, xform.point()) {
            // Only instances nobody changed by hand get here: the others were held above.
            out.blocked += 1;
            out.remove.push(e.id);
        } else if xform == e.xform && choice == e.choice {
            out.keep.push(e.id);
        } else {
            out.update.push((e.id, Placed { slot: e.slot, mix: f.mix, choice, xform }));
        }
    }
    for f in &fresh.placed {
        if by_slot.contains_key(&f.slot) {
            continue;
        }
        if obstacles.blocks(f.slot, f.xform.point()) {
            out.blocked += 1;
        } else {
            out.create.push(f.clone());
        }
    }
    out.keep.sort();
    out.remove.sort();
    out.orphaned.sort();
    out.held.sort();
    out.duplicates.sort();
    Ok(out)
}
