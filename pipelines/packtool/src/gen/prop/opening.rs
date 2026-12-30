//! Stone and Timber's six openings (R4 B2), seen from above, each set in a wall that runs across
//! its box (along `x`) through its middle: the anchor is the middle of the wall at the middle of
//! the opening, and a map sets an opening by its anchor and turns it with its wall. Lengths are
//! cells (see [`super`] for how pieces become a symbol).
//!
//! They differ by **shape, not colour alone** (05-themes §4.3, N-S-30): each reads in grey.
//!
//! - `opening.door` (one leaf) and its double (two): its jambs in `door`, the wall's charcoal; a
//!   stone threshold; each leaf a plank board in `wood`, thinner than the wall, with its iron
//!   straps and a handle, shut in line with the wall or now and then standing ajar, swung about
//!   its hinge into the room on one side.
//! - `opening.secret`: no gap at all. The wall runs on through it as a slab in `door`, its two
//!   seams light (`wall_cap`) across it, and a game master's mark beside it on the floor: an
//!   **S** in `accent`. Now and then the slab stands a little open, turned on its middle.
//! - `opening.window`: jambs, and between them a pale pane (`wall_cap`) along the middle of the
//!   wall, its mullions across, over a stone sill that stands out into the room.
//! - `opening.arch`: an open way between two stone piers that stand out from both faces of the
//!   wall, with the arch's two edges overhead, thin stone bands, and the floor between them.
//! - `opening.portcullis`: jambs with their grooves, and between them a row of iron bars along
//!   the middle of the wall, a crossbar through them.
//!
//! An opening is flat on its wall's line and casts no shadow: the wall's own shadow (the theme's
//! wall shadow preset) falls past it. Each generator's check holds its reach inside the box
//! along the wall and across it, with the pen; a door's leaves at every corner and every turn
//! from shut to their widest swing, the extremes between included.

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{ItemId, Role, SlotId, Symbol, View};
use serde::{Deserialize, Serialize};

use super::{CELL, Piece, Placed, Shade, cells, centre, draw, ellipse, pick, place, rectangle, segment, share, solid, span, start, within};
use crate::Error;
use crate::generators::ink::{Checked, read};
use crate::hand::{Hand, V, add, mul, rotate};

pub const DOOR: &str = "opening.door";
pub const SECRET: &str = "opening.secret";
pub const WINDOW: &str = "opening.window";
pub const ARCH: &str = "opening.arch";
pub const PORTCULLIS: &str = "opening.portcullis";

/// The checks every opening shares: its slot and box (whole cells), a hand seen from above, and
/// its art, `along` the wall and `across` it from the anchor (cells), with the pen inside the box.
fn fits(slot: &str, placed: &Placed, hand: &Hand, along: f64, across: f64) -> Result<(), String> {
    let cells = |q: i64| q > 0 && q % (1024 * super::SCALE) == 0 && q <= super::super::ink::MAX_SIDE;
    if SlotId::new(slot).is_err() {
        return Err("slot".into());
    }
    if ItemId::new(format!("{}.0", placed.name)).is_err() {
        return Err("placed.name".into());
    }
    if !(cells(placed.size[0]) && cells(placed.size[1])) {
        return Err("placed.size".into());
    }
    hand.check().map_err(|_| "hand".to_owned())?;
    if hand.view != View::TopDown {
        return Err("hand.view (openings are drawn from above only: `top_down`)".into());
    }
    let pen = 2.0 * (hand.weight + hand.wobble);
    let ok = |reach: f64, side: i64| reach.is_finite() && reach > 0.0 && reach * CELL + pen <= side as f64 / 2.0;
    if !(ok(along, placed.size[0]) && ok(across, placed.size[1])) {
        return Err("reach (the opening or the pen could pass the box)".into());
    }
    Ok(())
}

/// The jambs either side of a gap `g` wide, each `j` along the wall and `t` across it, in `role`.
fn jambs(c: V, g: f64, j: f64, t: f64, role: Role) -> [Piece; 2] {
    [-1.0, 1.0].map(|s| Piece::new(rectangle(add(c, [s * (g + j) / 2.0, 0.0]), j, t, 0.0), role, 0.0, Shade::Flat))
}

/// `prop.door`'s parameters, a door of one leaf or two (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    /// The wall's thickness.
    pub wall: f64,
    /// The gap between the jambs, and each jamb's length along the wall.
    pub gap: [f64; 2],
    pub jamb: [f64; 2],
    /// How many leaves (1 or 2).
    pub leaves: u32,
    /// A leaf's thickness, as a share of the wall's.
    pub leaf: [f64; 2],
    /// The chance that a leaf stands ajar, and how far it is swung (turns, at most a fifth).
    pub ajar: f64,
    pub swing: [f64; 2],
}

impl Checked for Door {
    fn check(&self) -> Result<(), String> {
        let p = self;
        let checks = [
            (share(p.wall, 0.1, 0.6), "wall"),
            (within(p.gap, 0.4, 3.0), "gap"),
            (within(p.jamb, 0.05, 0.4), "jamb"),
            ((1..=2).contains(&p.leaves), "leaves"),
            (within(p.leaf, 0.15, 0.9), "leaf"),
            (share(p.ajar, 0.0, 1.0), "ajar"),
            (within(p.swing, 0.0, 0.2), "swing"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        let (along, across) = leaf_reach(p.gap[1], p.leaves, p.leaf[1] * p.wall, p.swing[1]);
        fits(&p.slot, &p.placed, &p.hand, (p.gap[1] / 2.0 + p.jamb[1]).max(along), across.max(0.55 * p.wall))
    }
}

/// How far a door's leaves reach from its anchor, along the wall and across it (cells): each
/// corner of a leaf (`gap / leaves` long, `thick` thick) at every turn it may stand at, from shut
/// to `swing`, its extremes between them included. The leaves mirror one another, so one is
/// enough: the left leaf, hinged at its corner on the side it swings to.
fn leaf_reach(gap: f64, leaves: u32, thick: f64, swing: f64) -> (f64, f64) {
    let length = gap / f64::from(leaves);
    let hinge = [-gap / 2.0, thick / 2.0];
    // The most `dot(u(t), w)` takes for a unit vector `u(t)` turned `t` from x, `t` from 0 to
    // `swing` (under half a turn): `w`'s length when its own direction lies between, else the
    // larger end.
    let most = |w: V| {
        let (lo, hi) = (rotate([1.0, 0.0], 0.0), rotate([1.0, 0.0], swing));
        let cross = |a: V, b: V| a[0] * b[1] - a[1] * b[0];
        let ends = (lo[0] * w[0] + lo[1] * w[1]).max(hi[0] * w[0] + hi[1] * w[1]);
        if cross(lo, w) >= 0.0 && cross(w, hi) >= 0.0 { (w[0] * w[0] + w[1] * w[1]).sqrt().max(ends) } else { ends }
    };
    let (mut along, mut across) = (0.0f64, 0.0f64);
    for x in [0.0, length] {
        for y in [0.0, thick] {
            // The corner (x, −y) from the hinge, turned by t: its x is dot(u, (x, y)) and its y
            // dot(u, (−y, x)); each way, its largest and (negated) its smallest.
            let (wx, wy) = ([x, y], [-y, x]);
            along = along.max(hinge[0] + most(wx)).max(-(hinge[0] - most(mul(wx, -1.0))));
            across = across.max(hinge[1] + most(wy)).max(-(hinge[1] - most(mul(wy, -1.0))));
        }
    }
    (along, across)
}

pub(super) fn draw_door(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Door>(DOOR, params)?;
    let (cx, mut rng) = start(DOOR, seed);
    let c = centre(&p.placed);
    let (g, j, t) = (cells(&mut rng, p.gap), cells(&mut rng, p.jamb), p.wall * CELL);
    let d = rng.range(p.leaf[0], p.leaf[1]) * t;
    // The room is on one side: the way the leaves swing.
    let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    let mut pieces = vec![Piece::new(rectangle(c, g, 0.6 * t, 0.0), Role::Stone, 0.0, Shade::Flat)];
    pieces.extend(jambs(c, g, j, 1.06 * t, Role::Door));
    let length = g / f64::from(p.leaves);
    for k in 0..p.leaves {
        // A leaf hangs from the jamb at its own end; a double door's meet in the middle.
        let from = if k == 0 { -1.0 } else { 1.0 };
        let hinge = add(c, [from * g / 2.0, side * d / 2.0]);
        let turn = if rng.unit() < p.ajar { -from * side * rng.range(p.swing[0], p.swing[1]) } else { 0.0 };
        let local = |x: f64, y: f64| add(hinge, rotate([-from * x, -side * y], turn));
        let corners = vec![local(0.0, 0.0), local(length - 0.01 * CELL, 0.0), local(length - 0.01 * CELL, d), local(0.0, d)];
        let mut leaf = Piece::new(corners, Role::Wood, 0.0, Shade::Flat).of("leaf");
        let boards = 2 + (rng.next_u64() % 3) as u32;
        for b in 1..boards {
            let y = d * f64::from(b) / f64::from(boards);
            leaf.lines.push(vec![local(0.02 * CELL, y), local(length - 0.03 * CELL, y)]);
        }
        // Iron straps near either end, and a handle near its free edge.
        for x in [0.14, 0.72] {
            let a = x * length;
            leaf.accents.push((
                Role::Metal,
                solid(vec![local(a, -0.01 * CELL), local(a + 0.06 * CELL, -0.01 * CELL), local(a + 0.06 * CELL, d + 0.01 * CELL), local(a, d + 0.01 * CELL)]),
            ));
        }
        let handle = local(length - 0.12 * CELL, d / 2.0);
        leaf.accents.push((Role::Metal, solid(ellipse(handle, 0.035 * CELL, 0.035 * CELL, 0.0, 12))));
        pieces.push(leaf);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `opening.secret`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secret {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub wall: f64,
    /// The slab's length along the wall.
    pub gap: [f64; 2],
    pub jamb: [f64; 2],
    /// The chance that it stands a little open, and how far it is turned (turns).
    pub ajar: f64,
    pub swing: [f64; 2],
    /// The mark's height, and how far from the wall's face it stands.
    pub mark: [f64; 2],
    pub off: [f64; 2],
}

impl Checked for Secret {
    fn check(&self) -> Result<(), String> {
        let p = self;
        let checks = [
            (share(p.wall, 0.1, 0.6), "wall"),
            (within(p.gap, 0.4, 3.0), "gap"),
            (within(p.jamb, 0.05, 0.4), "jamb"),
            (share(p.ajar, 0.0, 1.0), "ajar"),
            (within(p.swing, 0.0, 0.08), "swing"),
            (within(p.mark, 0.1, 0.8), "mark"),
            (within(p.off, 0.0, 0.5), "off"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        let slab = rotate([p.gap[1] / 2.0, p.wall / 2.0], p.swing[1]);
        let across = (p.wall / 2.0 + p.off[1] + 1.15 * p.mark[1]).max(slab[1]);
        let along = (p.gap[1] / 2.0 + p.jamb[1]).max(slab[0]).max(0.45 * p.gap[1] + 0.4 * p.mark[1]);
        fits(&p.slot, &p.placed, &p.hand, along, across)
    }
}

pub(super) fn draw_secret(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Secret>(SECRET, params)?;
    let (cx, mut rng) = start(SECRET, seed);
    let c = centre(&p.placed);
    let (g, j, t) = (cells(&mut rng, p.gap), cells(&mut rng, p.jamb), p.wall * CELL);
    let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    let turn = if rng.unit() < p.ajar { side * rng.range(p.swing[0], p.swing[1]) } else { 0.0 };
    let mut pieces: Vec<Piece> = jambs(c, g, j, t, Role::Door).into();
    // The slab: the wall running on, its seams light across it near its ends.
    let mut slab = Piece::new(rectangle(c, g - 0.02 * CELL, t, turn), Role::Door, 0.0, Shade::Flat);
    for s in [-1.0, 1.0] {
        let x = s * (g / 2.0 - 0.06 * CELL);
        slab.accents.push((Role::WallCap, solid(rectangle(place(c, [x, 0.0], turn), 0.035 * CELL, 1.2 * t, turn))));
    }
    pieces.push(slab);
    // The mark: an S on the floor on the room's side, a little along from the middle.
    let h = cells(&mut rng, p.mark);
    let at = add(c, [rng.range(-0.45, 0.45) * g, side * (t / 2.0 + cells(&mut rng, p.off) + h / 2.0)]);
    pieces.push(Piece::new(letter_s(at, h, rng.range(-0.04, 0.04)), Role::Accent, 0.0, Shade::Flat));
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// A letter S `h` tall round `at`, a little slanted: its stroke's outline, two half-rings turned
/// opposite ways and joined, each a fifth of its height thick.
fn letter_s(at: V, h: f64, slant: f64) -> Vec<V> {
    let r = h / 4.0;
    let w = 0.11 * h;
    // The stroke's middle: from the top's right, over the top and down to the middle, then round
    // the bottom's right to the bottom's left.
    let mut spine: Vec<V> = Vec::new();
    for k in 0..=12 {
        let a = -0.1 - 0.65 * f64::from(k) / 12.0;
        spine.push(add([0.0, -r], rotate([r, 0.0], a)));
    }
    for k in 1..=12 {
        let a = -0.25 + 0.65 * f64::from(k) / 12.0;
        spine.push(add([0.0, r], rotate([r, 0.0], a)));
    }
    // Each side of the stroke, from the spine's normal at each point.
    let normal = |i: usize| {
        let (a, b) = (spine[i.saturating_sub(1)], spine[(i + 1).min(spine.len() - 1)]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
        [-d[1] / l, d[0] / l]
    };
    let left: Vec<V> = (0..spine.len()).map(|i| add(spine[i], mul(normal(i), w))).collect();
    let right: Vec<V> = (0..spine.len()).rev().map(|i| add(spine[i], mul(normal(i), -w))).collect();
    left.into_iter().chain(right).map(|q| place(at, q, slant)).collect()
}

/// `opening.window`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub wall: f64,
    pub gap: [f64; 2],
    pub jamb: [f64; 2],
    /// The pane's thickness, as a share of the wall's; how many lights it is cut into.
    pub pane: [f64; 2],
    pub lights: [u32; 2],
    /// How far the sill stands out from the wall's face into the room.
    pub sill: [f64; 2],
}

impl Checked for Window {
    fn check(&self) -> Result<(), String> {
        let p = self;
        let checks = [
            (share(p.wall, 0.1, 0.6), "wall"),
            (within(p.gap, 0.4, 3.0), "gap"),
            (within(p.jamb, 0.05, 0.4), "jamb"),
            (within(p.pane, 0.1, 0.6), "pane"),
            (super::counts(p.lights, 1, 6), "lights"),
            (within(p.sill, 0.02, 0.5), "sill"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        fits(&p.slot, &p.placed, &p.hand, p.gap[1] / 2.0 + p.jamb[1], p.wall / 2.0 + p.sill[1])
    }
}

pub(super) fn draw_window(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Window>(WINDOW, params)?;
    let (cx, mut rng) = start(WINDOW, seed);
    let c = centre(&p.placed);
    let (g, j, t) = (cells(&mut rng, p.gap), cells(&mut rng, p.jamb), p.wall * CELL);
    let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
    // The sill: across the gap and into the jambs a little, out from the room's face.
    let out = cells(&mut rng, p.sill);
    let reach = g / 2.0 + 0.5 * j;
    let mut pieces = vec![Piece::new(span(c, [-reach, -side * t / 4.0], [reach, side * (t / 2.0 + out)], 0.0), Role::Stone, 0.0, Shade::Flat)];
    pieces.extend(jambs(c, g, j, 1.06 * t, Role::Door));
    let d = rng.range(p.pane[0], p.pane[1]) * t;
    let mut pane = Piece::new(rectangle(c, g, d, 0.0), Role::WallCap, 0.0, Shade::Flat);
    let lights = pick(&mut rng, p.lights);
    for k in 1..lights {
        let x = -g / 2.0 + g * f64::from(k) / f64::from(lights);
        pane.lines.push(segment(c, [x, -d], [x, d], 0.0));
    }
    pane.lines.push(segment(c, [-g / 2.0, 0.0], [g / 2.0, 0.0], 0.0));
    pieces.push(pane);
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `opening.arch`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arch {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub wall: f64,
    pub gap: [f64; 2],
    /// A pier's length along the wall, and how far it stands out from each face.
    pub pier: [f64; 2],
    pub stand: [f64; 2],
    /// The arch's edges overhead: each band's width.
    pub band: [f64; 2],
}

impl Checked for Arch {
    fn check(&self) -> Result<(), String> {
        let p = self;
        let checks = [
            (share(p.wall, 0.1, 0.6), "wall"),
            (within(p.gap, 0.4, 3.0), "gap"),
            (within(p.pier, 0.08, 0.5), "pier"),
            (within(p.stand, 0.0, 0.3), "stand"),
            (within(p.band, 0.02, 0.2) && p.band[1] * 2.0 < p.wall, "band"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        fits(&p.slot, &p.placed, &p.hand, p.gap[1] / 2.0 + p.pier[1], p.wall / 2.0 + p.stand[1])
    }
}

pub(super) fn draw_arch(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Arch>(ARCH, params)?;
    let (cx, mut rng) = start(ARCH, seed);
    let c = centre(&p.placed);
    let (g, t) = (cells(&mut rng, p.gap), p.wall * CELL);
    let mut pieces = Vec::new();
    // The arch's edges overhead, along each face, between the piers' faces.
    let band = cells(&mut rng, p.band);
    for s in [-1.0, 1.0] {
        pieces.push(
            Piece::new(span(c, [-g / 2.0 - 0.02 * CELL, s * t / 2.0], [g / 2.0 + 0.02 * CELL, s * (t / 2.0 - band)], 0.0), Role::Stone, 0.0, Shade::Flat)
                .of("band"),
        );
    }
    for s in [-1.0, 1.0] {
        let (j, out) = (cells(&mut rng, p.pier), cells(&mut rng, p.stand));
        let x = s * (g / 2.0 + j / 2.0);
        let mut pier = Piece::new(rectangle(add(c, [x, 0.0]), j, t + 2.0 * out, 0.0), Role::Stone, 0.0, Shade::Flat).of("pier");
        // Its jointing: a course line across it, its core's outline.
        pier.lines.push(segment(c, [x - j / 2.0, 0.0], [x + j / 2.0, 0.0], 0.0));
        pieces.push(pier);
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}

/// `opening.portcullis`'s parameters (cells).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portcullis {
    pub slot: String,
    pub placed: Placed,
    pub hand: Hand,
    pub wall: f64,
    pub gap: [f64; 2],
    pub jamb: [f64; 2],
    /// A bar's side, and the space between bars.
    pub bar: [f64; 2],
    pub spacing: [f64; 2],
}

impl Checked for Portcullis {
    fn check(&self) -> Result<(), String> {
        let p = self;
        let checks = [
            (share(p.wall, 0.1, 0.6), "wall"),
            (within(p.gap, 0.4, 3.0), "gap"),
            (within(p.jamb, 0.05, 0.4), "jamb"),
            (within(p.bar, 0.03, 0.15) && p.bar[1] < 0.8 * p.wall, "bar"),
            (within(p.spacing, 0.05, 0.5), "spacing"),
        ];
        if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
            return Err(what.to_owned());
        }
        fits(&p.slot, &p.placed, &p.hand, p.gap[1] / 2.0 + p.jamb[1], 0.55 * p.wall)
    }
}

pub(super) fn draw_portcullis(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let p = read::<Portcullis>(PORTCULLIS, params)?;
    let (cx, mut rng) = start(PORTCULLIS, seed);
    let c = centre(&p.placed);
    let (g, j, t) = (cells(&mut rng, p.gap), cells(&mut rng, p.jamb), p.wall * CELL);
    let mut pieces: Vec<Piece> = jambs(c, g, j, 1.06 * t, Role::Door).into();
    // The grooves the grille runs in, dark in each jamb's face.
    let bar = cells(&mut rng, p.bar);
    for (k, s) in [-1.0, 1.0].into_iter().enumerate() {
        let x = s * (g / 2.0 + 0.3 * j);
        if let Some(jamb) = pieces.get_mut(k) {
            jamb.accents.push((Role::Wall, solid(rectangle(add(c, [x, 0.0]), 0.6 * j + 0.02 * CELL, 1.4 * bar, 0.0))));
        }
    }
    // The crossbar along the middle, then the bars on it, evenly from jamb to jamb.
    pieces.push(Piece::new(rectangle(c, g + 0.6 * j, 0.35 * bar, rng.range(-0.002, 0.002)), Role::Metal, 0.0, Shade::Flat));
    let gaps = ((g / (bar + cells(&mut rng, p.spacing))) as u32).max(2);
    let step = g / f64::from(gaps);
    for k in 1..gaps {
        let at = add(c, [-g / 2.0 + step * f64::from(k), rng.range(-0.04, 0.04) * bar]);
        pieces.push(Piece::new(rectangle(at, bar, bar, rng.range(-0.02, 0.02)), Role::Metal, 0.0, Shade::Flat).of("bar"));
    }
    draw(cx, &p.hand, &mut rng, &p.slot, &p.placed, pieces)
}
