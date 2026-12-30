//! The patches between two versions of one map: undo and redo as patches, computed when they
//! happen (architecture §3.3, §3.5 `Revert` and `Reapply`), so replaying a journal never needs
//! the history.
//!
//! [`diff`] compares the versions where they do not share structure (§3.4): shared object-store
//! chunks are skipped without looking inside, a shared layer tree is not compared at all, and an
//! object list is looked into only where it differs. Its work is near-linear in what it looks at
//! (node lists, the object lists that differ, the unshared chunks): ordered sets and maps, never a
//! search inside a loop, and the staying nodes are reordered in one pass. [`diff_counting`]
//! reports the work as it is done: every list element visited, every set or map probe (each at
//! most logarithmic) and every content comparison (each as one, though it follows the object's
//! size, as the forward edit's did). The patches go through `doc`'s
//! checked edits like any other, in an order that keeps every step valid:
//!
//! 0. a core layer that only `to` has is added, empty ([`Patch::CoreAdd`]), and one that only `from` has goes last, once it is as empty
//!    ([`Patch::CoreRemove`]): between them both versions have the same ones;
//! 1. the paper is taken off when it changes (its wear names an object that may go);
//! 2. when the layer tree, a node's name or opacity, or any object changes, every locked core
//!    layer, node and changed object is unlocked (an object by [`Patch::ObjectMeta`], so the
//!    record does not hold its payload), so the edits below are not refused;
//! 3. objects that go, or move, or whose order among the ones that stay changes, are removed;
//!    then nodes that go, innermost first; the nodes that stay are put in their order; nodes
//!    that come back are restored in list order, empty;
//! 4. objects that stay change content in place (only the name or lock by [`Patch::ObjectMeta`],
//!    the style overrides by [`Patch::ObjectStyle`], a
//!    painted stack that changed only above a common prefix by [`Patch::StackEdit`], a painted
//!    object whose outline or base changed by [`Patch::PaintedEdit`], what changed only, with its
//!    name and lock after it; anything else by its whole content); objects that come back are
//!    restored in list order, so each lands at its position;
//! 5. names, opacity, visibility and locks are set as the target has them; then the settings, the
//!    paper, the generation records ([`Patch::Records`], whole) and the map's title
//!    ([`Patch::MapTitle`], exactly as the target stores it, empty or spaced), then the map's
//!    look and packs, whole ([`Patch::Look`], R4 K1).
//!
//! A node "stays" when it keeps its core layer, parent and kind, and its parent group stays: a
//! group that is rebuilt rebuilds everything inside it; one renamed is renamed
//! ([`Patch::NodeRename`]). Changes no patch expresses are refused with [`FormatError::NoPatch`]; no
//! command makes them yet: any change to the map's [`MapMeta`] but its title (its identity, kind,
//! extent, seed, grid, smallest feature and limits, every field compared), a core layer's
//! insertion layer.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::{CoreLayer, LayerId, LayerNode, Map, MapMeta, NodeKind, ObjectContent, Payload};

use crate::FormatError;
use crate::patch::{Patch, Target};

/// Whether node `a` of one version is node `b` of the other, unchanged but for its name, opacity,
/// flags and objects.
fn same_node(a: &LayerNode, b: &LayerNode) -> bool {
    a.id == b.id && a.parent == b.parent && matches!(a.kind, NodeKind::Group) == matches!(b.kind, NodeKind::Group)
}

fn index(i: usize) -> Result<u32, FormatError> {
    u32::try_from(i).map_err(|_| FormatError::NoPatch { what: "a list longer than a patch can index" })
}

fn content_of(map: &Map, id: ObjectId) -> Result<&ObjectContent, FormatError> {
    map.object(id).map(|o| o.content()).ok_or(FormatError::NoPatch { what: "an object listed without content" })
}

/// The work a diff does, counted where it is done (see the [module](self) docs).
#[derive(Default)]
struct Work(Cell<u64>);

impl Work {
    fn add(&self, n: usize) {
        self.0.set(self.0.get().saturating_add(u64::try_from(n).unwrap_or(u64::MAX)));
    }

    fn one(&self) {
        self.add(1);
    }

    /// The elements of `list`, each counted as it is visited.
    fn each<'a, T>(&'a self, list: &'a [T]) -> impl Iterator<Item = &'a T> + 'a {
        list.iter().inspect(|_| self.one())
    }

    /// A counted probe of an ordered set.
    fn has<T: Ord>(&self, set: &BTreeSet<T>, x: &T) -> bool {
        self.one();
        set.contains(x)
    }

    /// A counted comparison of two lists, element by element up to the first difference.
    fn same<T: PartialEq>(&self, a: &[T], b: &[T]) -> bool {
        self.one();
        a.len() == b.len() && self.each(a).zip(b).all(|(x, y)| x == y)
    }
}

/// The core layers of `map` and the `absent` ones it has not, in its kind's order.
fn whole<'a>(map: &'a Map, absent: &'a [CoreLayer]) -> Vec<&'a CoreLayer> {
    map.kind().core_kinds().iter().filter_map(|&k| map.layer(k).or_else(|| absent.iter().find(|l| l.kind == k))).collect()
}

/// The patches that turn `from` into `to`, two versions of the same map (see the [module](self)
/// docs). Empty when they hold the same content.
pub fn diff(from: &Map, to: &Map) -> Result<Vec<Patch>, FormatError> {
    diff_counting(from, to).map(|(patches, _)| patches)
}

/// [`diff`], with the work it did, counted as it was done.
pub fn diff_counting(from: &Map, to: &Map) -> Result<(Vec<Patch>, u64), FormatError> {
    let (a, b) = (from.meta(), to.meta());
    // Every field but the title: `from`'s meta given `to`'s title must be `to`'s, so a field added
    // to `MapMeta` is compared too.
    let retitled = MapMeta { title: b.title.clone(), ..a.clone() };
    if retitled != *b {
        return Err(FormatError::NoPatch { what: "the map's identity, kind, size, seed, grid or limits" });
    }
    // A layer one of them has not is empty there, under the id it has in the other.
    let absent = |map: &Map, of: &Map| -> Vec<CoreLayer> {
        of.layers().iter().filter(|l| map.lacks_core(l.kind)).map(|l| CoreLayer::empty(l.kind, l.insert_into)).collect()
    };
    let (added, removed) = (absent(from, to), absent(to, from));
    // Both list their layers in their kind's order, so with the absent ones in their places the two lists run side by side.
    let (before, after) = (whole(from, &added), whole(to, &removed));
    let cores: Vec<(&CoreLayer, &CoreLayer)> = before.iter().copied().zip(after.iter().copied()).collect();
    if before.len() != after.len() || cores.iter().any(|(a, b)| a.kind != b.kind || a.insert_into != b.insert_into) {
        return Err(FormatError::NoPatch { what: "a core layer or the layer new objects go into" });
    }
    let w = Work::default();
    let mut scanned = 0u64;
    let changed = from.objects().changed_ids_counting(to.objects(), &mut scanned);
    w.0.set(scanned);
    let plan = if from.shares_layers(to) { Plan::flat(&cores, &w) } else { Plan::of(&cores, &w) };
    let edited = plan.edited(from, to, &changed, &w)?;
    // Names and opacity as `to` has them. A lock refuses them like any edit, so a change to them
    // also takes every lock off first.
    let mut props = Vec::new();
    for (ci, (a, b)) in cores.iter().enumerate() {
        let before: BTreeMap<LayerId, &LayerNode> = w.each(&a.nodes).map(|n| (n.id, n)).collect();
        for n in w.each(&b.nodes) {
            w.one();
            let (name, opacity) = match before.get(&n.id).filter(|_| plan.keeps(ci, n.id, &w)) {
                Some(m) => (m.name.as_str(), m.opacity),
                // Restored with its name, opaque.
                None => (n.name.as_str(), FULL_OPACITY),
            };
            if name != n.name {
                props.push(Patch::NodeRename { id: n.id, name: n.name.clone() });
            }
            let scale = before.get(&n.id).filter(|_| plan.keeps(ci, n.id, &w)).and_then(|n| n.size_multiplier);
            if scale != n.size_multiplier {
                props.push(Patch::NodeSizeMultiplier { id: n.id, scale: n.size_multiplier });
            }
            if opacity != n.opacity {
                props.push(Patch::NodeOpacity { id: n.id, opacity: n.opacity });
            }
        }
    }
    let touch = plan.structural() || !edited.is_empty() || !props.is_empty();

    let mut out: Vec<Patch> = added.iter().map(|l| Patch::CoreAdd { core: l.kind, id: l.insert_into }).collect();
    let paper_differs = from.paper() != to.paper();
    if paper_differs && from.paper().is_some() {
        out.push(Patch::Paper { sheet: None });
    }
    if touch {
        structure(from, to, &cores, &plan, &edited, &w, &mut out)?;
    } else if stage_border_packs(from, to) {
        stage_ground(from, to, &mut out);
        out.push(Patch::Look { look: to.look().clone(), packs: to.packs().to_vec() });
    }
    out.extend(props);
    // Flags as `to` has them. With `touch`, every lock was taken off; restored nodes are visible.
    let mut locks = Vec::new();
    for (ci, (a, b)) in cores.iter().enumerate() {
        if a.visible != b.visible {
            out.push(Patch::Visible { target: Target::Core(b.kind), visible: b.visible });
        }
        if (a.locked && !touch) != b.locked {
            locks.push(Patch::Locked { target: Target::Core(b.kind), locked: b.locked });
        }
        let before: BTreeMap<LayerId, &LayerNode> = w.each(&a.nodes).map(|n| (n.id, n)).collect();
        for n in w.each(&b.nodes) {
            w.one();
            let (visible, locked) = match before.get(&n.id).filter(|_| plan.keeps(ci, n.id, &w)) {
                Some(m) => (m.visible, m.locked && !touch),
                // Restored visible and unlocked.
                None => (true, false),
            };
            if visible != n.visible {
                out.push(Patch::Visible { target: Target::Node(n.id), visible: n.visible });
            }
            if locked != n.locked {
                locks.push(Patch::Locked { target: Target::Node(n.id), locked: n.locked });
            }
        }
    }
    out.extend(locks);
    out.extend(removed.iter().map(|l| Patch::CoreRemove { core: l.kind }));
    if from.settings() != to.settings() {
        out.push(Patch::Settings { settings: to.settings().clone() });
    }
    if paper_differs && let Some(p) = to.paper() {
        out.push(Patch::Paper { sheet: Some(p.clone()) });
    }
    if from.reference() != to.reference() {
        out.push(match (from.reference(), to.reference()) {
            (Some(a), Some(b)) if a.same_picture(b) => Patch::ReferencePlace { place: b.place },
            (_, b) => Patch::Reference { picture: b.cloned() },
        });
    }
    // Records name objects without holding them, so they may follow any edit of the objects.
    w.one();
    if from.records() != to.records() {
        out.push(Patch::Records { records: to.records().to_vec() });
    }
    if a.title != b.title {
        out.push(Patch::MapTitle { title: b.title.clone() });
    }
    // The look whole, with the packs: it names no object, and its packs are checked against the
    // list it carries.
    w.one();
    if (from.look() != to.look() || from.packs() != to.packs()) && !stage_border_packs(from, to) {
        out.push(Patch::Look { look: to.look().clone(), packs: to.packs().to_vec() });
    }
    Ok((out, w.0.get()))
}

fn stage_ground(from: &Map, to: &Map, out: &mut Vec<Patch>) {
    if from.settings().ground_drawn_as.as_ref().is_some_and(|r| !to.packs().iter().any(|p| p.id == r.pack)) {
        let mut settings = from.settings().clone();
        settings.ground_drawn_as = None;
        out.push(Patch::Settings { settings });
    }
}

// Only package-border maps change the historical patch order. A valid target can drop packs
// after its objects change, but cannot admit a new reference before its pack is listed.
fn stage_border_packs(from: &Map, to: &Map) -> bool {
    from.packs() != to.packs() && to.drawing_refs().next().is_some()
}

/// The patches [`diff`] writes around the objects it restores when they were only deleted from
/// `map` (each taken out of its user layer, nothing else changed), so `map` is what they are
/// restored to: every locked core layer and node unlocked before them (step 2 of the
/// [module](self) docs), and locked again after them (step 5). The same for any such objects: a
/// check before a deletion counts them once with the restores ([`restore_patches`]).
pub fn locks_around_restore(map: &Map) -> (Vec<Patch>, Vec<Patch>) {
    let locks = |locked: bool| {
        let mut out = Vec::new();
        for c in map.layers() {
            if c.locked {
                out.push(Patch::Locked { target: Target::Core(c.kind), locked });
            }
            out.extend(c.nodes.iter().filter(|n| n.locked).map(|n| Patch::Locked { target: Target::Node(n.id), locked }));
        }
        out
    };
    (locks(false), locks(true))
}

/// The patches [`diff`] gives from `map` without `objects` (each only taken out of its user
/// layer) back to `map`, computed from `map` alone: what undoing their deletion writes. The locks
/// around them ([`locks_around_restore`]), and between those each object restored at its position,
/// layer by layer in list order. Empty for no objects; refused for an id in no user layer.
pub fn restore_patches(map: &Map, objects: &BTreeSet<ObjectId>) -> Result<Vec<Patch>, FormatError> {
    if objects.is_empty() {
        return Ok(Vec::new());
    }
    let mut restored: BTreeMap<LayerId, Vec<Patch>> = BTreeMap::new();
    let mut found = 0usize;
    for n in map.layers().iter().flat_map(|c| &c.nodes) {
        for (i, &id) in n.objects().iter().enumerate().filter(|(_, id)| objects.contains(id)) {
            found += 1;
            restored.entry(n.id).or_default().push(Patch::ObjectRestore { layer: n.id, index: index(i)?, id, content: content_of(map, id)?.clone() });
        }
    }
    if found != objects.len() {
        return Err(FormatError::NoPatch { what: "an object to restore that is in no user layer" });
    }
    let (unlock, relock) = locks_around_restore(map);
    Ok(unlock.into_iter().chain(restored.into_values().flatten()).chain(relock).collect())
}

/// What happens to the layer tree and the object lists.
struct Plan {
    /// Per core layer, the nodes that stay ([`same_node`], their parent staying too).
    kept: Vec<BTreeSet<LayerId>>,
    /// Whether a node goes or comes, or the order of the nodes that stay changes.
    nodes_change: bool,
    /// Objects that leave their place: they go, move to another layer, or their order among the
    /// objects that stay changes.
    gone: BTreeSet<ObjectId>,
    /// Objects put (back) in their place in `to`, by user layer, in list order.
    restored: BTreeMap<LayerId, Vec<(usize, ObjectId)>>,
}

impl Plan {
    /// Every node stays with its objects in place: the layer tree is shared.
    fn flat(cores: &[(&CoreLayer, &CoreLayer)], w: &Work) -> Plan {
        let kept = cores.iter().map(|(_, b)| w.each(&b.nodes).map(|n| n.id).collect()).collect();
        Plan { kept, nodes_change: false, gone: BTreeSet::new(), restored: BTreeMap::new() }
    }

    fn of(cores: &[(&CoreLayer, &CoreLayer)], w: &Work) -> Plan {
        let mut plan = Plan { kept: Vec::new(), nodes_change: false, gone: BTreeSet::new(), restored: BTreeMap::new() };
        for (a, b) in cores {
            let before: BTreeMap<LayerId, &LayerNode> = w.each(&a.nodes).map(|n| (n.id, n)).collect();
            // In list order, so a parent's verdict is known before its children's.
            let mut kept = BTreeSet::new();
            for n in w.each(&b.nodes) {
                w.one();
                if before.get(&n.id).is_some_and(|m| same_node(m, n)) && n.parent.is_none_or(|p| w.has(&kept, &p)) {
                    kept.insert(n.id);
                }
            }
            let order = |nodes: &[LayerNode]| w.each(nodes).filter(|n| w.has(&kept, &n.id)).map(|n| n.id).collect::<Vec<_>>();
            plan.nodes_change |= kept.len() != a.nodes.len() || kept.len() != b.nodes.len() || !w.same(&order(&a.nodes), &order(&b.nodes));
            let after: BTreeMap<LayerId, &LayerNode> = w.each(&b.nodes).map(|n| (n.id, n)).collect();
            for m in w.each(&a.nodes) {
                w.one();
                let new = after.get(&m.id).filter(|_| w.has(&kept, &m.id)).map_or(&[][..], |n| n.objects());
                // Equal lists (the common case) cost one comparison pass.
                if !w.same(m.objects(), new) {
                    plan.list(m.id, m.objects(), new, w);
                }
            }
            for n in w.each(&b.nodes) {
                if !w.has(&kept, &n.id) {
                    plan.list(n.id, &[], n.objects(), w);
                }
            }
            plan.kept.push(kept);
        }
        plan
    }

    /// User layer `layer`'s list changes from `old` to `new` (`old` empty: it comes back; `new`
    /// empty: it goes). The objects in both keep their place only if their order among
    /// themselves is unchanged; otherwise they all leave and come back. Near-linear: ordered sets,
    /// a fixed number of passes over each list.
    fn list(&mut self, layer: LayerId, old: &[ObjectId], new: &[ObjectId], w: &Work) {
        let old_set: BTreeSet<ObjectId> = w.each(old).copied().collect();
        let new_set: BTreeSet<ObjectId> = w.each(new).copied().collect();
        let in_place = w.each(old).filter(|o| w.has(&new_set, o)).eq(w.each(new).filter(|o| w.has(&old_set, o)));
        self.gone.extend(w.each(old).copied().filter(|o| !in_place || !w.has(&new_set, o)));
        let back: Vec<(usize, ObjectId)> = w.each(new).copied().enumerate().filter(|(_, o)| !in_place || !w.has(&old_set, o)).collect();
        if !back.is_empty() {
            self.restored.insert(layer, back);
        }
    }

    fn keeps(&self, core: usize, id: LayerId, w: &Work) -> bool {
        self.kept.get(core).is_some_and(|k| w.has(k, &id))
    }

    fn structural(&self) -> bool {
        self.nodes_change || !self.gone.is_empty() || !self.restored.is_empty()
    }

    /// The objects that stay in place and change content: among the ids whose allocation differs.
    fn edited(&self, from: &Map, to: &Map, changed: &BTreeSet<ObjectId>, w: &Work) -> Result<Vec<ObjectId>, FormatError> {
        let restored: BTreeSet<ObjectId> = self.restored.values().flat_map(|l| w.each(l)).map(|(_, o)| *o).collect();
        let mut out = Vec::new();
        for id in changed {
            w.one();
            if w.has(&self.gone, id) || w.has(&restored, id) {
                continue;
            }
            // Two lookups and a content comparison.
            w.add(3);
            match (from.object(*id), to.object(*id)) {
                (Some(a), Some(b)) if a.content() != b.content() => out.push(*id),
                (Some(_), Some(_)) => {}
                _ => return Err(FormatError::NoPatch { what: "an object listed without content" }),
            }
        }
        Ok(out)
    }
}

/// The moves that put the nodes that stay, listed in `current` order, in `target` order (the
/// same ids). Each takes the node that belongs at position `p` from where it is: everything
/// before `p` is placed, and what follows is the rest in `current` order, so a node needs a move
/// exactly when it is not the first node not yet placed. One pass with a cursor: linear.
fn reorder(current: &[LayerId], target: &[LayerId], w: &Work) -> Result<Vec<Patch>, FormatError> {
    let at: BTreeMap<LayerId, usize> = w.each(current).enumerate().map(|(i, &id)| (id, i)).collect();
    let mut placed = vec![false; current.len()];
    let mut first = 0;
    let mut out = Vec::new();
    for (p, &id) in w.each(target).enumerate() {
        while placed.get(first).copied().unwrap_or(false) {
            w.one();
            first += 1;
        }
        w.one();
        let i = *at.get(&id).ok_or(FormatError::NoPatch { what: "a layer's order" })?;
        if i != first {
            out.push(Patch::NodeMove { id, to: index(p)? });
        }
        if let Some(slot) = placed.get_mut(i) {
            *slot = true;
        }
    }
    Ok(out)
}

/// The patches that change object `id`'s content in place: a [`Patch::ObjectMeta`] when only its
/// name, lock or style overrides changed (after a [`Patch::ObjectStyle`] for the style); for a
/// painted object of the same kind, the patch of its stack
/// ([`crate::painted_patch`]: a [`Patch::StackEdit`] when only its entries changed, a
/// [`Patch::PaintedMove`] when the whole of it moved, a [`Patch::PaintedEdit`] of what changed
/// otherwise, so the record follows the change, not the
/// object), followed by a [`Patch::ObjectStyle`] when its style overrides differ and a
/// [`Patch::ObjectMeta`] when its name differs or it ends locked (it is unlocked before, step 2); otherwise, or when no painted patch is found, the whole content.
fn content_patch(from: &Map, to: &Map, id: ObjectId, w: &Work) -> Result<Vec<Patch>, FormatError> {
    let (a, b) = (content_of(from, id)?, content_of(to, id)?);
    w.one();
    // Unlocked before it (step 2), so its style overrides are set before its lock.
    let style = (a.style != b.style).then(|| Patch::ObjectStyle { id, style: b.style.clone() });
    if a.payload == b.payload {
        return Ok(style.into_iter().chain([Patch::ObjectMeta { id, name: b.name.clone(), locked: b.locked }]).collect());
    }
    if let (Payload::Painted { kind: ka, painted: pa }, Payload::Painted { kind: kb, painted: pb }) = (&a.payload, &b.payload)
        && ka == kb
    {
        let mut work = fantasymapcraft_brush_model::outline::DeltaWork::default();
        let found = crate::painted_patch(id, pa, pb, &mut work);
        w.add(usize::try_from(work.total()).unwrap_or(usize::MAX));
        w.add(pa.entries.len().min(pb.entries.len()));
        if let Some(p) = found {
            let mut out = vec![p];
            out.extend(style);
            // Unlocked before it (step 2), named as before.
            if a.name != b.name || b.locked {
                out.push(Patch::ObjectMeta { id, name: b.name.clone(), locked: b.locked });
            }
            return Ok(out);
        }
    }
    Ok(vec![Patch::ObjectReplace { id, content: b.clone() }])
}

/// Steps 2 to 4 of the [module](self) docs.
fn structure(
    from: &Map,
    to: &Map,
    cores: &[(&CoreLayer, &CoreLayer)],
    plan: &Plan,
    edited: &[ObjectId],
    w: &Work,
    out: &mut Vec<Patch>,
) -> Result<(), FormatError> {
    // Unlock everything locked, then the objects that change or go.
    for (a, _) in cores {
        if a.locked {
            out.push(Patch::Locked { target: Target::Core(a.kind), locked: false });
        }
        out.extend(w.each(&a.nodes).filter(|n| n.locked).map(|n| Patch::Locked { target: Target::Node(n.id), locked: false }));
    }
    for &id in plan.gone.iter().chain(edited) {
        w.one();
        let content = content_of(from, id)?;
        if content.locked {
            out.push(Patch::ObjectMeta { id, name: content.name.clone(), locked: false });
        }
    }
    out.extend(plan.gone.iter().map(|&id| Patch::ObjectRemove { id }));

    // New border references need their packs before object admission. Old references to packs
    // leaving the list are cleared after unlocking, then replaced by the target content below.
    if stage_border_packs(from, to) {
        for &id in edited {
            w.one();
            let old = content_of(from, id)?;
            if old.payload.drawing_refs().any(|item| !to.packs().iter().any(|p| p.id == item.pack)) {
                let mut content = old.clone();
                content.locked = false;
                content.payload.clear_unlisted_drawings(to.packs());
                out.push(Patch::ObjectReplace { id, content });
            }
        }
        stage_ground(from, to, out);
        out.push(Patch::Look { look: to.look().clone(), packs: to.packs().to_vec() });
    }

    for (ci, (a, b)) in cores.iter().enumerate() {
        // Nodes that go, innermost first (a group is listed before what it holds).
        out.extend(a.nodes.iter().rev().filter(|n| !plan.keeps(ci, n.id, w)).map(|n| Patch::NodeRemove { id: n.id }));
        // Nodes that stay, in their order: only they are listed now.
        let current: Vec<LayerId> = w.each(&a.nodes).filter(|n| plan.keeps(ci, n.id, w)).map(|n| n.id).collect();
        let target: Vec<LayerId> = w.each(&b.nodes).filter(|n| plan.keeps(ci, n.id, w)).map(|n| n.id).collect();
        if !w.same(&current, &target) {
            out.extend(reorder(&current, &target, w)?);
        }
        // Nodes that come back, in list order.
        for (i, n) in w.each(&b.nodes).enumerate().filter(|(_, n)| !plan.keeps(ci, n.id, w)) {
            let group = matches!(n.kind, NodeKind::Group);
            out.push(Patch::NodeRestore { core: b.kind, index: index(i)?, id: n.id, parent: n.parent, name: n.name.clone(), group });
        }
    }

    for &id in edited {
        w.one();
        out.extend(content_patch(from, to, id, w)?);
    }
    // Objects that come back, layer by layer in list order, so each lands at its position.
    for (&layer, objects) in &plan.restored {
        for &(i, id) in w.each(objects) {
            out.push(Patch::ObjectRestore { layer, index: index(i)?, id, content: content_of(to, id)?.clone() });
        }
    }
    Ok(())
}
