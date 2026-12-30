//! The pencil hand's generators (R4 pencil, D141; plan 09-pencil-technique §5): the Pencil
//! theme's symbols, drawn once and painted by either of its looks, **Graphite** (soft greys, the
//! paper's grain, smudged tone) or **Ink** (crisp lines, the smudge as stipple). The looks share
//! every symbol's geometry and seeds and differ only in paint (05-themes §1.1, R4 E5), so a
//! generator tags each part with the role and kind a look paints:
//!
//! | Part | Role, kind | Graphite | Ink |
//! |---|---|---|---|
//! | outline, edges | `ink`, ink | HB grey, grainy | near-black |
//! | hatch, ticks, texture | `ink`, shade | the same grey, grainier | near-black |
//! | smudge bands | `shade`, shade | translucent graphite; bands overlap into a gradient | stipple |
//! | pressed accents (4B–6B) | `settlement`, accent | the darkest grey, filled, no grain | near-black |
//! | restated strokes, construction lines | `forest_shade`, ink | a pale grey | the paper (erased) |
//! | the body that hides what is behind | `ground` or `forest`, fill | the paper's tone | the paper's tone |
//!
//! - [`terrain`]: `pencil.mountain` (a lone peak), `pencil.range` (left, middle and right range
//!   pieces) and `pencil.hill` (an open dome);
//! - [`tree`]: `pencil.broadleaf` and `pencil.conifer`, each with its small cast shadow;
//! - [`place`]: `pencil.settlement`, hamlet, village, town, city in its ring or walled town by its
//!   `rank`;
//! - [`landmark`]: `pencil.landmark`, a castle on its mound, a cave, a ruined tower, a lone tower, a
//!   temple or a port's anchor by its `kind`;
//! - [`compass`]: `pencil.compass`, an eight-point rose in a double ring, seen from above;
//! - [`vale`]: `pencil.vale`, loose houses, bold hills, tents, boulders, a ploughed field, an open broadleaf and a ring of
//!   low stones, in the shapes [`super::vale`] gives both World hands;
//! - [`wayside`]: `pencil.wayside`, a windmill, a bridge, standing stones, the strokes of open ground
//!   and of a marsh, and an arrow;
//! - [`scene`]: the anchor sheet's drawings that are not symbols (line and tone specimens, an
//!   island, a river and lake, roads and a border, textures), drawn in the same hand.
//!
//! **The pencil's three touches** ([`Touch`], the note's §5), beside the hand kit's pen, hatching
//! and crowns: [`restate`], a second stroke laid close beside part of a line, overshooting an end;
//! [`smudge`], nested bands of a shade face, each withdrawn from the face's side away from the
//! light, so where they overlap the tone is darkest at the face's lit edge (the ridge) and it fades
//! out before the far side; and [`press`], a short heavy accent where a stroke meets the ground or
//! a summit, which the Graphite look leaves without grain.
//!
//! **Not here: the grain.** The paper's grain is the map's (D22), shared by brushes and symbols
//! once renderers sample it (the note's gap 1, a follow-up). Symbols carry no grain; the anchor
//! sheet masks the Graphite look's paint with seeded tooth noise of its own
//! ([`crate::pencil_sheet`]).
//!
//! **The light** comes from the upper left, as for W1's ink hand ([`super::ink::upper_left`]):
//! faces lie right of their spur or midline, cast shadows fall right. **Arithmetic** as the hand
//! kit's (`+ − × ÷ √`, `floor`, `base::canon`, `geom`'s flattening and integer booleans), so every
//! target draws the same bytes; `packtool/it::scan` holds this folder to it.

pub mod broad;
pub mod compass;
pub mod landmark;
pub mod place;
pub mod scene;
pub mod terrain;
pub mod tree;
pub mod vale;
pub mod wayside;

use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role};
use serde::{Deserialize, Serialize};

use super::ink::{Checked, Ctx, counts, pick, read, share, within};
use super::{Draw, Generator};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, HandError, V, add, combine, length, mul, perp, pt, region, sub, union_all, unit, v};
use crate::rng::Stream;

/// Every generator a theme file may name.
pub const GENERATORS: [Generator; 12] = [
    Generator { id: terrain::PEAK, version: terrain::VERSION, draw: Draw::Params(terrain::draw_peak) },
    Generator { id: terrain::RANGE, version: terrain::VERSION, draw: Draw::Params(terrain::draw_range) },
    Generator { id: terrain::HILL, version: terrain::VERSION, draw: Draw::Params(terrain::draw_hill) },
    Generator { id: broad::MASSIF, version: broad::VERSION, draw: Draw::Params(broad::draw_massif) },
    Generator { id: broad::MOUND, version: broad::VERSION, draw: Draw::Params(broad::draw_mound) },
    Generator { id: tree::BROADLEAF, version: tree::VERSION, draw: Draw::Params(tree::draw_broadleaf) },
    Generator { id: tree::CONIFER, version: tree::VERSION, draw: Draw::Params(tree::draw_conifer) },
    Generator { id: place::ID, version: place::VERSION, draw: Draw::Params(place::draw) },
    Generator { id: landmark::ID, version: landmark::VERSION, draw: Draw::Params(landmark::draw) },
    Generator { id: compass::ID, version: compass::VERSION, draw: Draw::Params(compass::draw) },
    Generator { id: vale::ID, version: vale::VERSION, draw: Draw::Params(vale::draw) },
    Generator { id: wayside::ID, version: wayside::VERSION, draw: Draw::Params(wayside::draw) },
];

/// Checks `params` as `generator`'s parameters (their keys and ranges) without drawing.
pub fn check(generator: &Generator, params: &toml::Table) -> Result<(), Error> {
    match generator.id {
        terrain::PEAK => read::<terrain::Peak>(generator.id, params).map(drop),
        terrain::RANGE => read::<terrain::Range>(generator.id, params).map(drop),
        terrain::HILL => read::<terrain::Hill>(generator.id, params).map(drop),
        broad::MASSIF => read::<broad::Massif>(generator.id, params).map(drop),
        broad::MOUND => read::<broad::Mound>(generator.id, params).map(drop),
        tree::BROADLEAF => read::<tree::Broadleaf>(generator.id, params).map(drop),
        tree::CONIFER => read::<tree::Conifer>(generator.id, params).map(drop),
        place::ID => read::<place::Params>(generator.id, params).map(drop),
        landmark::ID => read::<landmark::Params>(generator.id, params).map(drop),
        compass::ID => read::<compass::Params>(generator.id, params).map(drop),
        vale::ID => read::<vale::Vale>(generator.id, params).map(drop),
        wayside::ID => read::<wayside::Params>(generator.id, params).map(drop),
        other => Err(Error::Snapshot(format!("{other} is not a pencil generator"))),
    }
}

/// The pencil's touches, shared by every pencil generator of a theme (each slot gives them).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Touch {
    /// The chance that a shaded line is restated.
    pub restate: f64,
    /// How far a restated stroke lies off its line, times the pen's weight.
    pub offset: [f64; 2],
    /// How much of its line a restated stroke follows, as a share of the line.
    pub span: [f64; 2],
    /// How far a restated stroke overshoots its line's end, times the pen's weight.
    pub overshoot: [f64; 2],
    /// How many smudge bands lie on a face, from and to (1 to [`MAX_BANDS`]).
    pub bands: [u32; 2],
    /// How far the innermost band withdraws from the face's side away from the light, as a share
    /// of the face's extent, from and to.
    pub reach: [f64; 2],
    /// How heavy a pressed accent's pen is, times the hand's.
    pub press: f64,
}

/// The most smudge bands on one face.
pub const MAX_BANDS: u32 = 6;

impl Touch {
    pub(crate) fn check(&self) -> Result<(), String> {
        let checks = [
            (share(self.restate, 0.0, 1.0), "touch.restate"),
            (within(self.offset, 0.2, 2.0), "touch.offset"),
            (within(self.span, 0.1, 1.0), "touch.span"),
            (within(self.overshoot, 0.0, 6.0), "touch.overshoot"),
            (counts(self.bands, 1, MAX_BANDS), "touch.bands"),
            (within(self.reach, 0.05, 0.9), "touch.reach"),
            (share(self.press, 1.0, 4.0), "touch.press"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => Ok(()),
        }
    }
}

/// A layer's place in a drawing: its role, its kind and, for smudge bands, its band (1 up; 0 for
/// every other layer), so overlapping bands stay separate parts and darken where they overlap.
pub type Key = (Role, PartKind, u8);

/// The terrain's and places' order, back to front: the body, the smudge bands, the hatching and
/// texture, the lines, the pressed accents.
pub(crate) const ORDER: [Key; 11] = [
    (Role::Ground, PartKind::Fill, 0),
    CONSTRUCTION,
    (Role::Shade, PartKind::Shade, 1),
    (Role::Shade, PartKind::Shade, 2),
    (Role::Shade, PartKind::Shade, 3),
    (Role::Shade, PartKind::Shade, 4),
    (Role::Shade, PartKind::Shade, 5),
    (Role::Shade, PartKind::Shade, 6),
    (Role::Ink, PartKind::Shade, 0),
    (Role::Ink, PartKind::Ink, 0),
    ACCENT,
];

/// Pressed accents (the note's 4B–6B), in a role of their own so a look paints them darker than
/// the HB lines: `settlement`, which no pencil symbol draws otherwise.
pub(crate) const ACCENT: Key = (Role::Settlement, PartKind::Accent, 0);

/// Construction: restated strokes and guide lines, which Graphite shows faintly and Ink erases
/// (the note's §1, D142), in a role of their own so the looks differ only in paint: `forest_shade`,
/// which no pencil symbol draws otherwise. Drawn under the smudge, so Ink's paper-coloured
/// construction never cuts its stipple.
pub(crate) const CONSTRUCTION: Key = (Role::ForestShade, PartKind::Ink, 0);

/// One piece of a drawing: the region it hides of the pieces behind it, and its layers.
pub(crate) struct Piece {
    pub body: MultiPolygon,
    pub layers: Vec<(Key, MultiPolygon)>,
}

impl Piece {
    /// Smudge `bands` laid on the piece as its band layers.
    pub(crate) fn smudged(mut self, bands: Vec<MultiPolygon>) -> Piece {
        for (i, band) in bands.into_iter().enumerate() {
            self.layers.push(((Role::Shade, PartKind::Shade, i as u8 + 1), band));
        }
        self
    }
}

/// `pieces`, back to front, as one drawing (as [`super::ink`]'s `compose`, with bands kept
/// apart): every layer of a piece less the bodies of the pieces in front of it, then one part per
/// key of `order`, the union of that layer over every piece, in `order`'s order.
pub(crate) fn compose(cx: Ctx, pieces: Vec<Piece>, order: &[Key]) -> Result<Vec<(Role, PartKind, MultiPolygon)>, Error> {
    let mut front = MultiPolygon::empty();
    let mut cut: Vec<(Key, MultiPolygon)> = Vec::new();
    for piece in pieces.into_iter().rev() {
        for (key, region) in piece.layers {
            let region = if front.is_empty() { region } else { combine(&region, &front, BoolOp::Difference).map_err(|e| cx.hand(e))? };
            cut.push((key, region));
        }
        if !piece.body.is_empty() {
            front = if front.is_empty() { piece.body } else { combine(&front, &piece.body, BoolOp::Union).map_err(|e| cx.hand(e))? };
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for &key in order {
        let regions = cut.iter().filter(|(k, _)| *k == key).map(|(_, r)| r.clone());
        out.push((key.0, key.1, union_all(regions).map_err(|e| cx.hand(e))?));
    }
    Ok(out)
}

/// `r` moved by `d` quanta.
pub fn shifted(r: &MultiPolygon, d: V) -> Result<MultiPolygon, HandError> {
    let d = pt(d)?;
    let loops: Vec<Vec<GridPoint>> = r.rings().map(|ring| ring.points().iter().map(|p| GridPoint::new(p.x + d.x, p.y + d.y)).collect()).collect();
    region(&loops)
}

/// Smudge (see the [module](self) docs): `touch.bands` nested bands of `face`, the first withdrawn
/// a little from the face's side away from the light and each next one further, the innermost by
/// `touch.reach` of the face's extent, each a little off line. Each band is what of the face still
/// lies in it when moved that far away from the light, so it is the face's part nearest the light's
/// side; overlapping, they darken towards the ridge. Every band lies inside the face. An empty
/// face gives none; a touch out of its ranges is refused.
pub fn smudge(hand: &Hand, rng: &mut Stream, touch: &Touch, face: &MultiPolygon) -> Result<Vec<MultiPolygon>, HandError> {
    // Anyone may call this with a touch of their own: hold it to its ranges first.
    touch.check().map_err(|_| HandError::Parameter("touch"))?;
    let Some(b) = face.bounds() else { return Ok(Vec::new()) };
    let extent = ((b.max().x - b.min().x).max(b.max().y - b.min().y)) as f64;
    // Withdrawn mostly across the face, a little up: a face's foot is level, and a band cut level
    // above it would read as a stripe, not a tone.
    let light = crate::hand::unit([hand.light()?[0], 0.35 * hand.light()?[1]]).ok_or(HandError::Parameter("light"))?;
    let n = pick(rng, touch.bands);
    let reach = rng.range(touch.reach[0], touch.reach[1]);
    let mut out = Vec::with_capacity(n as usize);
    for k in 0..n {
        // Every band withdrawn a little more, the first already a step from the far edge, so the
        // tone fades out across the face rather than filling it.
        let d = extent * reach * (f64::from(k) + 1.0) / f64::from(n) * rng.range(0.9, 1.1);
        let off = mul(perp(light), extent * rng.range(-0.04, 0.04));
        let band = combine(face, &shifted(face, add(mul(light, d), off))?, BoolOp::Intersection)?;
        if !band.is_empty() {
            out.push(band);
        }
    }
    Ok(out)
}

/// The point `s` along `path` (of total length `total`, `along` its distances), and the unit
/// tangent there.
fn sample(points: &[V], along: &[f64], s: f64) -> (V, V) {
    let k = along.partition_point(|&a| a <= s).saturating_sub(1).min(points.len().saturating_sub(2));
    let (a, b) = (points[k], points[k + 1]);
    let span = along[k + 1] - along[k];
    let t = if span > 0.0 { (s - along[k]) / span } else { 0.0 };
    (add(a, mul(sub(b, a), t)), unit(sub(b, a)).unwrap_or([1.0, 0.0]))
}

/// Restate (see the [module](self) docs): now and then (`touch.restate`), a second stroke beside
/// a seeded stretch of `path` (`touch.span` of it), off it by `touch.offset` pen weights to one
/// side and overshooting the stretch's far end by `touch.overshoot` weights, at a lighter pen.
/// `None` when the chance says no or the path is too short.
pub(crate) fn restate(hand: &Hand, rng: &mut Stream, touch: &Touch, path: &[GridPoint]) -> Result<Option<MultiPolygon>, HandError> {
    let chance = rng.unit();
    let mut points: Vec<V> = path.iter().map(|&p| v(p)).collect();
    points.dedup();
    if chance >= touch.restate || points.len() < 2 {
        return Ok(None);
    }
    let mut along = vec![0.0];
    for w in points.windows(2) {
        if let [a, b] = w {
            along.push(along.last().copied().unwrap_or(0.0) + length(sub(*b, *a)));
        }
    }
    let total = along.last().copied().unwrap_or(0.0);
    let span = total * rng.range(touch.span[0], touch.span[1]);
    let start = rng.range(0.0, (total - span).max(0.0));
    let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
    let off = side * hand.weight * rng.range(touch.offset[0], touch.offset[1]);
    let steps = ((span / hand.step).ceil() as usize).clamp(2, 256);
    let mut stroke = Vec::with_capacity(steps + 2);
    for i in 0..=steps {
        let (p, t) = sample(&points, &along, start + span * i as f64 / steps as f64);
        stroke.push(add(p, mul(perp(t), off)));
    }
    let (end, t) = sample(&points, &along, start + span);
    stroke.push(add(add(end, mul(perp(t), off)), mul(t, hand.weight * rng.range(touch.overshoot[0], touch.overshoot[1]))));
    let stroke: Vec<GridPoint> = stroke.into_iter().map(pt).collect::<Result<_, _>>()?;
    Ok(Some(pen_line(&Hand { weight: hand.weight * 0.7, ..hand.clone() }, rng, &stroke)?))
}

/// Press (see the [module](self) docs): a short heavy stroke along `path`, at `touch.press` pen
/// weights, tapering at both ends.
pub(crate) fn press(hand: &Hand, rng: &mut Stream, touch: &Touch, path: &[GridPoint]) -> Result<MultiPolygon, HandError> {
    pen_line(&Hand { weight: hand.weight * touch.press, taper: 0.45, wobble: 0.0, ..hand.clone() }, rng, path)
}

/// The leading `share` of `path`'s points (at least two).
pub(crate) fn head(path: &[GridPoint], share: f64) -> Vec<GridPoint> {
    let keep = ((path.len() as f64 * share).ceil() as usize).clamp(2, path.len().max(2));
    path.get(..keep).unwrap_or(path).to_vec()
}

/// A short pen stroke from `a` to `b` (apart) at `times` the hand's weight.
pub(crate) fn stroke(hand: &Hand, rng: &mut Stream, a: V, b: V, times: f64) -> Result<MultiPolygon, HandError> {
    pen_line(&Hand { weight: hand.weight * times, ..hand.clone() }, rng, &[pt(a)?, pt(b)?])
}

/// The touch and hand of a pencil slot, checked: the hand must have its light from the upper left.
pub(crate) fn checked(hand: &Hand, touch: &Touch) -> Result<(), String> {
    touch.check()?;
    super::ink::upper_left(hand)
}

/// A generator's errors in a hand primitive.
pub(crate) fn hand_err(cx: Ctx) -> impl Fn(HandError) -> Error {
    move |e| cx.hand(e)
}

/// The ring through `points` as a region (a closed outline).
pub(crate) fn closed(cx: Ctx, points: &[V]) -> Result<MultiPolygon, Error> {
    let ring: Vec<GridPoint> = points.iter().map(|&p| pt(p)).collect::<Result<_, _>>().map_err(hand_err(cx))?;
    region(&[ring]).map_err(hand_err(cx))
}

/// `p` checked before anything is drawn: the public drawing functions take parameters anyone can
/// build (not only a checked theme file), so each checks them first and refuses, never panics.
pub(crate) fn valid<P: Checked>(id: &str, p: &P) -> Result<(), Error> {
    p.check().map_err(|what| Error::Snapshot(format!("{id}: the parameter `{what}` is out of range")))
}

/// Parameters read and checked (used by the generators' `draw` functions).
pub(crate) fn params<P: serde::de::DeserializeOwned + Checked>(id: &str, table: &toml::Table) -> Result<P, Error> {
    read::<P>(id, table)
}
