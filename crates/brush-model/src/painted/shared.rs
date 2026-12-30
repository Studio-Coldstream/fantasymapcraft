//! Shared, immutable stack entries and base runs with content keys (P1b-M1a, #210).
//!
//! **The handles.** [`Entry`] and [`BaseRun`] each hold one `Arc` of their content
//! ([`EntryContent`], [`BaseRunContent`]) with its key and its buffers' size, all private. They are
//! made only by `new`, which runs the checks reading them from bytes runs (against the widest map
//! limits; a map checks its own again), or by reading them (serde: the content's own checked
//! reader, then the key), and never changed after: a changed entry is a new one. A clone copies
//! the pointer, so a stack's new version shares every entry and run it did not change, however it
//! was made (an append, a deep edit, a settle, an undo or redo). They read as their content
//! (`Deref`), are written as it (the serialized form is the content's, byte for byte) and print as
//! it (`Debug`).
//!
//! **The key** ([`ContentKey`]): BLAKE3, under a context of its own, over the content's canonical
//! stream ([`EntryContent::hash_content`], [`BaseRunContent::hash_content`]): its fields in their
//! stored (JSON) form, then its bulk (a ribbon's knots, a polygon's vertices, a run's channel
//! samples) as raw numbers, each list after its length; the stream `format`'s fingerprint has
//! hashed since P1b-D3b. A tip table (R5 CO2a) is added last, after `b"tips"`, only when there is
//! one, so a content without tips keeps its stream and key. It is made from what is stored, never from an address, so it is the same
//! on every target (H5) and for equal content made apart; it is 32 bytes, so two contents share one
//! only through a BLAKE3 collision. It is made once, with the handle, reading what the checks read:
//! charged like the read or the construction that makes it.
//!
//! **Equality** compares keys (the pointer first, so a shared entry is not read at all): bit for
//! bit, as the stored bytes are, so a `−0` is not a `+0` (as an outline's equality is).
//!
//! **Memory.** [`Entry::addr`] identifies the allocation while it is alive, and [`Entry::bytes`]
//! is what it owns (its `Arc` header, its inline size and its content's buffers by capacity),
//! measured when it was made, so `doc::memory`'s walk charges each once, by address, in constant
//! time.

use std::fmt;
use std::mem::size_of;
use std::ops::Deref;
use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_geom::MultiPolygon;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{BaseRunContent, EntryContent, PolygonEntry, Tips};
use crate::check::widest_limits;
use crate::{BrushModelError, BrushRef, Knot, Overrides, Part, Ribbon};

/// The bytes of an `Arc`'s reference counts, before its value.
const ARC_HEADER: u64 = 2 * size_of::<usize>() as u64;

/// A stored entry's or base run's content key: BLAKE3 over its canonical stream (see the
/// [module](self) docs).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentKey([u8; 32]);

impl ContentKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for ContentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().take(8).try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// What a handle points to.
struct Held<T> {
    key: ContentKey,
    /// The content's own buffers, by capacity.
    heap: u64,
    content: T,
}

/// Defines a shared handle over a stored content type (see the [module](self) docs).
macro_rules! handle {
    ($(#[$attr:meta])* $name:ident over $content:ident, context $context:literal) => {
        $(#[$attr])*
        #[derive(Clone)]
        pub struct $name(Arc<Held<$content>>);

        impl $name {
            /// The handle of `content`, after the checks reading it runs (against the widest map
            /// limits); its key made here.
            pub fn new(content: $content) -> Result<$name, BrushModelError> {
                content.check()?;
                Ok($name::checked(content))
            }

            /// The handle of content already checked (read through its checked reader).
            fn checked(content: $content) -> $name {
                let mut h = Hasher::new_derive_key($context);
                content.hash_content(&mut h);
                let key = ContentKey(h.finalize());
                let heap = content.heap_bytes();
                $name(Arc::new(Held { key, heap, content }))
            }

            pub fn content(&self) -> &$content {
                &self.0.content
            }

            /// This with its id changed to `id`: itself, shared, when it has that id already;
            /// otherwise a new handle (its key made again). No check reads the id, so none runs
            /// again (`Painted::validate` checks that ids are unique).
            pub fn with_id(&self, id: ObjectId) -> $name {
                if self.0.content.id() == id {
                    return self.clone();
                }
                let mut content = self.0.content.clone();
                content.set_id(id);
                $name::checked(content)
            }

            /// A copy of the content, to make a changed one from.
            pub fn to_content(&self) -> $content {
                self.0.content.clone()
            }

            pub fn key(&self) -> ContentKey {
                self.0.key
            }

            /// Whether both are the same allocation (shared, not only equal).
            pub fn ptr_eq(a: &$name, b: &$name) -> bool {
                Arc::ptr_eq(&a.0, &b.0)
            }

            /// The allocation's identity: the same for every version that shares it, unique among
            /// those alive at once.
            pub fn addr(&self) -> usize {
                Arc::as_ptr(&self.0).addr()
            }

            /// The bytes the allocation owns: its `Arc` header, its inline size and the content's
            /// buffers by capacity (measured when it was made).
            pub fn bytes(&self) -> u64 {
                ARC_HEADER.saturating_add(size_of::<Held<$content>>() as u64).saturating_add(self.0.heap)
            }
        }

        impl Deref for $name {
            type Target = $content;

            fn deref(&self) -> &$content {
                &self.0.content
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &$name) -> bool {
                Arc::ptr_eq(&self.0, &other.0) || self.0.key == other.0.key
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.content.fmt(f)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                self.0.content.serialize(s)
            }
        }

        impl schemars::JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
                $content::json_schema(generator)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<$name, D::Error> {
                // The content's reader runs its checks; only the key is left to make.
                $content::deserialize(d).map($name::checked)
            }
        }
    };
}

handle! {
    /// One entry of a stack, shared and immutable, with its content key (see the [module](self)
    /// docs): a stroke or a polygon fill ([`EntryContent`]).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    Entry over EntryContent, context b"FantasyMapCraft 2026-11-28 stack entry content key"
}

handle! {
    /// One run of a settled base, shared and immutable, with its content key (see the
    /// [module](self) docs; [`BaseRunContent`]).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    BaseRun over BaseRunContent, context b"FantasyMapCraft 2026-11-28 base run content key"
}

impl EntryContent {
    fn set_id(&mut self, id: ObjectId) {
        match self {
            EntryContent::Ribbon(r) => r.id = id,
            EntryContent::Polygon(p) => p.id = id,
        }
    }
}

impl BaseRunContent {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn set_id(&mut self, id: ObjectId) {
        self.id = id;
    }
}

impl Entry {
    /// The entry's id ([`EntryContent::id`]), here too so that `Entry::id` names a function.
    pub fn id(&self) -> ObjectId {
        self.0.content.id()
    }

    /// A stroke's entry ([`Entry::new`]).
    pub fn ribbon(r: Ribbon) -> Result<Entry, BrushModelError> {
        Entry::new(EntryContent::Ribbon(r))
    }

    /// A polygon fill's entry ([`Entry::new`]).
    pub fn polygon(p: PolygonEntry) -> Result<Entry, BrushModelError> {
        Entry::new(EntryContent::Polygon(p))
    }
}

/// The checks reading a content runs.
trait Checked {
    fn check(&self) -> Result<(), BrushModelError>;
}

impl Checked for EntryContent {
    fn check(&self) -> Result<(), BrushModelError> {
        self.validate(&widest_limits())
    }
}

impl Checked for BaseRunContent {
    fn check(&self) -> Result<(), BrushModelError> {
        self.validate()
    }
}

// The canonical stream ------------------------------------------------------------------------

/// A hasher with a count of the bytes given to it.
struct Stream<'a> {
    h: &'a mut Hasher,
    bytes: u64,
}

impl Stream<'_> {
    fn update(&mut self, b: &[u8]) -> &mut Self {
        self.bytes = self.bytes.saturating_add(b.len() as u64);
        self.h.update(b);
        self
    }
}

/// Hashes what is written into it (`serde_json::to_writer` into a BLAKE3 hasher, no copy kept).
struct HashWriter<'a, 'b>(&'a mut Stream<'b>);

impl std::io::Write for HashWriter<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Adds `value`'s serialized form to `h`, then whether it serialized (a stored type always does;
/// a failure would only change the stream, never make two contents' streams equal, since the form
/// so far is hashed too).
fn hash_json(h: &mut Stream<'_>, value: &impl Serialize) {
    let ok = serde_json::to_writer(HashWriter(h), value).is_ok();
    h.update(&[u8::from(ok)]);
}

/// The bytes hashed at a time from a long run of vertices.
const HASH_BLOCK: usize = 64 * 1024;

/// Adds every vertex of `region` to `h`, ring by ring, each after its length and role, in blocks
/// (a transient buffer of at most [`HASH_BLOCK`] bytes).
fn hash_region(h: &mut Stream<'_>, region: &MultiPolygon) {
    let mut buf = Vec::with_capacity(HASH_BLOCK);
    for p in region.polygons() {
        h.update(&(p.holes().len() as u64).to_le_bytes());
        for ring in p.rings() {
            h.update(&(ring.points().len() as u64).to_le_bytes());
            for block in ring.points().chunks(HASH_BLOCK / 16) {
                buf.clear();
                for q in block {
                    buf.extend_from_slice(&q.x.to_le_bytes());
                    buf.extend_from_slice(&q.y.to_le_bytes());
                }
                h.update(&buf);
            }
        }
    }
}

/// Adds a tip table, when there is one, at the end of a stream: `b"tips"`, then the table's
/// counted stream ([`Tips::counted_stream`]). Nothing is added without one, so a content without
/// tips keeps the stream (and so the key and `format`'s fingerprints) it had before tips.
fn hash_tips(h: &mut Stream<'_>, tips: Option<&Tips>) {
    if let Some(t) = tips {
        h.update(b"tips");
        t.counted_stream(|b| {
            h.update(b);
        });
    }
}

impl EntryContent {
    /// Adds the entry's canonical stream to `h` (see the [module](self) docs): a tag, its fields in
    /// their stored form, then the bulk (a ribbon's knots, a polygon's vertices) as raw numbers,
    /// every field of every knot and vertex. `format`'s fingerprints read it, and the key is made
    /// of it: a change here changes both (and the frozen patches' `before` stops matching).
    /// Returns the bytes it hashed.
    pub fn hash_content(&self, h: &mut Hasher) -> u64 {
        let mut s = Stream { h, bytes: 0 };
        self.stream(&mut s);
        s.bytes
    }

    fn stream(&self, h: &mut Stream<'_>) {
        match self {
            EntryContent::Ribbon(r) => {
                h.update(b"ribbon");
                let head = Ribbon {
                    id: r.id,
                    brush: r.brush.clone(),
                    seed: r.seed,
                    hand_version: r.hand_version,
                    mode: r.mode,
                    draw_scale: r.draw_scale,
                    lattice_pitch: r.lattice_pitch,
                    device: r.device,
                    parts: Vec::new(),
                    overrides: r.overrides.clone(),
                };
                hash_json(h, &head);
                let mut buf = Vec::with_capacity(64 * 40);
                for part in &r.parts {
                    h.update(&(part.knots.len() as u64).to_le_bytes());
                    for k in &part.knots {
                        let Knot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed } = *k;
                        buf.extend_from_slice(&x.to_le_bytes());
                        buf.extend_from_slice(&y.to_le_bytes());
                        buf.extend_from_slice(&u.to_le_bytes());
                        buf.extend_from_slice(&dt_ms.to_le_bytes());
                        buf.extend_from_slice(&pressure.to_le_bytes());
                        buf.extend_from_slice(&tilt_x.to_le_bytes());
                        buf.extend_from_slice(&tilt_y.to_le_bytes());
                        buf.extend_from_slice(&twist.to_le_bytes());
                        buf.extend_from_slice(&speed.to_le_bytes());
                        if buf.len() >= 64 * 40 {
                            h.update(&buf);
                            buf.clear();
                        }
                    }
                    h.update(&buf);
                    buf.clear();
                }
            }
            EntryContent::Polygon(g) => {
                h.update(b"polygon");
                // The head without its tips: an entry without them keeps its stream (and key).
                let head = PolygonEntry { id: g.id, brush: g.brush.clone(), seed: g.seed, mode: g.mode, body: MultiPolygon::empty(), tips: None };
                hash_json(h, &head);
                hash_region(h, &g.body);
                hash_tips(h, g.tips.as_ref());
            }
        }
    }

    /// The content's own buffers by capacity: a brush id's bytes (a clone allocates exactly as
    /// many), a ribbon's parts, their knots and its pressure curve's points, a polygon's body and
    /// its tip table.
    /// Every heap field of these types is listed here; a field added must be added too.
    pub fn heap_bytes(&self) -> u64 {
        match self {
            EntryContent::Ribbon(r) => {
                let knots = r.parts.iter().fold(0u64, |t, part| t.saturating_add(times(part.knots.capacity(), size_of::<Knot>())));
                brush_bytes(&r.brush)
                    .saturating_add(times(r.parts.capacity(), size_of::<Part>()))
                    .saturating_add(knots)
                    .saturating_add(overrides_bytes(&r.overrides))
            }
            EntryContent::Polygon(g) => {
                brush_bytes(&g.brush).saturating_add(g.body.heap_bytes().unwrap_or(u64::MAX)).saturating_add(g.tips.as_ref().map_or(0, Tips::heap_bytes))
            }
        }
    }
}

impl BaseRunContent {
    /// Adds the run's canonical stream to `h` (see the [module](self) docs): its fields in their
    /// stored form, then each channel's output and samples as raw bits, after their counts.
    /// `format`'s fingerprints read it, and the key is made of it. Returns the bytes it hashed.
    pub fn hash_content(&self, h: &mut Hasher) -> u64 {
        let mut s = Stream { h, bytes: 0 };
        self.stream(&mut s);
        s.bytes
    }

    fn stream(&self, h: &mut Stream<'_>) {
        let head = BaseRunContent {
            id: self.id,
            brush: self.brush.clone(),
            seed: self.seed,
            overrides: self.overrides.clone(),
            channels: Vec::new(),
            // Without its tips, which follow at the end: a run without them keeps its stream.
            settled: self.settled.as_ref().map(|s| super::SettledRun { tips: None, ..s.clone() }),
        };
        hash_json(h, &head);
        h.update(&(self.channels.len() as u64).to_le_bytes());
        for c in &self.channels {
            hash_json(h, &c.output);
            h.update(&(c.samples.len() as u64).to_le_bytes());
            for [s, v] in &c.samples {
                h.update(&s.to_bits().to_le_bytes()).update(&v.to_bits().to_le_bytes());
            }
        }
        hash_tips(h, self.settled.as_ref().and_then(|s| s.tips.as_ref()));
    }

    /// The run's own buffers by capacity: its brush id's bytes, its pressure curve's points, its
    /// channels and their samples, and its tip table.
    pub fn heap_bytes(&self) -> u64 {
        let channels = self
            .channels
            .iter()
            .fold(times(self.channels.capacity(), size_of::<super::Channel>()), |t, c| t.saturating_add(times(c.samples.capacity(), size_of::<[f64; 2]>())));
        let tips = self.settled.as_ref().and_then(|s| s.tips.as_ref()).map_or(0, Tips::heap_bytes);
        brush_bytes(&self.brush).saturating_add(overrides_bytes(&self.overrides)).saturating_add(channels).saturating_add(tips)
    }
}

fn times(n: usize, each: usize) -> u64 {
    (n as u64).saturating_mul(each as u64)
}

fn brush_bytes(b: &BrushRef) -> u64 {
    b.id.as_str().len() as u64
}

fn overrides_bytes(o: &Overrides) -> u64 {
    o.pressure.as_ref().map_or(0, |c| times(c.points.capacity(), size_of::<[f64; 2]>()))
}
