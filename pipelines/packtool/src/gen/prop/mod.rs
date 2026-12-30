//! The prop hand's generators (R4 B1): Stone and Timber's props, drawn as 05-themes §4.3 asks,
//! top-down at the grid, with one light: each prop a few **pieces** (a barrel, a table's top, a
//! chair beside it), each filled in its material's role (`wood`, `stone`, `metal`), edged with
//! the pen and lined with its details (staves, seams, joints), and each casting its shadow on the
//! floor.
//!
//! - [`wood`]: `prop.barrel`, `prop.crate`, `prop.chest`, `prop.table`, `prop.chair`,
//!   `prop.bench`, `prop.bed`, `prop.bookshelf`;
//! - [`stone`]: `prop.rubble`, `prop.boulder`, `prop.pillar`, `prop.altar`, `prop.well`,
//!   `prop.brazier` (iron on a stone foot); B2's `prop.statue`, `prop.sarcophagus`, `prop.fire`;
//! - [`fittings`] (B2): `prop.stairs`, `prop.ladder`, `prop.trapdoor`, `prop.counter`,
//!   `prop.rack`; [`cloth`] (B2): `prop.rug`, `prop.sacks`;
//! - [`opening`] (B2): the six openings, `opening.door` (one leaf or two), `opening.secret`,
//!   `opening.window`, `opening.arch`, `opening.portcullis`, set in a wall and casting no shadow.
//! - [`outdoors`] (D338): trees by their crowns, bushes, groups of rocks and reeds, for a wood, a bog and a pass.
//!
//! **One light, from the direction the hand states** ([`Hand::light`]), at one height for the
//! whole theme: a piece `h` tall casts its shadow [`SHADOW`]`·h` away from the light. Nothing here
//! assumes the upper left: shadows and shade follow whatever light the hand gives.
//!
//! **The cast shadow** is the piece's outline swept along the shadow's direction (the Minkowski
//! sum of the body with a segment, as a prism standing on the floor throws it), less the piece
//! and every piece at least as tall. What is left falls on the floor beside the prop, and on the
//! lower pieces it crosses (an altar's step, a bed's pillows under its headboard, water under a
//! well's beam), painted over them. It is painted in Battle's `shadow`, a translucent role (D125),
//! so the floor, its grid and the lower pieces show through it.
//!
//! **Shade is a face, never a moved copy** (N53): a rounded piece (a barrel's bulging staves, a
//! boulder, a column) is shaded on the face away from the light, its body beyond a chord across
//! it, hatched in ink and cut to the face. A flat top (a table, a crate's lid) is lit evenly and
//! only casts its shadow.
//!
//! **Irregularity, not repetition** (N56): every number a variant draws is a seeded range, and
//! each generator breaks its pattern now and then (a cask beside a barrel, a lid open, a column
//! broken). No two pieces of one kind overlap (chairs round a table; a well's posts and its
//! bucket; a column and its fallen drum): [`draw`] refuses them, so a generator places them
//! apart.
//!
//! **Inside the box**: each generator's check refuses numbers that could put a piece, its shadow
//! and the pen (weight and wobble) past its box: every piece lies within [`Reach`] of the box's
//! middle, its shadow reaching on by its tallest piece's. `check`'s relation "not cut by its box"
//! (its sides, top and, seen from above, bottom) holds every candidate it is shown.
//!
//! Every prop is drawn at [`SCALE`] times its map size (a cell is [`CELL`] quanta of its box), its
//! anchor the middle of the box, its footprint the bounds of everything it draws. Parameters are
//! in cells. Arithmetic as the hand kit's (`+ − × ÷ √`, `canon_sin_cos`, the integer booleans).

pub mod cloth;
pub mod fittings;
pub mod opening;
pub mod outdoors;
pub mod room;
pub mod stone;
pub mod wood;

use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding};
use fantasymapcraft_pack::{Geometry, ItemId, Mode, PartKind, Role, SlotId, Symbol, SymbolInfo, SymbolPart, View};
use serde::{Deserialize, Serialize};

use super::ink::{Ctx, read};
use super::{Draw, Generator};
use crate::Error;
use crate::hand::hatch::hatch;
use crate::hand::pen::pen_line;
use crate::hand::{Hand, HandError, V, add, clip, combine, dot, mul, perp, pt, region, rotate, sub, union_all};
use crate::rng::Stream;

/// How many times its map size a prop is drawn in its box.
pub const SCALE: i64 = super::ink::SCALE;
/// A grid cell, in quanta of a prop's box.
pub const CELL: f64 = (1024 * SCALE) as f64;
/// How far a piece's shadow falls, as a share of its height: the light's one elevation.
pub const SHADOW: f64 = 0.3;
/// The pen's weight for details (staves, seams, joints), as a share of the hand's.
pub const DETAIL: f64 = 0.55;

/// Every generator a theme file may name here.
pub const GENERATORS: [Generator; 35] = [
    Generator { id: wood::BARREL, version: VERSION, draw: Draw::Params(wood::draw_barrel) },
    Generator { id: wood::CRATE, version: VERSION, draw: Draw::Params(wood::draw_crate) },
    Generator { id: wood::CHEST, version: VERSION, draw: Draw::Params(wood::draw_chest) },
    Generator { id: wood::TABLE, version: VERSION, draw: Draw::Params(wood::draw_table) },
    Generator { id: wood::CHAIR, version: VERSION, draw: Draw::Params(wood::draw_chair) },
    Generator { id: wood::BENCH, version: VERSION, draw: Draw::Params(wood::draw_bench) },
    Generator { id: wood::BED, version: VERSION, draw: Draw::Params(wood::draw_bed) },
    Generator { id: wood::BOOKSHELF, version: VERSION, draw: Draw::Params(wood::draw_bookshelf) },
    Generator { id: stone::RUBBLE, version: VERSION, draw: Draw::Params(stone::draw_rubble) },
    Generator { id: stone::BOULDER, version: VERSION, draw: Draw::Params(stone::draw_boulder) },
    Generator { id: stone::PILLAR, version: VERSION, draw: Draw::Params(stone::draw_pillar) },
    Generator { id: stone::ALTAR, version: VERSION, draw: Draw::Params(stone::draw_altar) },
    Generator { id: stone::WELL, version: VERSION, draw: Draw::Params(stone::draw_well) },
    Generator { id: stone::BRAZIER, version: VERSION, draw: Draw::Params(stone::draw_brazier) },
    Generator { id: stone::STATUE, version: VERSION, draw: Draw::Params(stone::draw_statue) },
    Generator { id: stone::SARCOPHAGUS, version: VERSION, draw: Draw::Params(stone::draw_sarcophagus) },
    Generator { id: stone::FIRE, version: VERSION, draw: Draw::Params(stone::draw_fire) },
    Generator { id: fittings::STAIRS, version: VERSION, draw: Draw::Params(fittings::draw_stairs) },
    Generator { id: fittings::LADDER, version: VERSION, draw: Draw::Params(fittings::draw_ladder) },
    Generator { id: fittings::TRAPDOOR, version: VERSION, draw: Draw::Params(fittings::draw_trapdoor) },
    Generator { id: fittings::COUNTER, version: VERSION, draw: Draw::Params(fittings::draw_counter) },
    Generator { id: fittings::RACK, version: VERSION, draw: Draw::Params(fittings::draw_rack) },
    Generator { id: cloth::RUG, version: VERSION, draw: Draw::Params(cloth::draw_rug) },
    Generator { id: cloth::SACKS, version: VERSION, draw: Draw::Params(cloth::draw_sacks) },
    Generator { id: opening::DOOR, version: VERSION, draw: Draw::Params(opening::draw_door) },
    Generator { id: opening::SECRET, version: VERSION, draw: Draw::Params(opening::draw_secret) },
    Generator { id: opening::WINDOW, version: VERSION, draw: Draw::Params(opening::draw_window) },
    Generator { id: opening::ARCH, version: VERSION, draw: Draw::Params(opening::draw_arch) },
    Generator { id: opening::PORTCULLIS, version: VERSION, draw: Draw::Params(opening::draw_portcullis) },
    Generator { id: outdoors::BROADLEAF, version: VERSION, draw: Draw::Params(outdoors::draw_broadleaf) },
    Generator { id: outdoors::CONIFER, version: VERSION, draw: Draw::Params(outdoors::draw_conifer) },
    Generator { id: outdoors::BARE, version: VERSION, draw: Draw::Params(outdoors::draw_bare) },
    Generator { id: outdoors::BUSH, version: VERSION, draw: Draw::Params(outdoors::draw_bush) },
    Generator { id: outdoors::ROCKS, version: VERSION, draw: Draw::Params(outdoors::draw_rocks) },
    Generator { id: outdoors::REEDS, version: VERSION, draw: Draw::Params(outdoors::draw_reeds) },
];

/// Every prop generator's version: what one draws for a seed and parameters changes only with it.
pub const VERSION: u32 = 1;

/// Checks `params` as `generator`'s parameters (their keys and ranges) without drawing.
pub fn check(generator: &Generator, params: &toml::Table) -> Result<(), Error> {
    let id = generator.id;
    match id {
        wood::BARREL => read::<wood::Barrel>(id, params).map(drop),
        wood::CRATE => read::<wood::Crate>(id, params).map(drop),
        wood::CHEST => read::<wood::Chest>(id, params).map(drop),
        wood::TABLE => read::<wood::Table>(id, params).map(drop),
        wood::CHAIR => read::<wood::Chair>(id, params).map(drop),
        wood::BENCH => read::<wood::Bench>(id, params).map(drop),
        wood::BED => read::<wood::Bed>(id, params).map(drop),
        wood::BOOKSHELF => read::<wood::Bookshelf>(id, params).map(drop),
        stone::RUBBLE => read::<stone::Rubble>(id, params).map(drop),
        stone::BOULDER => read::<stone::Boulder>(id, params).map(drop),
        stone::PILLAR => read::<stone::Pillar>(id, params).map(drop),
        stone::ALTAR => read::<stone::Altar>(id, params).map(drop),
        stone::WELL => read::<stone::Well>(id, params).map(drop),
        stone::BRAZIER => read::<stone::Brazier>(id, params).map(drop),
        stone::STATUE => read::<stone::Statue>(id, params).map(drop),
        stone::SARCOPHAGUS => read::<stone::Sarcophagus>(id, params).map(drop),
        stone::FIRE => read::<stone::Fire>(id, params).map(drop),
        fittings::STAIRS => read::<fittings::Stairs>(id, params).map(drop),
        fittings::LADDER => read::<fittings::Ladder>(id, params).map(drop),
        fittings::TRAPDOOR => read::<fittings::Trapdoor>(id, params).map(drop),
        fittings::COUNTER => read::<fittings::Counter>(id, params).map(drop),
        fittings::RACK => read::<fittings::Rack>(id, params).map(drop),
        cloth::RUG => read::<cloth::Rug>(id, params).map(drop),
        cloth::SACKS => read::<cloth::Sacks>(id, params).map(drop),
        opening::DOOR => read::<opening::Door>(id, params).map(drop),
        opening::SECRET => read::<opening::Secret>(id, params).map(drop),
        opening::WINDOW => read::<opening::Window>(id, params).map(drop),
        opening::ARCH => read::<opening::Arch>(id, params).map(drop),
        opening::PORTCULLIS => read::<opening::Portcullis>(id, params).map(drop),
        outdoors::BROADLEAF | outdoors::CONIFER | outdoors::BARE | outdoors::BUSH => read::<outdoors::Tree>(id, params).map(drop),
        outdoors::ROCKS => read::<outdoors::Rocks>(id, params).map(drop),
        outdoors::REEDS => read::<outdoors::Reeds>(id, params).map(drop),
        other => Err(Error::Snapshot(format!("{other} is not a prop generator"))),
    }
}

/// What every prop shares: the slot it fills (added by the theme), its name (its symbols' ids are
/// `<name>.<seed>`) and its box, in quanta, a whole number of cells each way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub name: String,
    pub size: [i64; 2],
}

/// How far a prop may reach from its box's middle: its pieces (`body`, cells from the middle),
/// and how tall its tallest piece is (`tall`, cells), whose shadow falls [`SHADOW`] of that beyond
/// (along the light, so towards a side of the box by the light's larger component of that).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reach {
    pub body: f64,
    pub tall: f64,
}

/// The checks every prop's parameters share: its slot and box, a hand whose light is any
/// direction, and every piece, its shadow and the pen (at its weight and its wobble) a pen's width
/// inside the box.
pub(crate) fn fits(slot: &str, placed: &Placed, hand: &Hand, reach: Reach) -> Result<(), String> {
    let cells = |q: i64| q > 0 && q % (1024 * SCALE) == 0 && q <= super::ink::MAX_SIDE;
    let named = ItemId::new(format!("{}.0", placed.name)).is_ok();
    if SlotId::new(slot).is_err() {
        return Err("slot".into());
    }
    if !named {
        return Err("placed.name".into());
    }
    if !(cells(placed.size[0]) && cells(placed.size[1])) {
        return Err("placed.size".into());
    }
    hand.check().map_err(|_| "hand".to_owned())?;
    if hand.view != View::TopDown {
        return Err("hand.view (props are drawn from above only: `top_down`)".into());
    }
    let light = hand.light().map_err(|_| "hand".to_owned())?;
    let half = placed.size[0].min(placed.size[1]) as f64 / 2.0;
    let pen = 2.0 * (hand.weight + hand.wobble);
    // The shadow runs along the light: its reach along either side of the box is its length
    // times the larger of the light's two components.
    let along = light[0].abs().max(light[1].abs());
    let finite = reach.body.is_finite() && reach.tall.is_finite() && reach.body > 0.0 && reach.tall >= 0.0;
    if !finite || (reach.body + SHADOW * along * reach.tall) * CELL + pen > half {
        return Err("reach (a piece, its shadow or the pen could pass the box)".into());
    }
    Ok(())
}

/// How a piece is shaded: lit evenly (a flat top), or on the face away from the light beyond a
/// chord `from` (a share of its reach from its middle, 0 to below 1) of the way out (a rounded
/// body).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shade {
    Flat,
    Round { from: f64 },
}

/// One piece of a prop (see the [module](self) docs), in the box's quanta: its outline (a
/// simple polygon), its material's role, its height (for its shadow), its shade, its detail lines
/// (open paths, cut to it) and its accents (regions of other roles on it, cut to it: loops under
/// the non-zero rule, so [`solid`] for a shape, [`annulus`] for a band round a hole).
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub body: Vec<V>,
    pub role: Role,
    pub height: f64,
    pub shade: Shade,
    pub lines: Vec<Vec<V>>,
    pub accents: Vec<(Role, Vec<Vec<V>>)>,
    /// What its shaded face keeps clear of (a barrel's lid inside its hoop), if anything.
    pub unshaded: Option<Vec<V>>,
    /// Its kind among the prop's pieces, when no two of a kind may overlap (chairs round a table,
    /// what stands on the floor beside a well, a column and its fallen drum).
    pub kin: Option<&'static str>,
}

impl Piece {
    pub(crate) fn new(body: Vec<V>, role: Role, height: f64, shade: Shade) -> Piece {
        Piece { body, role, height, shade, lines: Vec::new(), accents: Vec::new(), unshaded: None, kin: None }
    }

    /// The piece as one of `kin`: [`draw`] refuses two of a kind that overlap.
    pub(crate) fn of(self, kin: &'static str) -> Piece {
        Piece { kin: Some(kin), ..self }
    }
}

/// The roles a prop's pieces and accents are filled in, in drawing order.
const MATERIALS: [Role; 10] =
    [Role::Wood, Role::Stone, Role::Metal, Role::Wall, Role::Door, Role::WallCap, Role::Water, Role::Accent, Role::Joint, Role::Shadow];

/// The direction the shadows fall (away from the light), a unit vector.
pub(crate) fn away(cx: Ctx, hand: &Hand) -> Result<V, Error> {
    hand.light().map(|l| mul(l, -1.0)).map_err(|e| cx.hand(e))
}

fn grid_points(cx: Ctx, points: &[V]) -> Result<Vec<GridPoint>, Error> {
    let mut out: Vec<GridPoint> = points.iter().map(|&p| pt(p)).collect::<Result<_, _>>().map_err(|e| cx.hand(e))?;
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    Ok(out)
}

/// Twice the signed area of a polygon.
fn twice_area(points: &[V]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// `points` wound one way (positive area), so loops of a region unite under non-zero winding.
fn wound(mut points: Vec<V>) -> Vec<V> {
    if twice_area(&points) < 0.0 {
        points.reverse();
    }
    points
}

/// The region a piece's outline encloses.
fn body(cx: Ctx, points: &[V]) -> Result<MultiPolygon, Error> {
    region(&[grid_points(cx, &wound(points.to_vec()))?]).map_err(|e| cx.hand(e))
}

/// The region `points` swept along `by`: the outline, the outline moved by `by`, and the band
/// each edge sweeps between them, united (the Minkowski sum of the polygon with the segment).
pub(crate) fn sweep(cx: Ctx, points: &[V], by: V) -> Result<MultiPolygon, Error> {
    let start = wound(points.to_vec());
    let moved: Vec<V> = start.iter().map(|&p| add(p, by)).collect();
    let mut loops = vec![grid_points(cx, &start)?, grid_points(cx, &moved)?];
    let n = start.len();
    for i in 0..n {
        let (a, b) = (start[i], start[(i + 1) % n]);
        let band = vec![a, b, add(b, by), add(a, by)];
        if twice_area(&band).abs() > 1.0 {
            let band = grid_points(cx, &wound(band))?;
            if band.len() >= 3 {
                loops.push(band);
            }
        }
    }
    region(&loops).map_err(|e| cx.hand(e))
}

/// The mean of `points`.
pub(crate) fn middle(points: &[V]) -> V {
    let n = points.len().max(1) as f64;
    let s = points.iter().fold([0.0, 0.0], |s, &p| add(s, p));
    [s[0] / n, s[1] / n]
}

/// The face of `points` away from the light `away`, beyond a chord `from` of its reach out from
/// its middle, and that chord's ends (the guide the hatching starts from).
fn face(cx: Ctx, points: &[V], body: &MultiPolygon, away: V, from: f64) -> Result<(MultiPolygon, [V; 2], f64), Error> {
    let c = middle(points);
    let side = perp(away);
    let reach = points.iter().map(|&p| dot(sub(p, c), away)).fold(0.0, f64::max);
    let wide = points.iter().map(|&p| dot(sub(p, c), side).abs()).fold(0.0, f64::max);
    let chord = add(c, mul(away, from * reach));
    let far = 2.0 * (reach + wide) + 1.0;
    let beyond = vec![
        add(chord, mul(side, far)),
        add(add(chord, mul(side, far)), mul(away, far)),
        add(sub(chord, mul(side, far)), mul(away, far)),
        sub(chord, mul(side, far)),
    ];
    let half = region(&[grid_points(cx, &wound(beyond))?]).map_err(|e| cx.hand(e))?;
    let face = combine(body, &half, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
    Ok((face, [add(chord, mul(side, wide)), sub(chord, mul(side, wide))], (1.0 - from) * reach))
}

/// The pieces of a prop, lowest first (a later piece stands on or above the earlier ones), drawn
/// as one symbol of `slot` in `placed`'s box (see the [module](self) docs).
pub(crate) fn draw(cx: Ctx, hand: &Hand, rng: &mut Stream, slot: &str, placed: &Placed, pieces: Vec<Piece>) -> Result<Symbol, Error> {
    let down = away(cx, hand)?;
    let bodies: Vec<MultiPolygon> = pieces.iter().map(|p| body(cx, &p.body)).collect::<Result<_, _>>()?;
    let all = union_all(bodies.iter().cloned()).map_err(|e| cx.hand(e))?;
    // Above `i`: every body after it.
    let mut above = vec![MultiPolygon::empty(); bodies.len()];
    let mut over = MultiPolygon::empty();
    for i in (0..bodies.len()).rev() {
        above[i] = over.clone();
        over = if over.is_empty() { bodies[i].clone() } else { combine(&over, &bodies[i], BoolOp::Union).map_err(|e| cx.hand(e))? };
    }
    // No two pieces of one kind overlap (chairs round a table, a well's posts and its bucket).
    for (i, a) in pieces.iter().enumerate() {
        for (j, b) in pieces.iter().enumerate().skip(i + 1) {
            if a.kin.is_some() && a.kin == b.kin && !combine(&bodies[i], &bodies[j], BoolOp::Intersection).map_err(|e| cx.hand(e))?.is_empty() {
                return Err(cx.hand(HandError::Parameter("two pieces of one kind overlap")));
            }
        }
    }
    // Each piece's shadow, cut by itself and every piece at least as tall: what is left falls on
    // the floor or on lower pieces.
    let mut shadows = Vec::with_capacity(pieces.len());
    for p in &pieces {
        if p.height > 0.0 {
            let taller = union_all(pieces.iter().zip(&bodies).filter(|(q, _)| q.height >= p.height).map(|(_, b)| b.clone())).map_err(|e| cx.hand(e))?;
            let cast = sweep(cx, &p.body, mul(down, SHADOW * p.height))?;
            shadows.push(cut_by(cx, cast, &taller)?);
        }
    }
    let cast = union_all(shadows).map_err(|e| cx.hand(e))?;
    let shadow = combine(&cast, &all, BoolOp::Difference).map_err(|e| cx.hand(e))?;

    let fine = Hand { weight: hand.weight * DETAIL, ..hand.clone() };
    let mut fills: Vec<(Role, MultiPolygon)> = Vec::new();
    let mut accents: Vec<(Role, MultiPolygon)> = Vec::new();
    let (mut hatching, mut ink) = (Vec::new(), Vec::new());
    let cut = |r: MultiPolygon, by: &MultiPolygon| cut_by(cx, r, by);
    for (i, p) in pieces.iter().enumerate() {
        let seen = cut(bodies[i].clone(), &above[i])?;
        fills.push((p.role, seen.clone()));
        for (role, loops) in &p.accents {
            let loops: Vec<Vec<GridPoint>> = loops.iter().map(|l| grid_points(cx, l)).collect::<Result<_, _>>()?;
            let shape = region(&loops).map_err(|e| cx.hand(e))?;
            let on = combine(&shape, &seen, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
            accents.push((*role, on));
        }
        // Taller pieces' shadows on this one, over its fill and accents (painted last of them).
        let on = combine(&cast, &seen, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
        if !on.is_empty() {
            accents.push((Role::Shadow, on));
        }
        if let Shade::Round { from } = p.shade {
            let (f, guide, depth) = face(cx, &p.body, &bodies[i], down, from)?;
            let f = match &p.unshaded {
                Some(clear) => cut(f, &body(cx, clear)?)?,
                None => f,
            };
            if !f.is_empty() && depth > 0.0 {
                let guide = grid_points(cx, &guide)?;
                if guide.len() == 2 {
                    let strokes = hatch(hand, rng, &guide, down, [0.8 * depth, 1.6 * depth]).map_err(|e| cx.hand(e))?;
                    let on = combine(&strokes.region, &f, BoolOp::Intersection).map_err(|e| cx.hand(e))?;
                    hatching.push(cut(on, &above[i])?);
                }
            }
        }
        for line in &p.lines {
            let path = grid_points(cx, line)?;
            if path.len() >= 2 {
                let mark = pen_line(&fine, rng, &path).map_err(|e| cx.hand(e))?;
                ink.push(combine(&mark, &seen, BoolOp::Intersection).map_err(|e| cx.hand(e))?);
            }
        }
        let mut ring = grid_points(cx, &p.body)?;
        ring.extend(ring.first().copied());
        let outline = pen_line(hand, rng, &ring).map_err(|e| cx.hand(e))?;
        ink.push(cut(outline, &above[i])?);
    }
    let mut parts = vec![(Role::Shadow, PartKind::Shade, shadow)];
    for role in MATERIALS {
        let r = union_all(fills.iter().filter(|(f, _)| *f == role).map(|(_, m)| m.clone())).map_err(|e| cx.hand(e))?;
        parts.push((role, PartKind::Fill, r));
    }
    for role in MATERIALS {
        let r = union_all(accents.iter().filter(|(a, _)| *a == role).map(|(_, m)| m.clone())).map_err(|e| cx.hand(e))?;
        parts.push((role, PartKind::Accent, r));
    }
    parts.push((Role::Ink, PartKind::Shade, union_all(hatching).map_err(|e| cx.hand(e))?));
    parts.push((Role::Ink, PartKind::Ink, union_all(ink).map_err(|e| cx.hand(e))?));
    finish(cx, slot, placed, Mode::Battle, parts)
}

/// `r` less `by`.
fn cut_by(cx: Ctx, r: MultiPolygon, by: &MultiPolygon) -> Result<MultiPolygon, Error> {
    if by.is_empty() { Ok(r) } else { combine(&r, by, BoolOp::Difference).map_err(|e| cx.hand(e)) }
}

/// The symbol of `parts` (cut to the box, empty ones left out), of `mode`, seen from above:
/// anchored at the box's middle, its footprint the bounds of what it draws (from the art alone, so
/// the anchor lies in it only if the prop is drawn round it). Market Town's plan pieces share it.
pub(crate) fn finish(cx: Ctx, slot: &str, placed: &Placed, mode: Mode, parts: Vec<(Role, PartKind, MultiPolygon)>) -> Result<Symbol, Error> {
    let size = GridPoint::new(placed.size[0], placed.size[1]);
    let anchor = GridPoint::new(placed.size[0] / 2, placed.size[1] / 2);
    let mut out = Vec::with_capacity(parts.len());
    let mut bounds: Option<GridRect> = None;
    for (role, kind, region) in parts {
        let region = clip(&region, size).map_err(|e| cx.hand(e))?;
        if let Some(b) = region.bounds() {
            bounds = Some(bounds.map_or(b, |a| a.union(b)));
            out.push(SymbolPart { role, kind, geometry: Geometry::Fill(region) });
        }
    }
    let bounds = bounds.ok_or_else(|| cx.hand(HandError::Parameter("a prop that draws nothing")))?;
    let (lo, hi) = (bounds.min(), bounds.max());
    let corners = [lo, GridPoint::new(lo.x, hi.y), hi, GridPoint::new(hi.x, lo.y)];
    let footprint = Polygon::new(Ring::new(corners, &Limits::default()).map_err(|e| cx.geom(e))?.with_winding(Winding::CounterClockwise), []);
    let info = SymbolInfo {
        id: ItemId::new(format!("{}.{}", placed.name, cx.seed.0)).map_err(|e| cx.pack(e))?,
        mode,
        slot: SlotId::new(slot).map_err(|e| cx.pack(e))?,
        variant_group: None,
        weight: 1,
        view: View::TopDown,
        default_size: placed.size[0] / SCALE,
    };
    Symbol::new(info, size, anchor, footprint, out).map_err(|e| cx.pack(e))
}

// Shapes, in the box's quanta, `c` their middle and `turn` how far they are turned.

/// A point `p` (from the middle) turned by `turn` and set at `c`.
pub(crate) fn place(c: V, p: V, turn: f64) -> V {
    add(c, rotate(p, turn))
}

/// An ellipse of half-axes `rx`, `ry`, `n` points.
pub(crate) fn ellipse(c: V, rx: f64, ry: f64, turn: f64, n: usize) -> Vec<V> {
    (0..n)
        .map(|k| {
            let u = rotate([1.0, 0.0], k as f64 / n as f64);
            place(c, [u[0] * rx, u[1] * ry], turn)
        })
        .collect()
}

/// A rectangle `w` by `h`.
pub(crate) fn rectangle(c: V, w: f64, h: f64, turn: f64) -> Vec<V> {
    [[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]].iter().map(|&p| place(c, p, turn)).collect()
}

/// A rectangle from `a` to `b` (corners from the middle), turned and set at `c`.
pub(crate) fn span(c: V, a: V, b: V, turn: f64) -> Vec<V> {
    [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]].iter().map(|&p| place(c, p, turn)).collect()
}

/// A line from `a` to `b` (from the middle), turned and set at `c`.
pub(crate) fn segment(c: V, a: V, b: V, turn: f64) -> Vec<V> {
    vec![place(c, a, turn), place(c, b, turn)]
}

/// An irregular stone: `n` corners round `c` at radius `r`, each its own distance (`jag` of the
/// radius either way) and a little off its even spacing.
pub(crate) fn stone(rng: &mut Stream, c: V, r: f64, n: usize, jag: f64) -> Vec<V> {
    let lean = rng.unit();
    (0..n)
        .map(|k| {
            let turn = lean + (k as f64 + rng.range(-0.3, 0.3)) / n as f64;
            add(c, mul(rotate([1.0, 0.0], turn), r * rng.range(1.0 - jag, 1.0 + jag)))
        })
        .collect()
}

/// A shape as an accent's loops.
pub(crate) fn solid(points: Vec<V>) -> Vec<Vec<V>> {
    vec![wound(points)]
}

/// The band between two outlines, `outer` round `inner`, as an accent's loops.
pub(crate) fn annulus(outer: Vec<V>, inner: Vec<V>) -> Vec<Vec<V>> {
    let mut inner = wound(inner);
    inner.reverse();
    vec![wound(outer), inner]
}

/// A closed path round `points`, back to its first point (a line drawn all the way round).
pub(crate) fn closed(mut points: Vec<V>) -> Vec<V> {
    if let Some(&first) = points.first() {
        points.push(first);
    }
    points
}

/// A point `gap` beyond the edge of a disc of radius `r` round `c`, `turn` turns round, where a
/// disc of radius `s` touches it.
pub(crate) fn beside(c: V, r: f64, s: f64, gap: f64, turn: f64) -> V {
    add(c, mul(toward(turn), r + s + gap))
}

/// A count from `r`, seeded.
pub(crate) fn pick(rng: &mut Stream, r: [u32; 2]) -> u32 {
    super::ink::pick(rng, r)
}

/// `r` in cells, drawn and in quanta.
pub(crate) fn cells(rng: &mut Stream, r: [f64; 2]) -> f64 {
    rng.range(r[0], r[1]) * CELL
}

/// The box's middle.
pub(crate) fn centre(placed: &Placed) -> V {
    [placed.size[0] as f64 / 2.0, placed.size[1] as f64 / 2.0]
}

/// The common start of a generator: its context and its stream.
pub(crate) fn start(id: &'static str, seed: Seed) -> (Ctx, Stream) {
    (Ctx { id, seed }, Stream::new(id, seed))
}

/// A unit vector `turn` turns round from `x`.
pub(crate) fn toward(turn: f64) -> V {
    rotate([1.0, 0.0], turn)
}

/// Whether `r` is a finite range from `lo` up to `hi`, low end first.
pub(crate) fn within(r: [f64; 2], lo: f64, hi: f64) -> bool {
    super::ink::within(r, lo, hi)
}

/// Whether `v` is finite and from `lo` to `hi`.
pub(crate) fn share(v: f64, lo: f64, hi: f64) -> bool {
    super::ink::share(v, lo, hi)
}

/// Whether `r` is a count range from `lo` up to `hi`, low end first.
pub(crate) fn counts(r: [u32; 2], lo: u32, hi: u32) -> bool {
    super::ink::counts(r, lo, hi)
}

/// Implements [`Checked`] for a prop's parameters, given its reach.
macro_rules! checked {
    ($t:ty, |$p:ident| $reach:expr, [$(($ok:expr, $what:literal)),* $(,)?]) => {
        impl crate::generators::ink::Checked for $t {
            fn check(&self) -> Result<(), String> {
                let $p = self;
                let checks: Vec<(bool, &str)> = vec![$(($ok, $what)),*];
                if let Some((_, what)) = checks.into_iter().find(|(ok, _)| !ok) {
                    return Err(what.to_owned());
                }
                crate::generators::prop::fits(&$p.slot, &$p.placed, &$p.hand, $reach)
            }
        }
    };
}

pub(crate) use checked;
