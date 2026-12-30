//! Deep edits (P1b-O5a, D124): an entry below the top deleted or replaced, as an exact ordered
//! replay from the base or a prefix checkpoint ([`deep_edit`]); the changed areas it reports;
//! repeated replacements; restyles that keep the body; and coast addresses through it all.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush::{BodyBudget, ribbon_body};
use fantasymapcraft_brush_model::{Device, Mode, Outline, Owner, OwnerSpan};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_region::{
    By, Checkpoints, CoastAddress, ConsequenceSet, DeepEdit, Detailed, EdgeBudget, EdgeStyle, EntryChange, Flow, KeyedEdit, KeyedOps, Lod, Mapped, OpKey,
    RegionBudget, ReplayError, Revision, SHARE_PER_VERTEX, SetChanges, StackOp, StackOps, Unresolved, WaterBudget, WaterLine, Whole, base_key, body_stamp,
    deep_edit, deep_edit_keyed, derive, derive_in, map_address, owner_bounds, region_cells, stack_apply, stack_apply_in,
};

use crate::{Q, knots, land_rough, ribbon};

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn poly(points: &[(i64, i64)]) -> Option<MultiPolygon> {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).ok().filter(|m| !m.is_empty())
}

/// A polygon in map units.
fn units(points: &[(i64, i64)]) -> MultiPolygon {
    poly(&points.iter().map(|&(x, y)| (x * Q, y * Q)).collect::<Vec<_>>()).unwrap()
}

fn stroke(points: &[(i64, i64)]) -> Option<MultiPolygon> {
    let recipe = land_rough();
    ribbon_body(&ribbon(knots(points, |_| 50_000), 1.0, Device::Pen), &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).ok()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }

    /// A rectangle, a triangle or a Land-rough stroke body within `±span` units, half of them on
    /// a 50-unit grid.
    fn body(&mut self, span: i64) -> MultiPolygon {
        loop {
            let snap = self.next().is_multiple_of(2);
            let point = |rng: &mut Rng| {
                let (x, y) = (rng.range(-span * Q, span * Q), rng.range(-span * Q, span * Q));
                if snap { (x / (50 * Q) * 50 * Q, y / (50 * Q) * 50 * Q) } else { (x, y) }
            };
            let made = match self.next() % 3 {
                0 => {
                    let (x, y) = point(self);
                    let (w, h) = (50 * Q * self.range(1, 4), 50 * Q * self.range(1, 4));
                    poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
                }
                1 => poly(&[point(self), point(self), point(self)]),
                _ => stroke(&[point(self), point(self), point(self)]),
            };
            if let Some(m) = made {
                return m;
            }
        }
    }
}

/// A stack of bodies: entry `i` is owned by object `i + 1`.
#[derive(Clone)]
struct Stack {
    bodies: Vec<(MultiPolygon, Mode, ObjectId)>,
}

impl Stack {
    fn random(seed: u64, depth: usize, span: i64) -> Self {
        let mut rng = Rng(seed);
        let bodies = (0..depth).map(|i| (rng.body(span), if rng.next().is_multiple_of(3) { Mode::Remove } else { Mode::Add }, id(i as u64 + 1))).collect();
        Self { bodies }
    }

    fn ops(&self) -> Vec<StackOp<'_>> {
        self.bodies.iter().map(|(body, mode, owner)| StackOp::Body { body, mode: *mode, owner: *owner, budget: RegionBudget::default() }).collect()
    }

    /// The fresh fold, every append through `stack_apply`, with the checkpoints the appends leave.
    fn fold(&self) -> Result<(Outline, Checkpoints), String> {
        self.fold_over(&Outline::empty())
    }

    /// [`Stack::fold`] over `base`.
    fn fold_over(&self, base: &Outline) -> Result<(Outline, Checkpoints), String> {
        let limits = Limits::default();
        let mut outline = base.clone();
        let mut checkpoints = Checkpoints::new(&outline);
        for op in self.ops() {
            let StackOp::Body { body, mode, owner, budget } = op;
            outline = stack_apply(&outline, body, mode, owner, &limits, &budget).map_err(|e| format!("{e:?}"))?.outline;
            checkpoints.appended(&op, &outline);
        }
        Ok((outline, checkpoints))
    }
}

fn go_on(_: fantasymapcraft_region::Progress) -> Flow {
    Flow::Continue
}

fn edges(o: &Outline) -> Vec<(GridPoint, GridPoint, Vec<OwnerSpan>)> {
    let mut out: Vec<_> = o.rings().flat_map(|r| r.edge_spans().map(|(a, b, s)| (a, b, s.to_vec())).collect::<Vec<_>>()).collect();
    out.sort_by_key(|e| (e.0, e.1));
    out
}

fn assert_same(what: &str, a: &Outline, b: &Outline) {
    assert!(a == b, "{what}: the outlines differ");
    assert_eq!(a.to_spans(), b.to_spans(), "{what}: the spans differ");
    assert_eq!(serde_json::to_string(a).unwrap(), serde_json::to_string(b).unwrap(), "{what}: the serialized form differs");
}

/// E6, the region's side: a delete or a replacement under later entries equals the stack folded
/// afresh, bit for bit, owner intervals included, whether it starts from a checkpoint or the base;
/// deep edits one after another keep their checkpoints right; a checkpoint whose key is not the
/// stack's is not used; a cancellation or a refusal changes nothing, and the edit then goes through.
#[test]
fn a_deep_edit_equals_the_stack_folded_afresh() {
    let limits = Limits::default();
    let (mut edits, mut from_checkpoint, mut cancelled) = (0, 0, 0);
    for seed in 0..10u64 {
        let mut stack = Stack::random(seed, 16, 300);
        let Ok((mut outline, mut checkpoints)) = stack.fold() else { continue };
        let mut rng = Rng(seed + 1000);
        for round in 0..6 {
            let k = rng.range(0, stack.bodies.len() as i64 - 1) as usize;
            let replacement = rng.body(300);
            let mut edited = stack.clone();
            let ops = stack.ops();
            let (owner, mode) = (stack.bodies[k].2, stack.bodies[k].1);
            let edit = if round % 2 == 0 {
                edited.bodies.remove(k);
                DeepEdit::Delete
            } else {
                edited.bodies[k].0 = replacement.clone();
                DeepEdit::Replace(StackOp::Body { body: &replacement, mode, owner, budget: RegionBudget::default() })
            };
            let here = format!("seed {seed}, round {round}, entry {k}");
            let Ok((fresh, _)) = edited.fold() else { continue };
            // Cancelled after the first step: nothing changes, then the edit goes through.
            let kept: Vec<(usize, [u8; 32])> = checkpoints.kept().iter().map(|c| (c.len, c.key)).collect();
            let mut first = true;
            let cancel = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut checkpoints, &limits, &mut |_| {
                if std::mem::replace(&mut first, false) { Flow::Cancel } else { Flow::Continue }
            });
            if let Err(ReplayError::Cancelled { .. }) = cancel {
                cancelled += 1;
            }
            assert!(matches!(cancel, Err(ReplayError::Cancelled { .. })), "{here}: not cancelled");
            assert_eq!(checkpoints.kept().iter().map(|c| (c.len, c.key)).collect::<Vec<_>>(), kept, "{here}: a cancelled edit changed the checkpoints");
            // From the base, with no checkpoint: the same as with them.
            let mut none = Checkpoints::new(&Outline::empty());
            let from_base = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut none, &limits, &mut go_on).unwrap();
            let done = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
            assert_eq!(from_base.work.from, 0, "{here}");
            assert!(done.replayed && !done.work.stale, "{here}");
            if done.work.from > 0 {
                from_checkpoint += 1;
            }
            assert_same(&format!("{here}, from a checkpoint"), &done.outline, &fresh);
            assert_same(&format!("{here}, from the base"), &from_base.outline, &fresh);
            // The top checkpoint is the result itself, sharing what it shares with the outline before.
            let top = checkpoints.kept().last().map(|c| (c.len, Arc::ptr_eq(c.outline.shared_index(), done.outline.shared_index())));
            assert_eq!(top, Some((edited.bodies.len(), true)), "{here}: the top checkpoint");
            // The next edit works on the edited stack and its checkpoints.
            outline = done.outline;
            stack = edited;
            edits += 1;
        }
        // Checkpoints of another stack (its first entry otherwise) are not used.
        let mut other = stack.clone();
        other.bodies[0].0 = units(&[(-900, -900), (-880, -900), (-880, -880)]);
        let (_, mut foreign) = other.fold().unwrap();
        let last = stack.bodies.len() - 2;
        let mut deleted = stack.clone();
        deleted.bodies.remove(last);
        let done =
            deep_edit(StackOps { base: &Outline::empty(), ops: &stack.ops() }, last, DeepEdit::Delete, &outline, &mut foreign, &limits, &mut go_on).unwrap();
        assert!(done.work.stale && done.work.from == 0, "seed {seed}: a foreign checkpoint was used");
        assert_same(&format!("seed {seed}, foreign checkpoints"), &done.outline, &deleted.fold().unwrap().0);
    }
    // A refusal: an operation over its budget changes nothing and says where.
    let stack = Stack::random(3, 8, 300);
    let (outline, mut checkpoints) = stack.fold().unwrap();
    let kept = checkpoints.kept().len();
    let tight = RegionBudget { boolean: BooleanBudget { max_vertices: 4, max_segment_pairs: 4, ..BooleanBudget::default() } };
    let mut ops = stack.ops();
    if let Some(StackOp::Body { budget, .. }) = ops.get_mut(6) {
        *budget = tight;
    }
    let refused = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, 2, DeepEdit::Delete, &outline, &mut checkpoints, &limits, &mut go_on);
    assert!(matches!(refused, Err(ReplayError::Refused { step: 5, .. })), "{:?}", refused.map(|_| ()));
    assert_eq!(checkpoints.kept().len(), kept, "a refused edit changed the checkpoints");
    println!("{edits} deep edits, {from_checkpoint} from a checkpoint, {cancelled} cancelled");
    assert!(edits > 40 && from_checkpoint * 2 > edits && cancelled * 2 > edits, "{edits} edits, {from_checkpoint} from a checkpoint, {cancelled} cancelled");
}

/// E4 for deep edits (D124's amended wording): far coast may change, and every edge added, removed
/// or given other spans lies within one of the rectangles the edit reports, far ones included; some
/// edits on these stacks change edges outside the edited bodies' bounds, so the far case is met.
#[test]
fn a_deep_edit_reports_every_edge_it_changed_far_ones_included() {
    let limits = Limits::default();
    let widest = fantasymapcraft_region::SNAP_TOLERANCES.iter().copied().max().unwrap();
    let (mut checked, mut far) = (0, 0);
    for seed in 0..12u64 {
        let stack = Stack::random(seed + 77, 24, 600);
        let Ok((outline, checkpoints)) = stack.fold() else { continue };
        let ops = stack.ops();
        let mut rng = Rng(seed);
        for (k, (old, mode, owner)) in stack.bodies.iter().enumerate().take(stack.bodies.len() - 1) {
            let replacement = rng.body(600);
            for edit in [DeepEdit::Delete, DeepEdit::Replace(StackOp::Body { body: &replacement, mode: *mode, owner: *owner, budget: RegionBudget::default() })]
            {
                let mut cp = checkpoints.clone();
                let Ok(done) = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut cp, &limits, &mut go_on) else { continue };
                let (before, after) = (edges(&outline), edges(&done.outline));
                let mut bodies = old.bounds().unwrap();
                if let DeepEdit::Replace(_) = edit {
                    let b = replacement.bounds().unwrap();
                    bodies = bodies.including(b.min()).including(b.max());
                }
                let bound = GridRect::new(
                    GridPoint::new(bodies.min().x - widest, bodies.min().y - widest),
                    GridPoint::new(bodies.max().x + widest, bodies.max().y + widest),
                );
                let mut far_here = false;
                for e in before.iter().filter(|e| !after.contains(e)).chain(after.iter().filter(|e| !before.contains(e))) {
                    let r = GridRect::new(e.0, e.1);
                    assert!(
                        done.changed.iter().any(|c| c.contains(r.min()) && c.contains(r.max())),
                        "seed {seed}, entry {k}: the changed edge {:?} → {:?} is in no reported rectangle",
                        e.0,
                        e.1
                    );
                    far_here |= !r.intersects(&bound);
                }
                checked += 1;
                far += usize::from(far_here);
            }
        }
    }
    println!("{checked} deep edits, {far} changed edges outside the edited bodies");
    assert!(checked > 400 && far > 0, "{checked} deep edits checked, {far} with far changes");
}

/// E3 with D124's clause: a hundred replacements of one entry under later ones, each a deep edit of
/// the last result with the checkpoints it left, equal one replacement with the final body and the
/// stack folded afresh, bit for bit: each is evaluated from the unchanged prefix, never by applying
/// a body to the result of the replacement before it.
#[test]
fn a_hundred_replacements_of_one_entry_equal_one_from_the_unchanged_prefix() {
    let limits = Limits::default();
    let path = |k: i64| (0..=6).map(|i| (-200 * Q + i * 60 * Q, 20 * Q + (i * k * 7919) % (30 * Q))).collect::<Vec<_>>();
    let mut stack = Stack {
        bodies: vec![
            (units(&[(-300, -100), (300, -100), (300, 100), (-300, 100)]), Mode::Add, id(1)),
            (units(&[(-250, -40), (250, -40), (250, 40), (-250, 40)]), Mode::Remove, id(2)),
            (stroke(&path(0)).unwrap(), Mode::Add, id(3)),
            (units(&[(-120, -150), (-60, -150), (-60, 150), (-120, 150)]), Mode::Remove, id(4)),
            (units(&[(40, -10), (160, -10), (160, 70), (40, 70)]), Mode::Add, id(5)),
            (stroke(&[(-280 * Q, 60 * Q), (0, 0), (280 * Q, 60 * Q)]).unwrap(), Mode::Remove, id(6)),
        ],
    };
    let (start, start_checkpoints) = stack.fold().unwrap();
    let (mut outline, mut checkpoints) = (start.clone(), start_checkpoints.clone());
    for k in 1..=100 {
        let body = stroke(&path(k)).unwrap();
        let ops = stack.ops();
        let done = deep_edit(
            StackOps { base: &Outline::empty(), ops: &ops },
            2,
            DeepEdit::Replace(StackOp::Body { body: &body, mode: Mode::Add, owner: id(3), budget: RegionBudget::default() }),
            &outline,
            &mut checkpoints,
            &limits,
            &mut go_on,
        )
        .unwrap();
        assert!(done.work.from <= 2, "edit {k}: the replay started above the replaced entry");
        outline = done.outline;
        stack.bodies[2].0 = body;
    }
    let mut original = stack.clone();
    original.bodies[2].0 = stroke(&path(0)).unwrap();
    let ops = original.ops();
    let last = stack.bodies[2].0.clone();
    let mut cp = start_checkpoints;
    let once = deep_edit(
        StackOps { base: &Outline::empty(), ops: &ops },
        2,
        DeepEdit::Replace(StackOp::Body { body: &last, mode: Mode::Add, owner: id(3), budget: RegionBudget::default() }),
        &start,
        &mut cp,
        &limits,
        &mut go_on,
    )
    .unwrap();
    assert_same("a hundred replacements against one", &outline, &once.outline);
    assert_same("a hundred replacements against the fresh fold", &outline, &stack.fold().unwrap().0);
    assert!(outline != start, "the replacements changed nothing");
}

/// A restyle that keeps the body (a seed, edge terms) is not replayed: the outline is the one it was
/// given, the same allocation, and the rectangles it reports hold every edge the entry owns.
#[test]
fn a_restyle_that_keeps_the_body_is_not_replayed() {
    let limits = Limits::default();
    let stack = Stack::random(5, 12, 300);
    let (outline, mut checkpoints) = stack.fold().unwrap();
    let ops = stack.ops();
    let mut checked = 0;
    for (k, (body, mode, owner)) in stack.bodies.iter().enumerate().take(stack.bodies.len() - 1) {
        let same = body.clone();
        let done = deep_edit(
            StackOps { base: &Outline::empty(), ops: &ops },
            k,
            DeepEdit::Replace(StackOp::Body { body: &same, mode: *mode, owner: *owner, budget: RegionBudget::default() }),
            &outline,
            &mut checkpoints,
            &limits,
            &mut go_on,
        )
        .unwrap();
        assert!(!done.replayed && done.work.steps == 0, "entry {k}: replayed");
        assert!(Arc::ptr_eq(done.outline.shared_index(), outline.shared_index()), "entry {k}: not the outline it was given");
        for r in outline.rings() {
            for (a, b, spans) in r.edge_spans() {
                for (i, s) in spans.iter().enumerate().filter(|(_, s)| s.interval.owner == Owner::Entry(*owner)) {
                    let end = spans.get(i + 1).map_or(b, |n| n.from);
                    assert!(done.changed.iter().any(|c| c.contains(s.from) && c.contains(end)), "entry {k}: a piece it owns of {a:?} → {b:?} is not reported");
                    checked += 1;
                }
            }
        }
        assert_eq!(done.changed, owner_bounds(&outline, Owner::Entry(*owner)));
    }
    assert!(checked > 20, "{checked} owned pieces checked");
}

/// A comb standing out of the ground's right side: a base, a right tooth, and a left tooth `first`
/// units wide (none for 0), a two-unit gap between them; in map units, at `(81, −50)`.
fn comb(first: i64) -> MultiPolygon {
    comb_notched(first, false)
}

/// [`comb`], with the right tooth's inner wall bent to a vertex at `(110, 5)` when `notched`: the
/// way across the gap at that height meets the tooth's boundary only at that vertex.
fn comb_notched(first: i64, notched: bool) -> MultiPolygon {
    let mut points = vec![(0, 0), (40, 0), (40, 100), (30, 100)];
    if notched {
        points.push((29, 55));
    }
    points.extend([(30, 10), (28, 10)]);
    if first > 0 {
        points.extend([(28, 100), (28 - first, 100), (28 - first, 10)]);
    }
    points.extend([(0, 10)]);
    units(&points.iter().map(|&(x, y)| (x + 81, y - 50)).collect::<Vec<_>>())
}

/// Coast addresses (notes-o5 §6): an address of an owner whose body did not change is the same; a
/// deleted owner's is gone; one a later entry covers is hidden; a replaced owner's goes to the edge
/// of the new body along its old segment, else to the nearest qualifying edge, never across the
/// body's boundary to another tooth; a stale one is refused.
#[test]
fn coast_addresses_follow_their_owners_through_deep_edits() {
    let limits = Limits::default();
    let ground = units(&[(-100, -100), (100, -100), (100, 100), (-100, 100)]);
    let cover = units(&[(-100, 50), (100, 50), (100, 150), (-100, 150)]);
    let stack = Stack { bodies: vec![(ground.clone(), Mode::Add, id(1)), (comb(0), Mode::Add, id(2)), (cover.clone(), Mode::Add, id(3))] };
    let (outline, checkpoints) = stack.fold().unwrap();
    let address = |owner: u64, body: &MultiPolygon, segment: u32, t: f64| CoastAddress { owner: Owner::Entry(id(owner)), segment, t, stamp: body_stamp(body) };
    // The segment of `body` between two points (map units), whichever way it runs.
    let segment_of = |body: &MultiPolygon, a: (i64, i64), b: (i64, i64)| {
        let (a, b) = (GridPoint::new(a.0 * Q, a.1 * Q), GridPoint::new(b.0 * Q, b.1 * Q));
        body.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).position(|e| e == (a, b) || e == (b, a)).unwrap() as u32
    };

    // Replace the comb by one with a tooth at the left: the base stays, so does its address.
    let toothed = comb(8);
    let ops = stack.ops();
    let done = deep_edit(
        StackOps { base: &Outline::empty(), ops: &ops },
        1,
        DeepEdit::Replace(StackOp::Body { body: &toothed, mode: Mode::Add, owner: id(2), budget: RegionBudget::default() }),
        &outline,
        &mut checkpoints.clone(),
        &limits,
        &mut go_on,
    )
    .unwrap();
    let change = EntryChange::Replaced { owner: id(2), old: &stack.bodies[1].0, new: &toothed, reach: 20 * Q };
    // The ground's bottom edge: another owner, the same address, on the coast.
    let bottom = address(1, &ground, segment_of(&ground, (-100, -100), (100, -100)), 0.5);
    assert_eq!(map_address(&bottom, &change, &done.outline), Mapped::Preserved(bottom));
    // The ground's top edge lies under the cover: hidden.
    let top = address(1, &ground, segment_of(&ground, (100, 100), (-100, 100)), 0.5);
    assert!(matches!(map_address(&top, &change, &done.outline), Mapped::Hidden { by: None, .. }));
    // The comb's right wall is in both bodies: by provenance, renumbered.
    let old = &stack.bodies[1].0;
    let wall = address(2, old, segment_of(old, (121, -50), (121, 50)), 0.25);
    match map_address(&wall, &change, &done.outline) {
        Mapped::Remapped { to, by: By::Provenance } => assert_eq!(to.segment, segment_of(&toothed, (121, -50), (121, 50))),
        other => panic!("the wall: {other:?}"),
    }
    // A stale address (taken on another body) is refused.
    let stale = address(2, &toothed, 0, 0.5);
    assert_eq!(map_address(&stale, &change, &done.outline), Mapped::Unresolved(Unresolved::Stale));

    // The other way: the tooth goes. An address on its right wall finds no edge: the right tooth's
    // wall runs the same way but lies across the gap's far side, the body's boundary.
    let back = EntryChange::Replaced { owner: id(2), old: &toothed, new: old, reach: 20 * Q };
    let gap_wall = address(2, &toothed, segment_of(&toothed, (109, -40), (109, 50)), 0.5);
    assert_eq!(map_address(&gap_wall, &back, &outline), Mapped::Unresolved(Unresolved::NoCandidate));
    // A narrower tooth: its outer wall moved a unit, found by the fallback, no farther than that.
    let narrow = comb(7);
    let thinner = EntryChange::Replaced { owner: id(2), old: &toothed, new: &narrow, reach: 20 * Q };
    let outer_wall = address(2, &toothed, segment_of(&toothed, (101, -40), (101, 50)), 0.5);
    match map_address(&outer_wall, &thinner, &outline) {
        Mapped::Remapped { to, by: By::Nearest { distance } } | Mapped::Hidden { at: to, by: Some(By::Nearest { distance }) } => {
            assert_eq!(to.segment, segment_of(&narrow, (102, -40), (102, 50)));
            assert!(distance <= Q as f64 + 1e-6, "{distance}");
        }
        other => panic!("the narrower tooth: {other:?}"),
    }

    // Deleting the comb: its addresses are gone, the others stay.
    let deleted = EntryChange::Deleted(id(2));
    assert_eq!(map_address(&wall, &deleted, &outline), Mapped::Deleted);
    assert_eq!(map_address(&bottom, &deleted, &outline), Mapped::Preserved(bottom));
}

/// Codex's review of O5a, P1: a set of checkpoints made over one base is not used over another,
/// even for the same operations (their keys were seeded from the base given, not the set's own),
/// and the result is the stack folded afresh over the base given; the set is then over that base.
#[test]
fn checkpoints_of_another_base_are_not_used() {
    let limits = Limits::default();
    let stack = Stack::random(11, 10, 300);
    let (_, mut over_empty) = stack.fold().unwrap();
    let base =
        stack_apply(&Outline::empty(), &units(&[(-400, -400), (400, -400), (400, 400), (-400, 400)]), Mode::Add, id(99), &limits, &RegionBudget::default())
            .unwrap()
            .outline;
    let (before, _) = stack.fold_over(&base).unwrap();
    let ops = stack.ops();
    let k = 4;
    let mut edited = stack.clone();
    edited.bodies.remove(k);
    let done = deep_edit(StackOps { base: &base, ops: &ops }, k, DeepEdit::Delete, &before, &mut over_empty, &limits, &mut go_on).unwrap();
    assert_eq!(done.work.from, 0, "a checkpoint of the empty base was used over another");
    assert_same("over another base", &done.outline, &edited.fold_over(&base).unwrap().0);
    // The set is now over this base: the next edit starts from one of its checkpoints.
    let ops = edited.ops();
    let mut again = edited.clone();
    again.bodies.remove(6);
    let next = deep_edit(StackOps { base: &base, ops: &ops }, 6, DeepEdit::Delete, &done.outline, &mut over_empty, &limits, &mut go_on).unwrap();
    assert!(next.work.from > 0, "the set was not brought over to the base");
    assert_same("the next edit over that base", &next.outline, &again.fold_over(&base).unwrap().0);
}

/// D146 PR 3: a set keys its base by the outline it holds (`Checkpoints::key_of`), not by hashing
/// it again. Another base outline is hashed, so the set is not used over it; an outline of the same
/// content in another allocation hashes to the same key, so it is.
#[test]
fn a_sets_base_is_known_by_the_outline_it_holds_and_any_other_is_hashed() {
    let limits = Limits::default();
    let stack = Stack::random(17, 10, 300);
    let square = |r: i64| {
        stack_apply(&Outline::empty(), &units(&[(-r, -r), (r, -r), (r, r), (-r, r)]), Mode::Add, id(99), &limits, &RegionBudget::default()).unwrap().outline
    };
    let (a, b) = (square(400), square(500));
    let ops = stack.ops();
    let (over_a, _) = stack.fold_over(&a).unwrap();
    // A set over `a`, its checkpoints made by an edit from the base.
    let mut set = Checkpoints::new(&a);
    let mut edited = stack.clone();
    edited.bodies.remove(1);
    let done = deep_edit(StackOps { base: &a, ops: &ops }, 1, DeepEdit::Delete, &over_a, &mut set, &limits, &mut go_on).unwrap();
    assert_eq!(set.key_of(&a), base_key(&a));
    assert!(!set.is_empty(), "the edit left checkpoints");
    let (edited_ops, k) = (edited.ops(), 6);
    let mut again = edited.clone();
    again.bodies.remove(k);
    // Over another outline: hashed, another key, the set not used.
    assert_eq!(set.key_of(&b), base_key(&b));
    let (over_b, _) = edited.fold_over(&b).unwrap();
    let other = deep_edit(StackOps { base: &b, ops: &edited_ops }, k, DeepEdit::Delete, &over_b, &mut set.clone(), &limits, &mut go_on).unwrap();
    assert_eq!(other.work.from, 0, "a set over one base outline was used over another");
    assert_same("over another base", &other.outline, &again.fold_over(&b).unwrap().0);
    // The same content in another allocation: the same key, the set used.
    let copy = Outline::new(a.to_region(), a.to_spans()).unwrap();
    assert!(!Arc::ptr_eq(copy.shared_index(), a.shared_index()));
    assert_eq!(set.key_of(&copy), set.key_of(&a));
    let same = deep_edit(StackOps { base: &copy, ops: &edited_ops }, k, DeepEdit::Delete, &done.outline, &mut set, &limits, &mut go_on).unwrap();
    assert!(same.work.from > 0, "a set was not used over a base of its content");
    assert_same("over a copy of its base", &same.outline, &again.fold_over(&a).unwrap().0);
}

/// Codex's review of O5a, P2: a cancellation is honoured at every step, the last one included,
/// also in a replay of one step; nothing changes, and the checkpoints are as they were.
#[test]
fn a_cancellation_at_any_step_changes_nothing() {
    let limits = Limits::default();
    let stack = Stack::random(13, 9, 300);
    let (outline, checkpoints) = stack.fold().unwrap();
    let ops = stack.ops();
    let mut one_step = false;
    for k in [0, 3, 6, ops.len() - 1] {
        let (_, mode, owner) = &stack.bodies[k];
        let body = units(&[(-20, -20), (20, -20), (20, 20), (-20, 20)]);
        let edit = DeepEdit::Replace(StackOp::Body { body: &body, mode: *mode, owner: *owner, budget: RegionBudget::default() });
        let steps =
            deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut checkpoints.clone(), &limits, &mut go_on).unwrap().work.steps;
        one_step |= steps == 1;
        let kept: Vec<(usize, [u8; 32])> = checkpoints.kept().iter().map(|c| (c.len, c.key)).collect();
        for at in 1..=steps {
            let mut cp = checkpoints.clone();
            let mut calls = 0;
            let cancelled = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut cp, &limits, &mut |_| {
                calls += 1;
                if calls == at { Flow::Cancel } else { Flow::Continue }
            });
            assert!(matches!(cancelled, Err(ReplayError::Cancelled { .. })), "entry {k}, cancelled at step {at} of {steps}: {:?}", cancelled.map(|_| ()));
            assert_eq!(cp.kept().iter().map(|c| (c.len, c.key)).collect::<Vec<_>>(), kept, "entry {k}, step {at}: the checkpoints changed");
        }
    }
    assert!(one_step, "no replay of one step");
}

/// #271b: under a byte cap (each operation's `budget.boolean.max_bytes`), each step's boolean is
/// given the cap less what the replay holds before the step, and is refused past it before it
/// runs. The least cap a replay passes at is above every step's own bound (`geom::boolean_bound`
/// of what it unites), by what the replay holds beside it; at that cap the result is the uncapped
/// one, bit for bit; one byte less is refused with `geom`'s `TooMuchMemory`, stated against the
/// operation's cap with the step's need (what the replay held and the boolean's bound), and the
/// caller's checkpoints as they were.
#[test]
fn a_capped_step_is_given_what_the_replay_leaves() {
    let limits = Limits::default();
    let stack = Stack::random(29, 9, 300);
    let (outline, checkpoints) = stack.fold().unwrap();
    let k = 2;
    let capped = |cap: u64| -> Vec<StackOp<'_>> {
        stack
            .ops()
            .into_iter()
            .map(|StackOp::Body { body, mode, owner, budget }| {
                let mut budget = budget;
                budget.boolean.max_bytes = cap;
                StackOp::Body { body, mode, owner, budget }
            })
            .collect()
    };
    // From the base, so that every step of the edited stack runs.
    let replay = |ops: &[StackOp<'_>], cp: &mut Checkpoints| {
        deep_edit(StackOps { base: &Outline::empty(), ops }, k, DeepEdit::Delete, &outline, cp, &limits, &mut go_on)
    };
    let open = replay(&stack.ops(), &mut Checkpoints::new(&Outline::empty())).unwrap();
    // Every step's own bound: the edited stack folded afresh.
    let mut beneath = Outline::empty();
    let mut bound = 0u64;
    for (i, op) in stack.ops().into_iter().enumerate().filter(|(i, _)| *i != k) {
        let StackOp::Body { body, mode, owner, budget } = op;
        bound = bound.max(fantasymapcraft_geom::boolean_bound(&beneath.to_region(), body, &budget.boolean).unwrap().bytes());
        beneath = stack_apply(&beneath, body, mode, owner, &limits, &budget).unwrap_or_else(|e| panic!("step {i}: {e:?}")).outline;
    }
    let passes = |cap: u64| replay(&capped(cap), &mut Checkpoints::new(&Outline::empty())).is_ok();
    assert!(passes(u64::MAX - 1) && !passes(0));
    let (mut lo, mut hi) = (0u64, u64::MAX - 1);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if passes(mid) { hi = mid } else { lo = mid }
    }
    assert!(hi > bound, "the least cap {hi} is not above the steps' bound {bound}: what the replay holds is not counted");
    let fits = replay(&capped(hi), &mut Checkpoints::new(&Outline::empty())).unwrap();
    assert_same("capped at the least cap it passes", &fits.outline, &open.outline);
    let mut cp = checkpoints.clone();
    let kept: Vec<(usize, [u8; 32])> = cp.kept().iter().map(|c| (c.len, c.key)).collect();
    let refused = deep_edit(
        StackOps { base: &Outline::empty(), ops: &capped(lo) },
        k,
        DeepEdit::Delete,
        &outline,
        &mut Checkpoints::new(&Outline::empty()),
        &limits,
        &mut go_on,
    );
    match refused {
        Err(ReplayError::Refused {
            error: fantasymapcraft_brush::BrushError::Geom(fantasymapcraft_geom::GeomError::TooMuchMemory { needed, cap }), ..
        }) => {
            assert!(cap == lo && needed > cap, "refused against the operation's cap {lo}: needed {needed}, cap {cap}");
        }
        other => panic!("not refused for its memory: {:?}", other.map(|e| e.work)),
    }
    // A populated checkpoint can skip the step that bound the from-base replay.
    // Find its own refusing cap, so this still exercises refusal with checkpoints
    // to preserve even when the owner/bucket phase binds an earlier step.
    let (mut cp_lo, mut cp_hi) = (0, hi);
    assert!(replay(&capped(cp_lo), &mut cp.clone()).is_err());
    while cp_hi - cp_lo > 1 {
        let mid = cp_lo + (cp_hi - cp_lo) / 2;
        if replay(&capped(mid), &mut cp.clone()).is_ok() { cp_hi = mid } else { cp_lo = mid }
    }
    let with_room = replay(&capped(cp_hi), &mut cp.clone()).unwrap();
    assert_same("capped with populated checkpoints", &with_room.outline, &open.outline);
    // A caller's checkpoints are as they were after a refusal.
    assert!(replay(&capped(cp_lo), &mut cp).is_err());
    assert_eq!(cp.kept().iter().map(|c| (c.len, c.key)).collect::<Vec<_>>(), kept, "a refused replay changed the checkpoints");
}

/// Codex's review of O5a, P2: the fallback's way may not pass through a vertex of either body's
/// boundary. Both combs have the right tooth's inner wall bent to a vertex on the way across the
/// gap; with the left tooth gone, an address on its gap wall finds no edge (the right tooth's far
/// wall lies beyond that vertex), as without the bend.
#[test]
fn the_fallback_does_not_pass_through_a_boundary_vertex() {
    let segment_of = |body: &MultiPolygon, a: (i64, i64), b: (i64, i64)| {
        let (a, b) = (GridPoint::new(a.0 * Q, a.1 * Q), GridPoint::new(b.0 * Q, b.1 * Q));
        body.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).position(|e| e == (a, b) || e == (b, a)).unwrap() as u32
    };
    let (toothed, bare) = (comb_notched(8, true), comb_notched(0, true));
    let wall = CoastAddress { owner: Owner::Entry(id(2)), segment: segment_of(&toothed, (109, -40), (109, 50)), t: 0.5, stamp: body_stamp(&toothed) };
    let gone = EntryChange::Replaced { owner: id(2), old: &toothed, new: &bare, reach: 20 * Q };
    assert_eq!(map_address(&wall, &gone, &Outline::empty()), Mapped::Unresolved(Unresolved::NoCandidate));
}

/// Codex's review of O5a, P2: a ring split in several hands its addresses to any of them. A strip
/// becomes three rectangles; the middle one, a unit higher, keeps the strip's bottom edge, and an
/// address on the strip's top above it goes to the middle one's top.
#[test]
fn an_address_on_a_split_ring_finds_the_part_it_lies_over() {
    let strip = units(&[(0, 0), (100, 0), (100, 10), (0, 10)]);
    let parts = {
        let r =
            |x0: i64, x1: i64, h: i64| vec![GridPoint::new(x0 * Q, 0), GridPoint::new(x1 * Q, 0), GridPoint::new(x1 * Q, h * Q), GridPoint::new(x0 * Q, h * Q)];
        MultiPolygon::from_loops(&[r(0, 40, 10), r(45, 55, 11), r(60, 100, 10)], &Limits::default(), &BooleanBudget::default()).unwrap()
    };
    let top = strip.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).position(|(a, b)| a.y == 10 * Q && b.y == 10 * Q).unwrap();
    let t = 0.5;
    let addr = CoastAddress { owner: Owner::Entry(id(1)), segment: top as u32, t, stamp: body_stamp(&strip) };
    let change = EntryChange::Replaced { owner: id(1), old: &strip, new: &parts, reach: 5 * Q };
    let middle_top = parts.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).position(|(a, b)| a.y == 11 * Q && b.y == 11 * Q).unwrap() as u32;
    match map_address(&addr, &change, &Outline::empty()) {
        Mapped::Hidden { at, by: Some(By::Nearest { distance }) } => {
            assert_eq!(at.segment, middle_top);
            assert!((distance - Q as f64).abs() < 1e-6, "{distance}");
        }
        other => panic!("{other:?}"),
    }
}

/// Codex's verify of O5a, P2: only the address's own segment may touch the way at its start. Here
/// the old ring is a sliver: its other long edge passes a twenty-thousandth of a quantum from the
/// address, and the way to the candidate crosses it there. It is met, not taken for the source.
#[test]
fn the_fallback_does_not_cross_a_thin_corner_beside_its_start() {
    let old = poly(&[(0, 0), (2, 10_000), (1, 10_000)]).unwrap();
    let new = poly(&[(-12, -100), (-12, 9999), (2, 9999), (2, 10_000), (-13, 10_000)]).unwrap();
    let (a, b) = (GridPoint::new(0, 0), GridPoint::new(2, 10_000));
    let edges: Vec<_> = old.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect();
    let (segment, t) = match edges.iter().position(|&e| e == (a, b)) {
        Some(i) => (i, 0.00005),
        None => (edges.iter().position(|&e| e == (b, a)).unwrap(), 1.0 - 0.00005),
    };
    let addr = CoastAddress { owner: Owner::Entry(id(1)), segment: segment as u32, t, stamp: body_stamp(&old) };
    let change = EntryChange::Replaced { owner: id(1), old: &old, new: &new, reach: 13 };
    assert_eq!(map_address(&addr, &change, &Outline::empty()), Mapped::Unresolved(Unresolved::NoCandidate));
}

/// The coordinator's ruling on the verify round: where an end of the fallback's way is exactly a
/// vertex, the edge of the same ring sharing it may touch the way there. A square shrinks by a unit
/// at its right and top: an address near the top of its right side goes to the new right side's
/// top corner; one at the square's lower right vertex (`t` 0) goes to the new lower right corner of
/// a square raised a unit. Without the allowance the edges at the corners block both ways.
#[test]
fn the_fallback_reaches_a_corner_and_leaves_a_vertex() {
    let square = units(&[(0, 0), (100, 0), (100, 100), (0, 100)]);
    let edges = |m: &MultiPolygon| m.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
    // The vertical side at `x` (map units), and the parameter of height `y` along it, whichever
    // way it runs.
    let side = |m: &MultiPolygon, x: i64, y: f64| {
        let (k, (a, b)) = edges(m).into_iter().enumerate().find(|(_, (a, b))| a.x == x * Q && b.x == x * Q).unwrap();
        (k as u32, (y * Q as f64 - a.y as f64) / (b.y - a.y) as f64)
    };
    for (name, new, from, to) in
        [("to a corner", units(&[(0, 0), (99, 0), (99, 99), (0, 99)]), 99.5, 99.0), ("from a vertex", units(&[(0, 1), (99, 1), (99, 100), (0, 100)]), 0.0, 1.0)]
    {
        let (segment, t) = side(&square, 100, from);
        let addr = CoastAddress { owner: Owner::Entry(id(1)), segment, t, stamp: body_stamp(&square) };
        let change = EntryChange::Replaced { owner: id(1), old: &square, new: &new, reach: 3 * Q };
        match map_address(&addr, &change, &Outline::empty()) {
            Mapped::Hidden { at, by: Some(By::Nearest { .. }) } => assert_eq!((at.segment, at.t), side(&new, 99, to), "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// E4 for what is derived (P1b-O5b; O5a checked the stored outline): after a deep edit, the
/// derived edge and the water line differ from the ones before only inside the areas the edit
/// reports, far ones included, each grown by the edge's influence (`Detailed::changed_in`) and the
/// line's reach (`ConsequenceSet::next_in`), unless a derivation gave a ring back as stored (the
/// edge's stated exception: the whole object); and the edge derived from the one before over
/// those areas (`derive_in`) is the fresh one.
#[test]
fn what_is_derived_differs_only_inside_a_deep_edits_reported_areas() {
    use std::collections::BTreeMap;
    let (limits, budget) = (Limits::default(), EdgeBudget::default());
    let rough = |n: u64| EdgeStyle::of(&land_rough(), fantasymapcraft_base::Seed(n), 1.0, &fantasymapcraft_brush_model::Overrides::default()).unwrap();
    let styles: BTreeMap<Owner, EdgeStyle> = (1..64).map(|n| (Owner::Entry(id(n)), rough(n))).collect();
    let line = WaterLine::new(Mu(1.5), Mu(0.15)).unwrap();
    let outside = |edges: Vec<(GridPoint, GridPoint)>, areas: &[GridRect]| {
        let mut v: Vec<_> = edges.into_iter().filter(|(a, b)| !areas.iter().any(|r| r.intersects(&GridRect::new(*a, *b)))).collect();
        v.sort();
        v
    };
    let detailed_edges = |d: &Detailed| d.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
    let line_edges = |m: &MultiPolygon| m.rings().flat_map(|r| r.edges().collect::<Vec<_>>()).collect::<Vec<_>>();
    let (mut checked, mut whole, mut far) = (0, 0, 0);
    for seed in 0..4u64 {
        let stack = Stack::random(seed + 77, 18, 600);
        let Ok((outline, checkpoints)) = stack.fold() else { continue };
        let ops = stack.ops();
        let before = derive(&outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
        let set = ConsequenceSet::derive(id(1), 1, &before, line, &limits, &WaterBudget::default()).unwrap();
        let mut rng = Rng(seed);
        for (k, (old, mode, owner)) in stack.bodies.iter().enumerate().take(stack.bodies.len() - 1) {
            let replacement = rng.body(600);
            for edit in [DeepEdit::Delete, DeepEdit::Replace(StackOp::Body { body: &replacement, mode: *mode, owner: *owner, budget: RegionBudget::default() })]
            {
                let mut cp = checkpoints.clone();
                let Ok(done) = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, k, edit, &outline, &mut cp, &limits, &mut go_on) else { continue };
                if done.changed.is_empty() {
                    continue;
                }
                let after = derive_in(&done.outline, &styles, Lod::FULL, &limits, &budget, Some((&before.cache, &done.changed))).unwrap();
                let fresh = derive(&done.outline, &styles, Lod::FULL, &limits, &budget, None).unwrap();
                assert!(after.rings().eq(fresh.rings()) && after.cache == fresh.cache, "seed {seed}, entry {k}: derived over the areas, not the fresh edge");
                let Some(areas) = after.changed_in(&before, &done.changed).unwrap() else {
                    whole += 1;
                    continue;
                };
                assert_eq!(outside(detailed_edges(&before), &areas), outside(detailed_edges(&after), &areas), "seed {seed}, entry {k}: the edge outside");
                let step = Revision { revision: 2, previous: &before, detailed: &after, dirty: done.changed[0] };
                let (next, change) = set.next_in(&step, &done.changed, line, &limits, &WaterBudget::default()).unwrap();
                match change {
                    SetChanges::None => assert_eq!(next.line, set.line),
                    SetChanges::Within(within) => {
                        assert_eq!(
                            outside(line_edges(&set.line), &within),
                            outside(line_edges(&next.line), &within),
                            "seed {seed}, entry {k}: the line outside"
                        )
                    }
                    SetChanges::Whole => panic!("seed {seed}, entry {k}: the line changed whole where the edge did not"),
                }
                // A reported area away from the edited bodies: what is derived differs out there.
                let mut bodies = old.bounds().unwrap();
                if let DeepEdit::Replace(_) = edit {
                    bodies = bodies.union(replacement.bounds().unwrap());
                }
                far += usize::from(done.changed.iter().any(|c| !c.intersects(&bodies)));
                checked += 1;
            }
        }
    }
    println!("{checked} deep edits checked, {whole} under the stated exception, {far} with an area away from the bodies");
    assert!(checked > 60 && far > 0, "{checked} deep edits checked, {far} with an area away from the bodies");
}

// Through the cells (D146, PR 1) ---------------------------------------------------------------

/// A rectangle in quanta.
fn rect_q(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]).unwrap()
}

/// `stack` folded over `base` in the cells (`stack_apply_in`, which equals the whole ring's fold
/// bit for bit: region invariant 6), with the checkpoints its appends leave.
fn fold_in_cells(stack: &Stack, base: &Outline) -> (Outline, Checkpoints) {
    let limits = Limits::default();
    let mut cells = region_cells(base, &limits).unwrap();
    let mut checkpoints = Checkpoints::new(base);
    let mut outline = base.clone();
    for op in stack.ops() {
        let StackOp::Body { body, mode, owner, budget } = op;
        outline = stack_apply_in(&mut cells, body, mode, owner, &limits, &budget).unwrap().0.outline;
        checkpoints.appended(&op, &outline);
    }
    (outline, checkpoints)
}

/// The counters a deep edit's work is held flat by: the cell steps' (summed) and the whole-ring
/// steps' segments.
fn replay_counters(w: &fantasymapcraft_region::ReplayWork) -> Vec<(&'static str, u64)> {
    let mut out = w.cells.counters().to_vec();
    out.push(("segments", w.segments));
    out
}

/// D146 (PR 1), §5 "Locality of work" for deep edits: in a stack of a comb coast (a fill) and
/// sixteen of the window's edits above it ([`crate::cells::window_edits`]), a delete 10 deep
/// replays its entries in the cells, so on combs of about 15k, 60k and 250k vertices with 64 lakes
/// its steps' work is about the same: every `CellWork` counter summed over the steps, and the
/// whole-ring steps' segments, at most 1.10 times the 15k coast's plus 64 a step (and what reading
/// down taller trees adds, D106). No step goes through the whole outline; only the start's index
/// grows with the coast (`indexed`, the start's vertices). The result is the edited stack folded
/// afresh. The counters are printed; no timings.
#[test]
fn the_work_of_a_deep_edit_follows_the_entries_it_replays_not_the_coast() {
    let limits = Limits::default();
    let mut runs = Vec::new();
    for vertices in [15_000, 60_000, 250_000] {
        let mut stack = Stack { bodies: vec![(crate::cells::comb(vertices, 64), Mode::Add, id(1))] };
        stack.bodies.extend(crate::cells::window_edits((60, -2)).into_iter().take(16).enumerate().map(|(n, (b, m))| (b, m, id(n as u64 + 2))));
        let (outline, mut checkpoints) = fold_in_cells(&stack, &Outline::empty());
        let starts: Vec<(usize, usize)> = checkpoints.kept().iter().map(|c| (c.len, c.outline.vertex_count())).collect();
        let k = stack.bodies.len() - 10;
        let mut edited = stack.clone();
        edited.bodies.remove(k);
        let done =
            deep_edit(StackOps { base: &Outline::empty(), ops: &stack.ops() }, k, DeepEdit::Delete, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
        assert_same(&format!("{vertices} vertices"), &done.outline, &fold_in_cells(&edited, &Outline::empty()).0);
        let w = done.work;
        let start = starts.iter().find(|s| s.0 == w.from).map(|s| s.1 as u64);
        println!(
            "{vertices} vertices ({} stored): from {}, {} steps, whole {}, indexed {}, segments {}, compared {}, cell work {}: {:?}",
            outline.vertex_count(),
            w.from,
            w.steps,
            w.whole,
            w.indexed,
            w.segments,
            w.compared,
            w.cells.counters().iter().map(|c| c.1).sum::<u64>(),
            w.cells.counters()
        );
        assert!(w.from > 0 && w.steps > 0, "{vertices} vertices: from a checkpoint, with steps");
        assert_eq!((w.whole, w.cells.why), (0, None), "{vertices} vertices: a step went through the whole outline");
        assert_eq!(Some(w.indexed), start, "{vertices} vertices: the start's vertices indexed, once");
        runs.push((vertices, outline.vertex_count(), w));
    }
    let (_, ns, small) = runs[0];
    for &(vertices, nl, large) in &runs[1..] {
        assert_eq!((large.from, large.steps), (small.from, small.steps), "{vertices} vertices: the same steps");
        let steps = large.steps as u64;
        let more = crate::cells::levels(nl).saturating_sub(crate::cells::levels(ns));
        for ((label, a), (_, b)) in replay_counters(&small).into_iter().zip(replay_counters(&large)) {
            let per_level = crate::cells::PER_LEVEL.iter().find(|(name, _)| *name == label).map_or(0, |(_, c)| *c);
            let allowed = a + a / 10 + 64 * steps + per_level * more * steps;
            assert!(b <= allowed, "{vertices} against 15k vertices, {label}: {a} against {b}, at most {allowed} ({more} levels more)");
        }
        assert!(large.indexed > small.indexed, "{vertices} vertices: the index is built of the start");
    }
}

/// D146 (PR 1): a step the cells cannot take goes through the whole outline inside the replay, and
/// the steps after it go on in the index carried to its result. #243's case (H4's, at grid offset
/// (0, ½)) and a seeded sweep of stacks that put a vertex beside a long edge
/// ([`crate::cells::beside_a_long_edge`]), each with two entries above it and a far entry below
/// it that is deleted, so the replay runs every step from the base: the result equals the edited
/// stack folded afresh by the whole ring, and so does every checkpoint the edit leaves (the prefix
/// of its length). #243's case and part of the sweep go whole (`ReplayWork::whole`, the reason
/// `Whole::Refused`), never every step.
#[test]
fn a_step_the_cells_cannot_take_goes_whole_and_gives_the_stack_folded_afresh() {
    use crate::ownership::oracle::Kind;
    let limits = Limits::default();
    let half = (1i64 << fantasymapcraft_region::CELL_LOG2) / 2;
    let (_, h4) = crate::ownership::corner_cases().into_iter().find(|(name, _)| *name == "a cut edge's kept piece crossing its ring far away").unwrap();
    let h4: Vec<(MultiPolygon, Mode)> = h4
        .iter()
        .map(|e| match &e.kind {
            Kind::Body { body, mode } => (crate::cells::shifted(body, 0, half), *mode),
        })
        .collect();
    let mut cases = vec![("#243".to_owned(), h4)];
    cases.extend((0..32u64).map(|seed| (format!("seed {seed}"), crate::cells::beside_a_long_edge(0x243_0000 + seed))));
    let (mut checked, mut went_whole) = (0, 0);
    for (name, bodies) in cases {
        let mut stack = Stack { bodies: vec![(rect_q(-2_000 * Q, -2_000 * Q, -1_990 * Q, -1_990 * Q), Mode::Add, id(1))] };
        stack.bodies.extend(bodies.into_iter().enumerate().map(|(i, (b, m))| (b, m, id(i as u64 + 2))));
        stack.bodies.push((units(&[(-40, -40), (40, -40), (40, 40), (-40, 40)]), Mode::Remove, id(90)));
        stack.bodies.push((units(&[(-100, 20), (100, 20), (100, 30), (-100, 30)]), Mode::Add, id(91)));
        let Ok((outline, _)) = stack.fold() else { continue };
        let mut edited = stack.clone();
        edited.bodies.remove(0);
        let Ok((fresh, _)) = edited.fold() else { continue };
        let mut checkpoints = Checkpoints::new(&Outline::empty());
        let done =
            deep_edit(StackOps { base: &Outline::empty(), ops: &stack.ops() }, 0, DeepEdit::Delete, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
        assert_same(&name, &done.outline, &fresh);
        for c in checkpoints.kept() {
            let prefix = Stack { bodies: edited.bodies[..c.len].to_vec() };
            assert_same(&format!("{name}, checkpoint {}", c.len), &c.outline, &prefix.fold().unwrap().0);
        }
        let w = done.work;
        assert!(w.whole < w.steps as u64, "{name}: every step went through the whole outline ({w:?})");
        if w.whole > 0 {
            assert_eq!(w.cells.why, Some(Whole::Refused), "{name}");
            went_whole += 1;
        }
        if name == "#243" {
            assert!(w.whole >= 1, "#243's case went through the cells");
        }
        checked += 1;
    }
    println!("{checked} stacks, {went_whole} with a step through the whole outline");
    assert!(checked > 24 && went_whole >= 4, "{checked} stacks, {went_whole} with a step through the whole outline");
}

/// D146 (PR 1): a deep edit over a base awaiting the pairing rule ([`crate::cells::touching_holes`],
/// an outline stored before it) takes its first step through the whole outline
/// (`Whole::Unpaired`), builds its index again once, for that step's result, which is paired, and
/// takes every later step in the cells. The result equals the edited stack folded afresh over that
/// base by the whole ring; the vertices indexed are the base's and that result's.
#[test]
fn a_deep_edit_over_an_outline_awaiting_the_pairing_rule_rebuilds_its_index_once() {
    let limits = Limits::default();
    let base = crate::cells::touching_holes();
    let stack = Stack {
        bodies: vec![
            (rect_q(0, 200_000, 1000, 201_000), Mode::Add, id(2)),
            (rect_q(5000, 3000, 7000, 7000), Mode::Remove, id(3)),
            (rect_q(10_000, -3000, 12_000, 3000), Mode::Remove, id(4)),
            (rect_q(-1000, 4000, 3000, 9000), Mode::Add, id(5)),
            (rect_q(-4000, -4500, 14_000, -4000), Mode::Remove, id(6)),
        ],
    };
    let (outline, _) = stack.fold_over(&base).unwrap();
    let k = 1;
    let mut edited = stack.clone();
    edited.bodies.remove(k);
    let (fresh, _) = edited.fold_over(&base).unwrap();
    let mut checkpoints = Checkpoints::new(&base);
    let done = deep_edit(StackOps { base: &base, ops: &stack.ops() }, k, DeepEdit::Delete, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
    assert_same("over the stored base", &done.outline, &fresh);
    let w = done.work;
    let StackOp::Body { body, mode, owner, budget } = edited.ops()[0];
    let first = stack_apply(&base, body, mode, owner, &limits, &budget).unwrap().outline;
    assert_eq!((w.from, w.steps), (0, edited.bodies.len()), "every step from the base");
    assert_eq!((w.whole, w.cells.why), (1, Some(Whole::Unpaired)), "the first step only through the whole outline");
    assert_eq!(w.cells.carry.rebuilt, 1, "the index built again once");
    assert_eq!(w.indexed, (base.vertex_count() + first.vertex_count()) as u64, "the base's vertices and the first result's");
}

/// The stack of the capped replays: a comb coast of `vertices` (entry 1) and three of the window's
/// strokes above it, folded in the cells, with the checkpoints its appends leave (the comb's among
/// them). Deleting the first stroke replays the other two from the comb's checkpoint.
fn capped_case(vertices: i64) -> (Stack, Outline, Checkpoints) {
    let mut stack = Stack { bodies: vec![(crate::cells::comb(vertices, 64), Mode::Add, id(1))] };
    stack.bodies.extend(crate::cells::window_edits((60, -2)).into_iter().take(3).enumerate().map(|(n, (b, m))| (b, m, id(n as u64 + 2))));
    let (outline, checkpoints) = fold_in_cells(&stack, &Outline::empty());
    (stack, outline, checkpoints)
}

/// The delete of [`capped_case`]'s first stroke, its operations capped at `cap` bytes (only the
/// last when `last_only`), from a copy of its checkpoints; and what each step reported held.
fn replay_capped(case: &(Stack, Outline, Checkpoints), cap: u64, last_only: bool) -> (Result<fantasymapcraft_region::Edited, ReplayError>, Vec<u64>) {
    let (stack, outline, checkpoints) = case;
    let n = stack.bodies.len();
    let ops: Vec<StackOp<'_>> = stack
        .ops()
        .into_iter()
        .enumerate()
        .map(|(i, StackOp::Body { body, mode, owner, budget })| {
            let mut budget = budget;
            if !last_only || i + 1 == n {
                budget.boolean.max_bytes = cap;
            }
            StackOp::Body { body, mode, owner, budget }
        })
        .collect();
    let mut cp = checkpoints.clone();
    let mut held = Vec::new();
    let done = deep_edit(StackOps { base: &Outline::empty(), ops: &ops }, 1, DeepEdit::Delete, outline, &mut cp, &Limits::default(), &mut |p| {
        held.push(p.held);
        Flow::Continue
    });
    (done, held)
}

/// D146 (PR 1), the coordinator's ruling on the first stop, test (i): a replay whose cap is below
/// the exact size of its start's index cannot build it (`geom` refuses the first growth past the
/// cap), so every step goes through today's whole-ring path with today's room: the edit is taken,
/// with the result of the uncapped replay, no vertex indexed and every step whole.
#[test]
fn a_replay_capped_below_its_index_goes_through_the_whole_ring_with_its_result() {
    let case = capped_case(15_000);
    let start = case.2.kept().iter().find(|c| c.len == 1).map(|c| c.outline.clone()).unwrap();
    let index = region_cells(&start, &Limits::default()).unwrap().heap_bytes();
    let (open, _) = replay_capped(&case, u64::MAX, false);
    let open = open.unwrap();
    assert!(open.work.whole == 0 && open.work.indexed > 0, "uncapped, in the cells: {:?}", open.work);
    let (capped, _) = replay_capped(&case, index - 1, false);
    let capped = capped.unwrap_or_else(|e| panic!("capped one byte below the index ({index} bytes): {e:?}"));
    assert_same("capped below the index", &capped.outline, &open.outline);
    let w = capped.work;
    assert_eq!((w.indexed, w.whole, w.from), (0, w.steps as u64, open.work.from), "every step whole, no vertex indexed: {w:?}");
    assert!(w.whole > 0);
}

/// The least cap in `0..2^40` that `ok` holds at, `ok` holding past it.
fn least_cap(ok: &dyn Fn(u64) -> bool) -> u64 {
    let (mut lo, mut hi) = (0u64, 1u64 << 40);
    assert!(ok(hi) && !ok(lo));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if ok(mid) { hi = mid } else { lo = mid }
    }
    hi
}

/// D146 (PR 1), the coordinator's ruling on the first stop, test (ii) as the comb allows it (its
/// index holds more than the whole-ring boolean's bound at every size, so no cap lies between the
/// two): with only the last step capped, the least cap at which that step stays in the cells runs
/// it locally with the uncapped result; one byte under it the cells yield (the index is dropped)
/// and the step goes through the whole ring, with the same result; and one byte under the least
/// cap the edit passes at all (the whole ring's, below the cells') it is refused cleanly for its
/// memory.
#[test]
fn a_capped_step_stays_in_the_cells_where_they_fit_and_yields_to_the_whole_ring_where_not() {
    let case = capped_case(15_000);
    let (open, _) = replay_capped(&case, u64::MAX, true);
    let open = open.unwrap();
    let local = least_cap(&|cap| replay_capped(&case, cap, true).0.is_ok_and(|e| e.work.whole == 0));
    let taken = least_cap(&|cap| replay_capped(&case, cap, true).0.is_ok());
    println!("the last step in the cells from {local} bytes, the edit taken from {taken}");
    assert!(taken < local, "the edit is taken below where the cells fit ({taken} against {local})");
    let at = replay_capped(&case, local, true).0.unwrap();
    assert_eq!((at.work.whole, at.work.indexed > 0), (0, true), "at the least cap for the cells: {:?}", at.work);
    assert_same("in the cells", &at.outline, &open.outline);
    let under = replay_capped(&case, local - 1, true).0.unwrap_or_else(|e| panic!("one byte under the cells' cap, refused: {e:?}"));
    assert!(under.work.whole >= 1, "one byte under the cells' cap, a step whole: {:?}", under.work);
    assert_same("yielded to the whole ring", &under.outline, &open.outline);
    match replay_capped(&case, taken - 1, true).0 {
        Err(ReplayError::Refused {
            error: fantasymapcraft_brush::BrushError::Geom(fantasymapcraft_geom::GeomError::TooMuchMemory { needed, cap }), ..
        }) => {
            assert!(cap == taken - 1 && needed > cap, "refused against its cap: needed {needed}, cap {cap}");
        }
        other => panic!("one byte under the least cap, not refused for its memory: {:?}", other.map(|e| e.work)),
    }
}

/// #419: a cap funding the fold need not fund the optional final tree rebuild.
#[test]
fn a_fold_that_fits_without_final_sharing_keeps_its_valid_result() {
    use fantasymapcraft_brush_model::outline::chunk::NodeVisit;
    let loops: Vec<_> = (0..1000)
        .map(|i| {
            let x = i * 10 * Q;
            vec![GridPoint::new(x, 0), GridPoint::new(x + Q, 0), GridPoint::new(x, Q)]
        })
        .collect();
    let islands = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap();
    let stack = Stack {
        bodies: vec![
            (islands, Mode::Add, id(1)),
            (units(&[(-60, -40), (-40, -40), (-40, -20), (-60, -20)]), Mode::Add, id(2)),
            (units(&[(-30, -40), (-10, -40), (-10, -20), (-30, -20)]), Mode::Add, id(3)),
        ],
    };
    let (outline, checkpoints) = fold_in_cells(&stack, &Outline::empty());
    let case = (stack, outline, checkpoints);
    let shared = replay_capped(&case, u64::MAX, true).0.unwrap();
    let cap = least_cap(&|cap| replay_capped(&case, cap, true).0.is_ok());
    let unshared = replay_capped(&case, cap, true).0.unwrap();
    assert_same("fold without sharing", &unshared.outline, &shared.outline);
    assert_eq!(base_key(&unshared.outline), base_key(&shared.outline), "content identity ignores sharing");
    assert!(unshared.sharing_bytes <= cap);
    assert!(unshared.outline.reshare_charge(&case.1) > cap - unshared.sharing_bytes);
    let addresses = |outline: &Outline| {
        let mut out = std::collections::BTreeSet::new();
        outline.visit_nodes(&mut |node| {
            out.insert(node.addr());
            NodeVisit::Descend
        });
        out
    };
    let before = addresses(&case.1);
    assert!(addresses(&unshared.outline).intersection(&before).count() < addresses(&shared.outline).intersection(&before).count());
    assert!(!unshared.changed.is_empty());
    assert!(replay_capped(&case, cap - 1, true).0.is_err(), "below the fold's cap still refuses");
}

/// D146 PR 4: a deep edit handed a cell index of a version of its stack's outline (as a host keeps
/// one for the object it paints: here the index its appends were made in, describing the top)
/// replays in it, carried to its start, and builds none (`indexed` 0); the result is the edited
/// stack folded afresh, and the index comes back describing the very outline it gives, holding
/// what a fresh index of it holds. Handed back to the next deep edit, it serves that one too. A
/// restyle that keeps the body hands it back describing the outline before, which it gives.
#[test]
fn a_deep_edit_handed_an_index_replays_in_it_and_hands_it_back_describing_its_result() {
    let limits = Limits::default();
    let mut stack = Stack { bodies: vec![(crate::cells::comb(15_000, 64), Mode::Add, id(1))] };
    stack.bodies.extend(crate::cells::window_edits((60, -2)).into_iter().take(16).enumerate().map(|(n, (b, m))| (b, m, id(n as u64 + 2))));
    let mut cells = region_cells(&Outline::empty(), &limits).unwrap();
    let mut checkpoints = Checkpoints::new(&Outline::empty());
    let mut outline = Outline::empty();
    for op in stack.ops() {
        let StackOp::Body { body, mode, owner, budget } = op;
        outline = stack_apply_in(&mut cells, body, mode, owner, &limits, &budget).unwrap().0.outline;
        checkpoints.appended(&op, &outline);
    }
    let mut handed = Some(cells);
    for depth in [10, 4] {
        let k = stack.bodies.len() - depth;
        let ops = stack.ops();
        let keys: Vec<OpKey> = ops.iter().map(StackOp::key).collect();
        let keyed = KeyedOps { base: &Outline::empty(), keys: &keys, from: 0, ops: &ops, cells: handed.take() };
        let done = deep_edit_keyed(keyed, k, KeyedEdit::Delete, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
        let mut edited = stack.clone();
        edited.bodies.remove(k);
        assert_same(&format!("{depth} deep"), &done.outline, &fold_in_cells(&edited, &Outline::empty()).0);
        let w = done.work;
        assert!(w.from > 0 && w.steps > 0 && w.whole == 0, "{depth} deep: from a checkpoint, in the cells: {w:?}");
        assert_eq!(w.indexed, 0, "{depth} deep: the replay built an index");
        let back = done.cells.unwrap_or_else(|| panic!("{depth} deep: the index was not handed back"));
        assert!(Arc::ptr_eq(back.outline().shared_index(), done.outline.shared_index()), "{depth} deep: the index describes another outline");
        let fresh = region_cells(&done.outline, &limits).unwrap();
        assert!(back.index().contents() == fresh.index().contents(), "{depth} deep: the index differs from a fresh one");
        (stack, outline, handed) = (edited, done.outline, Some(back));
    }
    // A restyle that keeps the body: the outline before, and the index describing it.
    let ops = stack.ops();
    let keys: Vec<OpKey> = ops.iter().map(StackOp::key).collect();
    let k = ops.len() - 2;
    let same = KeyedEdit::Replace(ops[k], keys[k]);
    let keyed = KeyedOps { base: &Outline::empty(), keys: &keys, from: k, ops: &ops[k..=k], cells: handed };
    let done = deep_edit_keyed(keyed, k, same, &outline, &mut checkpoints, &limits, &mut go_on).unwrap();
    assert!(!done.replayed, "the restyle keeps the body");
    let back = done.cells.expect("the index is handed back");
    assert!(Arc::ptr_eq(back.outline().shared_index(), outline.shared_index()), "the index describes another outline");
}

/// #341: a deep edit handed no index hands back the one its replay built of its start, carried to
/// the outline it gives and holding what a fresh index of it holds, where it fits through the final
/// sharing: within the last step's cap, beside what the replay held at that step (the index with
/// it) and the sharing ([`SHARE_PER_VERTEX`] a vertex of the result). One byte under that, the
/// replay is the same, in the cells, but the index is dropped before the sharing. Handing it back
/// costs no work: the index is moved to the shared result, which holds the very region, not
/// carried to it by what they do not share (from the base, every edge; 13 times the test's time on
/// a 200k coast before this was seen, #341).
#[test]
fn a_deep_edit_hands_back_the_index_it_built_only_where_it_fits_through_the_sharing() {
    let case = capped_case(15_000);
    let (open, held) = replay_capped(&case, u64::MAX, true);
    let open = open.unwrap();
    let fits = held.last().unwrap() + SHARE_PER_VERTEX * open.outline.vertex_count() as u64;
    let dropped = replay_capped(&case, fits - 1, true).0.unwrap().work;
    for (cap, kept) in [(u64::MAX, true), (fits, true), (fits - 1, false)] {
        let done = replay_capped(&case, cap, true).0.unwrap_or_else(|e| panic!("cap {cap}: refused: {e:?}"));
        assert_same(&format!("cap {cap}"), &done.outline, &open.outline);
        assert!(done.work.whole == 0 && done.work.indexed > 0, "cap {cap}: built in the cells: {:?}", done.work);
        let Some(back) = done.cells else {
            assert!(!kept, "cap {cap}: the index it built was not handed back ({fits} fit)");
            continue;
        };
        assert!(kept, "cap {cap}: the index was held through the sharing past the cap ({fits} needed)");
        assert_eq!(done.work, dropped, "cap {cap}: handing the index back cost work beyond the replay's");
        assert!(Arc::ptr_eq(back.outline().shared_index(), done.outline.shared_index()), "cap {cap}: the index describes another outline");
        let fresh = region_cells(&done.outline, &Limits::default()).unwrap();
        assert!(back.index().contents() == fresh.index().contents(), "cap {cap}: the index differs from a fresh one");
    }
}

/// #341, review of PR 4b (F1): a delete of the top entry from the checkpoint beneath it replays
/// no step, and an index handed over is carried to that checkpoint. It comes back by the rule any
/// other does: where it fits through the final sharing within the deleted operation's cap, beside
/// what the replay holds (the index with it). The least cap it comes back at holds more than the
/// index and the sharing; one byte under that, the result is the same and the index is dropped.
#[test]
fn a_delete_of_the_top_entry_replays_no_step_and_hands_the_index_back_only_where_it_fits_through_the_sharing() {
    let (stack, outline, checkpoints) = capped_case(15_000);
    let n = stack.bodies.len();
    let handed = region_cells(&outline, &Limits::default()).unwrap();
    let mut edited = stack.clone();
    edited.bodies.remove(n - 1);
    let fresh = fold_in_cells(&edited, &Outline::empty()).0;
    let delete = |cap: u64| {
        let ops: Vec<StackOp<'_>> = stack
            .ops()
            .into_iter()
            .map(|StackOp::Body { body, mode, owner, mut budget }| {
                budget.boolean.max_bytes = cap;
                StackOp::Body { body, mode, owner, budget }
            })
            .collect();
        let keys: Vec<OpKey> = ops.iter().map(StackOp::key).collect();
        let mut cp = checkpoints.clone();
        let keyed = KeyedOps { base: &Outline::empty(), keys: &keys, from: 0, ops: &ops, cells: Some(handed.clone()) };
        let original = format!("{cp:?}");
        let done = match deep_edit_keyed(keyed, n - 1, KeyedEdit::Delete, &outline, &mut cp, &Limits::default(), &mut go_on) {
            Ok(done) => done,
            Err(e) => {
                assert_eq!(format!("{cp:?}"), original, "cap {cap}: a refusal changed checkpoints");
                assert!(
                    matches!(e, ReplayError::Refused { error: fantasymapcraft_brush::BrushError::Geom(fantasymapcraft_geom::GeomError::TooMuchMemory { needed, cap: reserved }), .. } if reserved == cap && needed > cap),
                    "cap {cap}: dishonest refusal: {e:?}"
                );
                return Err(e);
            }
        };
        assert_same(&format!("cap {cap}"), &done.outline, &fresh);
        assert_eq!((done.work.from, done.work.steps), (n - 1, 0), "cap {cap}: from the checkpoint beneath the top, no step");
        Ok(done)
    };
    // No fold step allocates here: the retained checkpoint is already the result.
    // Even zero sharing room succeeds, preserving content and the no-step relation.
    let unshared = delete(0).expect("the checkpoint needs no fold allocation or final sharing");
    assert!(unshared.cells.is_none());
    assert!(unshared.sharing_bytes < fresh.reshare_charge(&outline));
    let shared = delete(u64::MAX).unwrap();
    assert_same("unshared versus shared", &unshared.outline, &shared.outline);

    let open = delete(u64::MAX).unwrap().cells.expect("uncapped, the index is handed back");
    assert!(open.index().contents() == region_cells(&fresh, &Limits::default()).unwrap().index().contents(), "the index differs from a fresh one");
    let least = least_cap(&|cap| delete(cap).is_ok_and(|done| done.cells.is_some()));
    let share = SHARE_PER_VERTEX * fresh.vertex_count() as u64;
    println!("the index ({} bytes) back from {least} bytes, the sharing {share}", open.heap_bytes());
    // More than the index and the sharing: the replay holds the set of its start's nodes beside them.
    assert!(least > open.heap_bytes() + share, "handed back at {least} bytes, not past the index and the sharing ({} and {share})", open.heap_bytes());
    let below = delete(least - 1).expect("just below the index threshold, sharing still fits without the index");
    assert!(below.cells.is_none(), "below the index threshold, the index was retained");
    let back = delete(least).unwrap().cells.expect("at the least cap, the index is handed back");
    assert!(back.index().contents() == open.index().contents(), "at the least cap, the index differs from the uncapped one");
}

/// R5 CO2a: a settled tipped coast hidden under a later fill and then revealed by deleting that
/// fill (a deep edit) comes back as it was: the same stored coast, owned by the settled run at the
/// same segments, drawn with its tips (both halves rough, the Rocky half rougher), the same edge it
/// had before it was hidden.
#[test]
fn a_revealed_settled_coast_shows_its_tips() {
    use crate::character::{Shores, derived_with, long_coast, rocky_then_beach, strays, tipped_stack};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Painted, PolygonEntry};
    let (shores, limits, body, tips) = (Shores::new(), Limits::default(), long_coast(), rocky_then_beach());
    // The tipped fill, settled.
    let painted = tipped_stack(id(1), &body, Some(tips.clone()));
    let op = StackOp::Body { body: &body, mode: Mode::Add, owner: id(1), budget: RegionBudget::default() };
    let mut checkpoints = Checkpoints::new(&Outline::empty());
    checkpoints.appended(&op, &painted.outline);
    let s = fantasymapcraft_region::settle(&painted, &[op], 1, &checkpoints, |b| shores.recipe(b), &limits, &mut go_on).unwrap();
    let settled = s.painted;
    let base = settled.base.clone().unwrap();
    let drawn = derived_with(&settled, &shores).region_in(None);

    // A fill over the middle of the second (Rocky) segment hides that stretch of coast.
    let (a, b) = body.rings().next().unwrap().edges().nth(1).unwrap();
    let (mx, my) = ((a.x + b.x) / 2 / Q, (a.y + b.y) / 2 / Q);
    let cover = units(&[(mx - 200, my - 200), (mx + 200, my - 200), (mx + 200, my + 200), (mx - 200, my + 200)]);
    let brush = BrushRef { id: BrushId::new("land-fill").unwrap(), version: 1 };
    let fill =
        Entry::polygon(PolygonEntry { id: id(4), brush, seed: fantasymapcraft_base::Seed(2), mode: Mode::Add, body: cover.clone(), tips: None }).unwrap();
    let hide = StackOp::Body { body: &cover, mode: Mode::Add, owner: id(4), budget: RegionBudget::default() };
    let hidden_outline = stack_apply(&settled.outline, &cover, Mode::Add, id(4), &limits, &RegionBudget::default()).unwrap().outline;
    let mut checkpoints = s.checkpoints;
    checkpoints.appended(&hide, &hidden_outline);
    let hidden = Painted { base: Some(base.clone()), entries: vec![fill], outline: hidden_outline.clone() };
    assert!(hidden.outline.owners().any(|o| o == Owner::Entry(id(4))), "the fill owns part of the coast");
    assert_ne!(derived_with(&hidden, &shores).region_in(None), drawn, "the stretch is hidden");

    // Deleting the fill reveals the settled coast.
    let done = deep_edit(StackOps { base: &base.outline, ops: &[hide] }, 0, DeepEdit::Delete, &hidden_outline, &mut checkpoints, &limits, &mut go_on).unwrap();
    assert_eq!(done.outline, settled.outline, "the coast comes back as it was, owned by the run at its segments");
    let revealed = Painted { base: Some(base), entries: Vec::new(), outline: done.outline };
    let coast = derived_with(&revealed, &shores).region_in(None);
    assert_eq!(coast, drawn, "drawn as before it was hidden");
    let [rocky, beach] = strays(&coast, &body, &tips, 120.0)[..] else { panic!("two runs") };
    assert!(beach > 0.0 && rocky > beach, "both halves rough, the Rocky half rougher: {rocky} px, {beach} px");
}

/// A split ring with two reachable shores nearly equally close cannot choose a new identity.
#[test]
fn two_rings_near_the_best_candidate_are_ambiguous() {
    let rect = |x0, x1, h| vec![GridPoint::new(x0, 0), GridPoint::new(x1, 0), GridPoint::new(x1, h), GridPoint::new(x0, h)];
    let limits = Limits::default();
    let old = MultiPolygon::from_loops(&[rect(-100, 100, 10)], &limits, &BooleanBudget::default()).unwrap();
    let top = old.rings().flat_map(|r| r.edges()).position(|(a, b)| a.y == 10 && b.y == 10).unwrap();
    let addr = CoastAddress { owner: Owner::Entry(id(1)), segment: top as u32, t: 0.5, stamp: body_stamp(&old) };
    let mapped = |right| {
        let new = MultiPolygon::from_loops(&[rect(-100, -1, 11), rect(right, 100, 11)], &limits, &BooleanBudget::default()).unwrap();
        let left_top = new.rings().flat_map(|r| r.edges()).position(|(a, b)| a.y == 11 && b.y == 11 && a.x < 0 && b.x < 0).unwrap();
        let result = map_address(&addr, &EntryChange::Replaced { owner: id(1), old: &old, new: &new, reach: 20 }, &Outline::empty());
        (result, left_top)
    };
    for right in [4, 5] {
        let (result, left_top) = mapped(right);
        let Mapped::Hidden { at, by: Some(By::Nearest { .. }) } = result else { panic!("a farther ring leaves one best candidate: {result:?}") };
        assert_eq!(at.segment as usize, left_top, "the left ring's top segment is nearest");
    }
    for right in [2, 3] {
        assert_eq!(mapped(right).0, Mapped::Unresolved(Unresolved::Ambiguous));
    }
}
