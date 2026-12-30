//! The symbols a fill keeps off (#840): a town on a world map, a house, a bed. Each stands alone, placed by hand or by what
//! is no fill (a row of houses, a town wall's tower), in a layer the fill keeps off; the symbols of fills are none, so two
//! fills never wait for each other through what they place.
//!
//! **What of one is kept off.** The convex hull of its footprint as it is drawn (at its layer's and its own size, turned and
//! mirrored), swept by how far the fill's own symbols are drawn beyond their own footprints ([`beyond`]): `scatter` keeps
//! the footprint off, and the sweep keeps off what of the drawing is outside it, such as the crown of a tree in front of a
//! town. A symbol no loaded pack draws has no footprint, and nothing keeps off it; the fill remembers which those were
//! ([`Near::undrawn`]), so once their pack is here it is derived whole, off them, by the next edit near it. One put away ([tombstone]) is not there.
//!
//! **One of the fill's own kind** ([`akin`]: a mountain, a hill or a tree in a mountain fill) keeps no such ground clear.
//! The fill draws its own symbols over each other as near as its spacing, so one placed by hand stands among them as
//! another of them: as far from them as their footprints would be to touch, or as much nearer as the spacing lets the
//! fill's own ([`apart`]). What the fill compares with it is charged with it (`Stand::compared`). The fill is arranged as if it were not there and then loses the symbols that near
//! (`fantasymapcraft_scatter::Stand::Among`): the others stay where they are, and none comes in place of those lost.
//!
//! **On a Battle map a prop takes its room.** Only what lies strewn on a floor ([`STREWN`]) is one of a fill's own there, and only of
//! a fill of nothing else: crates and barrels fill a storeroom beside the ones placed by hand, never on them, however near the fill's
//! own stand. Trees stand among trees there as on a World map, crowns over crowns, and rocks among rocks.
//!
//! **All that keep ground clear are one shape.** Their hulls run the same way round, and `scatter` reads a shape by its loops' non-zero
//! winding and the distance to its nearest edge: where hulls overlap, that is what their union would give, so nothing is
//! united, nothing is rounded, and one changed hull changes nothing outside its own old and new boxes.
//!
//! **Places and names** ([`Off::places`]). A fill or a stroke may keep clear of every settlement, landmark and other single thing on a
//! World map, whatever layer it is in ([`is_place`]), and of its names, as whole symbols keep clear of a road: of all that is drawn of one
//! and a little room about it ([`ROOM`]), not of its footprint alone. A name's place is worked out from its letters, each as wide as it is in
//! the widest face, and how large its style draws them ([`strips`]), so it is the same whatever fonts a computer has; a name placed, moved or made larger is
//! made room for as a town is.
//!
//! **Buildings in a town's Ground** ([`Off::built`]), for a stroke alone, whose symbols are placed once: every symbol set there by itself but a
//! tree, a bush or a hedge ([`is_built`]) is kept off by its footprint, as one in Buildings is, also one of the stroke's own kind.
//!
//! **Only those near the fill** (`sources::near_of`) are read, by their names in the packs; the layers themselves are
//! walked once. They are not counted among the sources' areas (`sources::MAX_SOURCE_AREAS`): a town has thousands.
//!
//! [tombstone]: fantasymapcraft_doc::PlacementOverrides::tombstone

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Limits, Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::build::{Resolved, Resolver, Shelf};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{
    Align, CoreKind, FillArea, FillSource, Label, LabelAnchor, LayerId, Map, MapKind, ObjectContent, Payload, SourceRef, SourceRole, SymbolChoice,
};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{Look, Mode, Pack, Symbol, TextCase, TextStyle};
use fantasymapcraft_scatter::Stand as Takes;

use super::Clearance;
use super::sources::{Meter, hull};
use crate::symbol::{TERRAIN, TREES, mode_of};

/// A symbol kept off: what it takes of a fill, ground's points counter-clockwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stand {
    pub id: ObjectId,
    pub takes: Takes,
}

/// The symbols kept off near a fill.
#[derive(Clone, Debug, Default)]
pub(crate) struct Near {
    pub stands: Vec<Stand>,
    /// Every one kept off that no loaded pack draws, by id, however far, a name in a style nobody has among them: how much ground it takes
    /// cannot be told.
    pub undrawn: Vec<ObjectId>,
}

/// What a fill or a stroke keeps off by what stands there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Off<'a> {
    pub sources: &'a [FillSource],
    /// Every settlement, landmark and other single thing of a World map, and its names.
    pub places: bool,
    /// The buildings in a City map's Ground: a stroke's alone, never a fill's, which would be arranged otherwise than it is stored.
    pub built: bool,
}

impl Off<'_> {
    pub(crate) fn of(area: &FillArea) -> Off<'_> {
        Off { sources: &area.sources, places: area.off_places, built: false }
    }
}

/// The layers of a World map whose settlements and landmarks [`Off::places`] keeps clear of, and that of its names.
pub(crate) const PLACES: [CoreKind; 2] = [CoreKind::WorldTerrain, CoreKind::WorldPlaces];
pub(crate) const NAMES: CoreKind = CoreKind::WorldNames;
/// Where the buildings of [`Off::built`] stand.
pub(crate) const GROUND: CoreKind = CoreKind::CityGround;

/// Whether what stands in `slot` on a City map is built, not grown; of a kind only its pack knows, it is taken to be.
fn is_built(slot: &str) -> bool {
    !slot.split('.').any(|word| ["bush", "hedge", "tree"].contains(&word))
}

/// Whether what stands in `slot` is a settlement, a landmark or another thing that stands for itself, not one of many: a tree, a hill.
fn is_place(slot: &str) -> bool {
    ["settlement.", "landmark.", "ornament."].iter().any(|of| slot.starts_with(of))
}

/// The room kept about a place, as a share of how large it is drawn, and about a name, of its letters' size.
const ROOM: f64 = 0.08;
const NAME_ROOM: f64 = 0.1;
/// How far a name's letters reach above and below the line they stand on, marks counted, and how far apart its lines are, in ems.
const ABOVE: f64 = 1.05;
const BELOW: f64 = 0.35;
const LEADING: f64 = 1.2;

/// The fill that asks: where its symbols may stand, and how far they are drawn beyond their footprints.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asks<'a> {
    pub off: Off<'a>,
    /// As `sources::near_of` gives it; everywhere when `None`.
    pub near: Option<GridRect>,
    pub beyond: Clearance,
    /// The slots of its mix.
    pub kinds: &'a [String],
    /// The radius of its widest footprint at its largest scale, and its spacing, in map units.
    pub widest: f64,
    pub spacing: f64,
}

/// How many objects of a layer walked are charged as one unit of work: a look at each, where a unit pays for placing a symbol.
const WALKED: usize = 8;
/// The most boxes [`moved`] gives apart: more are given as the one box about them.
const WINDOWS: usize = 32;
/// What reading one symbol's footprint is charged.
const READ: usize = 4;

/// How far to sweep what symbols drawn as far as `clear` from their anchors keep off, beside their footprints, the
/// narrowest of which has the radius of the least of `radii` (at scale one) at the scale `least`. `scatter` keeps that
/// circle off, and a box is inside one swept by a circle when each of its sides is nearer by at most the circle's radius
/// over √2: then the corners are too.
pub(crate) fn beyond(clear: Clearance, radii: &[Mu], least: u32) -> Clearance {
    let r = radii.iter().map(|r| r.0).reduce(f64::min).unwrap_or(0.0) * f64::from(least) / f64::from(SCALE_ONE) * std::f64::consts::FRAC_1_SQRT_2;
    Clearance { side: (clear.side - r).max(0.0), up: (clear.up - r).max(0.0), down: (clear.down - r).max(0.0) }
}

/// The slots of what lies strewn on a floor, over which more of it may lie.
const STREWN: [&str; 1] = ["prop.rubble"];

/// Whether `symbol` of `pack`, its footprint's radius `r` map units, stands among the symbols of the fill that asks as one of
/// them: it is of a kind that fills areas, and `related` to them or no larger. So a tree among mountains does, but a mountain
/// in a wood keeps the wood off its foot. A prop on a Battle map is one only where it and they are [`STREWN`], a tree or a rock where they
/// are all trees or all rocks.
fn akin(pack: &Pack, symbol: &Symbol, r: f64, asks: &Asks<'_>, related: impl FnOnce() -> bool) -> bool {
    let slot = pack.map_slot(symbol).as_str();
    let alike = |is: &dyn Fn(&str) -> bool| is(slot) && asks.kinds.iter().all(|k| is(k));
    let stands = symbol.mode() == Mode::Battle && !(alike(&|s| STREWN.contains(&s)) || alike(&|s| s.starts_with(TREES)) || alike(&|s| s.starts_with(TERRAIN)));
    !stands && pack.may_fill_areas(symbol) && (r <= asks.widest || related())
}

/// Whether `symbol` of `pack` is of the family (`terrain`, `tree`) of one of the slots `kinds`, by the slot it stands in on a
/// map, as a mix names its own ([`Pack::map_slot`]).
fn related(pack: &Pack, symbol: &Symbol, kinds: &[String]) -> bool {
    let slot = pack.map_slot(symbol).as_str();
    kinds.iter().any(|k| k.split_once('.').zip(slot.split_once('.')).is_some_and(|((a, _), (b, _))| a == b))
}

/// How far from the symbols of the fill that asks one akin to them stands, its footprint's radius `r` map units.
fn apart(r: f64, asks: &Asks<'_>) -> f64 {
    let own = 2.0 * asks.widest;
    (r + asks.widest) * if own > asks.spacing { asks.spacing / own } else { 1.0 }
}

/// Whether object `id` of `map` is a symbol that stands alone (see the [module](self) docs).
fn alone(map: &Map, id: ObjectId) -> bool {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Instance { area, placement, .. }) => {
            !placement.tombstone && area.is_none_or(|(of, _)| !matches!(map.object(of).map(|o| o.payload()), Some(Payload::FillArea(_))))
        }
        _ => false,
    }
}

/// Whether `id` of `map` may be a settlement, a landmark or another thing that stands for itself.
pub(super) fn may_be_place(map: &Map, id: ObjectId) -> bool {
    map.object(id).is_some_and(|o| place_or_pinned(o.content()))
}

/// Whether `object` may be one of the places [`Off::places`] keeps clear of: a pinned symbol's slot is told by its pack alone ([`near`]).
fn place_or_pinned(content: &ObjectContent) -> bool {
    matches!(&content.payload, Payload::Instance { choice, .. } if match choice {
        SymbolChoice::Slot { slot, .. } => is_place(slot.as_str()),
        SymbolChoice::Pinned { .. } => true,
    })
}

/// The settlements, landmarks and names of `map` that [`Off::places`] keeps clear of, each with the layer it is in.
pub(crate) fn places(map: &Map, meter: &mut dyn Meter) -> Result<BTreeMap<ObjectId, LayerId>, ToolError> {
    let mut out = BTreeMap::new();
    if map.kind() != MapKind::World {
        return Ok(out);
    }
    for (kind, names) in PLACES.into_iter().map(|k| (k, false)).chain([(NAMES, true)]) {
        for n in map.layer(kind).into_iter().flat_map(|c| &c.nodes) {
            meter.charge(n.objects().len().div_ceil(WALKED))?;
            let one = |&&o: &&ObjectId| match map.object(o) {
                Some(object) if names => matches!(object.payload(), Payload::Label(_)),
                Some(object) => place_or_pinned(object.content()) && alone(map, o),
                None => false,
            };
            out.extend(n.objects().iter().filter(one).map(|&o| (o, n.id)));
        }
    }
    Ok(out)
}

/// What stands alone in the Ground of `map`, a City map's, each with the layer it is in; whether it [`is_built`] its drawing tells ([`near`]).
fn in_ground(map: &Map, meter: &mut dyn Meter) -> Result<BTreeMap<ObjectId, LayerId>, ToolError> {
    let ground = [FillSource { role: SourceRole::Avoid, of: SourceRef::Core(GROUND) }];
    kept_off(map, &ground, meter)
}

/// The symbols that stand alone in what `sources` keep off, each with the layer it is in: whole layers only, as a symbol
/// named by itself has no area to keep off.
pub(crate) fn kept_off(map: &Map, sources: &[FillSource], meter: &mut dyn Meter) -> Result<BTreeMap<ObjectId, LayerId>, ToolError> {
    let mut out = BTreeMap::new();
    for source in sources.iter().filter(|s| s.role == SourceRole::Avoid) {
        let (core, below) = match source.of {
            SourceRef::Object(_) => continue,
            SourceRef::Core(kind) => (map.layer(kind), None),
            SourceRef::Layer(layer) => (map.layers().iter().find(|c| c.node(layer).is_some()), Some(layer)),
        };
        let Some(core) = core else { continue };
        let mut inside = std::collections::BTreeSet::new();
        // Parents come before their children.
        for n in &core.nodes {
            if below.is_some_and(|b| n.id != b && n.parent.is_none_or(|p| !inside.contains(&p))) {
                continue;
            }
            inside.insert(n.id);
            meter.charge(n.objects().len().div_ceil(WALKED))?;
            out.extend(n.objects().iter().filter(|&&o| alone(map, o)).map(|&o| (o, n.id)));
        }
    }
    Ok(out)
}

/// How many corners the footprint of `symbol` has.
fn corners(symbol: &Symbol) -> usize {
    symbol.footprint().rings().map(|r| r.points().len()).sum()
}

/// A digest of `stands`: their ground hangs on the look and the packs, which the generations of the symbols do not tell.
pub(crate) fn digest(stands: &[Stand]) -> [u8; 32] {
    let mut h = fantasymapcraft_base::blake3::Hasher::new_derive_key(b"FantasyMapCraft 2026-12-19 ground of the symbols a fill keeps off.");
    for s in stands {
        h.update(&s.id.raw().to_le_bytes());
        let (points, by) = match &s.takes {
            Takes::Ground(points) => (points.as_slice(), -1),
            Takes::Among { at, by } => (std::slice::from_ref(at), *by),
        };
        h.update(&by.to_le_bytes());
        h.update(&(points.len() as u64).to_le_bytes());
        for p in points {
            h.update(&p.x.to_le_bytes());
            h.update(&p.y.to_le_bytes());
        }
    }
    h.finalize()
}

/// A footprint's hull about its anchor, in quanta at an instance's scale one before its layer's.
fn footprint(symbol: &Symbol) -> Vec<[f64; 2]> {
    let (a, k) = (symbol.anchor(), symbol.info().default_size as f64 / symbol.size().x.max(1) as f64);
    let points = symbol.footprint().rings().flat_map(|r| r.points()).copied().collect();
    hull(points).into_iter().map(|p| [(p.x - a.x) as f64 * k, (p.y - a.y) as f64 * k]).collect()
}

/// A symbol, by its pack's content and its id.
type DrawnKey = ([u8; 32], String);
/// How many shapes about drawings are kept, and the bytes of them all.
const KEPT_DRAWINGS: (usize, u64) = (1024, fantasymapcraft_derive::build::process_bytes(1 << 20));
/// The shapes about the drawings last asked for in this process: a drawing has thousands of points, and every edit near a fill asks for the
/// same few. In no session's account, as `line`'s bands.
static DRAWINGS: Shelf<DrawnKey, Arc<Vec<[f64; 2]>>> = Shelf::new();

/// All that is drawn of `symbol` of `pack`, with its footprint, as [`footprint`] gives that.
fn drawing(pack: &Pack, symbol: &Symbol) -> Vec<[f64; 2]> {
    let make = |_: &DrawnKey| {
        let [drawn, _] = super::outlines(symbol);
        Ok::<_, std::convert::Infallible>(Arc::new(drawn.into_iter().map(|p| [p.x as f64, p.y as f64]).collect::<Vec<_>>()))
    };
    let bytes = |key: &DrawnKey, points: &Vec<[f64; 2]>| (size_of::<DrawnKey>() + key.1.capacity() + size_of_val(points.as_slice())) as u64;
    let Ok(found) = DRAWINGS.find_or((pack.content_hash(), symbol.id().to_string()), KEPT_DRAWINGS, make, |key, points| bytes(key, points));
    found.to_vec()
}

/// The most stretches a name along a curve is taken in, and how long one is at most, in its letters' size.
const STRETCHES: usize = 128;
const STRETCH: f64 = 1.2;
/// The widest any letter is counted, in ems.
const WIDEST: f64 = 1.35;

/// How wide the letter `c` is at most, in ems, in any of the faces that the looks letter their names with.
fn letter(c: char) -> f64 {
    match c {
        ' ' | '!' | ',' | '.' | '\'' | ':' | ';' | '|' | 'i' | 'j' | 'l' => 0.36,
        '"' | '(' | ')' | '-' | '[' | ']' | '`' | 'I' | 'f' | 'r' | 't' => 0.46,
        'm' | 'w' => 0.92,
        'M' | 'Q' | 'W' => 0.98,
        'a'..='z' | '0'..='9' => 0.62,
        'A'..='Z' => 0.8,
        // Letters with marks, and those of Hebrew.
        '\u{c0}'..='\u{17f}' if c.is_lowercase() => 0.96,
        '\u{c0}'..='\u{17f}' => 1.15,
        '\u{590}'..='\u{5ff}' => 0.8,
        _ if c.is_ascii() => 1.05,
        _ => WIDEST,
    }
}

/// How names are lettered in one style, as far as their room goes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lettering {
    /// How large its letters are, in map units.
    size: f64,
    /// How far apart, and how far their halo and their heavier strokes reach past them, in ems.
    apart: f64,
    past: f64,
    case: TextCase,
}

impl Lettering {
    /// Of `label` in `style`, whose names are drawn at `scale`.
    fn of(label: &Label, style: &TextStyle, scale: f64) -> Lettering {
        let o = &label.overrides;
        let ems = |v: f64| v / style.size.max(f64::MIN_POSITIVE);
        let halo = if o.bare { 0.0 } else { o.halo.unwrap_or(ems(style.halo_width)) };
        let past = halo + o.weight.unwrap_or(style.weight) / 2.0;
        Lettering { size: style.size * o.size_scale.unwrap_or(1.0) * scale, apart: o.letter_spacing.unwrap_or(ems(style.spacing)), past, case: style.case }
    }

    /// How long `line` is at most, in quanta.
    fn long(&self, line: &str) -> f64 {
        let wide = |c: char| match self.case {
            TextCase::Preserve | TextCase::Lower => letter(c),
            // A small letter's capital, which may be two.
            TextCase::Upper | TextCase::Title => c.to_uppercase().map(letter).sum::<f64>().max(letter(c)),
        };
        line.chars().map(|c| (wide(c) + self.apart).max(0.0)).sum::<f64>() * self.size * QUANTA_PER_MU as f64
    }

    /// How far any of `label` is from the points it stands by at most, in quanta, without reading its letters.
    fn reach(&self, label: &Label) -> f64 {
        // By its bytes, of which a letter that has a wide capital, or one of several letters, has two or more.
        let wide = if label.text.is_ascii() { 1.05 } else { 2.0 * WIDEST } + self.apart.max(0.0);
        // Its lines may be as many as its letters.
        let lines = label.text.matches('\n').count() as f64;
        let half = if label.align == Align::Centre { 0.5 } else { 1.0 };
        let ems = label.text.len() as f64 * wide * half + ABOVE + BELOW + LEADING * lines + NAME_ROOM + self.past;
        // Set off a bend, a name may take four times as much of its curve.
        let bent = if matches!(label.anchor, LabelAnchor::Curve(_)) && label.overrides.offset_mu != 0.0 { 4.0 } else { 1.0 };
        (ems * bent * self.size + label.overrides.offset_mu.abs()) * QUANTA_PER_MU as f64
    }
}

/// A line of points, on past both its ends as its first and last stretch go: how a name lies on its curve (`text`'s layout).
struct Course {
    points: Vec<[f64; 2]>,
    /// How far along each is.
    at: Vec<f64>,
}

impl Course {
    fn of(points: &[GridPoint]) -> Option<Course> {
        let mut out = Course { points: Vec::with_capacity(points.len()), at: Vec::with_capacity(points.len()) };
        for p in points.iter().map(|p| [p.x as f64, p.y as f64]) {
            let on = out.points.last().map_or(0.0, |&q| far(q, p));
            if out.points.is_empty() || on > 0.0 {
                out.at.push(out.at.last().copied().unwrap_or(0.0) + on);
                out.points.push(p);
            }
        }
        (out.points.len() >= 2).then_some(out)
    }

    fn reversed(self) -> Course {
        let whole = self.whole();
        Course { points: self.points.into_iter().rev().collect(), at: self.at.into_iter().rev().map(|a| whole - a).collect() }
    }

    fn whole(&self) -> f64 {
        self.at.last().copied().unwrap_or(0.0)
    }

    fn point(&self, along: f64) -> [f64; 2] {
        let i = self.at.partition_point(|&a| a <= along).saturating_sub(1).min(self.points.len().saturating_sub(2));
        let (Some(&[a, b]), Some(&[from, to])) = (self.points.get(i..i + 2).and_then(|w| w.first_chunk()), self.at.get(i..i + 2).and_then(|w| w.first_chunk()))
        else {
            return [0.0, 0.0];
        };
        let t = if to > from { (along - from) / (to - from) } else { 0.0 };
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    /// How much of it a line set `raised` off it takes for its own length at `along`, its letters `size` large: more round the inside of a
    /// bend, less round the outside.
    fn taken(&self, along: f64, raised: f64, size: f64) -> f64 {
        let [a, b, c] = [along - size / 2.0, along, along + size / 2.0].map(|s| self.point(s));
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let round = far(a, b) * far(b, c) * far(a, c);
        let bend = if round > 0.0 { 2.0 * (u[0] * v[1] - u[1] * v[0]) / round } else { 0.0 };
        1.0 / (1.0 + bend * raised).clamp(0.25, 4.0)
    }
}

fn far(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt()
}

/// Where the name `label` is, lettered as `with` says, on the map of `limits`: the convex outlines of its box, or of its stretches along its
/// curve, in quanta. It is no narrower than it is drawn, in whatever face.
fn strips(label: &Label, with: Lettering, limits: &Limits) -> Vec<Vec<[f64; 2]>> {
    let q = QUANTA_PER_MU as f64;
    let em = with.size * q;
    let o = &label.overrides;
    let long = label.text.lines().map(|l| with.long(l)).fold(0.0, f64::max);
    let room = (NAME_ROOM + with.past) * em;
    // From the first line's to the last's.
    let lines = LEADING * (label.text.lines().count().max(1) - 1) as f64 * em;
    let raised = o.offset_mu * q;
    match &label.anchor {
        LabelAnchor::Point(p) => {
            let (sin, cos) = canon_sin_cos(f64::from(o.rotation) / f64::from(ROTATION_STEPS));
            let x = match label.align {
                Align::Start => 0.0,
                Align::Centre => -long / 2.0,
                Align::End => -long,
            };
            // All its lines stand about the point.
            let half = (ABOVE + BELOW) / 2.0 * em + lines / 2.0 + room;
            let corners = [(x - room, -raised - half), (x + long + room, -raised - half), (x + long + room, -raised + half), (x - room, -raised + half)];
            vec![corners.map(|(x, y)| [p.x as f64 + x * cos - y * sin, p.y as f64 + x * sin + y * cos]).to_vec()]
        }
        LabelAnchor::Curve(points) => {
            let Some(course) = fantasymapcraft_derive::build::label_curve(points, with.size, limits).and_then(|c| Course::of(&c)) else { return Vec::new() };
            let from = |align: Align, whole: f64, long: f64| match align {
                Align::Start => 0.0,
                Align::Centre => (whole - long) / 2.0,
                Align::End => whole - long,
            };
            // It reads from left to right, or the other way where it is told to.
            let start = from(label.align, course.whole(), long);
            let turned = (course.point(start + long)[0] < course.point(start)[0]) != o.flip;
            let align = match label.align {
                Align::Start if turned => Align::End,
                Align::End if turned => Align::Start,
                as_it_is => as_it_is,
            };
            let course = if turned { course.reversed() } else { course };
            let count = ((long / (STRETCH * em)).ceil() as usize).clamp(1, STRETCHES);
            let step = long / count as f64;
            // Its first line stands on the curve, or as far off it as it is set, the others below.
            let lay = |from: f64| {
                let mut stops = Vec::with_capacity(count + 1);
                stops.push(from);
                let mut s = from;
                for _ in 0..count {
                    s += step * if raised == 0.0 { 1.0 } else { course.taken(s, raised, em) };
                    stops.push(s);
                }
                stops
            };
            let first = lay(from(align, course.whole(), long));
            let took = first.last().copied().unwrap_or(0.0) - first.first().copied().unwrap_or(0.0);
            let stops = if raised == 0.0 { first } else { lay(from(align, course.whole(), took)) };
            let (top, foot) = (raised + ABOVE * em + room, raised - lines - BELOW * em - room);
            let piece = |w: &[f64]| -> Option<Vec<[f64; 2]>> {
                let &[a, b] = w.first_chunk()?;
                let (mut out, mid) = (Vec::with_capacity(12), (a + b) / 2.0);
                let (p, r) = (course.point(a - room), course.point(b + room));
                let along = far(p, r);
                if along <= 0.0 {
                    return None;
                }
                let up = [(r[1] - p[1]) / along, -(r[0] - p[0]) / along];
                for at in [p, course.point(mid), r] {
                    out.extend([top, foot].map(|by| [at[0] + up[0] * by, at[1] + up[1] * by]));
                }
                Some(out)
            };
            stops.windows(2).filter_map(piece).collect()
        }
    }
}

/// `points`, in quanta, swept by how far the drawings that keep off them reach: the shape no anchor of theirs may be in.
fn swept(points: impl IntoIterator<Item = [f64; 2]>, (side, up, down): (f64, f64, f64)) -> Vec<GridPoint> {
    // The fill's drawings rise `up` above their anchors, so they cover what is `up` above them.
    let by = [(-side, -down), (side, -down), (side, up), (-side, up)];
    let at = points.into_iter().flat_map(|[x, y]| by.map(|(dx, dy)| Some(GridPoint::new(to_grid(x + dx)?, to_grid(y + dy)?))));
    hull(at.flatten().collect())
}

/// The symbols `asks` keeps off on `map`, and its places and names where it keeps clear of those, by id: those whose ground comes near it, and
/// those without a drawing.
pub(crate) fn near(map: &Map, packs: &[Arc<Pack>], asks: Asks<'_>, meter: &mut dyn Meter) -> Result<Near, ToolError> {
    near_among(map, packs, asks, None, meter)
}

/// Where the ground kept off changed from `before` to `after` ([`moved`]), looking at what differs between them alone: a town of
/// hundreds of houses is not looked at again for one more.
pub(crate) fn changed(before: &Map, after: &Map, packs: &[Arc<Pack>], asks: Asks<'_>, meter: &mut dyn Meter) -> Result<Vec<GridRect>, ToolError> {
    let mut there = |map: &Map| -> Result<BTreeMap<ObjectId, LayerId>, ToolError> {
        let mut out = kept_off(map, asks.off.sources, meter)?;
        if asks.off.places {
            out.extend(places(map, meter)?);
        }
        Ok(out)
    };
    let (was, now) = (there(before)?, there(after)?);
    let scales = |map: &Map, there: &BTreeMap<ObjectId, LayerId>| {
        let layers: BTreeSet<LayerId> = there.values().copied().collect();
        layers.into_iter().map(|l| (l, [false, true].map(|names| map.effective_scale(l, names).to_bits()))).collect::<BTreeMap<_, _>>()
    };
    let (old, new) = (scales(before, &was), scales(after, &now));
    let alike = before.look() == after.look() && before.packs() == after.packs() && old.iter().all(|(l, k)| new.get(l).is_none_or(|n| n == k));
    let differ = |id: &ObjectId| {
        let object = |map: &Map| map.object(*id).map(|o| o.generation());
        !was.contains_key(id) || !now.contains_key(id) || object(before) != object(after) || was.get(id).map(|l| old.get(l)) != now.get(id).map(|l| new.get(l))
    };
    let among: Option<BTreeSet<ObjectId>> = alike.then(|| was.keys().chain(now.keys()).filter(|id| differ(id)).copied().collect());
    if among.as_ref().is_some_and(BTreeSet::is_empty) {
        return Ok(Vec::new());
    }
    let of = |map: &Map, meter: &mut dyn Meter| near_among(map, packs, asks, among.as_ref(), meter).map(|n| n.stands);
    Ok(moved(&of(before, meter)?, &of(after, meter)?))
}

/// [`near`], of those `among` alone where that is given.
fn near_among(map: &Map, packs: &[Arc<Pack>], asks: Asks<'_>, among: Option<&BTreeSet<ObjectId>>, meter: &mut dyn Meter) -> Result<Near, ToolError> {
    let mut there = kept_off(map, asks.off.sources, meter)?;
    let places = if asks.off.places { places(map, meter)? } else { BTreeMap::new() };
    // What is a place alone, by nothing else kept off.
    let only: BTreeSet<ObjectId> = places.keys().filter(|id| !there.contains_key(id)).copied().collect();
    there.extend(places);
    let ground = if asks.off.built { in_ground(map, meter)? } else { BTreeMap::new() };
    // What stands in Ground alone, in no layer kept off: nothing keeps off it unless it is built.
    let loose: BTreeSet<ObjectId> = ground.keys().filter(|id| !there.contains_key(id)).copied().collect();
    there.extend(&ground);
    if let Some(among) = among {
        there.retain(|id, _| among.contains(id));
    }
    if there.is_empty() {
        return Ok(Near::default());
    }
    let look = fantasymapcraft_derive::build::map_look(map, packs);
    let mut resolver = look.map_or_else(Resolver::default, |l| Resolver::of(Some(map), packs, l));
    let (cancel, mode) = (CancelToken::new(), mode_of(map.kind()));
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let mut hulls: BTreeMap<(usize, String, bool), Vec<[f64; 2]>> = BTreeMap::new();
    let mut families: BTreeMap<(usize, String), bool> = BTreeMap::new();
    let mut scales: BTreeMap<LayerId, f64> = BTreeMap::new();
    // No symbol reaches farther from its anchor than the farthest of all, so one whose anchor is farther is not looked up.
    meter.charge(packs.iter().flat_map(|p| p.symbols()).map(corners).sum::<usize>().div_ceil(WALKED))?;
    let widest = packs.iter().flat_map(|p| p.symbols()).map(super::radius).fold(0.0, f64::max);
    let q = QUANTA_PER_MU as f64;
    let (side, up, down) = (asks.beyond.side * q, asks.beyond.up * q, asks.beyond.down * q);
    let sweep = (side, up, down);
    let mut names = Names::of(map, look, packs);
    let (mut out, mut undrawn) = (Vec::new(), Vec::new());
    let (mut far, mut far_work) = (BTreeMap::new(), Work::new(Budget::default(), &cancel, &NoProgress));
    for (id, layer) in there {
        let (choice, xform) = match map.object(id).map(|o| o.payload()) {
            Some(Payload::Instance { choice, xform, .. }) => (choice, xform),
            Some(Payload::Label(label)) => {
                let reach = (side + up + down).ceil();
                for strip in names.strips(label, layer, asks.near.map(|n| grown(n, to_grid(reach).unwrap_or(i64::MAX / 4))), meter)?.iter() {
                    let clear = swept(strip.iter().copied(), sweep);
                    let bounds = GridRect::bounding(clear.iter().copied()).filter(|_| clear.len() >= 3);
                    if bounds.is_some_and(|b| asks.near.is_none_or(|n| n.intersects(&b))) {
                        out.push(Stand { id, takes: Takes::Ground(clear) });
                    }
                }
                if names.lacks(label) {
                    undrawn.push(id);
                }
                continue;
            }
            _ => continue,
        };
        let k = *scales.entry(layer).or_insert_with(|| map.effective_scale(layer, false)) * f64::from(xform.scale) / f64::from(SCALE_ONE);
        let reach = to_grid(widest * k + side + up + down).unwrap_or(i64::MAX / 4).saturating_add(2);
        if asks.near.is_some_and(|n| !grown(n, reach).contains(xform.point())) {
            // The largest loaded says nothing of one that is not here: whether it is drawn is asked once for all that show the same.
            // That is charged to no edit, or one that fitted would not beside many kinds far away: it has a bound of its own, past
            // which one counts as not drawn.
            let key = match choice {
                SymbolChoice::Slot { slot, .. } => (slot.as_str(), None),
                SymbolChoice::Pinned { pack, symbol } => (symbol.as_str(), Some((pack.id.as_str(), pack.version, pack.content_hash))),
            };
            let drawn = match far.get(&key) {
                Some(&drawn) => drawn,
                None => {
                    let here = matches!(choice, SymbolChoice::Pinned { pack, .. } if packs.iter().any(|p| p.content_hash() == pack.content_hash));
                    let drawn = here || matches!(resolver.resolve(packs, mode, choice, &mut far_work), Ok(Resolved::Art { .. }));
                    *far.entry(key).or_insert(drawn)
                }
            };
            if !drawn {
                undrawn.push(id);
            }
            continue;
        }
        meter.charge(READ)?;
        let found = resolver.resolve(packs, mode, choice, &mut work).map_err(|e| ToolError::from_explain(&e))?;
        let Resolved::Art { pack, symbol, .. } = found else {
            undrawn.push(id);
            continue;
        };
        let place = asks.off.places && packs.get(pack).is_some_and(|p| is_place(p.map_slot(symbol).as_str()));
        let built = ground.contains_key(&id) && packs.get(pack).is_some_and(|p| is_built(p.map_slot(symbol).as_str()));
        if only.contains(&id) && !place || loose.contains(&id) && !built {
            continue;
        }
        let r = super::radius(symbol) * k / q;
        let mut of = |p: &Arc<Pack>| *families.entry((pack, symbol.id().to_string())).or_insert_with(|| related(p, symbol, asks.kinds));
        if !place && !built && packs.get(pack).is_some_and(|p| akin(p, symbol, r, &asks, || of(p))) {
            let Some(by) = to_grid(apart(r, &asks) * q) else { continue };
            let takes = Takes::Among { at: xform.point(), by };
            if asks.near.is_none_or(|n| takes.bounds().is_some_and(|b| n.intersects(&b))) {
                // Each symbol of the fill about it is compared with it.
                let cells = asks.near.map_or(0, |n| takes.compared(n, to_grid(asks.spacing * q).unwrap_or(1)));
                meter.charge(usize::try_from(cells).unwrap_or(usize::MAX).div_ceil(WALKED))?;
                out.push(Stand { id, takes });
            }
            continue;
        }
        let points = match hulls.entry((pack, symbol.id().to_string(), place)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                meter.charge(corners(symbol))?;
                e.insert(match packs.get(pack) {
                    Some(p) if place => drawing(p, symbol),
                    _ => footprint(symbol),
                })
            }
        };
        let room = if place { ROOM * symbol.info().default_size as f64 * k } else { 0.0 };
        // As `derive` draws it: mirrored, scaled, turned about the anchor.
        let (sin, cos) = canon_sin_cos(f64::from(xform.rotation) / f64::from(ROTATION_STEPS));
        let mirror = if xform.flip { -k } else { k };
        let drawn = points.iter().map(|&[x, y]| {
            let (x, y) = (x * mirror, y * k);
            [xform.x as f64 + (x * cos - y * sin), xform.y as f64 + (x * sin + y * cos)]
        });
        let clear = swept(drawn, (side + room, up + room, down + room));
        meter.charge(points.len())?;
        let Some(bounds) = GridRect::bounding(clear.iter().copied()).filter(|_| clear.len() >= 3) else { continue };
        if asks.near.is_none_or(|n| n.intersects(&bounds)) {
            out.push(Stand { id, takes: Takes::Ground(clear) });
        }
    }
    Ok(Near { stands: out, undrawn })
}

/// What a name's place is worked out from.
#[derive(Debug, PartialEq)]
struct NameKey {
    label: Label,
    with: Lettering,
    limits: Limits,
}
/// A name's convex outlines, as [`strips`] gives them.
type Strips = Arc<Vec<Vec<[f64; 2]>>>;
/// How many names' places are kept, and the bytes of them all.
const KEPT_NAMES: (usize, u64) = (256, fantasymapcraft_derive::build::process_bytes(1 << 20));
/// The places of the names last asked for in this process: each stroke of a brush beside one asks for it again and again. In no session's
/// account, as [`DRAWINGS`].
static NAMED: Shelf<NameKey, Strips> = Shelf::new();

#[cfg(test)]
thread_local! {
    /// Names whose place was worked out.
    static PLACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How large the names of a map are drawn, in its look.
struct Names<'a> {
    map: &'a Map,
    look: Option<&'a Look>,
    /// The packs its look takes text styles from.
    packs: Vec<Arc<Pack>>,
    styles: BTreeMap<&'a str, Option<TextStyle>>,
}

impl<'a> Names<'a> {
    fn of(map: &'a Map, look: Option<&'a Look>, packs: &[Arc<Pack>]) -> Self {
        Names { map, look, packs: fantasymapcraft_derive::map_packs(map, packs, look), styles: BTreeMap::new() }
    }

    /// Whether nobody has the style of `label`, once its [`Names::strips`] were asked for.
    fn lacks(&self, label: &Label) -> bool {
        matches!(self.styles.get(label.style.as_str()), Some(None))
    }

    /// [`strips`] of `label`, in the layer `layer`; none for one that is nowhere near `near`, told by where it stands and how long its text
    /// is, or in a style nobody has, which is not drawn. Charged for the look, and for its letters and its curve when they are read.
    fn strips(&mut self, label: &'a Label, layer: LayerId, near: Option<GridRect>, meter: &mut dyn Meter) -> Result<Strips, ToolError> {
        let none = || Ok(Strips::default());
        let points = label.anchor.points();
        meter.charge(1 + points.len().div_ceil(WALKED))?;
        let (look, packs) = (self.look, &self.packs);
        let style = self.styles.entry(label.style.as_str()).or_insert_with(|| {
            let id = fantasymapcraft_pack::ItemId::new(label.style.as_str()).ok()?;
            crate::label::text_style_of(look?, packs, &id)
        });
        let (Some(style), Some(stands)) = (style, GridRect::bounding(points.iter().copied())) else { return none() };
        let with = Lettering::of(label, style, self.map.effective_scale(layer, true));
        let reach = to_grid(with.reach(label).ceil()).unwrap_or(i64::MAX / 4);
        if near.is_some_and(|n| !grown(stands, reach).intersects(&n)) {
            return none();
        }
        // Its letters, its curve and what that is smoothed to, and its pieces.
        meter.charge(READ + label.text.len().div_ceil(WALKED) + points.len())?;
        let key = NameKey { label: label.clone(), with, limits: self.map.meta().limits };
        let make = |key: &NameKey| {
            #[cfg(test)]
            PLACED.with(|n| n.set(n.get() + 1));
            Ok::<_, std::convert::Infallible>(Arc::new(strips(&key.label, key.with, &key.limits)))
        };
        let bytes = |key: &NameKey, made: &Strips| {
            let own = key.label.text.len() + size_of_val(key.label.anchor.points());
            (size_of::<NameKey>() + own + made.iter().map(|s| size_of::<Vec<[f64; 2]>>() + size_of_val(s.as_slice())).sum::<usize>()) as u64
        };
        let Ok(found) = NAMED.find_or(key, KEPT_NAMES, make, bytes);
        meter.charge(found.len())?;
        Ok(found)
    }
}

fn grown(r: GridRect, by: i64) -> GridRect {
    GridRect::new(
        GridPoint::new(r.min().x.saturating_sub(by), r.min().y.saturating_sub(by)),
        GridPoint::new(r.max().x.saturating_add(by), r.max().y.saturating_add(by)),
    )
}

/// Where the symbols kept off changed from `old` to `new` (both by id, as [`near`] gives them): the old and the new box of
/// each that came, went, or keeps other ground clear. One recoloured, renamed or drawn with the same footprint is none.
pub(crate) fn moved(old: &[Stand], new: &[Stand]) -> Vec<GridRect> {
    // A name along a curve takes several pieces.
    let by = |s: &[Stand]| {
        let mut of: BTreeMap<ObjectId, Vec<Takes>> = BTreeMap::new();
        s.iter().for_each(|s| of.entry(s.id).or_default().push(s.takes.clone()));
        of
    };
    let (old, new) = (by(old), by(new));
    let mut out = Vec::new();
    for id in old.keys().chain(new.keys().filter(|id| !old.contains_key(id))) {
        let (was, now) = (old.get(id), new.get(id));
        if was != now {
            out.extend(was.into_iter().chain(now).filter_map(|takes| takes.iter().filter_map(Takes::bounds).reduce(GridRect::union)));
        }
    }
    // A quarter's worth of houses: one window about them all costs less than one about each.
    if out.len() > WINDOWS { out.into_iter().reduce(GridRect::union).into_iter().collect() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack may file its trees under a name of its own and lend them to a map's slot: they are trees.
    #[test]
    fn a_lent_symbol_is_of_the_family_of_the_slot_it_stands_in() {
        let tree = include_str!("../../packs/dev-world/symbols/tree-broadleaf.toml").replace("forest.tree", "own.oak");
        let manifest = "format = 1\nid = \"lent\"\nversion = 1\nname = \"Lent\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\narea_slots = [\"own.oak\"]\n";
        let theme = "id = \"lent\"\nname = \"Lent\"\nmodes = [\"world\"]\n[slots.\"tree.broadleaf\"]\nvariants = [\"tree-broadleaf\"]\n";
        let files: [(&str, &[u8]); 4] = [
            ("pack.toml", manifest.as_bytes()),
            ("palettes/development.toml", include_bytes!("../../packs/dev-world/palettes/development.toml")),
            ("symbols/tree-broadleaf.toml", tree.as_bytes()),
            ("themes/lent.toml", theme.as_bytes()),
        ];
        let pack = Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
        let oak = pack.symbols().next().unwrap();
        assert!(related(&pack, oak, &["tree.conifer".to_owned()]) && !related(&pack, oak, &["terrain.hill".to_owned()]));
    }

    /// A name far from what asks is told by where it stands, not by its letters and its curve, which are read only where it is near, charged for
    /// as many as there are, and worked out once.
    #[test]
    fn a_far_name_costs_a_look_and_a_near_one_what_it_is_long() {
        struct Counted(usize);
        impl Meter for Counted {
            fn charge(&mut self, units: usize) -> Result<(), ToolError> {
                self.0 += units;
                Ok(())
            }
            fn remaining(&self) -> usize {
                usize::MAX
            }
            fn exhaust(&mut self) -> ToolError {
                ToolError::Cancelled
            }
        }
        use fantasymapcraft_engine::{Authority, Caller, Session};
        let look = crate::packs::host_look(MapKind::World).unwrap();
        let (mut s, r) = (Session::new().with_look(look).with_packs(crate::packs::host_packs().unwrap()), crate::registry().unwrap());
        let mut run = |tool: &str, p: serde_json::Value| {
            r.invoke(&mut s, tool, p, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress).unwrap();
        };
        run("map.new", serde_json::json!({"kind": "world"}));
        let along = |x: f64, points: usize| (0..points).map(|i| [x + 100.0 * i as f64 / points as f64, 300.0 + (i % 2) as f64]).collect::<Vec<_>>();
        run("label.add", serde_json::json!({"text": "The long low downs of the west", "anchor": {"curve": along(-600.0, 900)}, "size": 9}));
        run("label.add", serde_json::json!({"text": "Mill", "anchor": {"curve": along(600.0, 2)}, "size": 9}));
        let (map, q) = (s.map().unwrap(), QUANTA_PER_MU);
        let asked = |x: i64| {
            let (mut meter, before) = (Counted(0), PLACED.with(std::cell::Cell::get));
            let near = Some(GridRect::new(GridPoint::new((x - 50) * q, 250 * q), GridPoint::new((x + 150) * q, 350 * q)));
            let beyond = Clearance { side: 5.0, up: 5.0, down: 5.0 };
            let asks = Asks { off: Off { sources: &[], places: true, built: false }, near, beyond, kinds: &[], widest: 1.0, spacing: 1.0 };
            let found = super::near(map, s.packs(), asks, &mut meter).unwrap();
            (found.stands.len(), meter.0, PLACED.with(std::cell::Cell::get) - before)
        };
        let ((nothing, look, read), (long, much, once), (short, little, _)) = (asked(0), asked(-600), asked(600));
        assert!(nothing == 0 && read == 0 && once == 1 && long > 1 && short >= 1, "{nothing} {read} {once} {long} {short}");
        assert!(much > little + 800 && little < look + 60, "{look} for neither, {little} for the short one and {much} for the long one");
        let again = asked(-600);
        assert!(again.0 == long && again.2 == 0, "worked out once: {again:?}");
    }

    /// On a Battle map only rubble lies among rubble: whatever fills areas beside it stands on ground of its own, before a fill of its
    /// own kind too, though the fill's own stand nearer than side by side.
    #[test]
    fn a_prop_placed_by_hand_takes_its_room_whatever_fills_areas() {
        let manifest = "format = 1\nid = \"props\"\nversion = 1\nname = \"Props\"\nlicence = \"CC0-1.0\"\nmodes = [\"battle\"]\narea_slots = [\"prop.crate\", \"prop.rubble\"]\n";
        let files: [(&str, &[u8]); 3] = [
            ("pack.toml", manifest.as_bytes()),
            ("symbols/crate.1.toml", include_bytes!("../../../../packs/battle-stone-and-timber/symbols/crate.1.toml")),
            ("symbols/rubble.1.toml", include_bytes!("../../../../packs/battle-stone-and-timber/symbols/rubble.1.toml")),
        ];
        let pack = Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
        let of = |slot: &str| pack.symbols().find(|s| s.slot().as_str() == slot).unwrap();
        let among = |by_hand: &str, mix: &[&str]| {
            let kinds: Vec<String> = mix.iter().map(|s| (*s).to_owned()).collect();
            let asks = Asks {
                off: Off { sources: &[], places: false, built: false },
                near: None,
                beyond: Clearance { side: 0.0, up: 0.0, down: 0.0 },
                kinds: &kinds,
                widest: 1e3,
                spacing: 1.0,
            };
            akin(&pack, of(by_hand), 1.0, &asks, || true)
        };
        assert!(among("prop.rubble", &["prop.rubble"]), "rubble on rubble, as ever");
        for (by_hand, mix) in [
            ("prop.crate", &["prop.rubble"][..]),
            ("prop.crate", &["prop.crate"]),
            ("prop.rubble", &["prop.crate"]),
            ("prop.rubble", &["prop.crate", "prop.rubble"]),
        ] {
            assert!(!among(by_hand, mix), "{by_hand} beside a fill of {mix:?}");
        }
    }

    /// A drawing stays clear of what is kept off at its corners too, where the footprint's circle reaches least.
    #[test]
    fn the_sweep_and_the_footprint_cover_the_drawing_to_its_corners() {
        for (clear, r) in [([10.0, 10.0, 10.0], 5.0), ([10.0, 30.0, 2.0], 4.0), ([3.0, 3.0, 3.0], 6.0)] {
            let clear = Clearance { side: clear[0], up: clear[1], down: clear[2] };
            let b = beyond(clear, &[Mu(r), Mu(r + 1.0)], SCALE_ONE);
            for (drawn, swept) in [(clear.up, b.up), (clear.down, b.down)] {
                let (dx, dy) = (clear.side - b.side, drawn - swept);
                assert!(dx * dx + dy * dy <= r * r * (1.0 + 1e-9), "{clear:?} {r}: {dx} {dy}");
            }
        }
    }
}
