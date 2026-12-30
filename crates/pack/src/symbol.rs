//! Symbols (`symbols/<id>.toml`): art baked to canonical grid geometry (architecture §1.2, §6.5).
//!
//! A pack ships its symbols already on the grid, so the runtime reads integers and checks them;
//! it imports nothing. SVG import, which needs a full SVG reader and the platform's trigonometry
//! for arcs and rotations, belongs to the pack-build tool (`pipelines/`), which writes this form.
//!
//! **Symbol space.** Points are grid quanta (1/1024 map unit) in the symbol's own box, from
//! `(0, 0)` to [`Symbol::size`], `x` right and `y` down (as the map). Every point lies in the box,
//! and so does the [`Symbol::anchor`], the point placed on the map. Scale, rotation and placement
//! are the look's and the derivation's.
//!
//! **Parts.** In drawing order, each a [`SymbolPart`]: the colour [`Role`] it paints (one of the
//! symbol's mode's vocabulary), its [`PartKind`] (ink, fill, shade or accent) and its
//! [`Geometry`]: a canonical, non-empty `MultiPolygon` fill (written exactly as `geom` stores it:
//! a file that is not canonical is refused, never repaired) or an open or closed polyline. Paint
//! is the look's palette's, by role: a part carries no colour, so two looks of one theme draw the
//! same geometry in different paint. What of a symbol stands on the ground is every part but those in a role its
//! mode lays over what it falls on ([`Mode::laid_over`](crate::Mode::laid_over): City's `shade`, Battle's `shadow`),
//! whatever the part's kind: a `shade` kind is a side in shade, which stands when drawn in its own role.
//!
//! **Placement.** A symbol fills a slot ([`SlotId`]) of its mode, as one variant among the slot's
//! others, picked by seed in proportion to its weight; variants that join (range pieces, forest
//! edges) share a variant group. Its footprint, a canonical polygon in the box, is the ground it
//! stands on, and holds the anchor. Its default size is how wide its box is drawn when placed,
//! its [`View`] how it is drawn (oblique or from above).
//!
//! **Budgets.** At most [`MAX_PARTS`] parts and [`MAX_POINTS`] points in all (each ring or line
//! counting at least one), counted on the data as read, before any ring is built. Reading stops
//! each list at its cap; the file's byte limit (`PackLimits::max_symbol_bytes`), checked before it
//! is parsed, bounds what the reader holds before the total is counted.

use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded, len64};
use crate::error::BorderFault;
use crate::{ItemId, Mode, PackError, Role, SlotId};

/// The most parts a symbol may have.
pub const MAX_PARTS: u64 = 1024;
/// The most points a symbol may have over all its parts.
pub const MAX_POINTS: u64 = 1 << 16;
/// The most polygons one fill, or holes one polygon, may have.
pub const MAX_RINGS: u64 = 1024;
/// The widest and tallest a symbol's box may be, in quanta (4,096 map units).
pub const MAX_SIZE: i64 = 4096 * QUANTA_PER_MU;
/// The largest variant weight.
pub const MAX_WEIGHT: u32 = 1 << 16;

/// A polyline on the grid: an open stroke, or a closed one whose last point joins its first. At
/// least two points, none repeated next to itself, and a closed line does not repeat its first
/// point at its end.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    points: Vec<GridPoint>,
    closed: bool,
}

impl Line {
    pub fn new(points: Vec<GridPoint>, closed: bool) -> Result<Line, PackError> {
        crate::check::count("symbol line", points.len(), 2, MAX_POINTS)?;
        let repeats = points.windows(2).any(|w| matches!(w, [a, b] if a == b));
        if repeats || (closed && points.first() == points.last()) {
            return Err(PackError::NotCanonical);
        }
        Ok(Line { points, closed })
    }

    pub fn points(&self) -> &[GridPoint] {
        &self.points
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The bytes this line owns on the heap: its point buffer, by capacity. `None` past
    /// `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        u64::try_from(self.points.capacity()).ok()?.checked_mul(u64::try_from(size_of::<GridPoint>()).ok()?)
    }
}

/// What a part is in the drawing: its line work, a body fill, a shaded side, or an accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Ink,
    Fill,
    Shade,
    Accent,
}

/// How a symbol is drawn: oblique (World's terrain, seen from the side and above) or from above
/// (City and Battle).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Oblique,
    TopDown,
}

/// A part's geometry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Geometry {
    /// A filled region, canonical and not empty.
    Fill(MultiPolygon),
    /// A stroked line.
    Line(Line),
}

impl Geometry {
    pub(crate) fn points(&self) -> Box<dyn Iterator<Item = &GridPoint> + '_> {
        match self {
            Geometry::Fill(region) => Box::new(region.rings().flat_map(Ring::points)),
            Geometry::Line(line) => Box::new(line.points.iter()),
        }
    }

    /// The bytes this geometry owns on the heap, by capacity. `None` past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        match self {
            Geometry::Fill(region) => region.heap_bytes(),
            Geometry::Line(line) => line.heap_bytes(),
        }
    }
}

/// One part of a symbol, in drawing order: the role it paints, its kind and its geometry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SymbolPart {
    pub role: Role,
    pub kind: PartKind,
    pub geometry: Geometry,
}

/// What a symbol is for and how it is placed: everything but its geometry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SymbolInfo {
    pub id: ItemId,
    /// The mode whose role vocabulary its parts use.
    pub mode: Mode,
    pub slot: SlotId,
    /// The variants of a slot that join one another (range pieces, forest edges), if any.
    pub variant_group: Option<ItemId>,
    /// How often this variant is picked among its slot's, relative to the others: 1 to
    /// [`MAX_WEIGHT`].
    pub weight: u32,
    pub view: View,
    /// How wide the box is drawn when placed, in 1/1024ths of the mode's unit (a map unit; a grid
    /// cell for Battle): 1 to [`MAX_SIZE`].
    pub default_size: i64,
}

impl SymbolInfo {
    fn validate(&self) -> Result<(), PackError> {
        if !(1..=MAX_WEIGHT).contains(&self.weight) {
            return Err(PackError::OutOfRange { field: "symbol.weight" });
        }
        if !(1..=MAX_SIZE).contains(&self.default_size) {
            return Err(PackError::OutOfRange { field: "symbol.default_size" });
        }
        Ok(())
    }

    fn heap_bytes(&self) -> u64 {
        self.id.heap_bytes().saturating_add(self.slot.heap_bytes()).saturating_add(self.variant_group.as_ref().map_or(0, ItemId::heap_bytes))
    }
}

/// A symbol's art on the grid (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Symbol {
    info: SymbolInfo,
    size: GridPoint,
    anchor: GridPoint,
    footprint: Polygon,
    parts: Vec<SymbolPart>,
}

impl Symbol {
    /// A symbol of `parts` in a box `size` quanta across and down (each 1 to [`MAX_SIZE`]), placed
    /// by `anchor` and standing on `footprint`. Refused when a point, the anchor or the footprint
    /// is outside the box, the anchor is outside the footprint, a part paints a role its mode does
    /// not have, a fill or the footprint is empty, there are no parts, or the symbol is past
    /// [`MAX_PARTS`], [`MAX_RINGS`] or [`MAX_POINTS`]: the caps reading applies, so whatever this
    /// accepts reads back.
    pub fn new(info: SymbolInfo, size: GridPoint, anchor: GridPoint, footprint: Polygon, parts: Vec<SymbolPart>) -> Result<Symbol, PackError> {
        let symbol = Symbol { info, size, anchor, footprint, parts };
        symbol.validate()?;
        Ok(symbol)
    }

    /// Places it at `percent` of its size, within 1 to [`MAX_SIZE`] (`Manifest::sizes`).
    pub(crate) fn resize(&mut self, percent: u32) {
        self.info.default_size = (self.info.default_size.saturating_mul(percent.into()) / 100).clamp(1, MAX_SIZE);
    }

    /// Checks the box, the anchor, the footprint, every role, every cap reading applies (parts,
    /// polygons per fill, holes per polygon, points), and that every fill has area. (Fills are
    /// canonical and lines checked by their types.) A symbol this accepts writes a file that reads
    /// back.
    pub fn validate(&self) -> Result<(), PackError> {
        check_box(self.size, self.anchor)?;
        self.info.validate()?;
        crate::check::count("symbol parts", self.parts.len(), 1, MAX_PARTS)?;
        let rings = |n: usize| if len64(n) > MAX_RINGS { Err(PackError::TooMany { field: "symbol rings", max: MAX_RINGS }) } else { Ok(()) };
        rings(self.footprint.holes().len())?;
        let mut points = 0u64;
        for ring in self.footprint.rings() {
            points = charge(points, ring.points().len())?;
        }
        if self.footprint.rings().flat_map(Ring::points).any(|&p| !inside(p, self.size)) {
            return Err(PackError::OutsideSymbol);
        }
        if self.footprint.twice_area() <= 0 {
            return Err(PackError::EmptySymbol);
        }
        for part in &self.parts {
            part.role.check(self.info.mode)?;
            match &part.geometry {
                Geometry::Fill(region) if region.is_empty() => return Err(PackError::EmptySymbol),
                Geometry::Fill(region) => {
                    rings(region.polygons().len())?;
                    for polygon in region.polygons() {
                        rings(polygon.holes().len())?;
                    }
                    for ring in region.rings() {
                        points = charge(points, ring.points().len())?;
                    }
                }
                Geometry::Line(line) => points = charge(points, line.points.len())?,
            }
            if part.geometry.points().any(|&p| !inside(p, self.size)) {
                return Err(PackError::OutsideSymbol);
            }
        }
        if !covers(&self.footprint, self.anchor) {
            return Err(PackError::AnchorOutsideFootprint);
        }
        Ok(())
    }

    pub fn id(&self) -> &ItemId {
        &self.info.id
    }

    /// What the symbol is for and how it is placed.
    pub fn info(&self) -> &SymbolInfo {
        &self.info
    }

    pub fn mode(&self) -> Mode {
        self.info.mode
    }

    pub fn slot(&self) -> &SlotId {
        &self.info.slot
    }

    /// The box's far corner, in quanta; its near corner is the origin.
    pub fn size(&self) -> GridPoint {
        self.size
    }

    /// The point placed on the map, in the footprint.
    pub fn anchor(&self) -> GridPoint {
        self.anchor
    }

    /// The ground the symbol stands on, in the box.
    pub fn footprint(&self) -> &Polygon {
        &self.footprint
    }

    pub fn parts(&self) -> &[SymbolPart] {
        &self.parts
    }

    /// How many points it has, its footprint's among them.
    pub fn points(&self) -> u64 {
        let drawn = self.parts.iter().map(|p| len64(p.geometry.points().count()));
        drawn.fold(len64(self.footprint.rings().map(|r| r.points().len()).sum()), u64::saturating_add)
    }

    /// The bytes this symbol owns on the heap: its ids, its footprint, its part list and every
    /// part's geometry, by capacity. `None` past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        let list = u64::try_from(self.parts.capacity()).ok()?.checked_mul(u64::try_from(size_of::<SymbolPart>()).ok()?)?;
        let mut total = list.checked_add(self.info.heap_bytes())?.checked_add(self.footprint.heap_bytes()?)?;
        for part in &self.parts {
            total = total.checked_add(part.geometry.heap_bytes()?)?;
        }
        Some(total)
    }
}

/// Whether `p` lies in `polygon` or on its boundary: on an edge of any ring, or where the rings'
/// winding numbers sum to other than zero (the region `geom` defines). Exact integer arithmetic.
fn covers(polygon: &Polygon, p: GridPoint) -> bool {
    let cross = |a: GridPoint, b: GridPoint| {
        (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y)) - (i128::from(p.x) - i128::from(a.x)) * (i128::from(b.y) - i128::from(a.y))
    };
    let mut winding = 0i64;
    for ring in polygon.rings() {
        for (a, b) in ring.edges() {
            let c = cross(a, b);
            if c == 0 && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x) && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y) {
                return true;
            }
            if a.y <= p.y && b.y > p.y && c > 0 {
                winding += 1;
            } else if a.y > p.y && b.y <= p.y && c < 0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

fn inside(p: GridPoint, size: GridPoint) -> bool {
    (0..=size.x).contains(&p.x) && (0..=size.y).contains(&p.y)
}

fn check_box(size: GridPoint, anchor: GridPoint) -> Result<(), PackError> {
    if !((1..=MAX_SIZE).contains(&size.x) && (1..=MAX_SIZE).contains(&size.y)) {
        return Err(PackError::OutOfRange { field: "symbol.size" });
    }
    if inside(anchor, size) { Ok(()) } else { Err(PackError::OutsideSymbol) }
}

/// `points + n` (a ring or line counting at least one), refused past [`MAX_POINTS`].
fn charge(points: u64, n: usize) -> Result<u64, PackError> {
    points.checked_add(len64(n.max(1))).filter(|&p| p <= MAX_POINTS).ok_or(PackError::TooMany { field: "symbol points", max: MAX_POINTS })
}

type RawPoint = [i64; 2];

fn max_parts<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RawPart>, D::Error> {
    bounded(d, "symbol parts", MAX_PARTS)
}

fn max_points<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RawPoint>, D::Error> {
    bounded(d, "symbol points", MAX_POINTS)
}

fn max_rings<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    bounded(d, "symbol rings", MAX_RINGS)
}

/// A ring as written, at most [`MAX_POINTS`] points.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
struct RawRing(#[serde(deserialize_with = "max_points")] Vec<RawPoint>);

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct RawPolygon {
    outer: RawRing,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "max_rings")]
    holes: Vec<RawRing>,
}

/// A fill as written, at most [`MAX_RINGS`] polygons.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub(crate) struct RawFill(#[serde(deserialize_with = "max_rings")] Vec<RawPolygon>);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawLine {
    points: RawRing,
    #[serde(default)]
    closed: bool,
}

/// A part as written: its role and kind, and exactly one of `fill` and `line`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    role: Role,
    kind: PartKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fill: Option<RawFill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line: Option<RawLine>,
}

/// [`Symbol`] as written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSymbol {
    id: ItemId,
    mode: Mode,
    slot: SlotId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant_group: Option<ItemId>,
    weight: u32,
    view: View,
    size: RawPoint,
    anchor: RawPoint,
    default_size: i64,
    footprint: RawPolygon,
    /// Not in any format yet, and refused by what it is rather than as unknown.
    #[serde(default, skip_serializing)]
    own: Option<OwnColours>,
    #[serde(deserialize_with = "max_parts")]
    parts: Vec<RawPart>,
}

/// Colours that a drawing keeps in every look: specified (docs/pack-format.md §4.3), read by no reader yet.
struct OwnColours;

impl<'de> Deserialize<'de> for OwnColours {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<OwnColours, D::Error> {
        Err(serde::de::Error::custom(PackError::OwnColours))
    }
}

fn point([x, y]: RawPoint) -> GridPoint {
    GridPoint::new(x, y)
}

fn raw_ring(points: &[GridPoint]) -> RawRing {
    RawRing(points.iter().map(|p| [p.x, p.y]).collect())
}

fn raw_fill(region: &MultiPolygon) -> RawFill {
    RawFill(region.polygons().iter().map(raw_polygon).collect())
}

fn raw_polygon(p: &Polygon) -> RawPolygon {
    RawPolygon { outer: raw_ring(p.outer().points()), holes: p.holes().iter().map(|h| raw_ring(h.points())).collect() }
}

/// The polygon `raw` describes, built but not yet compared with its canonical form.
fn polygon_from_raw(raw: &RawPolygon) -> Result<Polygon, PackError> {
    // Every point is in the symbol's box (checked before), so well within the default limits.
    let limits = Limits::default();
    let ring = |r: &RawRing| Ring::new(r.0.iter().copied().map(point), &limits).map_err(|_| PackError::NotCanonical);
    let holes = raw.holes.iter().map(ring).collect::<Result<Vec<_>, _>>()?;
    Ok(Polygon::new(ring(&raw.outer)?, holes))
}

/// The footprint `raw` describes, refused unless it is already canonical.
fn footprint_from_raw(raw: &RawPolygon) -> Result<Polygon, PackError> {
    let polygon = polygon_from_raw(raw)?;
    if raw_polygon(&polygon) == *raw { Ok(polygon) } else { Err(PackError::NotCanonical) }
}

/// The fill `raw` describes, refused unless it is already canonical (building it changes nothing).
fn fill_from_raw(raw: &RawFill) -> Result<MultiPolygon, PackError> {
    let region = MultiPolygon::new(raw.0.iter().map(polygon_from_raw).collect::<Result<Vec<_>, _>>()?);
    if raw_fill(&region) == *raw { Ok(region) } else { Err(PackError::NotCanonical) }
}

impl TryFrom<RawSymbol> for Symbol {
    type Error = PackError;

    fn try_from(raw: RawSymbol) -> Result<Symbol, PackError> {
        if raw.own.is_some() {
            return Err(PackError::OwnColours);
        }
        let (size, anchor) = (point(raw.size), point(raw.anchor));
        check_box(size, anchor)?;
        // Budgets, roles and the box first, on the numbers as read: nothing is built from input
        // past them.
        let mut points = 0u64;
        let mut check = |r: &RawRing| {
            points = charge(points, r.0.len())?;
            if r.0.iter().any(|&p| !inside(point(p), size)) { Err(PackError::OutsideSymbol) } else { Ok(()) }
        };
        std::iter::once(&raw.footprint.outer).chain(&raw.footprint.holes).try_for_each(&mut check)?;
        for part in &raw.parts {
            part.role.check(raw.mode)?;
            match (&part.fill, &part.line) {
                (Some(fill), None) => fill.0.iter().flat_map(|p| std::iter::once(&p.outer).chain(&p.holes)).try_for_each(&mut check)?,
                (None, Some(line)) => check(&line.points)?,
                _ => return Err(PackError::PartGeometry),
            }
        }
        let footprint = footprint_from_raw(&raw.footprint)?;
        let mut parts = Vec::with_capacity(raw.parts.len());
        for part in raw.parts {
            let geometry = match (part.fill, part.line) {
                (Some(fill), None) => Geometry::Fill(fill_from_raw(&fill)?),
                (None, Some(line)) => Geometry::Line(Line::new(line.points.0.into_iter().map(point).collect(), line.closed)?),
                _ => return Err(PackError::PartGeometry),
            };
            parts.push(SymbolPart { role: part.role, kind: part.kind, geometry });
        }
        let info = SymbolInfo {
            id: raw.id,
            mode: raw.mode,
            slot: raw.slot,
            variant_group: raw.variant_group,
            weight: raw.weight,
            view: raw.view,
            default_size: raw.default_size,
        };
        Symbol::new(info, size, anchor, footprint, parts)
    }
}

impl<'de> Deserialize<'de> for Symbol {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Symbol, D::Error> {
        Symbol::try_from(RawSymbol::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl Serialize for Symbol {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let parts = self
            .parts
            .iter()
            .map(|part| {
                let (fill, line) = match &part.geometry {
                    Geometry::Fill(region) => (Some(raw_fill(region)), None),
                    Geometry::Line(line) => (None, Some(RawLine { points: raw_ring(&line.points), closed: line.closed })),
                };
                RawPart { role: part.role, kind: part.kind, fill, line }
            })
            .collect();
        let info = &self.info;
        RawSymbol {
            id: info.id.clone(),
            mode: info.mode,
            slot: info.slot.clone(),
            variant_group: info.variant_group.clone(),
            weight: info.weight,
            view: info.view,
            size: [self.size.x, self.size.y],
            anchor: [self.anchor.x, self.anchor.y],
            default_size: info.default_size,
            footprint: raw_polygon(&self.footprint),
            own: None,
            parts,
        }
        .serialize(s)
    }
}

/// The drawing of a part of a border's piece as written, in a box of `size`: held to a symbol's bounds, but an outline may begin at any of its points and
/// go either way round, and a point may be said twice in a row, for it is written by hand.
pub(crate) fn drawing_from_raw(fill: Option<&RawFill>, line: Option<&RawLine>, size: [i64; 2]) -> Result<Geometry, BorderFault> {
    let within = |r: &RawRing| if r.0.iter().all(|&p| inside(point(p), point(size))) { Ok(()) } else { Err(BorderFault::Outside) };
    match (fill, line) {
        (Some(fill), None) if !fill.0.is_empty() => {
            fill.0.iter().flat_map(|p| std::iter::once(&p.outer).chain(&p.holes)).try_for_each(within)?;
            let polygons = fill.0.iter().map(polygon_from_raw).collect::<Result<Vec<_>, _>>();
            Ok(Geometry::Fill(MultiPolygon::new(polygons.map_err(|_| BorderFault::Nothing)?)))
        }
        (None, Some(line)) => {
            within(&line.points)?;
            let mut points: Vec<GridPoint> = line.points.0.iter().copied().map(point).collect();
            points.dedup();
            while line.closed && points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            Ok(Geometry::Line(Line::new(points, line.closed).map_err(|_| BorderFault::Nothing)?))
        }
        _ => Err(BorderFault::Drawing),
    }
}

/// [`drawing_from_raw`], the other way.
pub(crate) fn drawing_as_raw(geometry: &Geometry) -> (Option<RawFill>, Option<RawLine>) {
    match geometry {
        Geometry::Fill(region) => (Some(raw_fill(region)), None),
        Geometry::Line(line) => (None, Some(RawLine { points: raw_ring(&line.points), closed: line.closed })),
    }
}
