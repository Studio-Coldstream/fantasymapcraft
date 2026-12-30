//! Provisional derived ids and their re-keying (architecture §2.4), and what a patch writes.
//!
//! A transaction derives ids before it has a `CommandId`: provisionally, from `(cause, TxId,
//! ordinal)`, in the derived namespace. When it enters `Committing` they are re-keyed to
//! `ObjectId::derived(cause, CommandId, ordinal)` by **one remap table**, applied to its patches
//! before they are handed on, to its outcome, and to every later pending transaction's patches.
//!
//! Besides ids in patches, it re-keys the other payloads that carry them: `PaintedEdit`,
//! `StackEntryEdit` (D128) and `StackSettle` (D130). Restored strokes get new ids (`REKEYED`,
//! `Rekeys`).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{CommandId, ObjectId, TxId};
use fantasymapcraft_brush_model::outline::{Owner, Piece};
use fantasymapcraft_brush_model::{Base, Entry, Outline, Painted};
use fantasymapcraft_doc::{Map, ObjectContent, Payload};
use fantasymapcraft_format::painted::{BaseEdit, ChunkEdit};
use fantasymapcraft_format::{Patch, Target};

use crate::error::ToolError;
use crate::tx::{Key, Keys, core_of_node, core_of_object};

/// The BLAKE3 key-derivation context of provisional ids.
const PROVISIONAL_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-21 provisional derived object ids.";
/// The derived namespace's bit.
const DERIVED: u64 = 1 << 63;

/// A provisional id and what it is re-keyed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Provisional {
    pub cause: ObjectId,
    pub ordinal: u64,
    pub id: ObjectId,
}

/// The provisional id of the `ordinal`th thing transaction `tx` derives from `cause`.
pub(crate) fn provisional_id(cause: ObjectId, tx: TxId, ordinal: u64) -> ObjectId {
    let mut material = [0u8; 24];
    for (dst, src) in material.as_chunks_mut::<8>().0.iter_mut().zip([cause.raw(), tx.get(), ordinal]) {
        *dst = src.to_le_bytes();
    }
    let [h0, h1, h2, h3, h4, h5, h6, h7, ..] = Hasher::new_derive_key(PROVISIONAL_CONTEXT).update(&material).finalize();
    let low = u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]) & !DERIVED;
    // Never 0: the namespace bit is set.
    ObjectId::from_raw(DERIVED | low).unwrap_or(cause)
}

/// Provisional id to final id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Remap(BTreeMap<ObjectId, ObjectId>);

impl Remap {
    /// The table of `provisional` for the transaction that becomes `command`.
    pub(crate) fn new(provisional: &[Provisional], command: CommandId) -> Remap {
        Remap(provisional.iter().map(|p| (p.id, ObjectId::derived(p.cause, command, p.ordinal))).collect())
    }

    /// The table that gives every one of `provisional` the widest id there is: what a size is
    /// counted at when the final ids are not known yet, or may change (a rotation's re-keying), so
    /// the count bounds every re-keying's (an id is written as its decimal number).
    pub(crate) fn widest(provisional: &[Provisional]) -> Remap {
        Remap(provisional.iter().map(|p| (p.id, ObjectId::from_raw(u64::MAX).unwrap_or(p.id))).collect())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn id(&self, id: ObjectId) -> ObjectId {
        self.0.get(&id).copied().unwrap_or(id)
    }

    /// `patch` with every id in the table replaced.
    pub(crate) fn patch(&self, patch: &Patch) -> Result<Patch, ToolError> {
        if self.is_empty() {
            return Ok(patch.clone());
        }
        Ok(match patch {
            Patch::ObjectInsert { core, layer, id, content } => {
                Patch::ObjectInsert { core: *core, layer: *layer, id: self.id(*id), content: self.content(content)? }
            }
            Patch::ObjectReplace { id, content } => Patch::ObjectReplace { id: self.id(*id), content: self.content(content)? },
            Patch::ObjectRemove { id } => Patch::ObjectRemove { id: self.id(*id) },
            Patch::ObjectRestore { layer, index, id, content } => {
                Patch::ObjectRestore { layer: *layer, index: *index, id: self.id(*id), content: self.content(content)? }
            }
            Patch::StackEdit { id, keep, append } => Patch::StackEdit { id: self.id(*id), keep: *keep, append: append.iter().map(|e| self.entry(e)).collect() },
            Patch::ObjectMeta { id, name, locked } => Patch::ObjectMeta { id: self.id(*id), name: name.clone(), locked: *locked },
            Patch::ObjectStyle { id, style } => Patch::ObjectStyle { id: self.id(*id), style: style.clone() },
            // The places it names in the old outline hold what the map holds, re-keyed already;
            // only what it carries is re-keyed here.
            // Its `before` (the identity of the object it was made against) stays: a remap never
            // changes an id inside that object. A transaction's own patches are made against
            // objects that hold none of its provisional ids, and a later one is applied again
            // with a remap only where it read nothing the commit wrote, so its objects hold none
            // of the committing transaction's ids either (`Session::rebase_from`). Were that ever
            // not so, the patch is refused, never spliced into another object.
            Patch::PaintedEdit { id, before, keep, append, outline, base } => Patch::PaintedEdit {
                id: self.id(*id),
                before: *before,
                keep: *keep,
                append: append.iter().map(|e| self.entry(e)).collect(),
                outline: self.chunk_edit(outline),
                base: match base {
                    BaseEdit::Set { outline, runs } => {
                        BaseEdit::Set { outline: self.chunk_edit(outline), runs: runs.iter().map(|r| r.with_id(self.id(r.id))).collect() }
                    }
                    BaseEdit::Keep | BaseEdit::Clear => base.clone(),
                },
            },
            // One entry below the top (P1b-T3, D128): its id and what it carries re-keyed, as a
            // painted edit's; `before` stays, for the same reason.
            Patch::StackEntryEdit { id, before, index, entry, insert, outline } => Patch::StackEntryEdit {
                id: self.id(*id),
                before: *before,
                index: *index,
                entry: entry.as_ref().map(|e| self.entry(e)),
                insert: *insert,
                outline: self.chunk_edit(outline),
            },
            Patch::PaintedMove { id, before, by } => Patch::PaintedMove { id: self.id(*id), before: *before, by: *by },
            // A settle or its undo (P1b-T4, D130): its id, the entries it puts back and the runs
            // it sets re-keyed, as a painted edit's; `before` stays, for the same reason.
            Patch::StackSettle { id, before, settled, restore, outline, base } => Patch::StackSettle {
                id: self.id(*id),
                before: *before,
                settled: *settled,
                restore: restore.iter().map(|e| self.entry(e)).collect(),
                outline: self.chunk_edit(outline),
                base: match base {
                    BaseEdit::Set { outline, runs } => {
                        BaseEdit::Set { outline: self.chunk_edit(outline), runs: runs.iter().map(|r| r.with_id(self.id(r.id))).collect() }
                    }
                    BaseEdit::Keep | BaseEdit::Clear => base.clone(),
                },
            },
            other => other.clone(),
        })
    }

    fn content(&self, c: &ObjectContent) -> Result<ObjectContent, ToolError> {
        let payload = match &c.payload {
            Payload::Painted { kind, painted } => Payload::Painted { kind: *kind, painted: self.painted(painted)? },
            // Every other kind's ids are walked by `doc` (R5 DM1), so a new kind needs no change here.
            other => other.remap_ids(&|id| self.id(id)).map_err(|e| ToolError::from_explain(&e))?,
        };
        Ok(ObjectContent { payload, ..c.clone() })
    }

    /// The entry with its id re-keyed: itself, shared, when its id is final already (P1b-M1a).
    fn entry(&self, e: &Entry) -> Entry {
        e.with_id(self.id(e.id()))
    }

    fn painted(&self, p: &Painted) -> Result<Painted, ToolError> {
        let entries = p.entries.iter().map(|e| self.entry(e)).collect();
        let base = match &p.base {
            None => None,
            Some(b) => Some(Base { outline: self.outline(&b.outline)?, runs: b.runs.iter().map(|r| r.with_id(self.id(r.id))).collect() }),
        };
        Ok(Painted { base, entries, outline: self.outline(&p.outline)? })
    }

    /// An outline edit with the owner of every span it carries re-keyed.
    fn chunk_edit(&self, e: &ChunkEdit) -> ChunkEdit {
        let mut e = e.clone();
        for piece in e.0.rings.iter_mut().flat_map(|r| r.pieces.iter_mut()) {
            if let Piece::New { spans, .. } = piece {
                for s in spans {
                    s.interval.owner = self.owner(s.interval.owner);
                }
            }
        }
        e
    }

    fn owner(&self, w: Owner) -> Owner {
        match w {
            Owner::Entry(id) => Owner::Entry(self.id(id)),
            Owner::BaseRun(id) => Owner::BaseRun(self.id(id)),
        }
    }

    fn outline(&self, o: &Outline) -> Result<Outline, ToolError> {
        Ok(o.with_owners(&|w: Owner| self.owner(w)))
    }
}

/// What `patch` writes, applied to `before`: exact, so the sequencer invalidates only readers of
/// what changed. A node or object `before` does not hold counts as the whole map.
pub(crate) fn writes(patch: &Patch, before: Option<&Map>) -> Keys {
    let node = |id| before.and_then(|m| core_of_node(m, id)).map_or_else(Keys::whole_map, |k| Keys::of([Key::Core(k)]));
    match patch {
        Patch::CreateMap { .. } => Keys::whole_map(),
        Patch::NodeAdd { core, .. } | Patch::CoreAdd { core, .. } | Patch::CoreRemove { core } => Keys::of([Key::Core(*core)]),
        Patch::NodeRemove { id }
        | Patch::NodeMove { id, .. }
        | Patch::NodeRename { id, .. }
        | Patch::NodeOpacity { id, .. }
        | Patch::NodeSizeMultiplier { id, .. } => node(*id),
        Patch::Visible { target, .. } | Patch::Locked { target, .. } => match target {
            Target::Core(k) => Keys::of([Key::Core(*k)]),
            Target::Node(id) => node(*id),
        },
        Patch::Paper { .. } => Keys::of([Key::Paper]),
        Patch::Reference { .. } | Patch::ReferencePlace { .. } => Keys::of([Key::Reference]),
        Patch::ObjectInsert { core, id, .. } => Keys::of([Key::Core(*core), Key::Object(*id)]),
        Patch::ObjectReplace { id, .. }
        | Patch::StackEdit { id, .. }
        | Patch::ObjectMeta { id, .. }
        | Patch::ObjectStyle { id, .. }
        | Patch::PaintedEdit { id, .. }
        | Patch::StackEntryEdit { id, .. }
        | Patch::PaintedMove { id, .. }
        | Patch::StackSettle { id, .. } => Keys::of([Key::Object(*id)]),
        Patch::ObjectRemove { id } => match before.and_then(|m| core_of_object(m, *id)) {
            Some(k) => Keys::of([Key::Core(k), Key::Object(*id)]),
            None => Keys::whole_map(),
        },
        Patch::Settings { .. } => Keys::of([Key::Settings]),
        Patch::MapTitle { .. } => Keys::of([Key::Title]),
        // No key holds the generation records: a change of them counts as the whole map.
        Patch::Records { .. } => Keys::whole_map(),
        // The look styles everything drawn (R4 K1): no key narrower than the map holds it yet.
        Patch::Look { .. } => Keys::whole_map(),
        Patch::NodeRestore { core, .. } => Keys::of([Key::Core(*core)]),
        Patch::ObjectRestore { layer, id, .. } => match before.and_then(|m| core_of_node(m, *layer)) {
            Some(k) => Keys::of([Key::Core(k), Key::Object(*id)]),
            None => Keys::whole_map(),
        },
    }
}

/// What each of `run` writes ([`writes`]), together: patches that all leave each other's objects and every layer where they are, such as
/// removals one after another. The core layers of what they remove come from one walk of the map, not one each.
pub(crate) fn writes_of_run(run: &[Patch], before: &Map) -> Keys {
    let removed = |p: &Patch| if let Patch::ObjectRemove { id } = p { Some(*id) } else { None };
    let wanted: BTreeSet<ObjectId> = run.iter().filter_map(removed).collect();
    let mut cores = BTreeMap::new();
    if wanted.len() > 1 {
        for c in before.layers() {
            let ids = c.nodes.iter().flat_map(|n| n.objects()).filter(|id| wanted.contains(id));
            cores.extend(ids.map(|id| (*id, c.kind)));
        }
    }
    let mut out = Keys::NONE;
    for p in run {
        out.extend(&match removed(p).and_then(|id| cores.get(&id).map(|core| (id, *core))) {
            Some((id, core)) => Keys::of([Key::Core(core), Key::Object(id)]),
            None => writes(p, Some(before)),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{CommandId, ObjectId, Seed, TxId};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, PolygonEntry};
    use fantasymapcraft_format::Patch;
    use fantasymapcraft_format::painted::ChunkEdit;
    use fantasymapcraft_geom::MultiPolygon;

    use super::{Provisional, Remap, provisional_id, writes, writes_of_run};
    use crate::tx::{Key, Keys};

    /// A small square: a polygon fill's body (an entry holds only a checked one, P1b-M1a).
    fn square() -> MultiPolygon {
        let ring = [(0, 0), (64, 0), (64, 64), (0, 64)].map(|(x, y)| fantasymapcraft_geom::GridPoint::new(x, y));
        MultiPolygon::new([fantasymapcraft_geom::Polygon::new(fantasymapcraft_geom::Ring::new(ring, &fantasymapcraft_base::Limits::default()).unwrap(), [])])
    }

    /// P1b-T3 (D128): a stack entry edit (here an insert) is re-keyed as a painted edit is: its
    /// object and the entry it carries take their final ids, the insert stays one; `before` stays; it writes its object.
    #[test]
    fn a_stack_entry_edit_carries_its_entry_rekeyed() {
        let cause = ObjectId::from_raw(5).unwrap();
        let tx = TxId::new(3).unwrap();
        let entry_id = provisional_id(cause, tx, 0);
        let remap = Remap::new(&[Provisional { cause, ordinal: 0, id: entry_id }], CommandId::new(9).unwrap());
        let object = ObjectId::from_raw(7).unwrap();
        let fill = Entry::polygon(PolygonEntry {
            id: entry_id,
            brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
            seed: Seed(1),
            mode: Mode::Add,
            body: square(),
            tips: None,
        })
        .unwrap();
        let patch = Patch::StackEntryEdit { id: object, before: 42, index: 1, entry: Some(fill), insert: true, outline: ChunkEdit::default() };
        let Patch::StackEntryEdit { id, before, index, entry: Some(e), insert, .. } = remap.patch(&patch).unwrap() else { panic!("another patch") };
        assert_eq!((id, before, index, insert), (object, 42, 1, true));
        assert_eq!(e.id(), remap.id(entry_id));
        assert_ne!(e.id(), entry_id, "the entry kept its provisional id");
        assert!(writes(&patch, None) == Keys::of([Key::Object(object)]));
    }

    /// P1b-T4 (D130): a settle's undo is re-keyed as a painted edit is: its object, the entries it
    /// puts back and the runs it sets take their final ids; `settled` and `before` stay; it writes
    /// its object.
    #[test]
    fn a_stack_settle_carries_its_entries_and_runs_rekeyed() {
        use fantasymapcraft_brush_model::{BaseRun, BaseRunContent};
        use fantasymapcraft_format::painted::BaseEdit;
        let cause = ObjectId::from_raw(5).unwrap();
        let tx = TxId::new(3).unwrap();
        let (entry_id, run_id) = (provisional_id(cause, tx, 0), provisional_id(cause, tx, 1));
        let remap = Remap::new(&[Provisional { cause, ordinal: 0, id: entry_id }, Provisional { cause, ordinal: 1, id: run_id }], CommandId::new(9).unwrap());
        let object = ObjectId::from_raw(7).unwrap();
        let brush = BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 };
        let fill = Entry::polygon(PolygonEntry { id: entry_id, brush: brush.clone(), seed: Seed(1), mode: Mode::Add, body: square(), tips: None }).unwrap();
        let run =
            BaseRun::new(BaseRunContent { id: run_id, brush, seed: Seed(2), overrides: Default::default(), channels: Vec::new(), settled: None }).unwrap();
        let base = BaseEdit::Set { outline: ChunkEdit::default(), runs: vec![run] };
        let patch = Patch::StackSettle { id: object, before: 42, settled: 0, restore: vec![fill], base, outline: ChunkEdit::default() };
        let Patch::StackSettle { id, before, settled, restore, base: BaseEdit::Set { runs, .. }, .. } = remap.patch(&patch).unwrap() else {
            panic!("another patch")
        };
        assert_eq!((id, before, settled), (object, 42, 0));
        assert_eq!(restore.iter().map(Entry::id).collect::<Vec<_>>(), vec![remap.id(entry_id)]);
        assert_eq!(runs.iter().map(|r| r.id).collect::<Vec<_>>(), vec![remap.id(run_id)]);
        assert!(restore[0].id() != entry_id && runs[0].id != run_id, "a provisional id was kept");
        assert!(writes(&patch, None) == Keys::of([Key::Object(object)]));
    }

    /// What an undo of many things says it writes is what each of its patches writes on the map it is for: it is what tells whether an
    /// edit made meanwhile stands beside it.
    #[test]
    fn a_run_of_patches_writes_what_each_of_them_writes_on_its_own_map() {
        use fantasymapcraft_base::{Limits, MapId};
        use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, Payload, PlacementOverrides, RefId, SymbolChoice, Xform};
        use fantasymapcraft_geom::{GridPoint, GridRect};
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-1024, -1024), GridPoint::new(1024, 1024));
        let meta = MapMeta {
            id: MapId::from_bytes([1; 16]),
            kind: MapKind::World,
            title: "Test".into(),
            extent,
            seed: Seed(1),
            grid: None,
            min_feature_mu: 0.5,
            limits: Limits::default(),
        };
        let tree = || {
            let choice = SymbolChoice::Slot { slot: RefId::new("tree.conifer").unwrap(), variant_seed: Seed(1) };
            let payload = Payload::Instance { choice, xform: Xform::at(GridPoint::new(0, 0)), area: None, placement: PlacementOverrides::default() };
            ObjectContent::new("Tree", payload)
        };
        let map = Map::new(meta, &mut bk).unwrap();
        let (map, trees) = map.with_new_objects(CoreKind::WorldTerrain, None, vec![tree(); 3], &mut bk).unwrap();
        let (map, places) = map.with_new_objects(CoreKind::WorldPlaces, None, vec![tree(); 2], &mut bk).unwrap();
        let removals: Vec<Patch> = [trees[0], places[1], trees[2]].map(|id| Patch::ObjectRemove { id }).into();
        let layer = map.layer(CoreKind::WorldPlaces).unwrap().insert_into;
        let restores: Vec<Patch> =
            [trees[2], trees[0]].iter().enumerate().map(|(i, &id)| Patch::ObjectRestore { layer, index: i as u32, id, content: tree() }).collect();
        let mut at = map;
        for run in [removals, restores] {
            let together = writes_of_run(&run, &at);
            let mut each = Keys::NONE;
            for p in &run {
                each.extend(&writes(p, Some(&at)));
                at = p.apply(Some(&at), &mut bk).unwrap();
            }
            assert!(!each.is_whole_map() && together == each, "{together:?} {each:?}");
        }
        let unknown = [trees[1], ObjectId::from_raw(999).unwrap()].map(|id| Patch::ObjectRemove { id });
        assert!(writes_of_run(&unknown, &at).is_whole_map(), "one the map does not hold");
    }
}
