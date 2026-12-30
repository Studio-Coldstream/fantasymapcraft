//! The journal patch codec (architecture §3.5): typed patches for exactly the P0c edits, a stroke's stack append (`StackEdit`), R5's
//! property edits (`NodeRename`, `NodeOpacity`, `ObjectMeta`), the map's generation records (`Records`, R5 WG2) and a
//! painted object changed by what changed (`PaintedEdit`, P1b-D3b, [`crate::painted`]), one stack entry
//! replaced, taken out or put back below the top (`StackEntryEdit`, P1b-T3, D128), a settle (`StackSettle`, D130), the
//! map's title (`MapTitle`, R5 V3b), the map's look and an object's style overrides (`Look`, `ObjectStyle`, R4 K1),
//! their versioned encoding, and their application to a map through `doc`'s checked
//! edits; and a sealed stroke's recovery envelope ([`StrokeRecovery`]), the journal's sealed input for a stroke.
//!
//! **Results, not intentions.** A patch carries what the edit produced, ids included: a node or
//! object id the edit allocated, the first core user-layer id of a new map. Applying it raises the
//! session's allocator to that id, makes the same `doc` edit and checks that it gave that id
//! ([`FormatError::IdMismatch`] otherwise, or when the allocator has already passed it), then
//! raises the allocator past every id the patch names (the ids inside an object's payload, the ids
//! a line names, the paper's id). So replaying a journal on the checkpoint it follows gives the same map, with the
//! same ids, whatever the session allocated and did not journal.
//!
//! **Encoding.** `magic "FMP0" | version u32 LE | JSON`, at most [`MAX_PATCH_BYTES`] (one journal
//! record), or larger in parts: several records of one group ([`crate::parts`], P1b-D3a). The
//! length is checked before anything is parsed, then the magic and the version; the JSON is read
//! through `doc`'s validated types (each list capped, each value checked), with unknown fields
//! refused. JSON rather than postcard: `doc`'s stored types are written for a
//! self-describing format (optional fields are left out). A draft, like the bundle: development
//! builds only ([`Build`]).
//!
//! **Additive variants.** A patch is tagged by its variant's name; a new variant takes a new name
//! and never changes an existing one's fields, so the bytes the earlier variants encode to, and
//! the journals written before it, read and replay unchanged.

use std::fmt;

use fantasymapcraft_base::{InvocationId, ObjectId, Sample, Seed, Tilt, Tool, TxId};
use fantasymapcraft_brush_model::painted::MAX_ENTRIES;
use fantasymapcraft_brush_model::ribbon::MAX_ROUGHNESS;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Entry, Mode, Painted};
use fantasymapcraft_doc::layer::MAX_NAME;
use fantasymapcraft_doc::map::{MAX_PACKS, MAX_RECORDS, MAX_TITLE};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DocError, GenerationRecord, LayerId, LayerNode, LayerTarget, Map, MapLook, MapMeta, MapSettings, NodeKind, ObjectContent, PackRef,
    PaintedKind, PaperSheet, Payload, ReferencePicture, ReferencePlace, StyleOverrides,
};
use fantasymapcraft_journal::MAX_PAYLOAD;
use serde::de::Visitor;
use serde::{Deserialize, Deserializer, Serialize};

use crate::FormatError;
use crate::limits::Build;
use crate::painted::{BaseEdit, ChunkEdit};

/// The envelope's magic.
pub const MAGIC: [u8; 4] = *b"FMP0";
/// The patch encoding this build writes and reads.
pub const PATCH_VERSION: u32 = 0;
/// The largest patch written whole: one journal record's payload. A larger one is written in
/// parts, records of one group ([`crate::parts`]).
pub const MAX_PATCH_BYTES: usize = MAX_PAYLOAD;

const HEADER_LEN: usize = 8;

/// Puts the new content of an object a patch changes in the map ([`Patch::apply_with`]).
pub type PutObject<'a> = dyn FnMut(&Map, ObjectId, ObjectContent, &mut Bookkeeping) -> Result<Map, DocError> + 'a;

/// The part of the layer tree a visibility or lock patch is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Core(CoreKind),
    Node(LayerId),
}

impl From<Target> for LayerTarget {
    fn from(t: Target) -> Self {
        match t {
            Target::Core(k) => LayerTarget::Core(k),
            Target::Node(id) => LayerTarget::Node(id),
        }
    }
}

/// One P0c edit, as its result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    /// A new, empty map ([`Map::new`]); `first` is the id of its first core layer's user layer
    /// (the others follow it).
    CreateMap { meta: MapMeta, first: LayerId },
    /// A new user layer or group ([`Map::with_new_node`]) that got `id`.
    NodeAdd {
        core: CoreKind,
        parent: Option<LayerId>,
        #[serde(deserialize_with = "name_str")]
        name: String,
        group: bool,
        id: LayerId,
    },
    /// The core layer a map lacked ([`Map::with_core`]; docs/map-format.md §5.2), empty, its user layer under `id`: before the patches of the edit
    /// that first needs it, and of a redo.
    CoreAdd { core: CoreKind, id: LayerId },
    /// It taken away again ([`Map::without_core`]): undo ([`crate::revert`]).
    CoreRemove { core: CoreKind },
    /// [`Map::without_node`].
    NodeRemove { id: LayerId },
    /// [`Map::with_node_moved`].
    NodeMove { id: LayerId, to: u32 },
    /// [`Map::with_visible`].
    Visible { target: Target, visible: bool },
    /// [`Map::with_locked`].
    Locked { target: Target, locked: bool },
    /// [`Map::with_paper`].
    Paper { sheet: Option<PaperSheet> },
    /// [`Map::with_reference`]: the picture with its whole file.
    Reference { picture: Option<ReferencePicture> },
    /// [`Map::with_reference_place`]: the picture stays, so its file is not written again.
    ReferencePlace { place: ReferencePlace },
    /// A new object ([`Map::with_new_object`]) that got `id`.
    ObjectInsert { core: CoreKind, layer: Option<LayerId>, id: ObjectId, content: ObjectContent },
    /// [`Map::with_object`].
    ObjectReplace { id: ObjectId, content: ObjectContent },
    /// [`Map::without_object`].
    ObjectRemove { id: ObjectId },
    /// [`Map::with_settings`].
    Settings { settings: MapSettings },
    /// An empty user layer or group put back under its own id at position `index` of its core
    /// layer's flat list, visible and unlocked ([`Map::with_node_restored`]): undo and redo
    /// ([`crate::revert`]).
    NodeRestore {
        core: CoreKind,
        index: u32,
        id: LayerId,
        parent: Option<LayerId>,
        #[serde(deserialize_with = "name_str")]
        name: String,
        group: bool,
    },
    /// An object put back under its own id at position `index` of user layer `layer`
    /// ([`Map::with_object_restored`]): undo and redo ([`crate::revert`]).
    ObjectRestore { layer: LayerId, index: u32, id: ObjectId, content: ObjectContent },
    /// Painted object `id`'s stack cut to its first `keep` entries, then `append` added on top;
    /// its base, outline, name and kind unchanged ([`Map::with_object`]). A stroke appended to a
    /// mark group, and its undo and redo ([`crate::revert`]): the record holds the new entries
    /// only, not the whole stack, so its size does not grow with the stack beneath it.
    StackEdit {
        id: ObjectId,
        keep: u32,
        #[serde(deserialize_with = "entries")]
        append: Vec<Entry>,
    },
    /// [`Map::with_node_renamed`].
    NodeRename {
        id: LayerId,
        #[serde(deserialize_with = "name_str")]
        name: String,
    },
    /// [`Map::with_node_opacity`]: percent, 0 to `doc::layer::FULL_OPACITY`.
    NodeOpacity { id: LayerId, opacity: u8 },
    /// Optional size factor on a user layer or group.
    NodeSizeMultiplier { id: LayerId, scale: Option<f64> },
    /// Object `id`'s name and lock, its payload and style overrides unchanged ([`Map::with_object`]): a rename, a
    /// lock or an unlock records no payload, so its size does not grow with the object.
    ObjectMeta {
        id: ObjectId,
        #[serde(deserialize_with = "name_str")]
        name: String,
        locked: bool,
    },
    /// The map's generation records, oldest first, replacing the ones it had
    /// ([`Map::with_records`]): a generator's command and its undo and redo (R5 WG2). Whole,
    /// as records are few and small (the parameters and outputs of each generation).
    Records {
        #[serde(deserialize_with = "records")]
        records: Vec<GenerationRecord>,
    },
    /// Painted object `id` changed in place by what changed (P1b-D3b, [`crate::painted`]): its
    /// stack cut to its first `keep` entries and `append` added on top, its stored outline spliced
    /// by `outline` (the chunks it changed, places in the old rings for the rest), its base as
    /// `base` says; its name, lock and kind unchanged. What a changed outline or base is written
    /// as, on every path, so the record follows what changed, not the object.
    PaintedEdit {
        id: ObjectId,
        /// The object's stack this was made against ([`crate::painted::fingerprint`]): applied to
        /// any other, it is refused ([`FormatError::BaseMismatch`]).
        before: u64,
        keep: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "entries")]
        append: Vec<Entry>,
        #[serde(default, skip_serializing_if = "ChunkEdit::is_empty")]
        outline: ChunkEdit,
        #[serde(default, skip_serializing_if = "BaseEdit::is_keep")]
        base: BaseEdit,
    },
    /// Painted object `id`'s entry at `index` (below its top) replaced by `entry`, which keeps its
    /// id, or taken out when `entry` is left out; or, with `insert`, `entry` (an id the stack does
    /// not hold) put in at `index`, below the entry that was there. Its stored outline spliced by
    /// `outline`; its other entries, base, name, lock and kind unchanged (P1b-T3, D128). A deep edit
    /// (`stroke.delete`, `stroke.restyle`, `stroke.reshape`) and its undo and redo (a deletion's
    /// undo is the insert): the record holds the edited entry and the chunks the replay changed, not
    /// the entries above it. Bound to its base as [`Patch::PaintedEdit`] is (`before`).
    StackEntryEdit {
        id: ObjectId,
        /// The object's stack this was made against ([`crate::painted::fingerprint`]).
        before: u64,
        index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<Entry>,
        /// `entry` put in at `index` rather than replacing the entry there; left out when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        insert: bool,
        #[serde(default, skip_serializing_if = "ChunkEdit::is_empty")]
        outline: ChunkEdit,
    },
    /// Painted object `id`'s whole stack moved by `by` quanta, exactly
    /// ([`Painted::moved`], R5 CO2b): `object.move`, and its undo and redo. The record is the
    /// step alone, whatever the object's size. Bound to its base as [`Patch::PaintedEdit`] is
    /// (`before`).
    PaintedMove {
        id: ObjectId,
        /// The object's stack this was made against ([`crate::painted::fingerprint`]).
        before: u64,
        by: [i64; 2],
    },
    /// Painted object `id`'s oldest `settled` entries taken out of its stack, its base set as `base`
    /// says (a settle, P1b-T4, D130); or, with `restore` (and no `settled`), those entries put back
    /// below the others and the base as it was (its undo). Its stored outline spliced by `outline`
    /// (the settled owners renamed, or back); the entries above, its name, lock and kind unchanged.
    /// The record holds the base's change, the outline's changed chunks and, for an undo, the
    /// entries put back: never the entries kept above them. Bound to its base as
    /// [`Patch::PaintedEdit`] is (`before`).
    StackSettle {
        id: ObjectId,
        /// The object's stack this was made against ([`crate::painted::fingerprint`]).
        before: u64,
        /// The oldest entries taken out; left out when 0 (an undo).
        #[serde(default, skip_serializing_if = "is_zero")]
        settled: u32,
        /// The entries put back at the bottom, oldest first (an undo); left out when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "entries")]
        restore: Vec<Entry>,
        /// The base after it: set, or cleared by an undo of the first settle; never kept.
        base: BaseEdit,
        #[serde(default, skip_serializing_if = "ChunkEdit::is_empty")]
        outline: ChunkEdit,
    },
    /// The map's title, exactly as stored: [`Map::with_title`], no trimming (R5 V3b). A command
    /// that names the map trims and checks what it is given (`map.set_title`); the record holds
    /// the result, so undo and redo put back any stored title, empty or spaced.
    MapTitle {
        #[serde(deserialize_with = "title_str")]
        title: String,
    },
    /// The map's look, whole (every group and the map's overrides), and its pack list, which
    /// lists every pack the look names: [`Map::with_look`] (R4 K1). A look's apply, full or of
    /// some groups, and its undo and redo; no group is implied by another.
    Look {
        look: MapLook,
        #[serde(deserialize_with = "packs")]
        packs: Vec<PackRef>,
    },
    /// Object `id`'s style overrides, whole; its name, lock and payload unchanged
    /// ([`Map::with_object`], R4 K1): a restyle and its undo and redo record no payload.
    ObjectStyle { id: ObjectId, style: StyleOverrides },
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// At most [`MAX_RECORDS`] generation records: refused before the one past it is read.
fn records<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<GenerationRecord>, D::Error> {
    struct Records;

    impl<'de> Visitor<'de> for Records {
        type Value = Vec<GenerationRecord>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX_RECORDS} generation records")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<GenerationRecord>, A::Error> {
            let mut out = Vec::new();
            while let Some(r) = seq.next_element()? {
                if u64::try_from(out.len()).map_or(true, |n| n >= MAX_RECORDS) {
                    return Err(serde::de::Error::custom(DocError::Count { field: "records", found: MAX_RECORDS + 1, min: 0, max: MAX_RECORDS }));
                }
                out.push(r);
            }
            Ok(out)
        }
    }

    d.deserialize_seq(Records)
}

/// At most [`MAX_PACKS`] packs: refused before the one past it is read.
fn packs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PackRef>, D::Error> {
    struct Packs;

    impl<'de> Visitor<'de> for Packs {
        type Value = Vec<PackRef>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX_PACKS} packs")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<PackRef>, A::Error> {
            let mut out = Vec::new();
            while let Some(p) = seq.next_element()? {
                if u64::try_from(out.len()).map_or(true, |n| n >= MAX_PACKS) {
                    return Err(serde::de::Error::custom(DocError::Count { field: "packs", found: MAX_PACKS + 1, min: 0, max: MAX_PACKS }));
                }
                out.push(p);
            }
            Ok(out)
        }
    }

    d.deserialize_seq(Packs)
}

/// At most [`MAX_ENTRIES`] stack entries: refused before the one past it is read.
fn entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Entry>, D::Error> {
    struct Entries;

    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<Entry>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX_ENTRIES} stack entries")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<Entry>, A::Error> {
            let mut out = Vec::new();
            while let Some(e) = seq.next_element()? {
                if u64::try_from(out.len()).map_or(true, |n| n >= MAX_ENTRIES) {
                    return Err(serde::de::Error::custom(DocError::Count { field: "append", found: MAX_ENTRIES + 1, min: 0, max: MAX_ENTRIES }));
                }
                out.push(e);
            }
            Ok(out)
        }
    }

    d.deserialize_seq(Entries)
}

/// A name of at most [`MAX_NAME`] bytes: refused before it is copied when it is longer.
fn name_str<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    bounded_str(d, "name", MAX_NAME)
}

/// A map title of at most [`MAX_TITLE`] bytes: refused before it is copied when it is longer.
fn title_str<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    bounded_str(d, "title", MAX_TITLE)
}

/// A text `field` of at most `max` bytes, as `doc` bounds it: refused before it is copied when it
/// is longer.
fn bounded_str<'de, D: Deserializer<'de>>(d: D, field: &'static str, max: u64) -> Result<String, D::Error> {
    struct Text {
        field: &'static str,
        max: u64,
    }

    impl Visitor<'_> for Text {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a {} of at most {} bytes", self.field, self.max)
        }

        fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<String, E> {
            if u64::try_from(s.len()).is_ok_and(|n| n <= self.max) {
                Ok(s.to_owned())
            } else {
                Err(E::custom(DocError::TooLong { field: self.field, max: self.max }))
            }
        }
    }

    d.deserialize_str(Text { field, max })
}

/// Raises the allocator to `id`, refused if it has passed it already or if `id` is not one it
/// could hand out (a derived id), so a patch cannot push the allocator to the end of its range.
fn reach(bk: &mut Bookkeeping, id: ObjectId) -> Result<(), FormatError> {
    if id.is_derived() || bk.ids.floor() > id.raw() {
        return Err(FormatError::IdMismatch { expected: id });
    }
    bk.ids.raise_floor(id.raw());
    Ok(())
}

/// A position in a list, as `doc` takes it.
fn position(index: u32) -> Result<usize, FormatError> {
    usize::try_from(index).map_err(|_| FormatError::Doc(DocError::OutOfRange { field: "position" }))
}

/// `Ok` if the edit gave the id the patch recorded.
fn same(expected: ObjectId, got: ObjectId) -> Result<(), FormatError> {
    if expected == got { Ok(()) } else { Err(FormatError::IdMismatch { expected }) }
}

impl Patch {
    /// The ids this patch names that the allocator must be past after it: the new node's or
    /// object's, the ids inside an object's payload and those it names (`doc`'s
    /// `Payload::reserved_ids`: a line's junctions and ends, R5 LI5a; the others, #213), the
    /// paper's.
    fn named_ids(&self) -> Vec<ObjectId> {
        let held = |c: &ObjectContent| c.payload.nested_ids().chain(c.payload.reserved_ids()).collect::<Vec<_>>();
        match self {
            Patch::NodeAdd { id, .. } | Patch::CoreAdd { id, .. } => vec![id.0],
            Patch::ObjectInsert { id, content, .. } => std::iter::once(*id).chain(held(content)).collect(),
            Patch::ObjectReplace { content, .. } => held(content),
            Patch::Paper { sheet: Some(s) } => vec![s.id],
            Patch::NodeRestore { id, .. } => vec![id.0],
            Patch::ObjectRestore { id, content, .. } => std::iter::once(*id).chain(held(content)).collect(),
            Patch::StackEdit { append, .. } => append.iter().map(Entry::id).collect(),
            Patch::Records { records } => records.iter().flat_map(|r| r.outputs.iter().copied()).collect(),
            Patch::PaintedEdit { append, base, .. } => {
                let runs = match base {
                    BaseEdit::Set { runs, .. } => runs.as_slice(),
                    BaseEdit::Keep | BaseEdit::Clear => &[],
                };
                append.iter().map(Entry::id).chain(runs.iter().map(|r| r.id)).collect()
            }
            Patch::StackEntryEdit { entry, .. } => entry.iter().map(Entry::id).collect(),
            Patch::StackSettle { restore, base, .. } => {
                let runs = match base {
                    BaseEdit::Set { runs, .. } => runs.as_slice(),
                    BaseEdit::Keep | BaseEdit::Clear => &[],
                };
                restore.iter().map(Entry::id).chain(runs.iter().map(|r| r.id)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The highest id the allocator is past after this patch, but for one it was past before.
    fn passes(&self) -> Option<u64> {
        self.named_ids().into_iter().filter(|id| !id.is_derived()).map(ObjectId::raw).max()
    }

    /// The map after this patch: `map` is the map before it, `None` only for
    /// [`Patch::CreateMap`]. Every edit goes through `doc`'s checked API; ids are handled as the
    /// [module](self) docs say. An object it changes is checked whole ([`Map::with_object`]): what a
    /// replay uses, where this patch comes from a disk and a damaged one must not pass because the
    /// map it is for is already in memory.
    pub fn apply(&self, map: Option<&Map>, bk: &mut Bookkeeping) -> Result<Map, FormatError> {
        self.apply_with(map, bk, &mut Map::with_object)
    }

    /// [`Patch::apply`], an object it changes put in the map by `put`: for a patch this process
    /// made, [`Map::with_object_edited`], which gives the same map and the same refusals.
    pub fn apply_with(&self, map: Option<&Map>, bk: &mut Bookkeeping, put: &mut PutObject<'_>) -> Result<Map, FormatError> {
        let next = match (self, map) {
            (Patch::CreateMap { meta, first }, None) => {
                reach(bk, first.0)?;
                let map = Map::new(meta.clone(), bk)?;
                let got = map.layers().first().map(|c| c.insert_into).ok_or(FormatError::IdMismatch { expected: first.0 })?;
                same(first.0, got.0)?;
                map
            }
            (Patch::CreateMap { .. }, Some(_)) => return Err(FormatError::MapExists),
            (_, None) => return Err(FormatError::NoMap),
            (Patch::NodeAdd { core, parent, name, group, id }, Some(map)) => {
                reach(bk, id.0)?;
                let (map, got) = map.with_new_node(*core, *parent, name.clone(), *group, bk)?;
                same(id.0, got.0)?;
                map
            }
            (Patch::CoreAdd { core, id }, Some(map)) => map.with_core(*core, *id)?,
            (Patch::CoreRemove { core }, Some(map)) => map.without_core(*core)?,
            (Patch::NodeRemove { id }, Some(map)) => map.without_node(*id)?,
            (Patch::NodeMove { id, to }, Some(map)) => {
                let to = usize::try_from(*to).map_err(|_| DocError::OutOfRange { field: "layer position" })?;
                map.with_node_moved(*id, to)?
            }
            (Patch::Visible { target, visible }, Some(map)) => map.with_visible((*target).into(), *visible)?,
            (Patch::Locked { target, locked }, Some(map)) => map.with_locked((*target).into(), *locked)?,
            (Patch::Paper { sheet }, Some(map)) => map.with_paper(sheet.clone())?,
            (Patch::Reference { picture }, Some(map)) => map.with_reference(picture.clone())?,
            (Patch::ReferencePlace { place }, Some(map)) => map.with_reference_place(*place)?,
            (Patch::ObjectInsert { core, layer, id, content }, Some(map)) => {
                reach(bk, *id)?;
                let (map, got) = map.with_new_object(*core, *layer, content.clone(), bk)?;
                same(*id, got)?;
                map
            }
            (Patch::ObjectReplace { id, content }, Some(map)) => put(map, *id, content.clone(), bk)?,
            (Patch::ObjectRemove { id }, Some(map)) => map.without_object(*id)?,
            (Patch::Settings { settings }, Some(map)) => map.with_settings(settings.clone())?,
            (Patch::NodeRestore { core, index, id, parent, name, group }, Some(map)) => {
                let mut node = LayerNode::layer(*id, *parent, name.clone());
                if *group {
                    node.kind = NodeKind::Group;
                }
                map.with_node_restored(*core, position(*index)?, node)?
            }
            (Patch::ObjectRestore { layer, index, id, content }, Some(map)) => map.with_object_restored(*layer, position(*index)?, *id, content.clone(), bk)?,
            (Patch::StackEdit { id, keep, append }, Some(map)) => {
                let old = map.object(*id).ok_or(DocError::UnknownObject { id: *id })?.content();
                let Payload::Painted { kind, painted } = &old.payload else { return Err(DocError::OutOfRange { field: "stack edit object" }.into()) };
                let keep = position(*keep)?;
                let kept = painted.entries.get(..keep).ok_or(DocError::OutOfRange { field: "keep" })?;
                let entries = kept.iter().chain(append).cloned().collect();
                let painted = Painted { entries, ..painted.clone() };
                put(map, *id, ObjectContent { payload: Payload::Painted { kind: *kind, painted }, ..old.clone() }, bk)?
            }
            (Patch::NodeRename { id, name }, Some(map)) => map.with_node_renamed(*id, name.clone())?,
            (Patch::NodeOpacity { id, opacity }, Some(map)) => map.with_node_opacity(*id, *opacity)?,
            (Patch::NodeSizeMultiplier { id, scale }, Some(map)) => map.with_node_size_multiplier(*id, *scale)?,
            (Patch::ObjectMeta { id, name, locked }, Some(map)) => {
                let old = map.object(*id).ok_or(DocError::UnknownObject { id: *id })?.content();
                put(map, *id, ObjectContent { name: name.clone(), locked: *locked, ..old.clone() }, bk)?
            }
            (Patch::Records { records }, Some(map)) => map.with_records(records.clone())?,
            (Patch::PaintedEdit { id, before, keep, append, outline, base }, Some(map)) => {
                put(map, *id, crate::painted::edited(map, *id, *before, *keep, append, (outline, base))?, bk)?
            }
            (Patch::StackEntryEdit { id, before, index, entry, insert, outline }, Some(map)) => {
                put(map, *id, crate::painted::entry_edited(map, *id, *before, (*index, entry.as_ref(), *insert), outline)?, bk)?
            }
            (Patch::StackSettle { id, before, settled, restore, base, outline }, Some(map)) => {
                put(map, *id, crate::painted::settled(map, *id, *before, (*settled, restore), (outline, base))?, bk)?
            }
            (Patch::PaintedMove { id, before, by }, Some(map)) => put(map, *id, crate::painted::moved(map, *id, *before, *by)?, bk)?,
            (Patch::MapTitle { title }, Some(map)) => map.with_title(title.clone())?,
            (Patch::Look { look, packs }, Some(map)) => map.with_look(look.clone(), packs.clone())?,
            (Patch::ObjectStyle { id, style }, Some(map)) => {
                let old = map.object(*id).ok_or(DocError::UnknownObject { id: *id })?.content();
                put(map, *id, ObjectContent { style: style.clone(), ..old.clone() }, bk)?
            }
        };
        // A wall plan it writes is checked whole: `doc` checks its shape, `battle` that it is a plan.
        if let Patch::ObjectInsert { content, .. } | Patch::ObjectReplace { content, .. } | Patch::ObjectRestore { content, .. } = self {
            crate::check_plan(&content.payload)?;
        }
        if let Some(max) = self.passes() {
            bk.ids.raise_floor(max.checked_add(1).ok_or(DocError::Exhausted)?);
        }
        Ok(next)
    }

    /// The map after all of `patches`, one after the other, `put` as [`Patch::apply_with`] takes it: the same map, ids and generations as
    /// each applied by itself gives. Consecutive removals, restorations to one layer and symbols inserted into one layer are batched.
    /// Symbols put one after another into one layer are put there together
    /// ([`Map::with_new_objects`]), so thousands of a stroke cost about the map's size and theirs, not their product. The same refusals too, and
    /// the ids passed when one is refused: a journal is replayed one patch after the other, so what is taken here must be taken there.
    pub fn apply_all(patches: &[Patch], map: &Map, bk: &mut Bookkeeping, put: &mut PutObject<'_>) -> Result<Map, FormatError> {
        let symbol = |p: &Patch| match p {
            Patch::ObjectInsert { core, layer, id, content } if matches!(content.payload, Payload::Instance { .. }) => Some((*core, *layer, id.raw())),
            _ => None,
        };
        let mut map = map.clone();
        let mut left = patches;
        while let Some(first) = left.first() {
            if matches!(first, Patch::ObjectRemove { .. }) {
                let run = left.iter().take_while(|p| matches!(p, Patch::ObjectRemove { .. })).count();
                let ids: Vec<_> = left[..run]
                    .iter()
                    .filter_map(|p| match p {
                        Patch::ObjectRemove { id } => Some(*id),
                        _ => None,
                    })
                    .collect();
                map = map.without_objects(&ids)?;
                left = &left[run..];
                continue;
            }
            if let Patch::ObjectRestore { layer, .. } = first {
                // Wall plans also need battle's per-patch check after doc's edit; keep that route.
                let run = left
                    .iter()
                    .take_while(
                        |p| matches!(p, Patch::ObjectRestore { layer: l, content, .. } if l == layer && !matches!(content.payload, Payload::WallPlan(_))),
                    )
                    .count();
                if run > 1 {
                    let restores = left[..run]
                        .iter()
                        .filter_map(|p| match p {
                            Patch::ObjectRestore { index, id, content, .. } => Some((*index as usize, *id, content.clone())),
                            _ => None,
                        })
                        .collect();
                    let mut completed = 0;
                    let next = map.with_objects_restored_tracked(*layer, restores, bk, &mut completed);
                    // The same successful prefix advanced the original generation source. Do not replay it on refusal.
                    for p in &left[..completed] {
                        if let Some(max) = p.passes() {
                            // Derived ids are left out of `passes`, so this is never past the range.
                            bk.ids.raise_floor(max.saturating_add(1));
                        }
                    }
                    map = next?;
                    left = &left[run..];
                    continue;
                }
            }
            let of = symbol(first);
            // Those that follow it with the ids that follow its. One that names an id past its own is the last of them: the allocator is past
            // that one after it, and gives the next no longer.
            let follows = |(k, p): &(usize, &Patch)| {
                let before = k.checked_sub(1).and_then(|k| left.get(k));
                before.is_none_or(|b| b.passes().is_some_and(|max| symbol(b).is_some_and(|(_, _, id)| max == id)))
                    && of.zip(symbol(p)).is_some_and(|((core, layer, id), (c, l, i))| (core, layer) == (c, l) && id.checked_add(*k as u64) == Some(i))
            };
            let run = left.iter().enumerate().take_while(follows).count();
            let (together, rest) = left.split_at(run.max(1));
            left = rest;
            let (Some((core, layer, _)), 2..) = (of, run) else {
                map = first.apply_with(Some(&map), bk, put)?;
                continue;
            };
            let inserts: Vec<(ObjectId, &ObjectContent)> =
                together.iter().filter_map(|p| if let Patch::ObjectInsert { id, content, .. } = p { Some((*id, content)) } else { None }).collect();
            if let Some((id, _)) = inserts.first() {
                reach(bk, *id)?;
            }
            let (next, got) = map.with_new_objects(core, layer, inserts.iter().map(|(_, c)| (*c).clone()).collect(), bk)?;
            inserts.iter().zip(got).try_for_each(|((id, _), got)| same(*id, got))?;
            if let Some(max) = together.iter().filter_map(Patch::passes).max() {
                bk.ids.raise_floor(max.checked_add(1).ok_or(DocError::Exhausted)?);
            }
            map = next;
        }
        Ok(map)
    }

    /// The patch's bytes, as a journal record's payload. Refused in a release build and past
    /// [`MAX_PATCH_BYTES`]. A larger patch is written in parts ([`Patch::encode_records`]).
    pub fn encode(&self, build: Build) -> Result<Vec<u8>, FormatError> {
        self.encode_within(build, MAX_PATCH_BYTES, "patch")
    }

    /// The patch's bytes, refused past `max`: the text is counted as it is written, so nothing
    /// past `max` is kept.
    pub(crate) fn encode_within(&self, build: Build, max: usize, what: &'static str) -> Result<Vec<u8>, FormatError> {
        build.check(crate::bundle::DRAFT)?;
        self.bytes_within(max, what)
    }

    /// [`Patch::encode_within`] without the build's policy, for checks that keep nothing
    /// ([`Patch::check_records`]).
    pub(crate) fn bytes_within(&self, max: usize, what: &'static str) -> Result<Vec<u8>, FormatError> {
        let too_large = || FormatError::TooLarge { what, max: u64::try_from(max).unwrap_or(u64::MAX) };
        let mut out = Capped { bytes: Vec::with_capacity(256), max };
        out.bytes.extend_from_slice(&MAGIC);
        out.bytes.extend_from_slice(&PATCH_VERSION.to_le_bytes());
        match serde_json::to_writer(&mut out, self) {
            Ok(()) if out.bytes.len() <= max => Ok(out.bytes),
            Ok(()) => Err(too_large()),
            Err(e) if e.is_io() => Err(too_large()),
            Err(e) => Err(FormatError::parse("patch", &e)),
        }
    }

    /// Whether it carries what only a draft's journal may still know ([`Map::has_former`]).
    fn has_former(&self) -> bool {
        match self {
            Patch::ObjectInsert { content, .. } | Patch::ObjectReplace { content, .. } | Patch::ObjectRestore { content, .. } => content.payload.has_former(),
            Patch::PaintedEdit { base: BaseEdit::Set { runs, .. }, .. } | Patch::StackSettle { base: BaseEdit::Set { runs, .. }, .. } => {
                runs.iter().any(|r| r.has_former())
            }
            _ => false,
        }
    }

    /// A patch read from a journal record's payload: its length, magic and version are checked
    /// before anything is parsed. A patch in parts: [`crate::parts::Assembler`].
    pub fn decode(bytes: &[u8], build: Build) -> Result<Patch, FormatError> {
        Patch::decode_within(bytes, build, MAX_PATCH_BYTES, "patch")
    }

    /// [`Patch::decode`] of at most `max` bytes.
    pub(crate) fn decode_within(bytes: &[u8], build: Build, max: usize, what: &'static str) -> Result<Patch, FormatError> {
        if bytes.len() > max {
            return Err(FormatError::TooLarge { what, max: u64::try_from(max).unwrap_or(u64::MAX) });
        }
        let (header, body) = bytes.split_at_checked(HEADER_LEN).ok_or(FormatError::NotAMap { what: "the patch is cut short" })?;
        let (magic, version) = header.split_at(4);
        if magic != MAGIC {
            return Err(FormatError::NotAMap { what: "the record is not a patch" });
        }
        let version = u32::from_le_bytes(version.try_into().map_err(|_| FormatError::NotAMap { what: "the patch is cut short" })?);
        if version != PATCH_VERSION {
            return Err(FormatError::UnknownVersion { version });
        }
        build.check(crate::bundle::DRAFT)?;
        match serde_json::from_slice::<Patch>(body) {
            // By the name that only `former` gives it.
            Ok(patch) if patch.has_former() => Err(FormatError::Inconsistent { field: "channels" }),
            Ok(patch) => Ok(patch),
            Err(e) => {
                // One of an earlier draft may have what is no more.
                let earlier = (build == Build::Development).then(|| crate::former::patch(body)).flatten();
                earlier.and_then(|text| serde_json::from_slice(&text).ok()).ok_or_else(|| FormatError::parse("patch", &e))
            }
        }
    }
}

/// A buffer that refuses to grow past `max` bytes.
struct Capped {
    bytes: Vec<u8>,
    max: usize,
}

impl std::io::Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(buf.len()) > self.max {
            return Err(std::io::Error::other("past the patch limit"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The magic of a [`StrokeRecovery`] envelope.
pub const RECOVERY_MAGIC: [u8; 4] = *b"FMSR";
/// The newest recovery envelope this build writes and reads: version 2 is version 1 with the
/// stroke's roughness after its seed. A stroke without one is written as version 1, which is read
/// too.
pub const RECOVERY_VERSION: u32 = 2;
/// The largest encoded envelope: what one sealed input of the journal holds.
pub const MAX_RECOVERY_BYTES: usize = fantasymapcraft_journal::ledger::MAX_INPUT;
/// The most samples an envelope holds: a stroke has at most `brush-model`'s `MAX_SAMPLES` distinct
/// sample times, and a device may report a time more than once. Every sample fits within
/// [`MAX_RECOVERY_BYTES`] at this count ([`SAMPLE_MAX_BYTES`] each).
pub const MAX_RECOVERY_SAMPLES: usize = 262_144;
/// The most ids a stroke reserves at admission (a new object's and the ribbon's).
pub const MAX_RECOVERY_IDS: u64 = 16;

/// The bytes of a sample with no optional field, and with all of them.
const SAMPLE_MIN_BYTES: usize = 1 + 4 * 8;
const SAMPLE_MAX_BYTES: usize = SAMPLE_MIN_BYTES + 4 * 4;

/// The most bytes of an envelope before its samples: the magic, the version and the transaction;
/// the invocation; the target (an object's id, or a new one's kind, core layer and layer); the ids;
/// the mode; the brush; its device, seed, roughness and hashes; the versions; the scales; the count.
const HEAD_MAX_BYTES: usize = 4 + 4 + 8 + TEXT_MAX + (1 + 1 + TEXT_MAX + 8) + 16 + 1 + (TEXT_MAX + 4) + (1 + 8 + 8 + 64) + 8 + (1 + 16) + 4;
/// The most bytes a text takes ([`put_text`]).
const TEXT_MAX: usize = 1 + u8::MAX as usize;
/// The most bytes an envelope of `samples` samples takes: every field of every sample given.
pub const fn max_envelope_bytes(samples: usize) -> usize {
    HEAD_MAX_BYTES.saturating_add(samples.saturating_mul(SAMPLE_MAX_BYTES))
}

/// Where a recovered stroke paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryTarget {
    /// An existing painted object.
    Object(ObjectId),
    /// An existing painted region and every other of its core layer that the stroke crosses.
    Through(ObjectId),
    /// The same, of its own user layer alone.
    Within(ObjectId),
    /// A new painted object of `kind` in core layer `core` (in user layer `layer`, or the one the
    /// core layer adds to).
    New { kind: PaintedKind, core: CoreKind, layer: Option<LayerId> },
}

/// A sealed stroke's **recovery envelope** (architecture §3.5 "Sealed inputs", §3.6 "Sealed-input
/// tail"): the full invocation of the stroke, as the journal's sealed input carries it from the
/// stroke's seal until it commits, is withdrawn or fails. A recovery offers it again (Restore or
/// Discard, D66) and re-applies it through `brush.stroke`'s route: the same samples conditioned by
/// the same Hand, with the same ids and the resolved seed. Its versions and hashes say whether
/// that re-application can give what was drawn; the engine refuses one whose do not match.
///
/// **Encoding** (version [`RECOVERY_VERSION`]): `magic "FMSR" | version u32 | fields`, little
/// endian and binary (a stroke's samples are most of it), at most [`MAX_RECOVERY_BYTES`]. Every
/// count is checked against the bytes left before anything is allocated, every value against its
/// range, and trailing bytes are refused.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeRecovery {
    /// The transaction the stroke was admitted as.
    pub tx: TxId,
    /// The invocation it was sealed for, if any.
    pub invocation: Option<InvocationId>,
    pub target: RecoveryTarget,
    /// The ids reserved for it at admission, `[first, end)`: a new object's, then the ribbon's.
    pub reserved: Option<(ObjectId, u64)>,
    pub mode: Mode,
    pub brush: BrushRef,
    pub device: Device,
    /// The seed it was given or resolved at admission.
    pub seed: Seed,
    /// How strong its rough edge is (`Overrides::roughness`), if it was given.
    pub roughness: Option<f64>,
    /// BLAKE3 of the brush recipe's stored form, and the content hash of the pack it came from.
    pub recipe_hash: [u8; 32],
    pub pack_hash: [u8; 32],
    /// The Hand's and `brush`'s algorithm versions that drew it.
    pub hand_version: u32,
    pub algorithm_version: u32,
    /// The scale a sample without one was given (`brush.stroke`'s `default_scale`), if any.
    pub default_scale: Option<f64>,
    /// Map units per screen pixel at the first sample.
    pub draw_scale: f64,
    /// The samples as the Hand was fed them, in order.
    pub samples: Vec<Sample>,
}

fn bad(field: &'static str) -> FormatError {
    FormatError::OutOfRange { field }
}

fn cut() -> FormatError {
    FormatError::NotAMap { what: "the stroke recovery envelope is cut short" }
}

/// A reader of an envelope's bytes; every take is checked.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or_else(cut)?;
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        self.take(N)?.try_into().map_err(|_| cut())
    }
    fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.array::<1>()?[0])
    }
    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, FormatError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn f32(&mut self) -> Result<f32, FormatError> {
        Ok(f32::from_le_bytes(self.array()?))
    }
    fn f64(&mut self) -> Result<f64, FormatError> {
        Ok(f64::from_le_bytes(self.array()?))
    }
    /// A string of at most `max` bytes, its length in one byte.
    fn text(&mut self, max: usize, field: &'static str) -> Result<&'a str, FormatError> {
        let len = usize::from(self.u8()?);
        if len > max {
            return Err(bad(field));
        }
        std::str::from_utf8(self.take(len)?).map_err(|_| bad(field))
    }
    fn id(&mut self, field: &'static str) -> Result<ObjectId, FormatError> {
        ObjectId::from_raw(self.u64()?).filter(|id| !id.is_derived()).ok_or(bad(field))
    }
}

fn put_text(out: &mut Vec<u8>, s: &str, field: &'static str) -> Result<(), FormatError> {
    let len = u8::try_from(s.len()).map_err(|_| bad(field))?;
    out.push(len);
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

/// A sample's tool in two bits; a tool this version does not know is refused.
fn tool_code(tool: Tool) -> Result<u8, FormatError> {
    match tool {
        Tool::Mouse => Ok(0),
        Tool::Pen => Ok(1),
        Tool::Eraser => Ok(2),
        Tool::Touch => Ok(3),
        _ => Err(bad("stroke recovery sample")),
    }
}

fn device_code(device: Device) -> u8 {
    match device {
        Device::Pen => 0,
        Device::Mouse => 1,
        Device::Touch => 2,
        Device::Synthetic => 3,
    }
}

/// A positive, finite scale.
fn scale_ok(s: f64) -> bool {
    s.is_finite() && s > 0.0
}

impl StrokeRecovery {
    /// Refuses what a reader would refuse: no or too many samples, a sample out of range or going
    /// back in time, a scale that is not positive and finite, a reserved range that is empty, too
    /// long or not of allocatable ids.
    fn check(&self) -> Result<(), FormatError> {
        if self.samples.is_empty() || self.samples.len() > MAX_RECOVERY_SAMPLES {
            return Err(bad("stroke recovery samples"));
        }
        if !scale_ok(self.draw_scale) || self.default_scale.is_some_and(|s| !scale_ok(s)) {
            return Err(bad("stroke recovery scale"));
        }
        if self.roughness.is_some_and(|r| !(0.0..=MAX_ROUGHNESS).contains(&r)) {
            return Err(bad("stroke recovery roughness"));
        }
        let mut last = f64::NEG_INFINITY;
        for s in &self.samples {
            if s.check().is_err() || s.t_ms < last {
                return Err(bad("stroke recovery sample"));
            }
            last = s.t_ms;
        }
        if let Some((first, end)) = self.reserved {
            let len = end.checked_sub(first.raw()).filter(|n| (1..=MAX_RECOVERY_IDS).contains(n));
            let last = end.checked_sub(1).and_then(ObjectId::from_raw);
            if len.is_none() || first.is_derived() || last.is_none_or(|id| id.is_derived()) {
                return Err(bad("stroke recovery ids"));
            }
        }
        if let RecoveryTarget::Object(id) | RecoveryTarget::Through(id) | RecoveryTarget::Within(id) = self.target
            && id.is_derived()
        {
            return Err(bad("stroke recovery target"));
        }
        if let RecoveryTarget::New { layer: Some(layer), .. } = self.target
            && layer.0.is_derived()
        {
            return Err(bad("stroke recovery layer"));
        }
        Ok(())
    }

    /// The envelope's bytes, as a sealed input's payload. Refused in a release build, when a
    /// value is out of range (see the type's docs) and past [`MAX_RECOVERY_BYTES`].
    pub fn encode(&self, build: Build) -> Result<Vec<u8>, FormatError> {
        build.check(crate::bundle::DRAFT)?;
        self.check()?;
        let mut out = Vec::with_capacity(256 + self.samples.len() * SAMPLE_MAX_BYTES);
        out.extend_from_slice(&RECOVERY_MAGIC);
        out.extend_from_slice(&self.roughness.map_or(1, |_| RECOVERY_VERSION).to_le_bytes());
        out.extend_from_slice(&self.tx.get().to_le_bytes());
        put_text(&mut out, self.invocation.as_ref().map_or("", InvocationId::as_str), "stroke recovery invocation")?;
        match self.target {
            RecoveryTarget::Object(id) => {
                out.push(0);
                out.extend_from_slice(&id.raw().to_le_bytes());
            }
            RecoveryTarget::Through(id) => {
                out.push(2);
                out.extend_from_slice(&id.raw().to_le_bytes());
            }
            RecoveryTarget::Within(id) => {
                out.push(3);
                out.extend_from_slice(&id.raw().to_le_bytes());
            }
            RecoveryTarget::New { kind, core, layer } => {
                out.push(1);
                out.push(match kind {
                    PaintedKind::Region => 0,
                    PaintedKind::MarkGroup => 1,
                });
                put_text(&mut out, core.id(), "stroke recovery core layer")?;
                out.extend_from_slice(&layer.map_or(0, |l| l.0.raw()).to_le_bytes());
            }
        }
        let (first, end) = self.reserved.map_or((0, 0), |(first, end)| (first.raw(), end));
        out.extend_from_slice(&first.to_le_bytes());
        out.extend_from_slice(&end.to_le_bytes());
        out.push(match self.mode {
            Mode::Add => 0,
            Mode::Remove => 1,
        });
        put_text(&mut out, self.brush.id.as_str(), "stroke recovery brush")?;
        out.extend_from_slice(&self.brush.version.to_le_bytes());
        out.push(device_code(self.device));
        out.extend_from_slice(&self.seed.0.to_le_bytes());
        if let Some(roughness) = self.roughness {
            out.extend_from_slice(&roughness.to_le_bytes());
        }
        out.extend_from_slice(&self.recipe_hash);
        out.extend_from_slice(&self.pack_hash);
        out.extend_from_slice(&self.hand_version.to_le_bytes());
        out.extend_from_slice(&self.algorithm_version.to_le_bytes());
        out.push(u8::from(self.default_scale.is_some()));
        out.extend_from_slice(&self.default_scale.unwrap_or(0.0).to_le_bytes());
        out.extend_from_slice(&self.draw_scale.to_le_bytes());
        let count = u32::try_from(self.samples.len()).map_err(|_| bad("stroke recovery samples"))?;
        out.extend_from_slice(&count.to_le_bytes());
        for s in &self.samples {
            let flags = u8::from(s.pressure.is_some()) | u8::from(s.tilt.is_some()) << 1 | u8::from(s.twist.is_some()) << 2 | tool_code(s.tool)? << 4;
            out.push(flags);
            for v in [s.t_ms, s.x, s.y, s.scale] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            let optional = s.pressure.into_iter().chain(s.tilt.into_iter().flat_map(|t| [t.x, t.y])).chain(s.twist);
            for v in optional {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        if out.len() > MAX_RECOVERY_BYTES {
            return Err(FormatError::TooLarge { what: "stroke recovery envelope", max: u64::try_from(MAX_RECOVERY_BYTES).unwrap_or(u64::MAX) });
        }
        Ok(out)
    }

    /// An envelope read from a sealed input's payload: its length, magic and version are checked
    /// before anything else, then every field as [`StrokeRecovery::encode`] would refuse it.
    pub fn decode(bytes: &[u8], build: Build) -> Result<StrokeRecovery, FormatError> {
        if bytes.len() > MAX_RECOVERY_BYTES {
            return Err(FormatError::TooLarge { what: "stroke recovery envelope", max: u64::try_from(MAX_RECOVERY_BYTES).unwrap_or(u64::MAX) });
        }
        let mut r = Bytes(bytes);
        if r.take(4).map_err(|_| cut())? != RECOVERY_MAGIC {
            return Err(FormatError::NotAMap { what: "the record is not a stroke recovery envelope" });
        }
        let version = r.u32()?;
        if !(1..=RECOVERY_VERSION).contains(&version) {
            return Err(FormatError::UnknownVersion { version });
        }
        build.check(crate::bundle::DRAFT)?;
        let tx = TxId::new(r.u64()?).ok_or(bad("stroke recovery transaction"))?;
        let invocation = match r.text(fantasymapcraft_base::ids::MAX_INVOCATION_ID, "stroke recovery invocation")? {
            "" => None,
            id => Some(InvocationId::new(id).ok_or(bad("stroke recovery invocation"))?),
        };
        let target = match r.u8()? {
            0 => RecoveryTarget::Object(r.id("stroke recovery target")?),
            1 => {
                let kind = match r.u8()? {
                    0 => PaintedKind::Region,
                    1 => PaintedKind::MarkGroup,
                    _ => return Err(bad("stroke recovery kind")),
                };
                let core = CoreKind::from_id(r.text(64, "stroke recovery core layer")?).ok_or(bad("stroke recovery core layer"))?;
                let layer = match r.u64()? {
                    0 => None,
                    raw => Some(LayerId(ObjectId::from_raw(raw).filter(|id| !id.is_derived()).ok_or(bad("stroke recovery layer"))?)),
                };
                RecoveryTarget::New { kind, core, layer }
            }
            2 => RecoveryTarget::Through(r.id("stroke recovery target")?),
            3 => RecoveryTarget::Within(r.id("stroke recovery target")?),
            _ => return Err(bad("stroke recovery target")),
        };
        let reserved = match (r.u64()?, r.u64()?) {
            (0, 0) => None,
            (first, end) => Some((ObjectId::from_raw(first).ok_or(bad("stroke recovery ids"))?, end)),
        };
        let mode = match r.u8()? {
            0 => Mode::Add,
            1 => Mode::Remove,
            _ => return Err(bad("stroke recovery mode")),
        };
        let id = BrushId::new(r.text(64, "stroke recovery brush")?).map_err(|_| bad("stroke recovery brush"))?;
        let brush = BrushRef { id, version: r.u32()? };
        let device = match r.u8()? {
            0 => Device::Pen,
            1 => Device::Mouse,
            2 => Device::Touch,
            3 => Device::Synthetic,
            _ => return Err(bad("stroke recovery device")),
        };
        let seed = Seed(r.u64()?);
        let roughness = if version == 1 { None } else { Some(r.f64()?) };
        let (recipe_hash, pack_hash) = (r.array()?, r.array()?);
        let (hand_version, algorithm_version) = (r.u32()?, r.u32()?);
        let default_scale = match (r.u8()?, r.f64()?) {
            (0, _) => None,
            (1, s) => Some(s),
            _ => return Err(bad("stroke recovery scale")),
        };
        let draw_scale = r.f64()?;
        let count = usize::try_from(r.u32()?).map_err(|_| bad("stroke recovery samples"))?;
        // Checked against the bytes left before anything is allocated.
        if count > MAX_RECOVERY_SAMPLES || count.saturating_mul(SAMPLE_MIN_BYTES) > r.0.len() {
            return Err(bad("stroke recovery samples"));
        }
        let mut samples = Vec::with_capacity(count);
        for _ in 0..count {
            let flags = r.u8()?;
            if flags & 0b1100_1000 != 0 {
                return Err(bad("stroke recovery sample"));
            }
            let tool = match flags >> 4 {
                0 => Tool::Mouse,
                1 => Tool::Pen,
                2 => Tool::Eraser,
                _ => Tool::Touch,
            };
            let (t_ms, x, y, scale) = (r.f64()?, r.f64()?, r.f64()?, r.f64()?);
            let pressure = if flags & 1 != 0 { Some(r.f32()?) } else { None };
            let tilt = if flags & 2 != 0 { Some(Tilt { x: r.f32()?, y: r.f32()? }) } else { None };
            let twist = if flags & 4 != 0 { Some(r.f32()?) } else { None };
            samples.push(Sample { t_ms, x, y, scale, pressure, tilt, twist, tool });
        }
        if !r.0.is_empty() {
            return Err(FormatError::NotAMap { what: "the stroke recovery envelope has bytes after its end" });
        }
        let envelope = StrokeRecovery {
            tx,
            invocation,
            target,
            reserved,
            mode,
            brush,
            device,
            seed,
            roughness,
            recipe_hash,
            pack_hash,
            hand_version,
            algorithm_version,
            default_scale,
            draw_scale,
            samples,
        };
        envelope.check()?;
        Ok(envelope)
    }
}
