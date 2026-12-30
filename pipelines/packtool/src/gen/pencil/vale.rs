//! `pencil.vale`: the Pencil theme's drawings for valleys and farmland, by `shape.kind`: loose houses, bold hills, tents,
//! boulders, a ploughed field, an open broadleaf and a ring of low stones. The shapes are [`super::super::vale`]'s; this is the
//! pencil's way with them: a face away from the light is smudged, a roof is toned all over and ruled with strokes down its
//! slope, openings and a hill's stroke are pressed, and so is the foot of a dark face.
//!
//! Parts as [`super`]'s table, with `paper` (fill) for lit walls, canvas and stone, which stand out on a coloured ground, and
//! `forest` (fill) for leaves. The footprint is a band across the base from end to end; the anchor the middle of the box on
//! the base.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol, View};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, finish, grid};
use super::super::vale::{Figure, Nib, Shape, Tone, figures, room, span};
use super::place::fitted;
use super::{ACCENT, CONSTRUCTION, Key, ORDER, Piece, Touch, checked, compose, hand_err, params, press, restate, smudge};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "pencil.vale";
/// The generator's version.
pub const VERSION: u32 = 1;

/// The lit bodies and the leaves lie over the ground's fill and under every mark.
const BODIES: [Key; 3] = [(Role::Ground, PartKind::Fill, 0), (Role::Paper, PartKind::Fill, 0), (Role::Forest, PartKind::Fill, 0)];
const TEXTURE: Key = (Role::Ink, PartKind::Shade, 0);
const LINE: Key = (Role::Ink, PartKind::Ink, 0);

/// `pencil.vale`'s parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vale {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    pub shape: Shape,
}

impl Checked for Vale {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        checked(&self.hand, &self.touch)?;
        self.shape.check(&self.placed, &self.hand)
    }
}

pub(super) fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    vale(&params::<Vale>(ID, table)?, seed)
}

/// The drawing of `seed` under `p`.
pub fn vale(p: &Vale, seed: Seed) -> Result<Symbol, Error> {
    super::valid(ID, p)?;
    let cx = Ctx { id: ID, seed };
    let mut rng = Stream::new(ID, seed);
    let room = room(&p.shape, &p.placed, &mut rng);
    let figures = figures(&p.shape, room, &p.hand, seed, &mut rng).map_err(hand_err(cx))?;
    let feet = span(&figures, room);
    let pieces = figures.into_iter().map(|f| piece(cx, p, &mut rng, f)).collect::<Result<Vec<Piece>, Error>>()?;
    let order: Vec<Key> = BODIES.into_iter().chain(ORDER.into_iter().filter(|k| !BODIES.contains(k))).collect();
    let parts = p.shape.kind.lighter(compose(cx, pieces, &order)?).map_err(hand_err(cx))?;
    let view = if p.shape.kind.seen_from_above() { View::TopDown } else { p.hand.view };
    let anchor = if p.shape.kind.at_corner() { room.x0 } else { (room.x0 + room.x1) / 2.0 };
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view, feet: feet.map(grid), anchor_x: grid(anchor) }, parts)
}

/// `f` in pencil.
fn piece(cx: Ctx, p: &Vale, rng: &mut Stream, f: Figure) -> Result<Piece, Error> {
    let e = hand_err(cx);
    let hand = &Hand { step: p.hand.step * p.shape.kind.coarser(), ..p.hand.clone() };
    let mut layers: Vec<(Key, MultiPolygon)> = Vec::new();
    for (tone, region) in f.faces {
        match tone {
            Tone::Land => layers.push((BODIES[0], region)),
            Tone::Pale => layers.push((BODIES[1], region)),
            Tone::Leaf => layers.push((BODIES[2], region)),
            Tone::Black => layers.push((ACCENT, region)),
            Tone::Roof => {
                // Toned all over, twice, so that a roof is the darkest face of its house.
                layers.push((BODIES[1], region.clone()));
                layers.extend([1, 2].map(|k| ((Role::Shade, PartKind::Shade, k), region.clone())));
            }
            // Grey, as the pencil has no brown.
            Tone::Dry => layers.extend([1, 2].map(|k| ((Role::Shade, PartKind::Shade, k), region.clone()))),
            Tone::Round(depth) => layers.push(((Role::Shade, PartKind::Shade, depth), region)),
            Tone::Earth => layers.push(((Role::Shade, PartKind::Shade, 1), region)),
            Tone::Dark | Tone::LeafDark | Tone::Half => {
                // Each part of a face is smudged by itself, so that none is toned by its place among the others.
                for polygon in region.polygons() {
                    let part = MultiPolygon::new([polygon.clone()]);
                    let Some(b) = part.bounds() else { continue };
                    let touch = fitted(&p.touch, (b.max().x - b.min().x) as f64, (b.max().y - b.min().y) as f64);
                    let bands = smudge(hand, rng, &touch, &part).map_err(&e)?;
                    layers.extend((1u8..).zip(bands).map(|(k, band)| ((Role::Shade, PartKind::Shade, k), band)));
                }
            }
        }
    }
    let points = |path: &[V]| path.iter().map(|&q| pt(q)).collect::<Result<Vec<GridPoint>, _>>().map_err(&e);
    let (mut edges, mut texture) = (Vec::new(), Vec::new());
    for (k, l) in f.lines.iter().enumerate().filter(|(_, l)| l.nib != Nib::Serif) {
        let path = points(&l.path)?;
        let into = if matches!(l.nib, Nib::Texture | Nib::Tile) { &mut texture } else { &mut edges };
        into.push(pen_line(&nib(hand, l.nib, l.weight), rng, &path).map_err(&e)?);
        // The first line of a thing is its outline: now and then a second stroke beside part of it.
        if k == 0 && l.nib == Nib::Stroke {
            let again = restate(&Hand { weight: hand.weight * l.weight, ..hand.clone() }, rng, &p.touch, &path).map_err(&e)?;
            // One that would run past the box is left out rather than cut by it.
            let clear =
                |r: &MultiPolygon| r.bounds().is_some_and(|b| b.min().x > 0 && b.min().y > 0 && b.max().x < p.placed.size[0] && b.max().y < p.placed.size[1]);
            layers.extend(again.filter(clear).map(|r| (CONSTRUCTION, r)));
        }
    }
    if f.pressed.len() >= 2 {
        let light = Hand { weight: hand.weight * 0.36, ..hand.clone() };
        layers.push((ACCENT, press(&light, rng, &p.touch, &points(&f.pressed)?).map_err(&e)?));
    }
    layers.push((LINE, union_all(edges).map_err(&e)?));
    layers.push((TEXTURE, union_all(texture).map_err(&e)?));
    Ok(Piece { body: f.body.unwrap_or_else(MultiPolygon::empty), layers })
}

/// The pencil for a line: an edge steadier than the hand draws terrain, and blunt at its ends, for these are small things.
fn nib(hand: &Hand, nib: Nib, weight: f64) -> Hand {
    let small = Hand { weight: hand.weight * weight, step: hand.step / 2.0, ..hand.clone() };
    match nib {
        Nib::Edge => Hand { taper: 0.04, variation: hand.variation * 0.7, ..small },
        _ => small,
    }
}
