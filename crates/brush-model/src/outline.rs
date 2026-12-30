//! Outlines: a painted object's stored region, with the owner of every piece of its boundary
//! (CONCEPT §2.5, B.4).
//!
//! The region is a canonical [`MultiPolygon`]. Every directed edge of every ring carries one or
//! more [`OwnerSpan`]s, in ring order: the first starts at the edge's first vertex, and the others
//! at points strictly inside the edge, further along it. A span is owned by one stack entry or base
//! run, and records the source segment and parameter interval it came from (the edge-owner rule of
//! B.4: "each output edge carries the directed source-segment interval it came from"). Spans exist
//! because a straight edge can change owner part-way: canonical rings keep no straight-through
//! vertices.
//!
//! **In memory** each ring is held as shared chunks, runs of its vertices keyed by cell with the
//! spans of the edges that start at them, under shared trees ([`chunk`], plan P1b O3), so versions
//! of a coast share every chunk an edit did not change. It is read through [`Outline::polygons`],
//! [`Outline::rings`], [`Outline::spans`] and [`Outline::owners`] without copying;
//! [`Outline::to_region`] builds the `geom` region, a copy, for what needs one (a boolean, a
//! drawing).
//!
//! Serialized as `{ region, spans }`, with points as `[x, y]` in quanta; only canonical regions are
//! read back (anything [`MultiPolygon`]'s constructors would change is refused). How the rings are
//! held in memory does not show in the serialized form, equality or `Debug`.

use std::cell::Cell;
use std::fmt;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use schemars::JsonSchema;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BrushModelError;
use crate::check::{bounded_list, count, range, widest_limits};

mod after;
mod cells;
pub mod chunk;
mod compare;
mod delta;
mod find;
mod seq;
mod splice;

pub use cells::{CarryWork, OutlineCells};
pub use chunk::{
    Bounds, CELL_SETTLE, CHUNK_CELL_LOG2, CHUNK_WINDOW, ChunkSum, Item, Items, MAX_DEPTH, MAX_FANOUT, NODE_RUN, NodeVisit, OutlineChunk, OutlineIndex,
    OutlineNode, OutlinePolygon, OutlineRing, Polygons, RingNode, RingSum, Tree, TreeChildren,
};
pub use compare::{CompareWork, Comparison, RingRun, SharedRun};
pub use delta::DeltaWork;
pub use find::{FindWork, RingAt, ray_crossing};
pub use seq::TreeWork;
pub use splice::{EditRefusal, Home, OutlineEdit, Piece, RingEdit, RingRef, SpliceWork};

/// The most vertices a stored region may have, over all its rings.
pub const MAX_OUTLINE_VERTICES: u64 = 1 << 20;
/// The most owner spans an outline may have.
pub const MAX_OUTLINE_SPANS: u64 = 1 << 21;
/// The most rings (or polygons) a stored region may have: each ring has at least three vertices.
pub const MAX_OUTLINE_RINGS: u64 = MAX_OUTLINE_VERTICES / 3;

bounded_list!(max_rings, "outline rings", MAX_OUTLINE_RINGS);
bounded_list!(max_vertices, "outline vertices", MAX_OUTLINE_VERTICES);
bounded_list!(max_spans, "outline spans", MAX_OUTLINE_SPANS);

/// Who owns a piece of boundary: a stack entry (a ribbon or a polygon fill) or a base run.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Entry(ObjectId),
    BaseRun(ObjectId),
}

impl Owner {
    pub fn id(self) -> ObjectId {
        match self {
            Owner::Entry(id) | Owner::BaseRun(id) => id,
        }
    }
}

/// A directed interval of an owner's source segment: segment `segment` of the owner's body outline,
/// from parameter `t[0]` to `t[1]` (each 0 to 1; `t[0] > t[1]` when the edge runs against it).
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawOwnerInterval")]
pub struct OwnerInterval {
    pub owner: Owner,
    pub segment: u32,
    pub t: [f64; 2],
}

/// `OwnerInterval` as written, before its checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOwnerInterval {
    owner: Owner,
    segment: u32,
    t: [f64; 2],
}

impl TryFrom<RawOwnerInterval> for OwnerInterval {
    type Error = BrushModelError;

    fn try_from(raw: RawOwnerInterval) -> Result<Self, BrushModelError> {
        let interval = OwnerInterval { owner: raw.owner, segment: raw.segment, t: raw.t };
        interval.validate()?;
        Ok(interval)
    }
}

impl OwnerInterval {
    /// Checks that both parameters are from 0 to 1 and differ: a span has length, so the source
    /// interval it came from has too.
    pub fn validate(&self) -> Result<(), BrushModelError> {
        let [t0, t1] = self.t;
        range("outline span parameter", t0, 0.0, 1.0)?;
        range("outline span parameter", t1, 0.0, 1.0)?;
        if t0 == t1 { Err(BrushModelError::OutOfRange { field: "outline span interval" }) } else { Ok(()) }
    }
}

/// The boundary from `from` to the start of the next span (or the end of its edge) is owned by
/// `interval`.
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnerSpan {
    pub from: GridPoint,
    pub interval: OwnerInterval,
}

/// A stored region with owned boundary spans (see the [module](self) documentation).
#[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#[derive(Clone, Default)]
pub struct Outline {
    /// Shared, so versions of a stack hold one copy of an outline they do not change, and below
    /// it every chunk an edit did not change.
    index: Arc<OutlineIndex>,
}

impl PartialEq for Outline {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.index, &other.index) || self.index == other.index
    }
}

impl fmt::Debug for Outline {
    /// As the outline read as one region and its spans per ring: the text does not depend on how
    /// the rings are held (the determinism replay hashes it).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outline").field("region", &self.to_region()).field("spans", &self.to_spans()).finish()
    }
}

/// `(b − a) × (c − a)` and `(b − a) · (c − a)`, exact.
fn cross_dot(a: GridPoint, b: GridPoint, c: GridPoint) -> (i128, i128) {
    let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let (ex, ey) = (i128::from(c.x) - i128::from(a.x), i128::from(c.y) - i128::from(a.y));
    (dx * ey - dy * ex, dx * ex + dy * ey)
}

/// Whether `p` lies on the segment `a → b`, strictly after `after` and strictly before `b`.
fn strictly_along(a: GridPoint, b: GridPoint, after: GridPoint, p: GridPoint) -> bool {
    let (on_line, _) = cross_dot(a, b, p);
    let (_, past_after) = cross_dot(after, b, p);
    let (_, before_b) = cross_dot(b, a, p);
    on_line == 0 && past_after > 0 && before_b > 0
}

/// `Ok` if `spans` follow the ring of `edges` (see the [module](self) documentation).
fn check_ring_spans<'a>(edges: impl Iterator<Item = (GridPoint, GridPoint)>, spans: impl Iterator<Item = &'a OwnerSpan>) -> Result<(), BrushModelError> {
    let mut spans = spans.peekable();
    for (a, b) in edges {
        let first = spans.next().ok_or(BrushModelError::SpansMisaligned)?;
        if first.from != a {
            return Err(BrushModelError::SpansMisaligned);
        }
        let mut at = a;
        while let Some(s) = spans.next_if(|s| strictly_along(a, b, at, s.from)) {
            at = s.from;
        }
    }
    if spans.next().is_some() { Err(BrushModelError::SpansMisaligned) } else { Ok(()) }
}

impl Outline {
    /// The empty outline.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The outline of `region` with `spans[i]` owning ring `i` of [`MultiPolygon::rings`]; refused
    /// unless the spans follow the rings (see the [module](self) documentation) and are in range.
    pub fn new(region: MultiPolygon, spans: Vec<Vec<OwnerSpan>>) -> Result<Self, BrushModelError> {
        check_spans(&region, &spans)?;
        Ok(Self { index: Arc::new(OutlineIndex::build(&region, &spans, None)) })
    }

    /// [`Outline::new`], sharing every chunk of `like` that is the same bit for bit: what a new
    /// version of an outline should be made with, so it holds only the chunks that changed.
    pub fn new_sharing(region: MultiPolygon, spans: Vec<Vec<OwnerSpan>>, like: &Outline) -> Result<Self, BrushModelError> {
        check_spans(&region, &spans)?;
        Ok(Self { index: Arc::new(OutlineIndex::build(&region, &spans, Some(&like.index))) })
    }

    /// `new_sharing` with new allocations charged before construction, refusing past `cap`.
    /// Existing chunks are counted by reference, not copied for the bound.
    pub fn new_sharing_within(region: MultiPolygon, spans: Vec<Vec<OwnerSpan>>, like: &Outline, cap: u64) -> Result<Self, BrushModelError> {
        if cap == u64::MAX {
            return Self::new_sharing(region, spans, like);
        }
        check_spans(&region, &spans)?;
        Ok(Self { index: Arc::new(OutlineIndex::build_within(&region, &spans, &like.index, cap)?) })
    }

    /// Share this stored outline with `like` as `new_sharing` would, keeping existing chunks
    /// for content absent from `like`. No vertices or spans are copied. The returned byte bound
    /// covers new nodes and construction scratch, charged before allocation against `cap`.
    pub fn reshare_within(&self, like: &Outline, cap: u64) -> Result<(Self, u64), BrushModelError> {
        let (index, bytes) = self.index.reshare_within(&like.index, cap)?;
        Ok((Self { index: Arc::new(index) }, bytes))
    }

    /// The charge for sharing, computed from stored tree counts without allocation.
    pub fn reshare_charge(&self, like: &Outline) -> u64 {
        self.index.reshare_charge(&like.index, u64::MAX).unwrap_or(u64::MAX)
    }

    /// This outline with every span's owner renamed by `rename`, its geometry and intervals as
    /// they are; chunks whose owners do not change are shared.
    pub fn with_owners(&self, rename: &dyn Fn(Owner) -> Owner) -> Self {
        Self { index: Arc::new(self.index.with_owners(rename)) }
    }

    /// This outline moved by `by`, exactly: its region, where its spans start, and nothing else.
    /// Refused when a vertex would leave `limits`.
    pub fn moved(&self, by: GridPoint, limits: &Limits) -> Result<Self, BrushModelError> {
        let region = self.to_region().moved(by, limits)?;
        let span = |s: &OwnerSpan| Ok(OwnerSpan { from: s.from.moved(by, limits)?, ..*s });
        let spans = self.spans().map(|r| r.map(span).collect()).collect::<Result<_, BrushModelError>>()?;
        Self::new(region, spans)
    }

    /// Peak additional bytes per input vertex while constructing and retaining `to_region()`.
    /// Point-vector growth holds fewer than 3n slots; cleaning retains fewer than 2n slots
    /// plus n byte flags. These two point phases never overlap, including across rings.
    /// An outer ring takes a Polygon slot and a hole a Ring slot, never both. Collection
    /// growth and sorting need at most four container slots per item (Polygon is larger);
    /// sorts of 20 or fewer items allocate nothing, larger sorts use at most len scratch
    /// slots. Every container item has at least three input vertices. Rings under three
    /// vertices take no container slot; their minimum four transient point slots also fit.
    /// With the current Vec growth and stable sort: 113 B/vertex on 64-bit, 81 on wasm32.
    pub const REGION_COPY_PER_VERTEX: u64 = 3 * size_of::<GridPoint>() as u64 + 1 + (4 * size_of::<fantasymapcraft_geom::Polygon>() as u64).div_ceil(3);

    /// The region as `geom` holds it: a copy, built from the chunks (linear in the vertices).
    pub fn to_region(&self) -> MultiPolygon {
        // Every stored ring was canonical within the widest limits, so none is dropped.
        MultiPolygon::new(self.polygons().filter_map(|p| p.to_polygon()))
    }

    /// The owner spans of each ring as lists, a copy, in the order of [`Outline::rings`].
    pub fn to_spans(&self) -> Vec<Vec<OwnerSpan>> {
        self.spans().map(|r| r.copied().collect()).collect()
    }

    /// The polygons, as [`MultiPolygon::polygons`] would give them.
    pub fn polygons(&self) -> Polygons<'_> {
        self.index.polygons()
    }

    /// Every ring: each polygon's outer ring, then its holes ([`MultiPolygon::rings`]' order).
    pub fn rings(&self) -> impl ExactSizeIterator<Item = OutlineRing<'_>> + Clone {
        self.index.rings().map(|r| r.view())
    }

    pub fn ring_count(&self) -> usize {
        self.index.ring_count()
    }

    /// The vertices over all rings.
    pub fn vertex_count(&self) -> usize {
        self.index.vertices()
    }

    pub fn span_count(&self) -> usize {
        self.index.spans()
    }

    pub fn is_empty(&self) -> bool {
        self.index.ring_count() == 0
    }

    /// The bounds of the region: of its outer rings.
    pub fn bounds(&self) -> Option<GridRect> {
        self.polygons().filter_map(|p| p.outer().bounds()).reduce(GridRect::union)
    }

    /// The owner spans of each ring, in the order of [`Outline::rings`].
    pub fn spans(&self) -> impl ExactSizeIterator<Item = impl Iterator<Item = &OwnerSpan> + Clone + '_> + Clone + '_ {
        self.rings().map(OutlineRing::spans)
    }

    /// Every span's owner, in ring order (with repeats).
    pub fn owners(&self) -> impl Iterator<Item = Owner> + '_ {
        self.rings().flat_map(OutlineRing::spans).map(|s| s.interval.owner)
    }

    /// The node this version owns, below which its trees, rings and chunks are shared.
    pub fn shared_index(&self) -> &Arc<OutlineIndex> {
        &self.index
    }

    /// The tree over its rings (in `geom::MultiPolygon::rings` order): read through
    /// [`Tree::children`] and [`RingNode::chunk_tree`], compared with another version's by
    /// [`Outline::compare`].
    pub fn ring_tree(&self) -> &Arc<Tree<RingNode>> {
        self.index.ring_tree()
    }

    /// Every chunk, ring by ring.
    pub fn chunks(&self) -> impl Iterator<Item = &Arc<OutlineChunk>> {
        self.index.rings().flat_map(|r| r.view().chunks())
    }

    /// Visits the nodes this outline holds, top down (its index, the nodes of the tree over its
    /// rings, each ring, the nodes of its tree over its chunks, each chunk), going below a node only
    /// when `visit` says [`NodeVisit::Descend`]; `false` if it said [`NodeVisit::Stop`]. A walk
    /// that skips the nodes it has seen reads, for a version that shares most of an earlier one,
    /// only what differs and the paths above it (for memory accounting, `doc::memory`).
    pub fn visit_nodes<'a>(&'a self, visit: &mut dyn FnMut(OutlineNode<'a>) -> NodeVisit) -> bool {
        OutlineIndex::visit(&self.index, visit)
    }

    /// Checks the vertex and span counts against the caps.
    fn check_counts(&self) -> Result<(), BrushModelError> {
        count("outline vertices", self.vertex_count(), 0, MAX_OUTLINE_VERTICES)?;
        count("outline spans", self.span_count(), 0, MAX_OUTLINE_SPANS)
    }

    fn check_stored_spans(&self) -> Result<(), BrushModelError> {
        self.check_counts()?;
        for ring in self.rings() {
            check_ring_spans(ring.edges(), ring.spans())?;
            for s in ring.spans() {
                s.interval.validate()?;
            }
        }
        Ok(())
    }

    /// Checks the spans and that every vertex lies within `limits`.
    pub fn validate(&self, limits: &Limits) -> Result<(), BrushModelError> {
        self.check_stored_spans()?;
        for p in self.rings().flat_map(OutlineRing::points) {
            p.check(limits)?;
        }
        Ok(())
    }
}

/// `Ok` if `spans[i]` follow ring `i` of `region` and are in range, within the outline caps.
fn check_spans(region: &MultiPolygon, spans: &[Vec<OwnerSpan>]) -> Result<(), BrushModelError> {
    let vertices = region.rings().map(|r| r.points().len()).sum();
    count("outline vertices", vertices, 0, MAX_OUTLINE_VERTICES)?;
    count("outline spans", spans.iter().map(Vec::len).sum(), 0, MAX_OUTLINE_SPANS)?;
    if spans.len() != region.rings().count() {
        return Err(BrushModelError::SpansMisaligned);
    }
    for (ring, spans) in region.rings().zip(spans) {
        check_ring_spans(ring.edges(), spans.iter())?;
        for s in spans {
            s.interval.validate()?;
        }
    }
    Ok(())
}

/// `Ok` if `region` has at most [`MAX_OUTLINE_VERTICES`] vertices, all within `limits`: the checks
/// reading a region applies.
pub(crate) fn check_region(region: &MultiPolygon, limits: &Limits) -> Result<(), BrushModelError> {
    count("outline vertices", region.rings().map(|r| r.points().len()).sum(), 0, MAX_OUTLINE_VERTICES)?;
    for p in region.rings().flat_map(Ring::points) {
        p.check(limits)?;
    }
    Ok(())
}

type RawPoint = [i64; 2];

/// The furthest a coordinate of any map is from 0, in quanta.
pub const MAX_COORDINATE: i64 = fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING * fantasymapcraft_base::QUANTA_PER_MU;

/// A position, `[x, y]` in quanta, 1,024 to a map unit; `x` grows to the right and `y` down. How a point is written, for the
/// written schema of a map (`format::schema`).
#[derive(JsonSchema)]
#[schemars(transparent)]
pub struct Position(#[schemars(inner(range(min = -MAX_COORDINATE, max = MAX_COORDINATE)))] pub RawPoint);

/// A region: a list of polygons, in the one form each has. How it is written, for the written schema of a map.
pub struct Region;

impl JsonSchema for Region {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Region".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A region: a list of polygons, in the one form each has.",
            "type": "array",
            "items": generator.subschema_for::<RawPolygon>(),
            "maxItems": MAX_OUTLINE_RINGS,
        })
    }
}

/// A polygon as written: the outer ring, then the holes, each a list of vertices.
#[derive(Serialize, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Polygon")]
struct RawPolygon {
    #[serde(deserialize_with = "max_vertices")]
    #[schemars(with = "Vec<Position>", length(min = 3, max = MAX_OUTLINE_VERTICES))]
    outer: Vec<RawPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_holes")]
    #[schemars(with = "Vec<Vec<Position>>", length(max = MAX_OUTLINE_RINGS), inner(length(min = 3, max = MAX_OUTLINE_VERTICES)))]
    holes: Vec<Vec<RawPoint>>,
}

/// Holes, each read with at most [`MAX_OUTLINE_VERTICES`] vertices.
fn max_holes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<RawPoint>>, D::Error> {
    Ok(max_rings::<_, BoundedRing>(d)?.into_iter().map(|r| r.0).collect())
}

/// A ring read with at most [`MAX_OUTLINE_VERTICES`] vertices.
#[derive(Deserialize)]
#[serde(transparent)]
struct BoundedRing(#[serde(deserialize_with = "max_vertices")] Vec<RawPoint>);

/// One ring's spans, read with at most [`MAX_OUTLINE_SPANS`] spans.
#[derive(Deserialize)]
#[serde(transparent)]
struct BoundedSpans(#[serde(deserialize_with = "max_spans")] Vec<RawSpan>);

/// The rings' spans, at most [`MAX_OUTLINE_RINGS`] rings.
fn max_ring_spans<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<RawSpan>>, D::Error> {
    Ok(max_rings::<_, BoundedSpans>(d)?.into_iter().map(|r| r.0).collect())
}

/// The region's polygons, at most [`MAX_OUTLINE_RINGS`].
fn max_polygons<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RawPolygon>, D::Error> {
    max_rings(d)
}

/// Refuses raw input past the outline budgets, counted before anything is built from it.
fn check_raw_counts<'a>(region: &[RawPolygon], spans: impl Iterator<Item = &'a Vec<RawSpan>>) -> Result<(), BrushModelError> {
    let vertices: usize = region.iter().map(|p| p.outer.len() + p.holes.iter().map(Vec::len).sum::<usize>()).sum();
    count("outline vertices", vertices, 0, MAX_OUTLINE_VERTICES)?;
    count("outline spans", spans.map(Vec::len).sum(), 0, MAX_OUTLINE_SPANS)
}

/// A piece of a ring: where it starts, and the part of its owner's edge that it is.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Span")]
struct RawSpan {
    #[schemars(with = "Position")]
    from: RawPoint,
    owner: Owner,
    segment: u32,
    #[schemars(inner(range(min = 0.0, max = 1.0)))]
    t: [f64; 2],
}

/// An area as it is, and for each of its rings, in order, who each piece of the boundary came from.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawOutline {
    #[serde(deserialize_with = "max_polygons")]
    #[schemars(with = "Region")]
    region: Vec<RawPolygon>,
    #[serde(deserialize_with = "max_ring_spans")]
    #[schemars(length(max = MAX_OUTLINE_RINGS), inner(length(max = MAX_OUTLINE_SPANS)))]
    spans: Vec<Vec<RawSpan>>,
}

fn raw_ring(r: &Ring) -> Vec<RawPoint> {
    r.points().iter().map(|p| [p.x, p.y]).collect()
}

fn raw_region(m: &MultiPolygon) -> Vec<RawPolygon> {
    m.polygons().iter().map(|p| RawPolygon { outer: raw_ring(p.outer()), holes: p.holes().iter().map(raw_ring).collect() }).collect()
}

/// The region `raw` describes, refused unless it is already canonical: the constructors would
/// change nothing.
fn region_from_raw(raw: &[RawPolygon], limits: &Limits) -> Result<MultiPolygon, BrushModelError> {
    check_raw_counts(raw, std::iter::empty())?;
    let ring = |points: &[RawPoint]| Ring::new(points.iter().map(|&[x, y]| GridPoint::new(x, y)), limits);
    let mut polygons = Vec::with_capacity(raw.len());
    for p in raw {
        let holes = p.holes.iter().map(|h| ring(h)).collect::<Result<Vec<_>, _>>()?;
        polygons.push(Polygon::new(ring(&p.outer)?, holes));
    }
    let region = MultiPolygon::new(polygons);
    if raw_region(&region) == raw { Ok(region) } else { Err(BrushModelError::NotCanonical) }
}

/// Serde for a canonical [`MultiPolygon`] stored on its own (a polygon fill's body), as a list of
/// `{ outer, holes }` with points `[x, y]` in quanta. Reading refuses what is not canonical and
/// checks coordinates against the widest limits.
pub mod region_serde {
    use super::*;

    pub fn serialize<S: Serializer>(region: &MultiPolygon, s: S) -> Result<S::Ok, S::Error> {
        raw_region(region).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<MultiPolygon, D::Error> {
        let raw = max_polygons(d)?;
        region_from_raw(&raw, &widest_limits()).map_err(serde::de::Error::custom)
    }

    /// [`deserialize`] with one budget of `max_vertices` over every ring, spent vertex by vertex
    /// as they are read (and `max_vertices / 3` rings, the most a region within it can have): a
    /// vertex or ring past it is refused before it is read, so nothing past the budget is
    /// allocated and no geometry is built from an over-budget region. For a region whose cap is
    /// below [`MAX_OUTLINE_VERTICES`] (a fill area's shape).
    pub fn deserialize_within<'de, D: Deserializer<'de>>(d: D, max_vertices: u64) -> Result<MultiPolygon, D::Error> {
        let budget = Budget { vertices: Cell::new(max_vertices), rings: Cell::new(max_vertices / 3), max_vertices };
        let raw = d.deserialize_seq(Polygons(&budget))?;
        region_from_raw(&raw, &widest_limits()).map_err(serde::de::Error::custom)
    }

    /// What is left of a region's budget while it is read.
    struct Budget {
        vertices: Cell<u64>,
        rings: Cell<u64>,
        max_vertices: u64,
    }

    impl Budget {
        /// Takes one from `left`, or refuses: the budget is spent.
        fn spend<E: serde::de::Error>(left: &Cell<u64>, field: &'static str, max: u64) -> Result<(), E> {
            let n = left.get().checked_sub(1).ok_or_else(|| E::custom(BrushModelError::TooMany { field, max }))?;
            left.set(n);
            Ok(())
        }

        fn vertex<E: serde::de::Error>(&self) -> Result<(), E> {
            Self::spend(&self.vertices, "region vertices", self.max_vertices)
        }

        fn ring<E: serde::de::Error>(&self) -> Result<(), E> {
            Self::spend(&self.rings, "region rings", self.max_vertices / 3)
        }
    }

    /// The region's polygons, read against the budget.
    struct Polygons<'b>(&'b Budget);

    impl<'de> Visitor<'de> for Polygons<'_> {
        type Value = Vec<RawPolygon>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of polygons with at most {} vertices", self.0.max_vertices)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(p) = seq.next_element_seed(PolygonSeed(self.0))? {
                out.push(p);
            }
            Ok(out)
        }
    }

    /// One polygon, `{ outer, holes }` as [`RawPolygon`] is written, read against the budget.
    struct PolygonSeed<'b>(&'b Budget);

    #[derive(Deserialize)]
    #[serde(field_identifier, rename_all = "snake_case")]
    enum Field {
        Outer,
        Holes,
    }

    impl<'de> DeserializeSeed<'de> for PolygonSeed<'_> {
        type Value = RawPolygon;

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<RawPolygon, D::Error> {
            d.deserialize_struct("RawPolygon", &["outer", "holes"], self)
        }
    }

    impl<'de> Visitor<'de> for PolygonSeed<'_> {
        type Value = RawPolygon;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a polygon: { outer, holes }")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawPolygon, A::Error> {
            let (mut outer, mut holes) = (None, None);
            while let Some(key) = map.next_key()? {
                match key {
                    Field::Outer if outer.is_some() => return Err(serde::de::Error::duplicate_field("outer")),
                    Field::Holes if holes.is_some() => return Err(serde::de::Error::duplicate_field("holes")),
                    Field::Outer => outer = Some(map.next_value_seed(RingSeed(self.0))?),
                    Field::Holes => holes = Some(map.next_value_seed(Rings(self.0))?),
                }
            }
            let outer = outer.ok_or_else(|| serde::de::Error::missing_field("outer"))?;
            Ok(RawPolygon { outer, holes: holes.unwrap_or_default() })
        }
    }

    /// A polygon's holes, read against the budget.
    struct Rings<'b>(&'b Budget);

    impl<'de> DeserializeSeed<'de> for Rings<'_> {
        type Value = Vec<Vec<RawPoint>>;

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_seq(self)
        }
    }

    impl<'de> Visitor<'de> for Rings<'_> {
        type Value = Vec<Vec<RawPoint>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a list of rings")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(r) = seq.next_element_seed(RingSeed(self.0))? {
                out.push(r);
            }
            Ok(out)
        }
    }

    /// One ring, each vertex paid for before it is read.
    struct RingSeed<'b>(&'b Budget);

    impl<'de> DeserializeSeed<'de> for RingSeed<'_> {
        type Value = Vec<RawPoint>;

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            self.0.ring()?;
            d.deserialize_seq(self)
        }
    }

    impl<'de> Visitor<'de> for RingSeed<'_> {
        type Value = Vec<RawPoint>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a ring: a list of [x, y] points")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            loop {
                if self.0.vertices.get() == 0 {
                    // Spent: a vertex past the budget is refused before any of it is read.
                    return match seq.next_element_seed(Past(self.0))? {
                        None => Ok(out),
                        Some(never) => match never {},
                    };
                }
                match seq.next_element::<RawPoint>()? {
                    Some(p) => {
                        self.0.vertex::<A::Error>()?;
                        out.push(p);
                    }
                    None => return Ok(out),
                }
            }
        }
    }

    /// Refuses a vertex past the budget without reading it.
    struct Past<'b>(&'b Budget);

    impl<'de> DeserializeSeed<'de> for Past<'_> {
        type Value = std::convert::Infallible;

        fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<Self::Value, D::Error> {
            Err(serde::de::Error::custom(BrushModelError::TooMany { field: "region vertices", max: self.0.max_vertices }))
        }
    }
}

fn raw_view_ring(r: OutlineRing<'_>) -> Vec<RawPoint> {
    r.points().map(|p| [p.x, p.y]).collect()
}

impl Serialize for Outline {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let raw = |sp: &OwnerSpan| RawSpan { from: [sp.from.x, sp.from.y], owner: sp.interval.owner, segment: sp.interval.segment, t: sp.interval.t };
        let region = self.polygons().map(|p| RawPolygon { outer: raw_view_ring(p.outer()), holes: p.holes().map(raw_view_ring).collect() }).collect();
        let spans = self.spans().map(|ring| ring.map(raw).collect()).collect();
        RawOutline { region, spans }.serialize(s)
    }
}

impl JsonSchema for Outline {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Outline".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        RawOutline::json_schema(generator)
    }
}

impl<'de> Deserialize<'de> for Outline {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = RawOutline::deserialize(d)?;
        // Budgets first: nothing is built from input past them (CONCEPT G2).
        check_raw_counts(&raw.region, raw.spans.iter()).map_err(serde::de::Error::custom)?;
        if raw.spans.len() != raw.region.iter().map(|p| 1 + p.holes.len()).sum::<usize>() {
            return Err(serde::de::Error::custom(BrushModelError::SpansMisaligned));
        }
        let region = region_from_raw(&raw.region, &widest_limits()).map_err(serde::de::Error::custom)?;
        let spans = raw
            .spans
            .into_iter()
            .map(|ring| {
                ring.into_iter()
                    .map(|s| OwnerSpan { from: GridPoint::new(s.from[0], s.from[1]), interval: OwnerInterval { owner: s.owner, segment: s.segment, t: s.t } })
                    .collect()
            })
            .collect();
        Outline::new(region, spans).map_err(serde::de::Error::custom)
    }
}
