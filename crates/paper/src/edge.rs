//! The sheet's edge: the R3.3a spike's border displacement and edge wear, made canonical.
//!
//! **The walk.** The page rectangle's perimeter is walked at steps of a coordinate `s` (`0` at
//! the top left corner, clockwise as the map is seen). Each sample moves inward from the page's
//! edge along a fixed ray: the side's normal, or within the margin of a corner a ray that fans
//! round it (the smooth base normal of the spike, which keeps the outline robust, not the jagged
//! edge's). The rays of a corner all point at one centre, the margin in from it on both axes, so
//! neighbouring rays never cross before the margin's depth. Rays, noise and bites are keyed by
//! `s` and depend on no parameter, so raising a parameter only moves points further along their
//! rays: between two neighbouring rays the new chord lies beyond the old one, and the new outline
//! inside the old (but for rounding to the grid), and a sweep stays coherent.
//!
//! **The samples.** Every corner gets a run of samples at the full step from the margin before it
//! to the margin after it, whatever the page's size; the straight stretches between share what is
//! left of [`MAX_SAMPLES`], so a very long, thin page gets a coarser step only along its long
//! sides. Every sample lies in the band, the margin deep, along its own side (a corner's samples in
//! both of its sides' bands), and neighbours always share a band, so the whole edge between them
//! stays within the margin too.
//!
//! **The depth** along the ray is never negative and stays below the
//! [margin](crate::Sheet::margin): past three fifths of it, a depth eases towards it without
//! reaching it, so deep damage never flattens against the margin. It is the sum of:
//!
//! - jaggedness `j`, made one-sided so more jaggedness never moves a point outward:
//!   `j · (12·(1 + wobble) + 14·⁴√j·(1 + rough)·(½ + e) + 2.5·(1 + grit)·(0.4 + e) + 1.2·(1 + fibre))`
//!   units, each noise in `[−1, 1]` (wavelengths 420, 50, 7 and 2.6 units), where `e` in `[0, 1]`
//!   is the edge's damage envelope: a slow noise (900 units) raised round the damage clusters, so
//!   the edge is rough in places and quieter between;
//! - wear `w`, as rounder corners: what it takes to reach a rounded rectangle of radius
//!   `3 + 16·w` units along the ray (the spike's radius; 3 units without wear, and from
//!   recipe 10 less on an edge hardly torn, none on a straight one);
//! - wear `w`, as bites torn out of the edge, drawn as candidates whatever `w` is (stable
//!   streams) and active when their rank is below a share of `w`, deeper as `w` grows: up to 56
//!   nicks (round, mostly small, most of them gathered round seven damage clusters with quiet
//!   stretches between), 12 tears in the clusters (broad and asymmetric: each side its own width,
//!   with a shoulder part way down, and a broken, notched tip) and a lost piece at each corner
//!   (as broad as deep, shouldered too). Every bite's depth is roughened by the grit and fibre
//!   noise along the edge, so its sides are ragged, not drawn with a ruler.
//!
//! - burn `b` (recipe 4, D239), along the burnt stretches: where a slow noise (260 units) rises
//!   past a level that falls as `b` grows, a burn intensity `i` in `[0, 1]`, and there a smooth,
//!   scalloped depth `i·T + i·⁴√i·70·(0.85 + 0.35·scallop) + i·6·|crackle|` units (45 and 9
//!   units), where `T` is the deepest the jaggedness above can reach.
//!   It is not added to the torn depth above but taken as the larger of the two, so a burnt
//!   stretch is calm (the fire ate the torn fibre) and more burn still never moves a point
//!   outward. The char inside it is [`Edge::char_bands`].
//!
//! A unit is a thousandth of the page's shorter side, so the look does not depend on the page's
//! size. Only `+ − × ÷ √`, `floor` and `ceil`, `base::canon`'s rounding and the
//! crate's own noise are used: the trim outline is the same bit for bit on every target.

use fantasymapcraft_base::canon::{round_half_even, to_grid};
use fantasymapcraft_base::{Parallel, parallel};
use fantasymapcraft_geom::{GeomError, GridPoint};

use crate::noise::{Stream, derive, fbm1};
use crate::params::Drawn;

/// The depth of the band the edge lies in, as a share of the page's shorter side.
pub const MARGIN_SHARE: f64 = 0.08;
/// The most samples along the edge; past it the straight stretches get a coarser step (a very
/// long, thin page).
pub const MAX_SAMPLES: usize = 16_384;
/// The step between samples, in units.
const STEP_UNITS: f64 = 1.4;
/// The corner radius of the walk's base, in units: the rounding of a sheet without wear.
const BASE_RADIUS: f64 = 3.0;
/// The share of the margin past which a depth eases towards it.
const KNEE: f64 = 0.6;
/// Samples per job of the parallel walk.
const CHUNK: usize = 512;
/// Damage clusters along the edge.
const CLUSTERS: usize = 7;

// Feature streams: each draws from its own, so one parameter never reshuffles another.
const WOBBLE: u64 = 1;
const ROUGH: u64 = 2;
const FIBRE: u64 = 3;
const NICKS: u64 = 4;
const TEARS: u64 = 5;
const CORNERS: u64 = 6;
const GRIT: u64 = 7;
const ENVELOPE: u64 = 8;
const CLUSTER: u64 = 9;
const BURN: u64 = 10;
const SCALLOP: u64 = 11;
const CRACKLE: u64 = 12;
const CHAR_WIDTH: u64 = 13;

/// The char bands inside a burnt edge, widest first: how far in each reaches at full burn
/// (units), its ink and opacity. Stacked, they make a soft brown gradient deep in that darkens to
/// a nearly black lip (the spike's 14 bands as ten, in even steps of width's ratio).
pub const CHAR_BANDS: [(f64, [u8; 3], f64); 10] = [
    (62.0, CHAR_FAR, 0.05),
    (40.0, CHAR_FAR, 0.055),
    (26.0, CHAR_FAR, 0.06),
    (17.0, CHAR_FAR, 0.07),
    (11.0, CHAR_MID, 0.08),
    (8.0, CHAR_MID, 0.1),
    (6.0, CHAR_MID, 0.14),
    (4.5, CHAR_LIP, 0.25),
    (3.0, CHAR_LIP, 0.45),
    (1.8, CHAR_LIP, 0.7),
];
/// The darkened rim's bands (recipe 8), widest first: how far in each reaches (units) and its
/// opacity at age 1. Stacked, the edge darkens most at its very lip and fades inward over about
/// twenty units, following every nick and tear (the spike's stacked strokes of the outline).
pub const RIM_BANDS: [(f64, f64); 5] = [(22.0, 0.03), (11.0, 0.05), (5.0, 0.08), (2.2, 0.16), (0.9, 0.3)];

/// The most points the rim is built from: per band, the edge and its inner edge.
pub const MAX_RIM_POINTS: u64 = RIM_BANDS.len() as u64 * 2 * MAX_SAMPLES as u64;

/// The most points the char is built from, for a caller's budget: per band, each burnt run's
/// samples twice (the edge and the inner edge) and an unburnt sample at each end, at most four
/// points for each of [`MAX_SAMPLES`].
pub const MAX_CHAR_POINTS: u64 = CHAR_BANDS.len() as u64 * 4 * MAX_SAMPLES as u64;

/// Char's inks: at the lip, a little in, and deep in.
const CHAR_LIP: [u8; 3] = [22, 15, 10];
const CHAR_MID: [u8; 3] = [66, 36, 16];
const CHAR_FAR: [u8; 3] = [136, 84, 38];

/// `3t² − 2t³`: from 0 at 0 to 1 at 1, flat at both ends.
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One side of a torn bite: from its rim (`x = 1`) the depth falls to `level` at the shoulder
/// `at`, then on down to the full depth at the tip, which is `tip` of the side wide.
#[derive(Clone, Copy, Debug)]
struct Side {
    half: f64,
    at: f64,
    level: f64,
}

/// A side `half` wide with its shoulder drawn from `stream`: at a share in `at` of the way out,
/// a share in `level` of the depth.
fn shoulder(stream: &mut Stream, half: f64, at: (f64, f64), level: (f64, f64)) -> Side {
    Side { half, at: stream.range(at.0, at.1), level: stream.range(level.0, level.1) }
}

/// The shape of a bite's depth across its width.
#[derive(Clone, Copy, Debug)]
enum Profile {
    /// A round nick: `√(1 − x²)`.
    Nick,
    /// A torn piece: a shoulder each side and a broken tip, `tip` of each side wide, notched
    /// `notch` of the depth in its middle.
    Torn { tip: f64, notch: f64 },
}

/// A piece worn out of the edge: centred at `s`, its two sides each with its own width and
/// shoulder, `depth` deep at the tip (quanta).
#[derive(Clone, Copy, Debug)]
struct Bite {
    s: f64,
    sides: [Side; 2],
    depth: f64,
    profile: Profile,
}

impl Bite {
    /// The share of the depth at `d` (quanta, signed) from the bite's middle: 0 outside it.
    fn at(&self, d: f64) -> f64 {
        let side = if d < 0.0 { self.sides[0] } else { self.sides[1] };
        let x = d.abs() / side.half;
        if x >= 1.0 {
            return 0.0;
        }
        match self.profile {
            Profile::Nick => (1.0 - x * x).sqrt(),
            Profile::Torn { tip, notch } => {
                if x > side.at {
                    side.level * smooth((1.0 - x) / (1.0 - side.at))
                } else if x > tip {
                    side.level + (1.0 - side.level) * smooth((side.at - x) / (side.at - tip))
                } else {
                    let t = 1.0 - x / tip;
                    1.0 - notch * t * t
                }
            }
        }
    }
}

/// One sample of the walk, for the char: its sharp coordinate, ray, edge depth, how burnt it is
/// and its point on the grid.
#[derive(Clone, Copy, Debug)]
struct Sample {
    s: f64,
    p: [f64; 2],
    n: [f64; 2],
    depth: f64,
    burnt: f64,
    at: GridPoint,
}

/// A damage cluster: centred at `s`, `spread` wide each side (quanta).
#[derive(Clone, Copy, Debug)]
struct Cluster {
    s: f64,
    spread: f64,
}

/// A lattice for one noise along the edge: `steps` whole wavelengths round the perimeter.
#[derive(Clone, Copy, Debug)]
struct Lattice {
    seed: u64,
    steps: i64,
    octaves: u32,
}

/// The edge of one sheet on a page of `w` × `h` quanta, ready to walk.
pub(crate) struct Edge {
    w: f64,
    h: f64,
    /// A unit: a thousandth of the shorter side, in quanta.
    u: f64,
    /// The worn corner radius, in quanta: at least `radius`.
    worn: f64,
    /// The margin, in quanta.
    margin: f64,
    /// The sharp perimeter, in quanta.
    perimeter: f64,
    jaggedness: f64,
    /// The burn share (0 below recipe 4).
    burn: f64,
    wobble: Lattice,
    rough: Lattice,
    grit: Lattice,
    fibre: Lattice,
    envelope: Lattice,
    burnt: Lattice,
    scallop: Lattice,
    crackle: Lattice,
    char_width: Lattice,
    clusters: Vec<Cluster>,
    bites: Vec<Bite>,
}

/// `a − b` on a loop of length `l`, in `[−l/2, l/2]`, for `a` and `b` in `[0, l)`.
fn around(a: f64, b: f64, l: f64) -> f64 {
    let d = a - b;
    if d > l * 0.5 {
        d - l
    } else if d < -l * 0.5 {
        d + l
    } else {
        d
    }
}

/// `x` brought into `[0, l)` for `x` in `[−l, 2l)`.
fn wrap(x: f64, l: f64) -> f64 {
    if x < 0.0 {
        x + l
    } else if x >= l {
        x - l
    } else {
        x
    }
}

impl Edge {
    /// The edge of a page `w` × `h` quanta (both positive) with the drawn parameters, how much of
    /// [`BASE_RADIUS`] its corners have (0 to 1), the burn share (0 for a recipe that does not draw burn) and a seed.
    pub(crate) fn new(w: f64, h: f64, drawn: &Drawn, round: f64, burn: f64, seed: u64) -> Self {
        let u = w.min(h) / 1000.0;
        let perimeter = 2.0 * (w + h);
        let units = perimeter / u;
        let lattice = |feature: u64, wavelength: f64, octaves: u32| {
            // A whole number of wavelengths round the edge, so it closes without a seam.
            let steps = round_half_even(units / wavelength).max(1.0) as i64;
            Lattice { seed: derive(seed, feature), steps, octaves }
        };
        let wear = drawn.wear;
        let mut clusters = Vec::with_capacity(CLUSTERS);
        let mut draw = Stream::new(derive(seed, CLUSTER));
        for _ in 0..CLUSTERS {
            clusters.push(Cluster { s: draw.unit() * perimeter, spread: draw.range(90.0, 300.0) * u });
        }
        // Somewhere within `share` of a cluster's spread of its centre, nearer the middle.
        let near = |draw: &mut Stream, c: Cluster, share: f64| wrap(c.s + (draw.unit() + draw.unit() - 1.0) * c.spread * share, perimeter);
        let mut bites = Vec::new();
        let mut nicks = Stream::new(derive(seed, NICKS));
        for _ in 0..56 {
            let (rank, pick) = (nicks.unit(), nicks.unit());
            // One nick in five lands anywhere; the rest in a cluster.
            let s = match clusters.get((pick * 1.25 * CLUSTERS as f64) as usize) {
                Some(&c) => near(&mut nicks, c, 1.0),
                None => nicks.unit() * perimeter,
            };
            // Mostly small: 1.5 to 10.5 units each side, skewed small, each side its own.
            let t = nicks.unit();
            let half = (1.5 + 9.0 * t * t) * u;
            let sides = [half * nicks.range(0.6, 1.4), half * nicks.range(0.6, 1.4)].map(|half| Side { half, at: 1.0, level: 1.0 });
            let depth = half * nicks.range(0.6, 1.5);
            if rank < wear * 0.9 {
                bites.push(Bite { s, sides, depth: depth * (0.6 + 0.6 * wear), profile: Profile::Nick });
            }
        }
        let mut tears = Stream::new(derive(seed, TEARS));
        for _ in 0..12 {
            let rank = tears.unit();
            let c = clusters.get((tears.unit() * CLUSTERS as f64) as usize).copied().unwrap_or(Cluster { s: 0.0, spread: 0.0 });
            let s = near(&mut tears, c, 0.6);
            // Broad: each side 14 to 40 units, the other side half to nearly twice as wide, and
            // never much deeper than a side is wide.
            let half = tears.range(14.0, 40.0) * u;
            let other = half * tears.range(0.5, 1.8);
            let sides = [shoulder(&mut tears, half, (0.45, 0.8), (0.25, 0.6)), shoulder(&mut tears, other, (0.45, 0.8), (0.25, 0.6))];
            let (depth, tip, notch) = ((half + other) * 0.5 * tears.range(0.55, 1.2), tears.range(0.18, 0.4), tears.range(0.0, 0.4));
            if rank < wear * 0.5 {
                bites.push(Bite { s, sides, depth: depth * (0.45 + 0.55 * wear), profile: Profile::Torn { tip, notch } });
            }
        }
        let mut corners = Stream::new(derive(seed, CORNERS));
        for corner in [0.0, w, w + h, 2.0 * w + h] {
            let (rank, depth) = (corners.unit(), corners.range(8.0, 38.0) * u);
            let offset = corners.range(-0.5, 0.5) * depth;
            let (left, right) = (depth * corners.range(1.0, 1.9), depth * corners.range(1.0, 1.9));
            let sides = [shoulder(&mut corners, left, (0.45, 0.8), (0.3, 0.65)), shoulder(&mut corners, right, (0.45, 0.8), (0.3, 0.65))];
            let (tip, notch) = (corners.range(0.12, 0.35), corners.range(0.0, 0.3));
            if rank < wear * 0.75 {
                let s = wrap(corner + offset, perimeter);
                bites.push(Bite { s, sides, depth: depth * (0.4 + 0.6 * wear), profile: Profile::Torn { tip, notch } });
            }
        }
        Self {
            w,
            h,
            u,
            worn: u * (BASE_RADIUS * round + 16.0 * wear),
            // Whole quanta, so a point within it stays within it once on the grid.
            margin: (MARGIN_SHARE * w.min(h)).floor(),
            perimeter,
            jaggedness: drawn.jaggedness,
            burn,
            wobble: lattice(WOBBLE, 420.0, 3),
            rough: lattice(ROUGH, 50.0, 6),
            grit: lattice(GRIT, 7.0, 2),
            fibre: lattice(FIBRE, 2.6, 1),
            envelope: lattice(ENVELOPE, 900.0, 2),
            burnt: lattice(BURN, 260.0, 3),
            scallop: lattice(SCALLOP, 45.0, 2),
            crackle: lattice(CRACKLE, 9.0, 1),
            char_width: lattice(CHAR_WIDTH, 30.0, 3),
            clusters,
            bites,
        }
    }

    /// The margin, in quanta.
    pub(crate) fn margin(&self) -> f64 {
        self.margin
    }

    /// The noise of `lattice` at `s`.
    fn noise(&self, lattice: Lattice, s: f64) -> f64 {
        fbm1(lattice.seed, s / self.perimeter * lattice.steps as f64, lattice.steps, lattice.octaves)
    }

    /// The corners: the sharp point and the way into the page from it.
    fn corners(&self) -> [([f64; 2], [f64; 2]); 4] {
        let (w, h) = (self.w, self.h);
        [([0.0, 0.0], [1.0, 1.0]), ([w, 0.0], [-1.0, 1.0]), ([w, h], [-1.0, -1.0]), ([0.0, h], [1.0, -1.0])]
    }

    /// How far `p` must move along `−n` to be inside the rectangle with corners worn round to
    /// the radius [`Edge::worn`]: 0 outside the corner squares. A larger radius gives a rounded
    /// rectangle inside the smaller one's, so the distance only grows with wear.
    fn rounding(&self, p: [f64; 2], n: [f64; 2]) -> f64 {
        let r = self.worn;
        for (at, into) in self.corners() {
            let c = [at[0] + r * into[0], at[1] + r * into[1]];
            let q = [p[0] - c[0], p[1] - c[1]];
            // Within the corner's square: past the circle's centre towards the corner on both axes.
            if q[0] * into[0] < 0.0 && q[1] * into[1] < 0.0 {
                let far = q[0] * q[0] + q[1] * q[1] - r * r;
                if far <= 0.0 {
                    return 0.0;
                }
                // |q − t·n| = r: t² − 2t(q·n) + far = 0, the nearer root.
                let along = q[0] * n[0] + q[1] * n[1];
                let disc = along * along - far;
                return if disc >= 0.0 { (along - disc.sqrt()).max(0.0) } else { 0.0 };
            }
        }
        0.0
    }

    /// The sample's ray at sharp coordinate `s`: its origin on the page's edge and its outward
    /// normal, relative to the page's corner. Within the margin of a corner the rays fan round it,
    /// each pointing away from a centre the margin in from the corner on both axes, so they turn
    /// smoothly from one side's normal to the other's and converge, never meeting before the
    /// margin's depth.
    fn ray(&self, s: f64) -> ([f64; 2], [f64; 2]) {
        let (w, h, m) = (self.w, self.h, self.margin);
        let (p, side) = if s < w {
            ([s, 0.0], [0.0, -1.0])
        } else if s < w + h {
            ([w, s - w], [1.0, 0.0])
        } else if s < 2.0 * w + h {
            ([w - (s - w - h), h], [0.0, 1.0])
        } else {
            ([0.0, h - (s - 2.0 * w - h)], [-1.0, 0.0])
        };
        for (at, into) in self.corners() {
            if (p[0] - at[0]).abs() < m && (p[1] - at[1]).abs() < m {
                let q = [p[0] - (at[0] + m * into[0]), p[1] - (at[1] + m * into[1])];
                // At least the margin long: the centre is the margin in on both axes.
                let len = (q[0] * q[0] + q[1] * q[1]).sqrt();
                return (p, [q[0] / len, q[1] / len]);
            }
        }
        (p, side)
    }

    /// The damage envelope at `s`, in `[0, 1]`: a slow noise, raised round each cluster.
    fn envelope(&self, s: f64) -> f64 {
        let mut e = 0.5 + 0.5 * self.noise(self.envelope, s);
        for c in &self.clusters {
            let d = around(s, c.s, self.perimeter).abs() / c.spread;
            if d < 1.0 {
                let bump = (1.0 - d * d) * (1.0 - d * d);
                e = e.max(bump);
            }
        }
        e.clamp(0.0, 1.0)
    }

    /// How deep jaggedness and the bites put the edge at `s`, in quanta: at least 0.
    fn depth(&self, s: f64) -> f64 {
        let (j, u) = (self.jaggedness, self.u);
        let fibre = self.noise(self.fibre, s);
        let grit = self.noise(self.grit, s);
        let mut depth = 0.0;
        if j > 0.0 {
            let e = self.envelope(s);
            let wobble = self.noise(self.wobble, s);
            let rough = self.noise(self.rough, s);
            let fine = 2.5 * (1.0 + grit) * (0.4 + e) + 1.2 * (1.0 + fibre);
            depth += j * (12.0 * (1.0 + wobble) + 14.0 * j.sqrt().sqrt() * (1.0 + rough) * (0.5 + e) + fine) * u;
        }
        // Ragged sides: every bite's depth, in [0.55, 1.45] of itself along the edge.
        let ragged = 1.0 + 0.3 * grit + 0.15 * fibre;
        for b in &self.bites {
            depth += b.depth * b.at(around(s, b.s, self.perimeter)) * ragged;
        }
        depth
    }

    /// How burnt the edge is at `s`, in `[0, 1]`: 0 without burn, and never less as burn grows.
    fn burnt(&self, s: f64) -> f64 {
        if self.burn <= 0.0 {
            return 0.0;
        }
        let n = self.noise(self.burnt, s);
        ((n + 0.55 - (1.0 - self.burn) * 1.25) / 0.7).clamp(0.0, 1.0)
    }

    /// How deep the fire put the edge at `s`, in quanta: smooth scallops, 0 where it is not burnt.
    fn burn_depth(&self, s: f64) -> f64 {
        let i = self.burnt(s);
        if i <= 0.0 {
            return 0.0;
        }
        let (u, j) = (self.u, self.jaggedness);
        // The deepest the torn edge's jaggedness reaches (each noise at 1, the envelope at 1), so a
        // fully burnt stretch lies past it: smooth scallops, the torn fibre burnt away.
        let torn = j * (24.0 + 42.0 * j.sqrt().sqrt() + 9.4) * u;
        i * torn + i * i.sqrt().sqrt() * 70.0 * u * (0.85 + 0.35 * self.noise(self.scallop, s)) + i * 6.0 * u * self.noise(self.crackle, s).abs()
    }

    /// `depth` eased below the margin: itself up to [`KNEE`] of it, then towards it, never
    /// reaching it, and never falling as `depth` grows.
    fn eased(&self, depth: f64) -> f64 {
        let (m, knee) = (self.margin, KNEE * self.margin);
        if depth <= knee {
            return depth.max(0.0);
        }
        let (past, room) = (depth - knee, m - knee);
        knee + room * past / (past + room)
    }

    /// The edge's depth at `s` along its ray, in quanta: the torn edge or the burnt one,
    /// whichever is deeper, with the rounding, eased below the margin.
    fn edge_depth(&self, s: f64, p: [f64; 2], n: [f64; 2]) -> f64 {
        self.eased(self.depth(s).max(self.burn_depth(s)) + self.rounding(p, n)).min(self.margin)
    }

    /// How far along its ray a point at `s` may lie and stay on its own side of its neighbours:
    /// a corner's rays meet at its centre, so short of it; a side's never meet.
    fn reach(&self, p: [f64; 2]) -> f64 {
        let m = self.margin;
        for (at, into) in self.corners() {
            if (p[0] - at[0]).abs() < m && (p[1] - at[1]).abs() < m {
                let q = [p[0] - (at[0] + m * into[0]), p[1] - (at[1] + m * into[1])];
                return 0.95 * (q[0] * q[0] + q[1] * q[1]).sqrt();
            }
        }
        self.w.max(self.h)
    }

    /// The point `depth` quanta in along the ray `(p, n)` on the grid, offset by `origin`.
    fn place(&self, p: [f64; 2], n: [f64; 2], depth: f64, origin: GridPoint) -> Result<GridPoint, GeomError> {
        let x = (p[0] - n[0] * depth).clamp(0.0, self.w);
        let y = (p[1] - n[1] * depth).clamp(0.0, self.h);
        match (to_grid(x), to_grid(y)) {
            (Some(x), Some(y)) => Ok(GridPoint::new(origin.x.saturating_add(x), origin.y.saturating_add(y))),
            _ => Err(GeomError::NotOnGrid),
        }
    }

    /// The sample at sharp coordinate `s` on the grid, offset by the page's corner `origin`.
    fn point(&self, s: f64, origin: GridPoint) -> Result<GridPoint, GeomError> {
        let (p, n) = self.ray(s);
        self.place(p, n, self.edge_depth(s, p, n), origin)
    }

    /// The char, one list of loops per [`CHAR_BANDS`] band in its order, or none without burn:
    /// along each burnt run of the edge, a closed piece from the edge in to the band's inner edge,
    /// each sample of the walk moved further in along its ray by the band's width times how burnt
    /// the edge is there, varied along the edge, and short of where a corner's rays meet. A run
    /// starts and ends at an unburnt sample, where the width is 0, so its piece closes on the edge;
    /// an edge burnt all round is one band, its edge and its inner edge reversed. Joined in order
    /// on `parallel`, as the walk is.
    pub(crate) fn char_bands(&self, origin: GridPoint, parallel: &dyn Parallel) -> Result<Vec<Vec<Vec<GridPoint>>>, GeomError> {
        if self.burn <= 0.0 {
            return Ok(Vec::new());
        }
        let at = self.samples();
        let jobs: Vec<&[f64]> = at.chunks(CHUNK).collect();
        // Each sample's ray, edge depth and burn, once for every band.
        let parts = parallel::map(parallel, &jobs, |chunk| {
            chunk
                .iter()
                .map(|&s| {
                    let (p, n) = self.ray(s);
                    let depth = self.edge_depth(s, p, n);
                    Ok(Sample { s, p, n, depth, burnt: self.burnt(s), at: self.place(p, n, depth, origin)? })
                })
                .collect::<Result<Vec<_>, GeomError>>()
        });
        let mut walk = Vec::with_capacity(at.len());
        for part in parts {
            walk.extend(part?);
        }
        // Start at an unburnt sample, so no run wraps past the end; none: burnt all round.
        let start = walk.iter().position(|w| w.burnt <= 0.0);
        if let Some(k) = start {
            walk.rotate_left(k);
        }
        let mut bands = Vec::with_capacity(CHAR_BANDS.len());
        for (k, &(width, ink, _)) in CHAR_BANDS.iter().enumerate() {
            // The black crust at the lip is as wide wherever the edge has begun to burn; the
            // gradient deeper in grows with how burnt it is.
            let crust = if ink == CHAR_LIP { 1.0 } else { 0.15 };
            let vary = Lattice { seed: derive(self.char_width.seed, k as u64), ..self.char_width };
            let inner = |w: &Sample| -> Result<GridPoint, GeomError> {
                let Sample { s, p, n, depth, burnt: i, .. } = *w;
                let begun = (i / 0.08).min(1.0);
                let wide = width * i.max(begun * crust) * self.u * (0.65 + 0.35 * (1.0 + self.noise(vary, s)));
                self.place(p, n, (depth + wide).min(self.reach(p).max(depth)), origin)
            };
            let mut loops = Vec::new();
            if start.is_none() {
                let outer: Vec<GridPoint> = walk.iter().map(|w| w.at).collect();
                let mut back = walk.iter().map(&inner).collect::<Result<Vec<_>, _>>()?;
                back.reverse();
                loops.push(outer);
                loops.push(back);
            } else {
                let mut j = 0;
                while j < walk.len() {
                    if walk.get(j).is_some_and(|w| w.burnt > 0.0) {
                        // The run and the unburnt sample each side of it (the last wraps to the first).
                        let from = j - 1;
                        let mut to = j;
                        while walk.get(to).is_some_and(|w| w.burnt > 0.0) {
                            to += 1;
                        }
                        let run: Vec<_> = (from..=to).filter_map(|x| walk.get(x % walk.len())).collect();
                        let mut piece: Vec<GridPoint> = run.iter().map(|w| w.at).collect();
                        for w in run.iter().rev() {
                            piece.push(inner(w)?);
                        }
                        loops.push(piece);
                        j = to;
                    }
                    j += 1;
                }
            }
            bands.push(loops);
        }
        Ok(bands)
    }

    /// The rim, one band per [`RIM_BANDS`] entry in its order: the edge all round and, reversed,
    /// the edge with each sample moved further in along its ray by the band's width, short of
    /// where a corner's rays meet, so each band is a ring just inside the edge that follows it.
    /// Joined in order on `parallel`, as the walk is.
    pub(crate) fn rim_bands(&self, origin: GridPoint, parallel: &dyn Parallel) -> Result<Vec<[Vec<GridPoint>; 2]>, GeomError> {
        let at = self.samples();
        let jobs: Vec<&[f64]> = at.chunks(CHUNK).collect();
        let parts = parallel::map(parallel, &jobs, |chunk| {
            chunk
                .iter()
                .map(|&s| {
                    let (p, n) = self.ray(s);
                    let depth = self.edge_depth(s, p, n);
                    let inner = RIM_BANDS
                        .iter()
                        .map(|&(width, _)| self.place(p, n, (depth + width * self.u).min(self.reach(p).max(depth)), origin))
                        .collect::<Result<Vec<_>, GeomError>>()?;
                    Ok((self.place(p, n, depth, origin)?, inner))
                })
                .collect::<Result<Vec<_>, GeomError>>()
        });
        let mut walk = Vec::with_capacity(at.len());
        for part in parts {
            walk.extend(part?);
        }
        let outer: Vec<GridPoint> = walk.iter().map(|(at, _)| *at).collect();
        Ok((0..RIM_BANDS.len())
            .map(|k| {
                let back: Vec<GridPoint> = walk.iter().rev().filter_map(|(_, inner)| inner.get(k).copied()).collect();
                [outer.clone(), back]
            })
            .collect())
    }

    /// Where the samples are along the edge: a run at the full step through each corner, from the
    /// margin before it to the margin after it, and what is left of [`MAX_SAMPLES`] shared by the
    /// straight stretches between, at least their ends (see the [module](self)).
    fn samples(&self) -> Vec<f64> {
        let (w, h, m) = (self.w, self.h, self.margin);
        let base = STEP_UNITS * self.u;
        // Each corner's run is two halves, one at each end of a side; at most 8 · 58 samples.
        let half = (m / base).ceil().max(1.0) as usize;
        let budget = MAX_SAMPLES.saturating_sub(8 * half).max(8);
        let straight = self.perimeter - 8.0 * m;
        // At most `budget − 4` steps along the four stretches, plus at most one each for the floor.
        let step = base.max(straight / (budget - 4) as f64);
        let mut at = Vec::with_capacity(MAX_SAMPLES);
        let mut run = |start: f64, len: f64, n: usize| at.extend((0..n).map(|i| start + len * i as f64 / n as f64));
        for (start, len) in [(0.0, w), (w, h), (w + h, w), (2.0 * w + h, h)] {
            let mid = len - 2.0 * m;
            run(start, m, half);
            run(start + m, mid, ((mid / step).floor() as usize).max(1));
            run(start + len - m, m, half);
        }
        at
    }

    /// How many samples the edge is drawn from, at most [`MAX_SAMPLES`].
    pub(crate) fn sample_count(&self) -> u64 {
        self.samples().len() as u64
    }

    /// The edge as a closed loop of grid points, clockwise as the map is seen, from the page's
    /// top left corner. The samples are split into jobs on `parallel` and joined in order, so one
    /// worker and many give the same loop.
    pub(crate) fn walk(&self, origin: GridPoint, parallel: &dyn Parallel) -> Result<Vec<GridPoint>, GeomError> {
        let at = self.samples();
        let n = at.len();
        let jobs: Vec<&[f64]> = at.chunks(CHUNK).collect();
        let parts = parallel::map(parallel, &jobs, |chunk| chunk.iter().map(|&s| self.point(s, origin)).collect::<Result<Vec<_>, _>>());
        let mut points = Vec::with_capacity(n);
        for part in parts {
            points.extend(part?);
        }
        Ok(points)
    }
}
