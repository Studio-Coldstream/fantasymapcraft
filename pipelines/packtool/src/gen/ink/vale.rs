//! `ink.vale`: Parchment's drawings for valleys and farmland, by `shape.kind`: loose houses, bold hills, tents, boulders, a
//! ploughed field, an open broadleaf and a ring of low stones. The shapes are [`super::super::vale`]'s; this is the ink hand's
//! way with them.
//!
//! - `ground` (fill): the land under a bold hill's arc; `paper` (fill): lit walls, canvas and stone, pale so that they stand
//!   out on a coloured ground as well as on bare land; `settlement` (fill): roofs; `forest` (fill): leaves;
//! - `shade` (fill): leaves gone brown; `shade` (shade): the faces away from the light and the turned earth of a field; `forest_shade` (shade): the crescents of
//!   a clump; `ink` (shade): texture;
//! - `ink` (ink): outlines, openings, a hill's brush stroke, furrows, trunk and boughs.
//!
//! The footprint is a band across the base from end to end; the anchor the middle of the box on the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol, View};
use serde::{Deserialize, Serialize};

use super::super::vale::{Figure, Nib, Shape, Tone, figures, room, span};
use super::{Checked, Ctx, Finish, Piece, Placed, compose, finish, grid, read, upper_left};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.vale";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 9] = [
    (Role::Ground, PartKind::Fill),
    (Role::Paper, PartKind::Fill),
    (Role::Settlement, PartKind::Fill),
    (Role::Forest, PartKind::Fill),
    (Role::Shade, PartKind::Fill),
    (Role::Shade, PartKind::Shade),
    (Role::ForestShade, PartKind::Shade),
    (Role::Ink, PartKind::Shade),
    (Role::Ink, PartKind::Ink),
];

/// `ink.vale`'s parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vale {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub shape: Shape,
}

impl Checked for Vale {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        upper_left(&self.hand)?;
        self.shape.check(&self.placed, &self.hand)
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Vale>(ID, params)?, seed)
}

/// The drawing of `seed` under `p`, which is checked first: anyone may build one, not only a checked theme file.
pub fn generate(p: &Vale, seed: Seed) -> Result<Symbol, Error> {
    p.check().map_err(|what| Error::Snapshot(format!("{ID}: the parameter `{what}` is out of range")))?;
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let room = room(&p.shape, &p.placed, &mut rng);
    let hand = Hand { step: p.hand.step * p.shape.kind.coarser(), ..p.hand.clone() };
    let figures = figures(&p.shape, room, &hand, seed, &mut rng).map_err(|e| cx.hand(e))?;
    let feet = span(&figures, room);
    let pieces = figures.into_iter().map(|f| piece(cx, &hand, &mut rng, f)).collect::<Result<Vec<Piece>, Error>>()?;
    let parts = p.shape.kind.lighter(compose(cx, pieces, &ORDER)?).map_err(|e| cx.hand(e))?;
    let view = if p.shape.kind.seen_from_above() { View::TopDown } else { p.hand.view };
    let anchor = if p.shape.kind.at_corner() { room.x0 } else { (room.x0 + room.x1) / 2.0 };
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view, feet: feet.map(grid), anchor_x: grid(anchor) }, parts)
}

/// `f` in ink.
fn piece(cx: Ctx, hand: &Hand, rng: &mut Stream, f: Figure) -> Result<Piece, Error> {
    let mut layers: Vec<(Role, PartKind, MultiPolygon)> = f
        .faces
        .into_iter()
        .filter_map(|(tone, region)| {
            let (role, kind) = match tone {
                Tone::Land => (Role::Ground, PartKind::Fill),
                Tone::Pale => (Role::Paper, PartKind::Fill),
                Tone::Roof => (Role::Settlement, PartKind::Fill),
                Tone::Leaf => (Role::Forest, PartKind::Fill),
                Tone::Dark | Tone::Earth | Tone::Round(1) => (Role::Shade, PartKind::Shade),
                // One flat wash; its depth is hatched.
                Tone::Round(_) => return None,
                Tone::LeafDark => (Role::ForestShade, PartKind::Shade),
                Tone::Black => (Role::Ink, PartKind::Ink),
                Tone::Dry => (Role::Shade, PartKind::Fill),
                Tone::Half => (Role::Ink, PartKind::Shade),
            };
            Some((role, kind, region))
        })
        .collect();
    let (mut edges, mut texture) = (Vec::new(), Vec::new());
    for l in f.lines {
        let into = match l.nib {
            Nib::Tile => continue,
            Nib::Texture => &mut texture,
            Nib::Edge | Nib::Stroke | Nib::Serif => &mut edges,
        };
        let path = l.path.iter().map(|&q| pt(q)).collect::<Result<Vec<GridPoint>, _>>().map_err(|e| cx.hand(e))?;
        into.push(pen_line(&nib(hand, l.nib, l.weight), rng, &path).map_err(|e| cx.hand(e))?);
    }
    layers.push((Role::Ink, PartKind::Ink, union_all(edges).map_err(|e| cx.hand(e))?));
    layers.push((Role::Ink, PartKind::Shade, union_all(texture).map_err(|e| cx.hand(e))?));
    Ok(Piece { body: f.body.unwrap_or_else(MultiPolygon::empty), layers })
}

/// The pen for a line: an edge steadier than the hand draws terrain, and blunt at its ends, for these are small things.
fn nib(hand: &Hand, nib: Nib, weight: f64) -> Hand {
    let small = Hand { weight: hand.weight * weight, step: hand.step / 2.0, wobble: hand.wobble * 0.5, ..hand.clone() };
    match nib {
        Nib::Edge | Nib::Serif => Hand { taper: 0.03, variation: hand.variation * 0.6, ..small },
        _ => small,
    }
}
