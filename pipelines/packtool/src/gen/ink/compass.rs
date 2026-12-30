//! `ink.compass`: Parchment's compass roses, the map's finishing touch, seen from above.
//!
//! **Points.** A rose has 8, 16 or 32 points round its middle: the four cardinal ones longest,
//! each lesser order (between them) a seeded share of the order above, the north point a little
//! longer still. Every point is a long kite from the middle to its tip, its sides running in to
//! the middle along the lines halfway to its neighbours (the 45° diagonals, for the cardinal
//! points), so all the points meet at one sharp middle where their split lines cross (D143's
//! follow-up, N88). Points are drawn from the shortest order to the longest, each hiding those
//! behind it, their direction and length moved a hair by the hand.
//!
//! **Faces, by convention** (D143). A point is a ridge split along its axis into two faces: the
//! face on its clockwise side is dark (ink), the other light (the paper's tone), for every point
//! alike. So north is dark on its east, south on its west, east on its south and west on its
//! north: opposite points' dark faces lie diagonally across the middle, and the rose looks the
//! same turned half round. A compass rose is a convention, not a lit object: the hand's light
//! does not move its faces (they are still faces, never a moved copy; N53).
//!
//! **Rings** (none to three, pen lines round the middle, the first at a seeded share of the north
//! point): with two or more, the band between the first two is filled in the paper's tone and,
//! with `ticks`, marked by short strokes. With the `fleur` chance a fleur-de-lis stands beyond the
//! north point and, with the `accent` chance, the north point's light (west) face is the settlement madder:
//! the ornate rose's marks of north. Now and then (N56) a rose has one ring fewer than its most.
//!
//! - `paper` (fill): the light faces, the ring band; `settlement` (fill): the north accent, the fleur;
//! - `ink` (shade): the dark faces; `ink` (ink): outlines, rings, ticks.
//!
//! The anchor is the rose's middle (its box's centre); the footprint a band across it.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_geom::{BoolOp, MultiPolygon};
use fantasymapcraft_pack::{PartKind, Role, Symbol};
use serde::{Deserialize, Serialize};

use super::{Checked, Ctx, Finish, Piece, Placed, compose, counts, finish, grid, outline, pick, read, share, weighted, within};
use crate::Error;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, V, add, combine, mul, pt, region, union_all};
use crate::rng::Stream;

/// The generator's id.
pub const ID: &str = "ink.compass";
/// The generator's version: what it draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

const ORDER: [(Role, PartKind); 4] =
    [(Role::Paper, PartKind::Fill), (Role::Settlement, PartKind::Fill), (Role::Ink, PartKind::Shade), (Role::Ink, PartKind::Ink)];

/// How much longer the north point is than the other cardinal ones.
const NORTH: f64 = 1.08;
/// How far past the north point's tip the fleur reaches, as a share of the north point.
const FLEUR: f64 = 0.24;
/// How much wider each further ring is than the one inside it, as a share of the first.
const RING_STEP: f64 = 0.1;

/// `ink.compass`'s parameters (quanta of the box unless said).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compass {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// How many points: 8, 16 or 32.
    pub points: u32,
    /// The cardinal points' length, as a share of half the box's width, from and to.
    pub radius: [f64; 2],
    /// Each lesser order's length, as a share of the order above, from and to.
    pub ratio: [f64; 2],
    /// A point's half-width at the middle, as a share of its length, from and to.
    pub width: [f64; 2],
    /// How many rings, from and to (0 to 3).
    pub rings: [u32; 2],
    /// The first ring's radius, as a share of a cardinal point's length, from and to.
    pub ring: [f64; 2],
    /// How many ticks mark the band between the first two rings (0, or 8 to 96).
    pub ticks: u32,
    /// The chance of a fleur-de-lis beyond the north point.
    pub fleur: f64,
    /// The chance that the north point's light (west) face is the madder.
    pub accent: f64,
}

impl Checked for Compass {
    fn check(&self) -> Result<(), String> {
        self.placed.check(&self.slot)?;
        let [w, h] = self.placed.size.map(|s| s as f64);
        let pen = self.hand.weight;
        let half = w / 2.0;
        // The north point (and its fleur) inside the top, every other point and ring inside the
        // sides, the middle at the box's centre.
        let reach = self.radius[1] * half;
        let up = reach * NORTH * if self.fleur > 0.0 { 1.0 + FLEUR } else { 1.0 };
        let widest = self.ring[1] * (1.0 + RING_STEP * f64::from(self.rings[1].saturating_sub(1)));
        let checks = [
            (w == h && 2 * self.placed.base_y == self.placed.size[1], "size"),
            (matches!(self.points, 8 | 16 | 32), "points"),
            (within(self.radius, 0.3, 1.0) && reach + pen <= half && up + pen <= h / 2.0, "radius"),
            (within(self.ratio, 0.3, 0.95), "ratio"),
            (within(self.width, 0.05, 0.3), "width"),
            (counts(self.rings, 0, 3), "rings"),
            (within(self.ring, 0.2, 1.0) && widest <= 1.0, "ring"),
            (self.ticks == 0 || (8..=96).contains(&self.ticks), "ticks"),
            (share(self.fleur, 0.0, 1.0), "fleur"),
            (share(self.accent, 0.0, 1.0), "accent"),
        ];
        match checks.into_iter().find(|(ok, _)| !ok) {
            Some((_, what)) => Err(what.to_owned()),
            None => self.hand.check().map_err(|_| "hand".to_owned()),
        }
    }
}

pub(super) fn draw(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    generate(&read::<Compass>(ID, params)?, seed)
}

/// The direction `turn` turns clockwise from north, on the page (`y` down).
fn heading(turn: f64) -> V {
    let (s, c) = canon_sin_cos(turn);
    [s, -c]
}

/// The compass rose of `seed` under `p`.
pub fn generate(p: &Compass, seed: Seed) -> Result<Symbol, Error> {
    let cx = Ctx { id: ID, seed };
    let hand = &p.hand;
    let mut rng = Stream::new(ID, seed);
    let [w, _] = p.placed.size.map(|s| s as f64);
    let c = [w / 2.0, p.placed.base_y as f64];
    let long = rng.range(p.radius[0], p.radius[1]) * w / 2.0;
    let ratios = [rng.range(p.ratio[0], p.ratio[1]), rng.range(p.ratio[0], p.ratio[1]), rng.range(p.ratio[0], p.ratio[1])];
    let width = rng.range(p.width[0], p.width[1]);
    let rings = pick(&mut rng, p.rings);
    let first = rng.range(p.ring[0], p.ring[1]) * long;
    let fleur = rng.unit() < p.fleur;
    let accent = rng.unit() < p.accent;
    let ring = |cx: Ctx, rng: &mut Stream, r: f64, weight: f64| -> Result<MultiPolygon, Error> {
        let mut path = (0..=96).map(|k| pt(add(c, mul(heading(f64::from(k) / 96.0), r)))).collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))?;
        path.dedup();
        pen_line(&weighted(hand, weight), rng, &path).map_err(|e| cx.hand(e))
    };

    let mut pieces = Vec::new();
    // The rings behind the points; with two or more, the band between the first two filled and
    // ticked.
    let radii: Vec<f64> = (0..rings).map(|i| first * (1.0 + RING_STEP * f64::from(i))).collect();
    if let [inner, outer, ..] = radii[..] {
        let disc = |r: f64| -> Result<MultiPolygon, Error> {
            let points = (0..96).map(|k| pt(add(c, mul(heading(f64::from(k) / 96.0), r)))).collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))?;
            region(&[points]).map_err(|e| cx.hand(e))
        };
        let band = combine(&disc(outer)?, &disc(inner)?, BoolOp::Difference).map_err(|e| cx.hand(e))?;
        let mut ticks = Vec::new();
        for k in 0..p.ticks {
            let d = heading(f64::from(k) / f64::from(p.ticks));
            let reach = if k % 4 == 0 { 1.0 } else { 0.55 };
            let path = [pt(add(c, mul(d, inner))), pt(add(c, mul(d, inner + (outer - inner) * reach)))];
            let path = path.into_iter().collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))?;
            ticks.push(pen_line(&Hand { taper: 0.1, ..weighted(hand, 0.35) }, &mut rng, &path).map_err(|e| cx.hand(e))?);
        }
        pieces.push(Piece {
            body: MultiPolygon::empty(),
            layers: vec![(Role::Paper, PartKind::Fill, band), (Role::Ink, PartKind::Ink, union_all(ticks).map_err(|e| cx.hand(e))?)],
        });
    }
    for &r in &radii {
        let line = ring(cx, &mut rng, r, 0.55)?;
        pieces.push(Piece { body: MultiPolygon::empty(), layers: vec![(Role::Ink, PartKind::Ink, line)] });
    }

    // The points, shortest order first.
    let n = p.points;
    // A point's order: 0 for the cardinal ones, 1 between them, and so on.
    let order = |k: u32| -> usize {
        let (mut level, mut step) = (0, n / 4);
        while step > 1 && !k.is_multiple_of(step) {
            level += 1;
            step /= 2;
        }
        level
    };
    let mut ks: Vec<u32> = (0..n).collect();
    ks.sort_by_key(|&k| std::cmp::Reverse(order(k)));
    for k in ks {
        let level = order(k);
        let mut len = long * ratios.iter().take(level).product::<f64>() * rng.range(0.98, 1.02);
        if k == 0 {
            len *= NORTH;
        }
        let turn = f64::from(k) / f64::from(n);
        let u = heading(turn + rng.range(-0.002, 0.002));
        let tip = add(c, mul(u, len));
        // The point's sides run in from its shoulders to the middle along the lines halfway to
        // the neighbouring points of its order or above (the diagonals, for the cardinal ones),
        // so every point meets the others at one sharp middle. A shoulder stands far enough out
        // that a cardinal point is `width` of its length wide each side; an order's shoulders
        // all stand alike, so neighbours meet on their shared line.
        let half_way = 1.0 / (8.0 * f64::from(1u32 << level));
        let shoulder = width * std::f64::consts::SQRT_2 * long * ratios.iter().take(level).product::<f64>();
        let (l, r) = (add(c, mul(heading(turn - half_way), shoulder)), add(c, mul(heading(turn + half_way), shoulder)));
        let tri = |a: V, b: V, d: V| -> Result<MultiPolygon, Error> {
            region(&[[a, b, d].iter().map(|&q| pt(q)).collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))?]).map_err(|e| cx.hand(e))
        };
        let (west, east) = (tri(c, l, tip)?, tri(c, tip, r)?);
        let body = combine(&west, &east, BoolOp::Union).map_err(|e| cx.hand(e))?;
        // The half on the point's clockwise side is dark, the other light, whatever the hand's
        // light (`west` is the anticlockwise half: west for north).
        let (lit, dark) = (west, east);
        let lit_role = if k == 0 && accent { Role::Settlement } else { Role::Paper };
        let ink = outline(cx, &weighted(hand, if level == 0 { 0.55 } else { 0.4 }), &mut rng, &body)?;
        pieces.push(Piece { body, layers: vec![(lit_role, PartKind::Fill, lit), (Role::Ink, PartKind::Shade, dark), (Role::Ink, PartKind::Ink, ink)] });
    }
    if fleur {
        pieces.push(fleur_de_lis(cx, hand, &mut rng, c, long * NORTH)?);
    }
    let parts = compose(cx, pieces, &ORDER)?;
    let reach = long.max(radii.last().copied().unwrap_or(0.0)) + hand.weight;
    finish(cx, Finish { slot: &p.slot, placed: &p.placed, view: hand.view, feet: [grid(c[0] - reach), grid(c[0] + reach)], anchor_x: grid(c[0]) }, parts)
}

/// A fleur-de-lis beyond the north point's tip (`north` from the middle `c`): a tall middle petal,
/// two curling side petals and a band across their feet, in the madder.
fn fleur_de_lis(cx: Ctx, hand: &Hand, rng: &mut Stream, c: V, north: f64) -> Result<Piece, Error> {
    let s = north * FLEUR;
    let foot = [c[0], c[1] - north - s * 0.08];
    let at = |x: f64, y: f64| [foot[0] + x * s, foot[1] - y * s];
    let shape = |points: &[V]| -> Result<MultiPolygon, Error> {
        region(&[points.iter().map(|&q| pt(q)).collect::<Result<Vec<_>, _>>().map_err(|e| cx.hand(e))?]).map_err(|e| cx.hand(e))
    };
    let lean = rng.range(-0.03, 0.03);
    let middle = shape(&[at(0.0, 0.1), at(0.17, 0.55), at(lean, 1.0), at(-0.17, 0.55)])?;
    let curl = rng.range(0.0, 0.08);
    let right = shape(&[at(0.06, 0.2), at(0.42, 0.42 + curl), at(0.5, 0.72 + curl), at(0.36, 0.52), at(0.12, 0.38)])?;
    let left = shape(&[at(-0.06, 0.2), at(-0.12, 0.38), at(-0.36, 0.52), at(-0.5, 0.72 + curl), at(-0.42, 0.42 + curl)])?;
    let band = shape(&[at(-0.24, 0.12), at(0.24, 0.12), at(0.24, 0.24), at(-0.24, 0.24)])?;
    let body = union_all([middle, right, left, band]).map_err(|e| cx.hand(e))?;
    let ink = outline(cx, &weighted(hand, 0.45), rng, &body)?;
    Ok(Piece { body: body.clone(), layers: vec![(Role::Settlement, PartKind::Fill, body), (Role::Ink, PartKind::Ink, ink)] })
}
