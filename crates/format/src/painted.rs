//! A painted object changed in place by what changed (P1b-D3b, plan P1b §3.5): the chunk patch
//! ([`Patch::PaintedEdit`]) and the one builder every path that changes a painted object uses
//! ([`painted_patch`]): the forward edit's staging, the worker's count of what it will write, and
//! [`crate::diff`] (undo and redo).
//!
//! **What it holds.** The stack above the common prefix of its entries (as
//! [`Patch::StackEdit`] does), the stored outline as the edit that splices the old one into the
//! new one ([`ChunkEdit`], an [`OutlineEdit`] found by `brush-model`'s [`Outline::delta`], reading
//! only near what changed), and a base change ([`BaseEdit`]: kept, cleared, or set, its outline as
//! an edit of the old base's or of the empty outline, its runs whole). A ring the outline changed
//! is written as places in the old rings for the runs both versions share, and vertices with their
//! spans for the chunks only the new one holds; its polygon by its outer ring; old outer rings
//! replaced or removed, and holes moved, by place. Rings both versions hold are not written at all.
//!
//! **Applied** by `brush-model`'s [`Outline::splice`], which checks what it changes (canonical
//! vertices and spans where pieces meet, winding, the canonical order of the rings, distinct rings,
//! every hole in a polygon), then through `doc`'s checks of the object (owners, ids, limits): the
//! whole of it in a replay ([`Patch::apply`]), what the edit changed for an edit this process made
//! (the engine's staging, by [`Patch::apply_with`]). The ids it names: the entries it appends and the base runs
//! it sets ([`Patch`]'s allocator rule); the owners in its spans name those or ones already held.
//!
//! **When there is none** ([`painted_patch`] gives `None`), the caller writes the object whole:
//! when the delta is not found (`brush-model`'s comparison refuses repeated content, or the
//! change is one its reading does not find: the known one, an unchanged hole moved between two
//! polygons whose outer rings did not change, no geometric edit makes today). A kind change is
//! never a painted edit.
//!
//! **Frozen.** Chunk patches are written to journals, so the bytes P1b-D3b wrote keep reading
//! (`tests/it/fixtures/chunk-patches-d3b.bin`); a change to its fields takes a new tag or version.
//!
//! **Bound to its base.** It carries the identity of the stack it was made against
//! ([`fingerprint`]: the outlines' tree keys, kept by the trees, and every entry's and base run's
//! content key, made once when the entry was; P1b-M1a), checked before anything is applied
//! ([`binds`], [`FormatError::BaseMismatch`]), so a patch never splices into another version of the
//! object, and neither making nor checking it reads an entry's body. A patch written before P1b-M1a
//! carries [`legacy_fingerprint`] (the same outlines and every entry's and run's whole content), which
//! [`binds`] accepts when the keyed identity does not match, so old journals and the frozen fixtures
//! still replay. Re-keying (provisional ids made final at commit) leaves it as it is: no remap
//! changes an id inside the object a patch was made against (the engine's `rekey`).
//!
//! **Encoding** (JSON, inside the patch envelope): `{"id", "before", "keep", "append"?, "outline"?, "base"?}`
//! with `outline` as `{"removed"?: [ring], "rings"?: [{"replaces"?, "hole_of"?, "pieces"}],
//! "moved"?: [{"ring", "hole_of"}]}`, a piece `{"old": {"ring", "from", "len"}}` or
//! `{"new": {"points": [[x, y]], "spans": [{"from", "owner", "segment", "t"}]}}` (the stored
//! outline's own forms), `hole_of` `{"old": ring}` or `{"new": ring of this edit}`. Each list is
//! capped before the item past its cap is read; indexes are `u32`.

use std::fmt;
use std::marker::PhantomData;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_brush_model::outline::{
    DeltaWork, FindWork, Home, MAX_OUTLINE_RINGS, MAX_OUTLINE_SPANS, MAX_OUTLINE_VERTICES, OutlineEdit, Piece, RingEdit, RingRef,
};
use fantasymapcraft_brush_model::painted::MAX_BASE_RUNS;
use fantasymapcraft_brush_model::{Base, BaseRun, Entry, Outline, Owner, OwnerInterval, OwnerSpan, Painted};
use fantasymapcraft_doc::{DocError, Map, ObjectContent, Payload};
use fantasymapcraft_geom::GridPoint;
use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::FormatError;
use crate::patch::Patch;

/// A list of at most `MAX` items, refused before the one past it is read.
struct Capped<T, const MAX: u64> {
    field: &'static str,
    item: PhantomData<T>,
}

impl<'de, T: Deserialize<'de>, const MAX: u64> Visitor<'de> for Capped<T, MAX> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a list of at most {MAX} {}", self.field)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
        let mut out = Vec::new();
        while let Some(x) = seq.next_element()? {
            if u64::try_from(out.len()).map_or(true, |n| n >= MAX) {
                return Err(serde::de::Error::custom(DocError::Count { field: self.field, found: MAX + 1, min: 0, max: MAX }));
            }
            out.push(x);
        }
        Ok(out)
    }
}

macro_rules! capped {
    ($name:ident, $field:literal, $max:expr) => {
        fn $name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
            d.deserialize_seq(Capped::<T, { $max }> { field: $field, item: PhantomData })
        }
    };
}

capped!(max_rings, "outline edit rings", MAX_OUTLINE_RINGS);
capped!(max_pieces, "outline edit pieces", MAX_OUTLINE_VERTICES);
capped!(max_points, "outline edit vertices", MAX_OUTLINE_VERTICES);
capped!(max_spans, "outline edit spans", MAX_OUTLINE_SPANS);
capped!(max_runs, "base.runs", MAX_BASE_RUNS);

/// An outline's change as the edit that splices the old version into the new one (see the
/// [module](self) docs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkEdit(pub OutlineEdit);

impl ChunkEdit {
    pub fn is_empty(&self) -> bool {
        self.0.removed.is_empty() && self.0.rings.is_empty() && self.0.moved.is_empty()
    }
}

/// A painted object's base, as a painted edit changes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BaseEdit {
    /// Unchanged.
    #[default]
    Keep,
    /// No base after it.
    Clear,
    /// The base set: its outline as the edit of the old base's outline (of the empty outline when
    /// there was none), its runs whole.
    Set {
        #[serde(default, skip_serializing_if = "ChunkEdit::is_empty")]
        outline: ChunkEdit,
        #[serde(deserialize_with = "max_runs")]
        runs: Vec<BaseRun>,
    },
}

impl BaseEdit {
    pub fn is_keep(&self) -> bool {
        matches!(self, BaseEdit::Keep)
    }
}

type RawPoint = [i64; 2];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawRef {
    Old(u32),
    New(u32),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSpan {
    from: RawPoint,
    owner: Owner,
    segment: u32,
    t: [f64; 2],
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawPiece {
    Old {
        ring: u32,
        from: u32,
        len: u32,
    },
    New {
        #[serde(deserialize_with = "max_points")]
        points: Vec<RawPoint>,
        #[serde(deserialize_with = "max_spans")]
        spans: Vec<RawSpan>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hole_of: Option<RawRef>,
    #[serde(deserialize_with = "max_pieces")]
    pieces: Vec<RawPiece>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMove {
    ring: u32,
    hole_of: RawRef,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEdit {
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_rings")]
    removed: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_rings")]
    rings: Vec<RawRing>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_rings")]
    moved: Vec<RawMove>,
}

/// An index as written: refused past `u32` (no outline has that many rings or vertices).
fn small(i: usize) -> Option<u32> {
    u32::try_from(i).ok()
}

fn raw_ref(r: RingRef) -> Option<RawRef> {
    Some(match r {
        RingRef::Old(i) => RawRef::Old(small(i)?),
        RingRef::New(i) => RawRef::New(small(i)?),
    })
}

fn ring_ref(r: RawRef) -> RingRef {
    match r {
        RawRef::Old(i) => RingRef::Old(i as usize),
        RawRef::New(i) => RingRef::New(i as usize),
    }
}

fn raw_piece(p: &Piece) -> Option<RawPiece> {
    Some(match p {
        Piece::Old { ring, from, len } => RawPiece::Old { ring: small(*ring)?, from: small(*from)?, len: small(*len)? },
        Piece::New { points, spans } => RawPiece::New {
            points: points.iter().map(|p| [p.x, p.y]).collect(),
            spans: spans
                .iter()
                .map(|s| RawSpan { from: [s.from.x, s.from.y], owner: s.interval.owner, segment: s.interval.segment, t: s.interval.t })
                .collect(),
        },
    })
}

fn raw_edit(e: &OutlineEdit) -> Option<RawEdit> {
    let home = |h: Home| match h {
        Home::Outer => Some(None),
        Home::HoleOf(r) => raw_ref(r).map(Some),
    };
    Some(RawEdit {
        removed: e.removed.iter().map(|&i| small(i)).collect::<Option<_>>()?,
        rings: e
            .rings
            .iter()
            .map(|r| {
                Some(RawRing {
                    replaces: match r.replaces {
                        Some(i) => Some(small(i)?),
                        None => None,
                    },
                    hole_of: home(r.home)?,
                    pieces: r.pieces.iter().map(raw_piece).collect::<Option<_>>()?,
                })
            })
            .collect::<Option<_>>()?,
        moved: e
            .moved
            .iter()
            .map(|&(ring, h)| match h {
                Home::HoleOf(r) => Some(RawMove { ring: small(ring)?, hole_of: raw_ref(r)? }),
                // Only holes move ([`Outline::splice`] refuses another); not written.
                Home::Outer => None,
            })
            .collect::<Option<_>>()?,
    })
}

fn edit_of(raw: RawEdit) -> OutlineEdit {
    let point = |[x, y]: RawPoint| GridPoint::new(x, y);
    let piece = |p: RawPiece| match p {
        RawPiece::Old { ring, from, len } => Piece::Old { ring: ring as usize, from: from as usize, len: len as usize },
        RawPiece::New { points, spans } => Piece::New {
            points: points.into_iter().map(point).collect(),
            spans: spans
                .into_iter()
                .map(|s| OwnerSpan { from: point(s.from), interval: OwnerInterval { owner: s.owner, segment: s.segment, t: s.t } })
                .collect(),
        },
    };
    OutlineEdit {
        removed: raw.removed.into_iter().map(|i| i as usize).collect(),
        rings: raw
            .rings
            .into_iter()
            .map(|r| RingEdit {
                replaces: r.replaces.map(|i| i as usize),
                home: r.hole_of.map_or(Home::Outer, |h| Home::HoleOf(ring_ref(h))),
                pieces: r.pieces.into_iter().map(piece).collect(),
            })
            .collect(),
        moved: raw.moved.into_iter().map(|m| (m.ring as usize, Home::HoleOf(ring_ref(m.hole_of)))).collect(),
    }
}

impl Serialize for ChunkEdit {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        raw_edit(&self.0).ok_or_else(|| serde::ser::Error::custom("an outline edit with an index past u32 or an outer ring moved"))?.serialize(s)
    }
}

impl<'de> Deserialize<'de> for ChunkEdit {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(ChunkEdit(edit_of(RawEdit::deserialize(d)?)))
    }
}

/// The outline `edit` makes of `old`: `old` itself for no edit. The edit is checked first
/// ([`Outline::preflight`]: the rings it names, its old pieces, the size of what it describes),
/// so a small edit cannot make the splice build a vast outline.
fn spliced(old: &Outline, edit: &ChunkEdit) -> Result<Outline, FormatError> {
    if edit.is_empty() {
        return Ok(old.clone());
    }
    let brush = |e| FormatError::Doc(DocError::from(e));
    old.preflight(&edit.0, &mut FindWork::default()).map_err(brush)?;
    old.splice(&edit.0).map(|(o, _)| o).map_err(brush)
}

/// What checking a patch's `before` against a stack read ([`binds`]): the bytes it hashed, and
/// whether it fell back to the legacy definition (plan P1b §5's counter for a patch's binding).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BindWork {
    /// Bytes handed to the hasher, both definitions together.
    pub hashed: u64,
    /// Whether the legacy definition was computed (the keyed one did not match).
    pub legacy: bool,
}

/// A hasher that counts what it is given.
struct Counted<'a> {
    h: Hasher,
    bytes: &'a mut u64,
}

impl Counted<'_> {
    fn update(&mut self, b: &[u8]) {
        *self.bytes = self.bytes.saturating_add(b.len() as u64);
        self.h.update(b);
    }

    fn finish(&self) -> u64 {
        let [a, b, c, d, e, f, g, k, ..] = self.h.finalize();
        u64::from_le_bytes([a, b, c, d, e, f, g, k])
    }
}

/// Adds an outline's identity: the key of its tree over rings (a hash of all it holds, kept by
/// the trees as they are built, so read in constant time) and its counts.
fn outline_identity(h: &mut Counted<'_>, o: &Outline) {
    h.update(&o.ring_tree().key().to_le_bytes());
    for n in [o.ring_count(), o.vertex_count(), o.span_count(), o.polygons().len()] {
        h.update(&(n as u64).to_le_bytes());
    }
}

/// The identity of a painted object's stack a patch is made against and checked against before it
/// is applied (the `before` of [`Patch::PaintedEdit`], [`Patch::StackEntryEdit`] and
/// [`Patch::StackSettle`]; P1b-M1a, #210): its outline and its base's outline by the keys their
/// trees keep, and every base run and entry by its content key (`brush-model`'s `ContentKey`,
/// made once when the entry was), each list after its length. It reads no entry's or run's body:
/// its cost is constant per entry and run, whatever their sizes and the coast's (32 bytes each).
/// Every patch written since P1b-M1a carries it; one written before carries [`legacy_fingerprint`],
/// which [`binds`] still accepts.
pub fn fingerprint(p: &Painted) -> u64 {
    keyed(p, &mut 0)
}

fn keyed(p: &Painted, bytes: &mut u64) -> u64 {
    let mut h = Counted { h: Hasher::new(), bytes };
    h.update(b"FantasyMapCraft painted edit base, by content keys");
    outline_identity(&mut h, &p.outline);
    match &p.base {
        None => h.update(&[0]),
        Some(b) => {
            h.update(&[1]);
            outline_identity(&mut h, &b.outline);
            h.update(&(b.runs.len() as u64).to_le_bytes());
            for r in &b.runs {
                h.update(r.key().as_bytes());
            }
        }
    }
    h.update(&(p.entries.len() as u64).to_le_bytes());
    for e in &p.entries {
        h.update(e.key().as_bytes());
    }
    h.finish()
}

/// The identity patches carried before P1b-M1a (P1b-D3b to T4), kept so that the journals and
/// fixtures written then still replay ([`binds`]): the outlines as [`fingerprint`] has them, and
/// the complete content of every entry and base run (`brush-model`'s canonical streams,
/// `EntryContent::hash_content` and `BaseRunContent::hash_content`, the bytes its keys are made
/// of), in one hash. It reads every body: its cost grows with the stack's bodies (the coast's own
/// fill among them). Never written by a new patch.
pub fn legacy_fingerprint(p: &Painted) -> u64 {
    legacy(p, &mut 0)
}

fn legacy(p: &Painted, bytes: &mut u64) -> u64 {
    let mut h = Counted { h: Hasher::new(), bytes };
    h.update(b"FantasyMapCraft painted edit base");
    outline_identity(&mut h, &p.outline);
    match &p.base {
        None => h.update(&[0]),
        Some(b) => {
            h.update(&[1]);
            outline_identity(&mut h, &b.outline);
            h.update(&(b.runs.len() as u64).to_le_bytes());
            for r in &b.runs {
                let n = r.hash_content(&mut h.h);
                *h.bytes = h.bytes.saturating_add(n);
            }
        }
    }
    h.update(&(p.entries.len() as u64).to_le_bytes());
    for e in &p.entries {
        let n = e.hash_content(&mut h.h);
        *h.bytes = h.bytes.saturating_add(n);
    }
    h.finish()
}

/// Whether `before` names `painted` (see the [module](self) docs, "Bound to its base"): its
/// [`fingerprint`], or failing that its [`legacy_fingerprint`], so a patch written before P1b-M1a
/// still replays. The legacy definition is computed only when the keyed one does not match: its
/// cost (every body read) falls only on those patches, and on a patch refused. Both definitions
/// hash under contexts of their own, so accepting either doubles at most a 2⁻⁶⁴ chance of taking
/// another stack's patch; what it makes is checked by `doc` either way (a replay's whole).
pub fn binds(painted: &Painted, before: u64, work: &mut BindWork) -> bool {
    if keyed(painted, &mut work.hashed) == before {
        return true;
    }
    work.legacy = true;
    legacy(painted, &mut work.hashed) == before
}

/// Object `id`'s content in `map` after a [`Patch::PaintedEdit`], not checked yet (see the [module](self) docs), `changes` its outline
/// and base edits: refused before anything else when the object is not the version it was made
/// against (`before`).
pub(crate) fn edited(
    map: &Map,
    id: ObjectId,
    before: u64,
    keep: u32,
    append: &[Entry],
    (outline, base): (&ChunkEdit, &BaseEdit),
) -> Result<ObjectContent, FormatError> {
    let old = map.object(id).ok_or(DocError::UnknownObject { id })?.content();
    let Payload::Painted { kind, painted } = &old.payload else { return Err(DocError::OutOfRange { field: "painted edit object" }.into()) };
    if !binds(painted, before, &mut BindWork::default()) {
        return Err(FormatError::BaseMismatch { id });
    }
    let keep = usize::try_from(keep).map_err(|_| DocError::OutOfRange { field: "keep" })?;
    let kept = painted.entries.get(..keep).ok_or(DocError::OutOfRange { field: "keep" })?;
    let entries = kept.iter().chain(append).cloned().collect();
    let base = match base {
        BaseEdit::Keep => painted.base.clone(),
        BaseEdit::Clear => None,
        BaseEdit::Set { outline: edit, runs } => {
            let empty = Outline::empty();
            let from = painted.base.as_ref().map_or(&empty, |b| &b.outline);
            Some(Base { outline: spliced(from, edit)?, runs: runs.clone() })
        }
    };
    let painted = Painted { base, entries, outline: spliced(&painted.outline, outline)? };
    Ok(ObjectContent { payload: Payload::Painted { kind: *kind, painted }, ..old.clone() })
}

/// Object `id`'s content in `map` after a [`Patch::PaintedMove`], not checked yet: refused before
/// anything else when the object is not the version it was made against (`before`), then when
/// anything of it would leave the map's limits.
pub(crate) fn moved(map: &Map, id: ObjectId, before: u64, [x, y]: [i64; 2]) -> Result<ObjectContent, FormatError> {
    let old = map.object(id).ok_or(DocError::UnknownObject { id })?.content();
    let Payload::Painted { kind, painted } = &old.payload else { return Err(DocError::OutOfRange { field: "painted edit object" }.into()) };
    if !binds(painted, before, &mut BindWork::default()) {
        return Err(FormatError::BaseMismatch { id });
    }
    let painted = painted.moved(GridPoint::new(x, y), &map.meta().limits).map_err(DocError::from)?;
    Ok(ObjectContent { payload: Payload::Painted { kind: *kind, painted }, ..old.clone() })
}

/// How far `new` is `old` moved whole ([`Painted::moved`]), if it is. It makes the moved stack
/// to compare only when every entry changed and the outlines are of one size and apart.
fn whole_move(old: &Painted, new: &Painted, work: &mut DeltaWork) -> Option<[i64; 2]> {
    // Any stored point tells how far; land erased whole has none left in its outline.
    let first = |p: &Painted| {
        let entry = || match p.entries.first()?.content() {
            fantasymapcraft_brush_model::EntryContent::Ribbon(r) => r.knots().next().map(|k| k.pos()),
            fantasymapcraft_brush_model::EntryContent::Polygon(p) => p.body.rings().next()?.points().first().copied(),
        };
        p.outline.rings().next().and_then(|r| r.points().next()).or_else(entry)
    };
    let (a, b) = (first(old)?, first(new)?);
    let by = GridPoint::new(b.x.checked_sub(a.x)?, b.y.checked_sub(a.y)?);
    let same_size = old.entries.len() == new.entries.len() && old.outline.vertex_count() == new.outline.vertex_count();
    if by == GridPoint::new(0, 0) || !same_size || old.entries.iter().zip(&new.entries).any(|(a, b)| a == b) {
        return None;
    }
    work.splice.vertices = work.splice.vertices.saturating_add(u64::try_from(old.outline.vertex_count()).unwrap_or(u64::MAX));
    (old.moved(by, &Limits::widest()).ok()? == *new).then_some([by.x, by.y])
}

/// Object `id`'s content in `map` after a [`Patch::StackEntryEdit`], not checked yet: refused before anything else when the object is not
/// the version it was made against (`before`); then when `index` is not below the stack's top (for
/// an insert: not below the entry there, so it lands below the top), when a replacing `entry` has
/// another id than the entry it replaces, and when an inserted one has none or an id the stack
/// holds (P1b-T3, D128).
pub(crate) fn entry_edited(
    map: &Map,
    id: ObjectId,
    before: u64,
    (index, entry, insert): (u32, Option<&Entry>, bool),
    outline: &ChunkEdit,
) -> Result<ObjectContent, FormatError> {
    let old = map.object(id).ok_or(DocError::UnknownObject { id })?.content();
    let Payload::Painted { kind, painted } = &old.payload else { return Err(DocError::OutOfRange { field: "stack entry edit object" }.into()) };
    if !binds(painted, before, &mut BindWork::default()) {
        return Err(FormatError::BaseMismatch { id });
    }
    let index = usize::try_from(index).map_err(|_| DocError::OutOfRange { field: "index" })?;
    let top = if insert { painted.entries.len() } else { painted.entries.len().saturating_sub(1) };
    if index >= top {
        return Err(DocError::OutOfRange { field: "index" }.into());
    }
    let mut entries = painted.entries.clone();
    match entry {
        Some(e) if insert => {
            if entries.iter().any(|held| held.id() == e.id()) {
                return Err(DocError::OutOfRange { field: "entry" }.into());
            }
            entries.insert(index, e.clone());
        }
        None if insert => return Err(DocError::OutOfRange { field: "entry" }.into()),
        Some(e) => {
            let slot = entries.get_mut(index).ok_or(DocError::OutOfRange { field: "index" })?;
            if slot.id() != e.id() {
                return Err(DocError::OutOfRange { field: "entry" }.into());
            }
            *slot = e.clone();
        }
        None => {
            entries.remove(index);
        }
    }
    let painted = Painted { entries, outline: spliced(&painted.outline, outline)?, ..painted.clone() };
    Ok(ObjectContent { payload: Payload::Painted { kind: *kind, painted }, ..old.clone() })
}

/// Object `id`'s content in `map` after a [`Patch::StackSettle`] (P1b-T4, D130), not checked yet: refused before anything else when the
/// object is not the version it was made against (`before`); then unless it does exactly one of
/// taking out `settled` entries (at least one, at most the stack's) and putting `restore` back
/// (at least one), and when its base is kept (a settle always changes the base). Then the base and
/// the outline as [`Patch::PaintedEdit`]'s are spliced. `doc`'s checks of the object follow (owners,
/// ids unique across entries and runs, limits).
pub(crate) fn settled(
    map: &Map,
    id: ObjectId,
    before: u64,
    (settled, restore): (u32, &[Entry]),
    (outline, base): (&ChunkEdit, &BaseEdit),
) -> Result<ObjectContent, FormatError> {
    let old = map.object(id).ok_or(DocError::UnknownObject { id })?.content();
    let Payload::Painted { kind, painted } = &old.payload else { return Err(DocError::OutOfRange { field: "stack settle object" }.into()) };
    if !binds(painted, before, &mut BindWork::default()) {
        return Err(FormatError::BaseMismatch { id });
    }
    let settled = usize::try_from(settled).map_err(|_| DocError::OutOfRange { field: "settled" })?;
    let entries: Vec<Entry> = match (settled, restore.is_empty()) {
        (0, false) => restore.iter().chain(&painted.entries).cloned().collect(),
        (n, true) if n > 0 => painted.entries.get(n..).ok_or(DocError::OutOfRange { field: "settled" })?.to_vec(),
        _ => return Err(DocError::OutOfRange { field: "settled" }.into()),
    };
    let base = match base {
        BaseEdit::Keep => return Err(DocError::OutOfRange { field: "base" }.into()),
        BaseEdit::Clear => None,
        BaseEdit::Set { outline: edit, runs } => {
            let empty = Outline::empty();
            let from = painted.base.as_ref().map_or(&empty, |b| &b.outline);
            Some(Base { outline: spliced(from, edit)?, runs: runs.clone() })
        }
    };
    let painted = Painted { base, entries, outline: spliced(&painted.outline, outline)? };
    Ok(ObjectContent { payload: Payload::Painted { kind: *kind, painted }, ..old.clone() })
}

/// A settle (`new` keeps `old`'s entries from some `n ≥ 1` on: `(n, [])`) or its undo (`new` puts
/// entries back below all of `old`'s: `(0, those)`); `None` for any other change.
fn settle_edit(old: &[Entry], new: &[Entry]) -> Option<(usize, Vec<Entry>)> {
    if new.len() < old.len() {
        let n = old.len() - new.len();
        return (old.get(n..)? == new).then_some((n, Vec::new()));
    }
    if new.len() > old.len() {
        let n = new.len() - old.len();
        return (new.get(n..)? == old).then(|| (0, new.get(..n).unwrap_or_default().to_vec()));
    }
    None
}

/// `new`'s base as an edit of `old`'s.
fn base_edit(old: &Painted, new: &Painted, work: &mut DeltaWork) -> Option<BaseEdit> {
    Some(match (&old.base, &new.base) {
        (a, b) if a == b => BaseEdit::Keep,
        (_, None) => BaseEdit::Clear,
        (a, Some(b)) => {
            let empty = Outline::empty();
            let from = a.as_ref().map_or(&empty, |a| &a.outline);
            BaseEdit::Set { outline: ChunkEdit(b.outline.delta(from, work)?), runs: b.runs.clone() }
        }
    })
}

/// The one entry below the top that `new` replaces (the same id, the entries above unchanged),
/// takes out of `old`, or puts in (an id `old` does not hold, below an entry of `old`), with the
/// entry and whether it is put in; `None` for any other change (an append, an edit of the top
/// entry, several entries changed).
fn one_entry_edit(old: &[Entry], new: &[Entry]) -> Option<(usize, Option<Entry>, bool)> {
    let keep = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if keep >= old.len() {
        return None;
    }
    let above = old.get(keep..)?;
    if new.len() == old.len() + 1 {
        let now = new.get(keep)?;
        let fresh = !old.iter().any(|e| e.id() == now.id());
        return (fresh && new.get(keep + 1..)? == above).then(|| (keep, Some(now.clone()), true));
    }
    if keep + 1 >= old.len() {
        return None;
    }
    let (was, above) = (old.get(keep)?, old.get(keep + 1..)?);
    if new.len() == old.len() {
        let now = new.get(keep)?;
        return (now.id() == was.id() && new.get(keep + 1..)? == above).then(|| (keep, Some(now.clone()), false));
    }
    (new.len() + 1 == old.len() && new.get(keep..)? == above).then_some((keep, None, false))
}

/// The patch that changes painted object `id`'s stack from `old` to `new` in place (its name,
/// lock and kind unchanged): a [`Patch::PaintedMove`] when the whole stack moved, a [`Patch::StackEntryEdit`] when one entry below the top is replaced,
/// taken out or put in, a [`Patch::StackEdit`] when only its entries changed above a common prefix, otherwise a
/// [`Patch::PaintedEdit`] of what changed (see the [module](self) docs). `None` when the outline's
/// delta is not found: the caller writes the object whole. What finding the deltas read and made is
/// added to `work`.
pub fn painted_patch(id: ObjectId, old: &Painted, new: &Painted, work: &mut DeltaWork) -> Option<Patch> {
    if let Some(by) = whole_move(old, new, work) {
        return Some(Patch::PaintedMove { id, before: fingerprint(old), by });
    }
    // One entry below the top replaced or taken out, the base unchanged (a deep edit, its undo or
    // redo; P1b-T3, D128): that entry alone, not the stack above it. Every other change (an append,
    // an edit of the top entry) keeps the patches it had.
    if old.base == new.base
        && let Some((index, entry, insert)) = one_entry_edit(&old.entries, &new.entries)
    {
        let outline = ChunkEdit(new.outline.delta(&old.outline, work)?);
        return Some(Patch::StackEntryEdit { id, before: fingerprint(old), index: small(index)?, entry, insert, outline });
    }
    // The oldest entries settled into a new base, or put back with the base before (a settle, its
    // undo and redo; P1b-T4, D130): the base's change, the outline's chunks and the entries put
    // back, never the entries kept above them.
    if old.base != new.base
        && let Some((settled, restore)) = settle_edit(&old.entries, &new.entries)
    {
        let outline = ChunkEdit(new.outline.delta(&old.outline, work)?);
        let base = base_edit(old, new, work)?;
        return Some(Patch::StackSettle { id, before: fingerprint(old), settled: small(settled)?, restore, base, outline });
    }
    let keep = old.entries.iter().zip(&new.entries).take_while(|(a, b)| a == b).count();
    let append = new.entries.get(keep..).unwrap_or_default().to_vec();
    let keep = small(keep)?;
    let outline = ChunkEdit(new.outline.delta(&old.outline, work)?);
    let base = base_edit(old, new, work)?;
    if outline.is_empty() && base.is_keep() {
        return Some(Patch::StackEdit { id, keep, append });
    }
    Some(Patch::PaintedEdit { id, before: fingerprint(old), keep, append, outline, base })
}
