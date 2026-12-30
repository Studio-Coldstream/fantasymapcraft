//! A scalloped crown: a tree's canopy, a bush or a cloud of foliage, as the union of a core disc
//! and a ring of lobes around it, through `geom::boolean`.
//!
//! The lobes sit evenly around the centre, each turned a little off its place (a fifth of its
//! share either way) from a seeded starting turn, each a seeded 30 to 42 % of the crown's radius
//! and set so its far edge touches the crown's radius. The core, 62 % of the radius, fills the
//! middle. Their outline bulges at every lobe and dips between them: the scallops.
//!
//! [`shade`] darkens the side of a crown away from the light: what is left of the crown after a
//! copy of it, its notches rounded, is moved towards the light. Rounding the copy's notches is
//! what keeps the shade a crescent along each lobe: moved as it is, the copy's notch (between two
//! lobes, or between a lobe and the core where the lobes are sparse) cuts a pointed wedge into the
//! shade on the far side, and lets a thin sliver of it through at the notches on the light's side.
//!
//! **Why the rounding is sound.** Where two lobes come close, the rounding fills the core's dip
//! between them with the triangle from the core's centre to the two lobes' centres (see
//! `fillet`). That is right only for crowns shaped as [`crown`] makes them, so a [`Crown`] can
//! come from nowhere else: its fields are private and [`Crown::of`] refuses any other arrangement.
//! In that family the lobes ring the core: each lobe's centre is at most 0.70 of the radius from
//! the core's and its disc reaches within 0.40 of it, inside the core's 0.62 (each length is
//! allowed a hundredth of the radius and a quantum either way, never more, and the reach inside
//! the core is checked outright), so the triangle's two sides from the core's centre lie inside
//! the crown, and its third side, between the lobes, is sealed by the fillet's rounding disc. What
//! is left outside the discs is the dip between the core's circle and that third side, about 0.08
//! of the radius deep: a rounding disc of radius more than its depth (as [`shade`] requires,
//! measured on the crown's own circles) cannot lie there, so filling it swallows no shade. An
//! arbitrary set of discs can hide a pocket there (a small lobe at the core's centre, two outer
//! lobes with room between them and the core), which is why it is refused.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, Ring, disc};

use super::{Hand, HandError, V, add, combine, dot, length, mul, perp, pt, region, rotate, sub, union_all, v};
use crate::rng::Stream;

/// Most points of one disc of a crown.
const DISC_POINTS: u32 = 256;

/// A crown: its region, the discs it is the union of (the core first, then the lobes in order
/// round the centre), and each disc's centre and radius in quanta, in the same order. Made only
/// by [`crown`] or [`Crown::of`], which keep it to the shapes [`shade`] is sound for.
#[derive(Clone, Debug)]
pub struct Crown {
    region: MultiPolygon,
    discs: Vec<Ring>,
    circles: Vec<(GridPoint, f64)>,
}

/// A crown of `lobes` (3 to 32) around `centre`, `radius` quanta from it at most.
pub fn crown(hand: &Hand, rng: &mut Stream, centre: GridPoint, radius: f64, lobes: u32) -> Result<Crown, HandError> {
    hand.check()?;
    if !(3..=32).contains(&lobes) || !(radius.is_finite() && radius > 0.0) {
        return Err(HandError::Parameter("crown"));
    }
    let mut circles = vec![(centre, radius * CORE)];
    let phase = rng.unit();
    for i in 0..lobes {
        let turn = phase + (f64::from(i) + rng.range(-0.2, 0.2)) / f64::from(lobes);
        let r = radius * rng.range(LOBE.0, LOBE.1);
        circles.push((pt(add(v(centre), mul(rotate([1.0, 0.0], turn), radius - r)))?, r));
    }
    Crown::of(hand, circles)
}

/// The core's radius, as a share of the crown's.
const CORE: f64 = 0.62;

/// The least and most radius of a lobe, as a share of the crown's.
const LOBE: (f64, f64) = (0.30, 0.42);

/// The most a length of a crown given to [`Crown::of`] may be off, as a share of the crown's
/// radius, however loose the hand.
const SLACK: f64 = 0.01;

impl Crown {
    /// The crown that is the union of the discs of `circles` (centre and radius in quanta), shaped
    /// as [`crown`] makes it: the core first, of radius 0.62 of the crown's radius `R`, then 3 to
    /// 32 lobes in order round its centre (turning from `x` towards `y`, once round), each of
    /// radius 0.30 to 0.42 of `R` with its centre `R` less its radius from the core's, so its far
    /// edge touches the crown's radius, and each lobe's disc reaching inside the core's. Lengths
    /// may be off by the hand's flattening tolerance, but never by more than a hundredth of `R`
    /// (a looser hand does not admit other shapes), plus a quantum of rounding. Any other
    /// arrangement is refused (`HandError::Parameter("crown")`): [`shade`] is sound only for these.
    pub fn of(hand: &Hand, circles: Vec<(GridPoint, f64)>) -> Result<Crown, HandError> {
        hand.check()?;
        if !in_family(&circles, hand.tolerance * 1024.0) {
            return Err(HandError::Parameter("crown"));
        }
        let limits = Limits::default();
        let discs = circles.iter().map(|&(at, r)| disc(at, Mu(r / 1024.0), hand.tolerance(), DISC_POINTS, &limits)).collect::<Result<Vec<_>, _>>()?;
        let regions = discs.iter().map(|d| region(std::slice::from_ref(d))).collect::<Result<Vec<_>, _>>()?;
        Ok(Crown { region: union_all(regions)?, discs, circles })
    }

    /// The crown's region: the union of its discs.
    pub fn region(&self) -> &MultiPolygon {
        &self.region
    }

    /// The discs the crown is the union of: the core first, then the lobes in order round it.
    pub fn discs(&self) -> &[Ring] {
        &self.discs
    }

    /// Each disc's centre and radius in quanta, in the order of [`Crown::discs`].
    pub fn circles(&self) -> &[(GridPoint, f64)] {
        &self.circles
    }
}

/// Whether `circles` are shaped as [`crown`] makes them (see [`Crown::of`]), each length within
/// `tolerance` quanta, capped at [`SLACK`] of the crown's radius, and a quantum.
fn in_family(circles: &[(GridPoint, f64)], tolerance: f64) -> bool {
    let Some((&(core, r0), lobes)) = circles.split_first() else { return false };
    if !(3..=32).contains(&lobes.len()) || !(r0.is_finite() && r0 > 0.0) {
        return false;
    }
    let big = r0 / CORE;
    let slack = tolerance.min(big * SLACK) + 1.0;
    let offsets: Vec<V> = lobes.iter().map(|&(at, _)| sub(v(at), v(core))).collect();
    // Each lobe's disc reaches inside the core's, whatever the slack: the middle fill needs it.
    let shaped = lobes.iter().zip(&offsets).all(|(&(_, r), &o)| {
        r.is_finite() && r >= big * LOBE.0 - slack && r <= big * LOBE.1 + slack && (length(o) - (big - r)).abs() <= slack && length(o) - r < r0
    });
    // In order once round: each step to the next lobe turns forwards by less than half a turn,
    // and exactly one step passes the first lobe's direction (the last, back to it).
    let cross = |a: V, b: V| a[0] * b[1] - a[1] * b[0];
    let steps = || offsets.iter().zip(offsets.iter().cycle().skip(1));
    let forwards = steps().all(|(&a, &b)| cross(a, b) > 0.0);
    let first = offsets[0];
    let rounds = steps().filter(|&(&a, &b)| cross(a, first) > 0.0 && cross(first, b) >= 0.0).count();
    shaped && forwards && rounds == 1
}

/// The part of `crown` in shade: what the crown keeps after a copy of it, its notches rounded with
/// radius `depth / 2`, is moved `depth` quanta towards the hand's light. A crescent along each lobe
/// facing away from the light, widest where the lobe faces straight away; none on the side facing
/// the light.
///
/// The rounded copy is the crown closed by a disc of radius `rho = depth / 2`: every place such a
/// disc cannot reach from outside is filled. Each notch of the outline, wherever two discs' circles
/// meet (two lobes, or a lobe and the core), is rounded by the disc of radius `rho` that touches
/// both from outside. Its centre is a corner of the outline of the crown's discs grown by `rho`:
/// a point where two grown circles cross that no third grown disc covers. Taking every such
/// corner, of every pair of discs (the core's with each lobe's too, which sparse lobes leave
/// exposed), rounds every notch the outline has; a gap narrower than `2 rho` between two lobes is
/// bridged by the one disc that touches both.
///
/// Refused (`HandError::Parameter("crown shade")`) unless `rho` is more than the farthest lobe
/// centre's distance from the core's centre less the core's radius (0.08 of the crown's radius at
/// most, so a depth of 0.16 of it or more always does): a smaller rounding disc could lie in the
/// core's dip between two lobes, which the fillet fills (see the module's note).
pub fn shade(hand: &Hand, crown: &Crown, depth: f64) -> Result<MultiPolygon, HandError> {
    hand.check()?;
    let rho = depth / 2.0;
    let Some((&(core, r0), lobes)) = crown.circles.split_first() else { return Err(HandError::Parameter("crown shade")) };
    let dip = lobes.iter().map(|&(at, _)| length(sub(v(at), v(core)))).fold(0.0, f64::max) - r0;
    if !(depth.is_finite() && depth > 0.0 && rho > dip) {
        return Err(HandError::Parameter("crown shade"));
    }
    let middle = v(core);
    let grown: Vec<(V, f64)> = crown.circles.iter().map(|&(at, r)| (v(at), r + rho)).collect();
    let mut closed = vec![crown.region.clone()];
    for (i, &a) in grown.iter().enumerate() {
        for (j, &b) in grown.iter().enumerate().skip(i + 1) {
            for f in crossings(a, b).into_iter().flatten() {
                let covered = grown.iter().enumerate().any(|(k, &(c, r))| k != i && k != j && length(sub(f, c)) < r);
                if !covered {
                    closed.push(fillet(hand, middle, a, b, f, rho)?);
                }
            }
        }
    }
    let closed = union_all(closed)?;
    let by = pt(mul(hand.light()?, depth))?;
    let moved: Vec<Vec<GridPoint>> = closed.rings().map(|r| r.points().iter().map(|p| GridPoint::new(p.x + by.x, p.y + by.y)).collect()).collect();
    combine(&crown.region, &region(&moved)?, BoolOp::Difference)
}

/// Where the circles `a` and `b` (centre, radius) cross: both points, or `None` when they do not
/// (one holds the other, they are apart, or they only just touch, the two points less than two
/// quanta apart, where the notch between them is too slight to round).
fn crossings(a: (V, f64), b: (V, f64)) -> Option<[V; 2]> {
    let ((ca, ra), (cb, rb)) = (a, b);
    let ab = sub(cb, ca);
    let d = length(ab);
    if !(d > (ra - rb).abs() && d < ra + rb) {
        return None;
    }
    let along = (ra * ra - rb * rb + d * d) / (2.0 * d);
    let off = (ra * ra - along * along).max(0.0).sqrt();
    if off < 1.0 {
        return None;
    }
    let foot = add(ca, mul(ab, along / d));
    let side = mul([-ab[1], ab[0]], off / d);
    Some([add(foot, side), sub(foot, side)])
}

/// What fills the notch between the discs whose circles grown by `rho` are `a` and `b`, rounded
/// by the disc of radius `rho` round `f`, a point where the grown circles cross: the quadrilateral
/// from each centre to where that disc touches its disc, less that disc. Where two lobes do not
/// meet but come within `2 rho` of each other, the notch between them holds the core's dip, which
/// reaches past the line between their centres: the crown's `middle` then joins the polygon, so
/// the fill takes in the triangle from the two lobes' centres to it (inside the crown but for
/// that dip, as the module's note says).
fn fillet(hand: &Hand, middle: V, a: (V, f64), b: (V, f64), f: V, rho: f64) -> Result<MultiPolygon, HandError> {
    let touch = |(c, r): (V, f64)| add(c, mul(sub(f, c), (r - rho) / r));
    let mut corners = vec![pt(a.0)?, pt(touch(a))?, pt(touch(b))?, pt(b.0)?];
    let side = |p: V| dot(perp(sub(b.0, a.0)), sub(p, a.0));
    if side(f) * side(middle) < 0.0 {
        corners.push(pt(middle)?);
    }
    let round = disc(pt(f)?, Mu(rho / 1024.0), hand.tolerance(), DISC_POINTS, &Limits::default())?;
    combine(&region(&[corners])?, &region(&[round])?, BoolOp::Difference)
}
