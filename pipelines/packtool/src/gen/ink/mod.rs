//! The ink hand's generators (R4 W1): Parchment's terrain, drawn as 05-themes §4.1 asks, a
//! single-weight ink contour with pressure variation, the shade side hatched, the body filled in
//! a role the look paints (the land's `ground` for terrain, so a biome's colour can show through;
//! `forest` for trees).
//!
//! - [`mountain`]: `ink.mountain`, a lone peak, and `ink.range`, range pieces (left, middle and
//!   right clusters of peaks that join a range by overlapping, one variant group with the peaks);
//! - [`hill`]: `ink.hill`, a low dome, now and then with a lesser one behind it;
//! - [`broad`]: `ink.massif`, a broad low mountain of several ridges, and `ink.mound`, a rounded hill (D274);
//! - [`tree`]: `ink.broadleaf`, a scalloped crown on a short trunk, and `ink.conifer`, tiers of
//!   toothed boughs;
//! - (W2) [`settlement`]: `ink.settlement`, clusters of houses side-on, from a hamlet to a walled town; [`landmark`]:
//!   `ink.landmark`, a castle, a tower, a ruin, a temple or a port's anchor; [`compass`]:
//!   `ink.compass`, a compass rose. A rose's faces follow the compass convention (each point dark
//!   on its clockwise side), not the light; the others are shaded, as the terrain, for light from
//!   the upper left only;
//! - [`vale`]: `ink.vale`, loose houses, bold hills, tents, boulders, a ploughed field, an open broadleaf and a ring of low
//!   stones, in the shapes [`super::vale`] gives both World hands;
//! - [`wayside`]: `ink.wayside`, a windmill, a stone bridge, a wooden one, a cave, standing stones, the strokes of open ground and of a marsh,
//!   and an arrow.
//!
//! **Shade is a face, never a moved copy.** A peak or a hill is shaded on the side away from the
//! light, bounded by a spur line from its summit to its foot, the way an engraver splits a lit and
//! a shaded face; a conifer's tier by a line from its apex down its middle; a broadleaf crown by
//! the hand's crescents ([`crate::hand::crown::shade`], whose rounded notches the owner approved,
//! N53, N55). None of them is a copy of the outline moved towards the light, which reads as a row
//! of triangles in the arcs (N53).
//!
//! **Irregularity, not repetition** (N56, D100): every number a variant draws is a seeded range,
//! and each generator also breaks its own pattern now and then: a lesser summit on a peak's lit
//! shoulder, a second hill behind the first, a crown leaning off its trunk, a conifer's tiers off
//! their axis.
//!
//! **The light** comes from the upper left: every face above is the one right of its spur or
//! midline (and the crown's crescents fall there too), so a hand with any other light is refused
//! by name ([`upper_left`]) rather than shaded towards it.
//!
//! **Inside the box.** A drawing that ran past its box would be cut flat along the edge. The
//! hill's, the crown's and the conifer's checks refuse numbers that could put their shape and the
//! pen's weight past the box's sides or top; the peak's and the range's bound only their feet and
//! summits (a knee's bulge and the roughening are not bounded), and no check counts the pen's
//! wobble. What holds for every theme, whatever its numbers, is `check`'s relation "not cut by its
//! box" ([`crate::check::Relation::NotCut`]), run on a theme's candidates and on every committed
//! pack.
//!
//! **One hand.** Every ink symbol is drawn at [`SCALE`] times its map size in its box (its default
//! size is its box's width over [`SCALE`]), so the theme's one [`Hand`] draws one pen width on the
//! map whatever the symbol. A theme file gives every parameter of every slot (see
//! [`crate::generators::from_file`]), and the theme's hand is each slot's `hand`.
//!
//! **Arithmetic** as the hand kit's (R4 plan §3.2, B.6): `+ − × ÷ √`, `floor`, `base::canon`,
//! `geom`'s flattening and integer booleans, so every target draws the same bytes
//! (`packtool/it::scan` holds this folder to it). Change what one draws and its `VERSION` goes up.

pub mod broad;
pub mod compass;
pub mod hill;
pub mod landmark;
pub mod mountain;
pub mod settlement;
pub mod tree;
pub mod vale;
pub mod wayside;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BoolOp, GeomError, GridPoint, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_pack::{Geometry, ItemId, Mode, PackError, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{Draw, Generator};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, HandError, clip, combine, union_all};
use crate::rng::Stream;

/// How many times its map size an ink symbol is drawn in its box.
pub const SCALE: i64 = 4;

/// Every generator a theme file may name.
pub const GENERATORS: [Generator; 12] = [
    Generator { id: mountain::PEAK, version: mountain::VERSION, draw: Draw::Params(mountain::draw_peak) },
    Generator { id: mountain::RANGE, version: mountain::VERSION, draw: Draw::Params(mountain::draw_range) },
    Generator { id: hill::ID, version: hill::VERSION, draw: Draw::Params(hill::draw) },
    Generator { id: broad::MASSIF, version: broad::VERSION, draw: Draw::Params(broad::draw_massif) },
    Generator { id: broad::MOUND, version: broad::VERSION, draw: Draw::Params(broad::draw_mound) },
    Generator { id: tree::BROADLEAF, version: tree::VERSION, draw: Draw::Params(tree::draw_broadleaf) },
    Generator { id: tree::CONIFER, version: tree::VERSION, draw: Draw::Params(tree::draw_conifer) },
    Generator { id: settlement::ID, version: settlement::VERSION, draw: Draw::Params(settlement::draw) },
    Generator { id: landmark::ID, version: landmark::VERSION, draw: Draw::Params(landmark::draw) },
    Generator { id: compass::ID, version: compass::VERSION, draw: Draw::Params(compass::draw) },
    Generator { id: vale::ID, version: vale::VERSION, draw: Draw::Params(vale::draw) },
    Generator { id: wayside::ID, version: wayside::VERSION, draw: Draw::Params(wayside::draw) },
];

/// Checks `params` as `generator`'s parameters (their keys and ranges) without drawing.
pub fn check(generator: &Generator, params: &toml::Table) -> Result<(), Error> {
    match generator.id {
        mountain::PEAK => read::<mountain::Peak>(generator.id, params).map(drop),
        mountain::RANGE => read::<mountain::Range>(generator.id, params).map(drop),
        hill::ID => read::<hill::Params>(generator.id, params).map(drop),
        broad::MASSIF => read::<broad::Massif>(generator.id, params).map(drop),
        broad::MOUND => read::<broad::Mound>(generator.id, params).map(drop),
        tree::BROADLEAF => read::<tree::Broadleaf>(generator.id, params).map(drop),
        tree::CONIFER => read::<tree::Conifer>(generator.id, params).map(drop),
        settlement::ID => read::<settlement::Settlement>(generator.id, params).map(drop),
        landmark::ID => read::<landmark::Landmark>(generator.id, params).map(drop),
        compass::ID => read::<compass::Compass>(generator.id, params).map(drop),
        vale::ID => read::<vale::Vale>(generator.id, params).map(drop),
        wayside::ID => read::<wayside::Wayside>(generator.id, params).map(drop),
        other => Err(Error::Snapshot(format!("{other} is not an ink generator"))),
    }
}

/// Parameters that check their own ranges.
pub(crate) trait Checked {
    fn check(&self) -> Result<(), String>;
}

/// `params` read as `P` and checked, before anything is drawn.
pub(crate) fn read<P: DeserializeOwned + Checked>(id: &str, params: &toml::Table) -> Result<P, Error> {
    let p: P = toml::Value::Table(params.clone())
        .try_into()
        .map_err(|e: toml::de::Error| Error::Snapshot(format!("{id}: the parameters do not read: {}", e.message())))?;
    p.check().map_err(|what| Error::Snapshot(format!("{id}: the parameter `{what}` is out of range")))?;
    Ok(p)
}

/// The most a box's side may be, in quanta (64 map units).
pub const MAX_SIDE: i64 = 1 << 16;

/// What every ink symbol shares: the slot it fills (the theme's slot id, added by the theme),
/// its name (its symbols' ids are `<name>.<seed>`), its variant group, its box, where its base
/// lies from the top, and how far its footprint reaches above and below the base.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub name: String,
    #[serde(default)]
    pub group: Option<String>,
    pub size: [i64; 2],
    pub base_y: i64,
    pub footprint: i64,
}

impl Placed {
    pub(crate) fn check(&self, slot: &str) -> Result<(), String> {
        let [w, h] = self.size;
        let side = 1024..=MAX_SIDE;
        let named = ItemId::new(format!("{}.0", self.name)).is_ok() && self.group.as_ref().is_none_or(|g| ItemId::new(g.as_str()).is_ok());
        let checks = [
            (SlotId::new(slot).is_ok(), "slot"),
            (named, "name"),
            (side.contains(&w) && side.contains(&h) && w % SCALE == 0, "size"),
            ((h / 2..h).contains(&self.base_y), "base_y"),
            ((1..=h - self.base_y).contains(&self.footprint), "footprint"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => Ok(()),
        }
    }
}

/// What fills the walls of a building or a bridge, and whatever else of it stands in the light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Walls {
    /// The land's colour (`ground`), which a biome's shows through: what every drawing had before it could be said, so it is not
    /// written in a snapshot and theirs stay as they are.
    #[default]
    Ground,
    /// The look's paper (`paper`), as boulders and clustered houses have (D302): pale on any ground.
    Paper,
}

impl Walls {
    pub(crate) fn is_ground(&self) -> bool {
        *self == Walls::Ground
    }

    /// `parts` with the walls so filled. Nothing else changes: the same regions, lines and shade.
    pub(crate) fn fill(self, mut parts: Vec<(Role, PartKind, MultiPolygon)>) -> Vec<(Role, PartKind, MultiPolygon)> {
        if self == Walls::Paper {
            for (role, _, _) in parts.iter_mut().filter(|(role, kind, _)| (*role, *kind) == (Role::Ground, PartKind::Fill)) {
                *role = Role::Paper;
            }
        }
        parts
    }
}

/// The hand, checked, with its light from the upper left: every ink generator shades the face
/// right of a spur, a midline or (the crown's own) a crescent, which is away from the light only
/// for light from the upper left, so any other light is refused by name rather than drawn wrong.
pub(crate) fn upper_left(hand: &Hand) -> Result<(), String> {
    hand.check().map_err(|_| "hand".to_owned())?;
    if hand.light[0] < 0.0 && hand.light[1] < 0.0 { Ok(()) } else { Err("hand.light (ink symbols are shaded for light from the upper left only)".to_owned()) }
}

/// Whether `r` is a finite range from `lo` up to `hi`, low end first.
pub(crate) fn within(r: [f64; 2], lo: f64, hi: f64) -> bool {
    r.iter().all(|v| v.is_finite()) && lo <= r[0] && r[0] <= r[1] && r[1] <= hi
}

/// Whether `v` is finite and from `lo` to `hi`.
pub(crate) fn share(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}

/// Whether `r` is a count range from `lo` up to `hi`, low end first.
pub(crate) fn counts(r: [u32; 2], lo: u32, hi: u32) -> bool {
    lo <= r[0] && r[0] <= r[1] && r[1] <= hi
}

/// A generator's errors, named by its id and the seed.
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    pub id: &'static str,
    pub seed: Seed,
}

impl Ctx {
    pub(crate) fn hand(self, error: HandError) -> Error {
        Error::Hand { generator: self.id, seed: self.seed.0, error }
    }

    pub(crate) fn geom(self, error: GeomError) -> Error {
        Error::Geom { generator: self.id, seed: self.seed.0, error }
    }

    pub(crate) fn pack(self, error: PackError) -> Error {
        Error::Symbol { generator: self.id, seed: self.seed.0, error }
    }
}

/// A count from `r`, seeded: each from `r[0]` to `r[1]` alike.
pub(crate) fn pick(rng: &mut Stream, r: [u32; 2]) -> u32 {
    let span = u64::from(r[1].saturating_sub(r[0])) + 1;
    r[0] + (rng.next_u64() % span) as u32
}

/// `x` rounded to the grid, half to even. Parameters keep every value far inside `i64`; were the
/// fallback taken, the point would lie outside the box, which `Symbol::new` refuses.
pub(crate) fn grid(x: f64) -> i64 {
    to_grid(x).unwrap_or(-1)
}

pub(crate) fn at(x: f64, y: f64) -> GridPoint {
    GridPoint::new(grid(x), grid(y))
}

/// One piece of a drawing: the region it hides of the pieces behind it, and its layers, each a
/// role, a kind and a region.
pub(crate) struct Piece {
    pub body: MultiPolygon,
    pub layers: Vec<(Role, PartKind, MultiPolygon)>,
}

/// `pieces`, back to front, as one drawing: every layer of a piece less the bodies of the pieces
/// in front of it, then one part per role and kind of `order`, the union of that layer over every
/// piece, in `order`'s order. A layer whose role and kind `order` lacks is left out.
pub(crate) fn compose(cx: Ctx, pieces: Vec<Piece>, order: &[(Role, PartKind)]) -> Result<Vec<(Role, PartKind, MultiPolygon)>, Error> {
    let mut front = MultiPolygon::empty();
    let mut cut: Vec<Vec<(Role, PartKind, MultiPolygon)>> = Vec::with_capacity(pieces.len());
    for piece in pieces.into_iter().rev() {
        let mut layers = Vec::with_capacity(piece.layers.len());
        for (role, kind, region) in piece.layers {
            let region = if front.is_empty() { region } else { combine(&region, &front, BoolOp::Difference).map_err(|e| cx.hand(e))? };
            layers.push((role, kind, region));
        }
        cut.push(layers);
        if !piece.body.is_empty() {
            front = if front.is_empty() { piece.body } else { combine(&front, &piece.body, BoolOp::Union).map_err(|e| cx.hand(e))? };
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for &(role, kind) in order {
        let regions = cut.iter().flatten().filter(|(r, k, _)| *r == role && *k == kind).map(|(_, _, region)| region.clone());
        out.push((role, kind, union_all(regions).map_err(|e| cx.hand(e))?));
    }
    Ok(out)
}

/// The pen drawn once round each outer ring of `body`, from and back to its first point.
pub(crate) fn outline(cx: Ctx, hand: &Hand, rng: &mut Stream, body: &MultiPolygon) -> Result<MultiPolygon, Error> {
    let mut marks = Vec::new();
    for polygon in body.polygons() {
        let mut path = polygon.outer().points().to_vec();
        path.extend(path.first().copied());
        marks.push(pen_line(hand, rng, &path).map_err(|e| cx.hand(e))?);
    }
    union_all(marks).map_err(|e| cx.hand(e))
}

/// `hand` with its pen `times` as heavy.
pub(crate) fn weighted(hand: &Hand, times: f64) -> Hand {
    Hand { weight: hand.weight * times, ..hand.clone() }
}

/// What makes a symbol of `parts` (cut to its box; empty ones left out): its info, and its
/// footprint, a band from `feet[0]` to `feet[1]` across, `placed.footprint` above and below the
/// base, anchored where `anchor_x` meets the base.
pub(crate) struct Finish<'a> {
    pub slot: &'a str,
    pub placed: &'a Placed,
    pub view: fantasymapcraft_pack::View,
    pub feet: [i64; 2],
    pub anchor_x: i64,
}

pub(crate) fn finish(cx: Ctx, f: Finish<'_>, parts: Vec<(Role, PartKind, MultiPolygon)>) -> Result<Symbol, Error> {
    let p = f.placed;
    let size = GridPoint::new(p.size[0], p.size[1]);
    let (x0, x1) = (f.feet[0].clamp(0, p.size[0]), f.feet[1].clamp(0, p.size[0]));
    let (y0, y1) = ((p.base_y - p.footprint).max(0), (p.base_y + p.footprint).min(p.size[1]));
    let band = [GridPoint::new(x0, y0), GridPoint::new(x0, y1), GridPoint::new(x1, y1), GridPoint::new(x1, y0)];
    let footprint = Polygon::new(Ring::new(band, &Limits::default()).map_err(|e| cx.geom(e))?.with_winding(Winding::CounterClockwise), []);
    let anchor = GridPoint::new(f.anchor_x.clamp(x0, x1), p.base_y);
    let mut out = Vec::with_capacity(parts.len());
    for (role, kind, region) in parts {
        let region = clip(&region, size).map_err(|e| cx.hand(e))?;
        if !region.is_empty() {
            out.push(SymbolPart { role, kind, geometry: Geometry::Fill(region) });
        }
    }
    let info = SymbolInfo {
        id: ItemId::new(format!("{}.{}", p.name, cx.seed.0)).map_err(|e| cx.pack(e))?,
        mode: Mode::World,
        slot: SlotId::new(f.slot).map_err(|e| cx.pack(e))?,
        variant_group: p.group.as_ref().map(|g| ItemId::new(g.as_str())).transpose().map_err(|e| cx.pack(e))?,
        weight: 1,
        view: f.view,
        default_size: p.size[0] / SCALE,
    };
    Symbol::new(info, size, anchor, footprint, out).map_err(|e| cx.pack(e))
}
