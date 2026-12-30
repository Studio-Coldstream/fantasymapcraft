//! `ink.settlement`: Parchment's settlements, from a hamlet of two or three houses to a walled
//! town, drawn side-on in the hand of the castle and the temple ([`super::landmark`]): from the
//! front and a little above, the light from the upper left.
//!
//! **A house** is a pale wall under a darker pitched roof: seen along its side (a roof of a ridge
//! shorter than its eaves) or at its gable end (a roof to a point), a seeded way. The wall's face
//! away from the light is the part right of its corner (a face, never a moved copy; N53), and a
//! gable roof's right slope is hatched; a door or a window is a dark tick on the lit part.
//!
//! **A cluster.** Houses stand in rows, the back rows a little higher on the page, and each house
//! hides those behind it, so a settlement reads as roofs rising behind roofs. Spires (the
//! landmark's roofed tower, narrow and tall: a church, a tall house) rise from the back rows. A
//! light pen line runs along the ground under the front row. With the `wall` chance, a low
//! battlemented wall with a gate runs across the front, round towers along it (the landmark's,
//! battlemented or roofed), the houses rising behind it.
//!
//! Every number is a seeded range; the theme's slots say how many houses, rows and spires make a
//! hamlet, a village, a town or a city. Now and then (N56) a house turns its gable to the front, a
//! roof is steeper, a back row holds a taller house.
//!
//! - `ground` (fill), or `paper` as `walls` says: walls and towers, as the landmarks' bodies; `settlement` (fill): roofs, the
//!   look's madder;
//! - `shade` (shade): the faces away from the light; `ink` (shade): hatching;
//! - `ink` (ink): outlines, doors and windows, the ground line.
//!
//! The anchor is the middle of the box on the base; the footprint a band across the cluster.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::landmark::{ROOF, Top, curtain, right_of, ring_of, tower};
use super::{Checked, Ctx, Finish, Piece, Placed, Walls, at, compose, counts, finish, grid, outline, pick, read, share, upper_left, weighted, within};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, combine, rect, region, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.settlement";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 5] = [
    (Role::Ground, PartKind::Fill),
    (Role::Settlement, PartKind::Fill),
    (Role::Shade, PartKind::Shade),
    (Role::Ink, PartKind::Shade),
    (Role::Ink, PartKind::Ink),
];

/// A house's wall height and its roof's height, as shares of its width, at most.
const TALLEST: [f64; 2] = [0.8, 0.6];
/// How much higher on the page each row back stands, as a share of the widest house.
const ROW_LIFT: f64 = 0.3;
/// How far up a walled town's houses stand behind the wall, as a share of the wall's height
/// (which is at most half the widest house).
const WALLED_RISE: f64 = 0.6;

/// `ink.settlement`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settlement {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many houses, from and to.
    pub houses: [u32; 2],
    /// How many rows they stand in (1 to 4).
    pub rows: u32,
    /// The cluster's width, as a share of the box's, from and to.
    pub spread: [f64; 2],
    /// A house's width, from and to.
    pub house: [f64; 2],
    /// How many spires rise from the back rows, from and to.
    pub spires: [u32; 2],
    /// A spire's height above its foot, as a share of the base's height in the box, from and to.
    pub spire: [f64; 2],
    /// The chance of a town wall across the front.
    pub wall: f64,
    /// How many round towers stand on the wall, from and to (2 to 4).
    pub towers: [u32; 2],
    /// What fills its walls.
    #[serde(default, skip_serializing_if = "Walls::is_ground")]
    pub walls: Walls,
}

impl Checked for Settlement {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, _] = self.placed.size.map(|s| s as f64);
        let base = self.placed.base_y as f64;
        let pen = self.hand.weight;
        let widest = self.house[1];
        let walled = if self.wall > 0.0 { widest * 0.5 * WALLED_RISE } else { 0.0 };
        let lift = ROW_LIFT * widest * f64::from(self.rows.saturating_sub(1)) + walled;
        // The cluster (its houses stand within it) and their eaves inside the sides; the tallest house
        // on the back row, and the tallest spire with its roof, inside the top.
        let checks = [
            (within(self.spread, 0.2, 1.0) && self.spread[1] * w / 2.0 + widest * 0.1 + pen <= w / 2.0, "spread"),
            (within(self.house, 512.0, w / 3.0) && lift + widest * (TALLEST[0] + TALLEST[1]) + pen <= base, "house"),
            (counts(self.houses, 1, 40), "houses"),
            ((1..=4).contains(&self.rows), "rows"),
            (counts(self.spires, 0, 4), "spires"),
            (within(self.spire, 0.1, 1.0) && lift + self.spire[1] * base + ROOF[0] * widest * 0.5 + pen <= base, "spire"),
            (share(self.wall, 0.0, 1.0), "wall"),
            (counts(self.towers, 2, 4), "towers"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => upper_left(&self.hand),
        }
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Settlement>(ID, params)?, seed)
}

/// What stands in the cluster: a house or a spire, its middle, its row and its width.
enum Kind {
    House,
    Spire,
}

/// The settlement of `seed` under `p`.
pub fn generate(p: &Settlement, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ID, seed };
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let [w, _] = p.placed.size.map(|s| s as f64);
    let base = p.placed.base_y as f64;
    let mid = w / 2.0;
    let half = rng.range(p.spread[0], p.spread[1]) * w / 2.0;
    let walled = rng.unit() < p.wall;
    let lift = ROW_LIFT * p.house[1];
    let last = p.rows.saturating_sub(1);
    // Behind a wall the houses stand on rising ground, half the wall's height up.
    let high = p.house[1] * rng.range(0.4, 0.5);
    let behind = if walled { high * WALLED_RISE } else { 0.0 };
    // Every house and spire: its row (0 at the back), its middle and its width. Houses are spread
    // along the cluster, each a seeded way from its even place.
    let mut stands: Vec<(u32, f64, f64, Kind)> = Vec::new();
    let n = pick(&mut rng, p.houses);
    for k in 0..n {
        let width = rng.range(p.house[0], p.house[1]);
        let row = (rng.next_u64() % u64::from(p.rows.max(1))) as u32;
        let even = (f64::from(k) + rng.range(0.1, 0.9)) / f64::from(n.max(1));
        let x = mid - half + width / 2.0 + (2.0 * half - width) * even;
        stands.push((row, x, width, Kind::House));
    }
    for _ in 0..pick(&mut rng, p.spires) {
        let width = rng.range(p.house[0], p.house[1]) * 0.5;
        let x = rng.range(mid - half * 0.7, mid + half * 0.7);
        stands.push((0, x, width, Kind::Spire));
    }
    // Back to front, and left to right within a row.
    stands.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut pieces = Vec::with_capacity(stands.len() + 6);
    for (row, x, width, kind) in stands {
        let foot = [x, base - behind - lift * f64::from(last - row.min(last))];
        pieces.push(match kind {
            Kind::House => house(cx, hand, &mut rng, foot, width)?,
            Kind::Spire => {
                let h = rng.range(p.spire[0], p.spire[1]) * base;
                tower(cx, hand, &mut rng, foot, width, h, Top::Roof)?
            }
        });
    }
    let (x0, x1) = (mid - half, mid + half);
    if walled {
        // A low battlemented wall across the front with its gate, round towers along it.
        pieces.push(curtain(cx, hand, &mut rng, [x0, x1], base, high)?);
        let n = pick(&mut rng, p.towers);
        let tw = p.house[1] * rng.range(0.5, 0.6);
        for k in 0..n {
            let along = f64::from(k) / f64::from(n.max(2) - 1);
            let tx = (x0 + tw / 2.0) + (x1 - x0 - tw) * along + rng.range(-0.03, 0.03) * (x1 - x0) * f64::from(u8::from(k > 0 && k + 1 < n));
            let top = if rng.unit() < 0.4 { Top::Roof } else { Top::Battlements };
            let th = high * rng.range(1.5, 1.8);
            pieces.push(tower(cx, hand, &mut rng, [tx, base], tw, th, top)?);
        }
    } else {
        // A light line along the ground under the front row.
        let path = ring_of(cx, &[[x0 - p.house[0] * 0.2, base], [x1 + p.house[0] * 0.2, base]])?;
        let line = pen_line(&weighted(hand, 0.5), &mut rng, &path).map_err(|e| cx.hand(e))?;
        pieces.push(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, line)] });
    }
    let parts = p.walls.fill(compose(cx, pieces, &ORDER)?);
    let reach = p.house[1] * 0.2;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [grid(x0 - reach), grid(x1 + reach)], anchor_x: grid(mid) }, parts)
}

/// One house standing on `foot` (its middle on its base), `width` wide (see the [module](self)
/// docs).
fn house(cx: Ctx, hand: &Hand, rng: &mut Stream, foot: V, width: f64) -> Result<Piece, Error> {
    let [x, base] = foot;
    // Now and then a house turns its gable end to the front: narrower, its roof to a point.
    let gable = rng.unit() < 0.3;
    let w = if gable { width * rng.range(0.6, 0.75) } else { width };
    let tall = width * rng.range(0.42, TALLEST[0]);
    let pitch = width * rng.range(0.3, TALLEST[1]);
    let top = base - tall;
    let (l, r) = (x - w / 2.0, x + w / 2.0);
    let walls = rect(at(l, top), at(r, base)).map_err(|e| cx.hand(e))?;
    let eave = w * rng.range(0.04, 0.09);
    let roof_points: Vec<V> = if gable {
        vec![[l - eave, top], [x + rng.range(-0.04, 0.04) * w, top - pitch], [r + eave, top]]
    } else {
        let ridge = w * rng.range(0.12, 0.25);
        vec![[l - eave, top], [l + ridge, top - pitch], [r - ridge, top - pitch], [r + eave, top]]
    };
    let roof = region(&[ring_of(cx, &roof_points)?]).map_err(|e| cx.hand(e))?;
    // The wall's face away from the light: right of its corner.
    let corner = if gable { x + w * rng.range(0.05, 0.2) } else { r - w * rng.range(0.18, 0.3) };
    let face = right_of(cx, &walls, corner)?;
    let mut hatching = MultiPolygon::empty();
    if gable {
        let slope = ring_of(cx, &[roof_points[1], roof_points[2]])?;
        let strokes = hatch(hand, rng, &slope, [-0.5, 1.0], [pitch * 0.25, pitch * 0.5]).map_err(|e| cx.hand(e))?;
        hatching = combine(&strokes.region, &right_of(cx, &roof, roof_points[1][0])?, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    }
    // A door or a window, a dark tick on the lit part.
    let (dw, dh) = (w * 0.09, tall * rng.range(0.3, 0.45));
    let dx = rng.range(l + w * 0.15, corner - w * 0.15).max(l + dw);
    let tick = rect(at(dx - dw / 2.0, base - dh), at(dx + dw / 2.0, base)).map_err(|e| cx.hand(e))?;
    let body = combine(&walls, &roof, BoolOp::Union).map_err(|e| cx.hand(e))?;
    let lines = union_all([outline(cx, &weighted(hand, 0.8), rng, &walls)?, outline(cx, &weighted(hand, 0.8), rng, &roof)?, tick]).map_err(|e| cx.hand(e))?;
    Ok(Piece {
        body,
        layers: vec![
            (Role::Ground, PartKind::Fill, walls),
            (Role::Settlement, PartKind::Fill, roof),
            (Role::Shade, PartKind::Shade, face),
            (Role::Ink, PartKind::Shade, hatching),
            (Role::Ink, PartKind::Ink, lines),
        ],
    })
}
