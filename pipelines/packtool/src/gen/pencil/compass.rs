//! `pencil.compass`: the Pencil theme's compass rose, seen from above (plan 09 §5, "Compass
//! rose"): eight points, four long and four short, each split along its axis with the half away
//! from the light smudged; a double ring with gaps at the long points and ticks between them; an
//! N above the north point. Whatever view the theme's hand states, a rose is seen from above. Every point is drawn by hand: its length, width and turn each a little
//! off, so no two are the same.
//!
//! Parts: `ground` fill (the rose and its ring's disc, which hide what is behind), `shade` bands
//! (the shaded halves), `ink` shade (ticks), `ink` ink (outlines, rings, the N), and faint
//! construction lines through the centre ([`super`]'s table). Now and then (one in three) eight small points stand between the others. Now and then (one in three) the ring encloses the whole rose. The footprint is the ring's square; the anchor is the centre.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol, View};
use serde::{Deserialize, Serialize};

use super::super::ink::{Checked, Ctx, Finish, Placed, finish, grid, outline, within};
use super::place::circle;
use super::{CONSTRUCTION, ORDER, Piece, Touch, closed, compose, hand_err, params, smudge, stroke};
use crate::Error;
use crate::hand::ring::ring;
use crate::hand::{Hand, add, dot, mul, pt, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "pencil.compass";
/// The generator's version.
pub const VERSION: u32 = 1;

/// `pencil.compass`'s parameters (shares of the box's width unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub touch: Touch,
    /// The long points' length, from and to.
    pub long: [f64; 2],
    /// The short points' length, as a share of the long ones', from and to.
    pub short: [f64; 2],
    /// A point's half-width at its root, as a share of its length, from and to.
    pub width: [f64; 2],
    /// The outer ring's radius, as a share of the long points' length, from and to.
    pub ring: [f64; 2],
}

impl Checked for Params {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let margin = 3.0 * self.hand.weight;
        // The longest point or the ring inside the sides and the bottom; the N above the north
        // point (1.3 of its length up) inside the top.
        let reach = self.long[1] * w * self.ring[1].max(1.12) + margin;
        let below = h - self.placed.base_y as f64;
        let checks = [
            (within(self.long, 0.15, 0.4) && reach <= w / 2.0 && reach <= below && 1.3 * self.long[1] * w + margin <= self.placed.base_y as f64, "long"),
            (within(self.short, 0.3, 0.9), "short"),
            (within(self.width, 0.06, 0.3), "width"),
            (within(self.ring, 0.3, 1.1), "ring"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => {
                self.touch.check()?;
                // A rose is shaded from the hand's light like every pencil symbol.
                let light = &self.hand.light;
                if light[0] < 0.0 && light[1] < 0.0 { self.hand.check().map_err(|_| "hand".to_owned()) } else { Err("hand.light".to_owned()) }
            }
        }
    }
}

pub(super) fn draw(table: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    compass(&params::<Params>(ID, table)?, seed)
}

/// The rose of `seed` under `p`.
pub fn compass(p: &Params, seed: Seed) -> Result<Symbol, Error> {
    super::valid(ID, p)?;
    let cx = Ctx { id: ID, seed };
    let e = hand_err(cx);
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let w = p.placed.size[0] as f64;
    let c = [w / 2.0, p.placed.base_y as f64];
    let long = w * rng.range(p.long[0], p.long[1]);
    let short = long * rng.range(p.short[0], p.short[1]);
    let width = rng.range(p.width[0], p.width[1]);
    let radius = long * rng.range(p.ring[0], p.ring[1]);
    // Where a point is widest, along it: slim waisted points to broad diamonds.
    let waist = rng.range(0.08, 0.3);
    // Now and then (one rose in three) the ring encloses the whole rose instead.
    let radius = if rng.unit() < 1.0 / 3.0 { long * rng.range(1.02, 1.12) } else { radius };
    let light = hand.light().map_err(&e)?;
    let fine = Hand { weight: hand.weight * 0.7, ..hand.clone() };

    // The ring's disc hides what is behind the rose; the rings and ticks lie on it.
    let disc = closed(cx, &(0..48).map(|i| circle(c, radius + hand.weight, f64::from(i) / 48.0)).collect::<Vec<_>>())?;
    let gaps: Vec<[f64; 2]> =
        (0..4).map(|k| f64::from(k) * 0.25 + 0.125 - 0.03).map(|g| [g + rng.range(-0.01, 0.01), g + 0.06 + rng.range(-0.01, 0.01)]).collect();
    let centre = pt(c).map_err(&e)?;
    let mut rings = vec![ring(hand, &mut rng, centre, radius, &gaps).map_err(&e)?];
    let inner = radius * rng.range(0.86, 0.92);
    rings.push(ring(&fine, &mut rng, centre, inner, &[]).map_err(&e)?);
    let mut ticks = Vec::new();
    for k in 0..32 {
        let t = f64::from(k) / 32.0;
        if k % 4 != 0 {
            ticks.push(stroke(hand, &mut rng, circle(c, inner, t), circle(c, inner + (radius - inner) * 0.8, t), 0.4).map_err(&e)?);
        }
    }
    let mut pieces = vec![Piece {
        body: disc.clone(),
        layers: vec![
            ((Role::Ground, PartKind::Fill, 0), disc),
            ((Role::Ink, PartKind::Shade, 0), union_all(ticks).map_err(&e)?),
            ((Role::Ink, PartKind::Ink, 0), union_all(rings).map_err(&e)?),
        ],
    }];
    // The short points first (behind), then the long ones; north (up) is a quarter turn back.
    for (first, len) in [(1, short), (0, long)] {
        for k in (first..8).step_by(2) {
            let turn = f64::from(k) / 8.0 - 0.25 + rng.range(-0.004, 0.004);
            let (s, co) = canon_sin_cos(turn);
            let dir = [co, s];
            let side = [-s, co];
            let length = len * rng.range(0.95, 1.03);
            let half = length * width * rng.range(0.9, 1.1);
            let tip = add(c, mul(dir, length));
            let root = |sign: f64| add(add(c, mul(dir, length * waist)), mul(side, sign * half));
            let a = closed(cx, &[tip, root(1.0), c])?;
            let b = closed(cx, &[tip, c, root(-1.0)])?;
            // The half whose side faces away from the light is shaded.
            let (lit, dark) = if dot(side, light) > 0.0 { (a, b) } else { (b, a) };
            let body = union_all([lit, dark.clone()]).map_err(&e)?;
            let bands = smudge(hand, &mut rng, &p.touch, &dark).map_err(&e)?;
            let mut lines = vec![outline(cx, &fine, &mut rng, &body)?];
            lines.push(stroke(hand, &mut rng, c, tip, 0.5).map_err(&e)?);
            pieces.push(
                Piece {
                    body: body.clone(),
                    layers: vec![((Role::Ground, PartKind::Fill, 0), body), ((Role::Ink, PartKind::Ink, 0), union_all(lines).map_err(&e)?)],
                }
                .smudged(bands),
            );
        }
    }
    // Now and then (one rose in three) eight small points between the others.
    if rng.unit() < 1.0 / 3.0 {
        for k in 0..8 {
            let turn = (2.0 * f64::from(k) + 1.0) / 16.0 - 0.25 + rng.range(-0.004, 0.004);
            let (s, co) = canon_sin_cos(turn);
            let (dir, side) = ([co, s], [-s, co]);
            let length = long * rng.range(0.3, 0.42);
            let half = length * width * 0.8;
            let tip = add(c, mul(dir, length + radius * 0.2));
            let root = |sign: f64| add(add(c, mul(dir, length * 0.3)), mul(side, sign * half));
            let body = closed(cx, &[tip, root(1.0), c, root(-1.0)])?;
            let ink = outline(cx, &fine, &mut rng, &body)?;
            pieces.insert(1, Piece { body: body.clone(), layers: vec![((Role::Ground, PartKind::Fill, 0), body), ((Role::Ink, PartKind::Ink, 0), ink)] });
        }
    }
    // The N above the north point, three strokes.
    let n_h = long * 0.22;
    let n_w = n_h * 0.7;
    let ny = c[1] - long * 1.04 - 2.0 * hand.weight;
    let (l, r) = (c[0] - n_w / 2.0, c[0] + n_w / 2.0);
    let n_strokes = [[[l, ny], [l, ny - n_h]], [[l, ny - n_h], [r, ny]], [[r, ny], [r, ny - n_h]]];
    let mut n = Vec::new();
    for [a, b] in n_strokes {
        n.push(stroke(hand, &mut rng, a, b, 0.8).map_err(&e)?);
    }
    // Construction lines through the centre, north to south and east to west (Graphite shows
    // them faintly; Ink erases them).
    let span = radius.max(long) * 1.02;
    let faint = Hand { weight: hand.weight * 0.35, wobble: 0.0, taper: 0.05, ..hand.clone() };
    let mut guides = Vec::new();
    for (a, b) in [([c[0], c[1] - span], [c[0], c[1] + span]), ([c[0] - span, c[1]], [c[0] + span, c[1]])] {
        guides.push(crate::hand::pen::pen_line(&faint, &mut rng, &[pt(a).map_err(&e)?, pt(b).map_err(&e)?]).map_err(&e)?);
    }
    pieces.push(Piece {
        body: MultiPolygon::empty(),
        layers: vec![((Role::Ink, PartKind::Ink, 0), union_all(n).map_err(&e)?), (CONSTRUCTION, union_all(guides).map_err(&e)?)],
    });
    let parts = compose(cx, pieces, &ORDER)?;
    let reach = grid(radius.max(long) + hand.weight);
    let anchor = GridPoint::new(grid(c[0]), grid(c[1]));
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: View::TopDown, feet: [anchor.x - reach, anchor.x + reach], anchor_x: anchor.x }, parts)
}
