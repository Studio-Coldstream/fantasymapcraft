//! The rolled sheet's surface (D239 RP1; D17, D20, D23, D25): per rolled edge, a roll the flat
//! sheet and the map on it are shown on, never applied to the stored map. Ported from the R3.3a
//! spike's checked roll (`plan/spikes/vector-paper/src/curl.rs`, rounds 3–10, against Blender;
//! our own code) and made canonical.
//!
//! **Frame.** One unit `u` is a thousandth of the page's shorter side. Each roll has an outward
//! direction `n` in the sheet's plane (towards its edge, turned by the skew), an axis `ax`
//! across it, and a start line through `p0`, as far inside the sheet's edge (its trimmed
//! outline's bounds) as the paper the roll needs; a torn edge then rolls a little less.
//! A flat point `p` has axis coordinate `a = (p − p0)·ax` and paper length past the start line
//! `u = (p − p0)·n`; a point with `u ≤ 0` stays flat.
//!
//! **Section.** One per column, every 6 u along the axis (at most [`MAX_COLUMNS`]), sampled every
//! half unit by arc length: `θ' = smooth(s ÷ onset) · w(θ) ÷ r(θ)`, `V' = cos θ`, `Z' = sin θ`, with
//! Z kept on or above the table. The radius shrinks by `gap` a turn (a loose spiral) and is
//! dented by the wear; `w` flattens the side the roll rests on. So each column is isometric along
//! `u`: the paper does not stretch across the roll.
//!
//! **Along the axis** the radius varies: taper, waviness, and each free end's flare (D25, its last
//! 18 % opening wider). Columns are independent, so where the radius changes along the axis the
//! paper stretches a little along it (the spike measured it; ROLL-REFERENCE §5).
//!
//! **Where the map lies** (D330). A map runs into its rolls, or lies whole on the flat part: then its sheet is larger than its page at
//! the rolled edges ([`beyond`]), by the paper the turns take and as much as the roll reaches back over the sheet, and the rolls are that paper.
//!
//! **From the document** ([`RollSurface`]): turns, looseness, taper (× 0.34, the spike's widest),
//! skew (× 2°), waviness (× 0.1, a little past the spike's 0.08), each end's flare; the wear comes from the sheet's edge wear.
//! Corner curls, crushed ends, part-rolls and bowed side edges are not made yet.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor`, `ceil`, `round`, comparisons, `canon_sin_cos` and this
//! crate's streams and noise.

use fantasymapcraft_base::Parallel;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::parallel::map;
use fantasymapcraft_doc::RollSurface;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::noise::{Stream, derive, fbm2};

const ROLL: u64 = 38;

const TAU: f64 = std::f64::consts::TAU;

/// The most columns a roll has: on a long edge they are spaced wider than 6 u.
pub const MAX_COLUMNS: usize = 512;

/// The most samples a column has: past them the roll's last sample holds.
pub const MAX_COLUMN_SAMPLES: usize = 2400;

/// The samples of the section that finds how much paper the turns take.
const PROBE: usize = 40_000;

/// A rolled edge of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RollEdge {
    Top,
    Bottom,
    Left,
    Right,
}

/// One roll: its frame and its table of sections.
#[derive(Clone, Debug, PartialEq)]
pub struct Roll {
    pub edge: RollEdge,
    /// The start line's point `p0`, in page quanta.
    pub origin: [f64; 2],
    /// `n`: in the sheet's plane, towards the rolled edge.
    pub outward: [f64; 2],
    /// `ax`: along the roll.
    pub axis: [f64; 2],
    /// The roll's radius at its middle before taper, waviness and flare, in quanta.
    pub radius: f64,
    a0: f64,
    da: f64,
    cols: usize,
    du: f64,
    nu: usize,
    /// `(θ, V, Z)` per column and sample.
    tab: Vec<[f64; 3]>,
    /// The paper each column has past the start line.
    ends: Vec<f64>,
}

/// `3t² − 2t³` on `[0, 1]`.
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A bell standing in for `e^(−x²)`: `(1 − x²/4)⁴`, zero past `|x| = 2`.
fn bell(x: f64) -> f64 {
    let t = 1.0 - x * x / 4.0;
    if t <= 0.0 { 0.0 } else { t * t * t * t }
}

/// One section: `(θ, V, Z)` every `du` for `nu` samples, from radius `r0` shrinking by `gap` a
/// turn, with the onset `onset`, the radius multiplier `m(θ)` and the resting side flattened by
/// `flat`. It ends early at the first sample that has turned as far as `until`.
fn section([r0, gap, onset, du]: [f64; 4], nu: usize, until: Option<f64>, m: &dyn Fn(f64) -> f64, flat: f64) -> Vec<[f64; 3]> {
    let (mut th, mut vv, mut zz) = (0.0f64, 0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(nu.min(MAX_COLUMN_SAMPLES));
    for k in 0..nu {
        out.push([th, vv, zz]);
        if until.is_some_and(|until| th >= until) {
            break;
        }
        let s = k as f64 * du;
        let r = (r0 * (1.0 - gap * th / TAU)).max(0.22 * r0) * m(th);
        let w = 1.0 - flat * 0.6 * bell((th - TAU) / 0.5);
        let kappa = smooth(s / onset) / r * w;
        let tm = th + 0.5 * kappa * du;
        let (sn, cs) = canon_sin_cos(tm / TAU);
        vv += cs * du;
        zz = (zz + sn * du).max(0.0);
        th += kappa * du;
    }
    out
}

/// The rolls of the sheet of a map on `page` whose trimmed outline is `outline`, one per rolled edge (top,
/// bottom, left, right), with `wear` (0 to 1) denting them; none for an empty outline or page. Where the sheet reaches past the
/// map (`RollSurface::whole_map`) they start as far past its edges as `beyond` says ([`beyond`]), and `outline` is that of the sheet it says.
pub fn rolls(surface: &RollSurface, wear: f64, page: GridRect, beyond: Option<&Beyond>, outline: &MultiPolygon, parallel: &dyn Parallel) -> Vec<Roll> {
    let points: Vec<[f64; 2]> = outline.rings().flat_map(|r| r.points().iter().map(|p| [p.x as f64, p.y as f64])).collect();
    let short = (page.max().x - page.min().x).min(page.max().y - page.min().y);
    if points.is_empty() || short <= 0 {
        return Vec::new();
    }
    let e = surface.edges;
    [(e.top, RollEdge::Top), (e.bottom, RollEdge::Bottom), (e.left, RollEdge::Left), (e.right, RollEdge::Right)]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, edge)| Roll::build(edge, surface, wear.clamp(0.0, 1.0), page, beyond.map(|s| s.of(edge)), &points, parallel))
        .collect()
}

impl RollEdge {
    /// This edge of `page`: a point on it and the unit vector out across it.
    pub fn of(self, page: GridRect) -> ([f64; 2], [f64; 2]) {
        let (lo, hi) = (page.min(), page.max());
        let corner = if matches!(self, RollEdge::Top | RollEdge::Left) { lo } else { hi };
        ([corner.x as f64, corner.y as f64], self.outward())
    }

    /// Out of the sheet, across this edge.
    fn outward(self) -> [f64; 2] {
        match self {
            RollEdge::Top => [0.0, -1.0],
            RollEdge::Bottom => [0.0, 1.0],
            RollEdge::Left => [-1.0, 0.0],
            RollEdge::Right => [1.0, 0.0],
        }
    }
}

/// How much of its radius a roll narrows by at the most, and waves by.
const TAPER: f64 = 0.34;
const WAVES: f64 = 0.1;

fn shorter(page: GridRect) -> f64 {
    ((page.max().x - page.min().x) as f64).min((page.max().y - page.min().y) as f64)
}

/// `n` turned by the skew.
fn leant(n: [f64; 2], skew: f64) -> [f64; 2] {
    let (ss, sc) = canon_sin_cos(skew.clamp(-1.0, 1.0) * 2.0 / 360.0);
    [n[0] * sc - n[1] * ss, n[0] * ss + n[1] * sc]
}

/// What a roll is made with, but for where it is: its draws from the seed, a thousandth of the page's shorter side, its radius
/// at the middle, how its spiral tightens and begins, the step it is sampled at and how far round it goes.
struct Making {
    wave: u64,
    dents: u64,
    u: f64,
    r0: f64,
    gap: f64,
    onset: f64,
    du: f64,
    target: f64,
}

impl Making {
    fn of(edge: RollEdge, surface: &RollSurface, short: f64) -> Making {
        let base = derive(derive(surface.seed.0, ROLL), edge as u64);
        let mut draw = Stream::new(base);
        let r_j = draw.range(0.85, 1.15);
        let onset_k = draw.range(0.5, 1.0);
        let turn_j = draw.range(0.9, 1.1);
        let u = short / 1000.0;
        let lo = surface.looseness.clamp(0.0, 1.0);
        let r0 = (18.0 + 30.0 * lo) * u * r_j;
        Making {
            wave: derive(base, 1),
            dents: derive(base, 2),
            u,
            r0,
            gap: 0.08 + 0.32 * lo,
            onset: onset_k * r0 * (0.8 + 0.6 * lo),
            du: 0.5 * u,
            target: surface.turns.max(0.05) * TAU * turn_j,
        }
    }
}

/// The paper the turns to `target` take from radius `r0`.
fn wound(r0: f64, gap: f64, onset: f64, du: f64, target: f64, flat: f64) -> f64 {
    let probe = section([r0, gap, onset, du], PROBE, Some(target), &|_| 1.0, flat);
    let k_end = probe.iter().position(|s| s[0] >= target).unwrap_or(PROBE - 1);
    k_end as f64 * du
}

/// The sheet of a map that lies on it whole (D330): larger than the map's page where it rolls, by the paper the rolls take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beyond {
    /// The sheet's page: the map's, and the added paper.
    pub sheet: GridRect,
    /// What a picture of all of it shows: the map's page, the rolls and the shadows they throw on the table.
    pub seen: GridRect,
    /// How far past the map's edges the rolls start, in quanta: top, bottom, left, right.
    starts: [f64; 4],
}

impl Beyond {
    fn of(&self, edge: RollEdge) -> f64 {
        let [top, bottom, left, right] = self.starts;
        match edge {
            RollEdge::Top => top,
            RollEdge::Bottom => bottom,
            RollEdge::Left => left,
            RollEdge::Right => right,
        }
    }
}

/// How far up a point's height moves it on screen, each way, as `render` draws a rolled sheet.
const TILT: f64 = 0.2;
/// How far down the page a point's height throws its shadow, as `render` lights a rolled sheet.
const SHADOW: f64 = 0.55 / 0.76;
/// The paper past what the turns take, for the sheet's torn edge.
const TORN: f64 = 6.0;

/// The sheet of a map on `page` whose rolls, as `surface` shapes them, are more paper beyond the map, which they hide nothing of, set
/// `clear` of it far enough that the upper one's shadow falls on bare paper and not on the map's frame; `None`
/// where the map runs into them, or its page is empty.
///
/// How far each roll reaches back over the sheet is bounded, not measured: by a section as wide as the flare, the waves and the wear
/// can make one, from a start as sharp as it can be. So it costs little and needs no outline, and the lists of a map's tiles, its
/// exports and its canvas all get the same sheet.
pub fn beyond(surface: &RollSurface, wear: f64, page: GridRect, clear: bool) -> Option<Beyond> {
    let short = shorter(page);
    if !surface.whole_map || short <= 0.0 {
        return None;
    }
    let (lo, hi) = (page.min(), page.max());
    let [wide, tall] = [(hi.x - lo.x) as f64, (hi.y - lo.y) as f64];
    let wear = wear.clamp(0.0, 1.0);
    let e = surface.edges;
    let mut starts = [0.0; 4];
    // Out from the map's page at each edge: the sheet, and what is seen.
    let (mut sheet, mut seen) = ([0.0f64; 4], [0.0f64; 4]);
    // How far past the sheet's own edges the ends of the rolls that meet them reach, and their shadows.
    let mut ends = [0.0f64; 4];
    for (i, (edge, on)) in [(RollEdge::Top, e.top), (RollEdge::Bottom, e.bottom), (RollEdge::Left, e.left), (RollEdge::Right, e.right)].into_iter().enumerate()
    {
        if !on {
            continue;
        }
        let Making { u, r0, gap, onset, du, target, .. } = Making::of(edge, surface, short);
        // Coarser than the roll is made: it is asked for each picture of the map.
        let du = 4.0 * du;
        let paper = wound(r0, gap, onset, du, target, 0.3 * wear) + TORN * u;
        // On screen height moves a point up and to the left: outward at the top and left, back over the sheet at the others.
        let up = if matches!(edge, RollEdge::Top | RollEdge::Left) { TILT } else { -TILT };
        let flare = surface.end_flare.iter().fold(0.0, |a: f64, f| a.max(*f)).clamp(0.0, 1.0);
        // As wide as taper, waves (`fbm2` is at most 1) and flare can make it together, and wear's dents do.
        let waves = 1.0 + 1.6 * WAVES * surface.waviness.clamp(0.0, 1.0);
        let widest = (1.0 + TAPER * surface.taper.abs().min(1.0)) * waves * (1.0 + 0.6 * flare) * (1.0 + 0.2 * wear);
        // How a roll that leans reaches farther back at one end, where it also has more paper to wind.
        let along = if edge.outward()[0] == 0.0 { wide } else { tall };
        let n = leant(edge.outward(), surface.skew);
        let slope = (n[0] * edge.outward()[1] - n[1] * edge.outward()[0]).abs();
        let (mut back, mut out, mut height) = (0.0f64, 0.0f64, 0.0f64);
        // Of the widths between too: the widest has too little paper to come as far round, and one narrower may reach farther back.
        for (k, on) in (0..=4).flat_map(|k| [(f64::from(k) / 4.0, onset), (f64::from(k) / 4.0, 0.7 * onset)]) {
            let (r, shadow) = (r0 * (1.0 + (widest - 1.0) * k), clear && k == 0.0);
            let samples = (((paper + slope * along) / du).ceil() as usize + 1).min(MAX_COLUMN_SAMPLES);
            for [_, v, z] in section([r, gap, on, du], samples, None, &|_| 1.0, 0.3 * wear) {
                let reach = if shadow { (SHADOW * z).max(-up * z) } else { -up * z };
                (back, out, height) = (back.max(reach - v), out.max(v + up * z), height.max(z));
            }
        }
        // At the page's end, and as far past it as height and the lean move a point aside.
        let aside = slope * (paper + out);
        let lean = slope * (0.5 * along + TILT * height + aside);
        let start = back + lean + u;
        // The sun is up and to the left: its shadow falls on the table below and to the right, the sky's little all round.
        let dark = |down: bool| if down { 1.2 * height } else { 0.4 * height };
        let ([before, after], down) = match edge {
            RollEdge::Top => ([2, 3], false),
            RollEdge::Bottom => ([2, 3], true),
            RollEdge::Left => ([0, 1], false),
            RollEdge::Right => ([0, 1], true),
        };
        if let (Some(s), Some(p), Some(v)) = (starts.get_mut(i), sheet.get_mut(i), seen.get_mut(i)) {
            (*s, *p) = (start, start + lean + paper);
            *v = v.max(start + lean + out + dark(down));
        }
        // Past its ends the roll itself, moved by its height and aside by how it leans, and its shadow.
        for (at, by) in [(before, TILT * height + dark(false)), (after, dark(true))] {
            if let Some(v) = ends.get_mut(at) {
                *v = v.max(by + aside);
            }
        }
    }
    // Rolled along both, the upper and lower rolls take the corners with them, so their ends lie past the paper the others are wound
    // from; the others end beneath them.
    for (((v, s), end), upright) in seen.iter_mut().zip(&sheet).zip(&ends).zip([true, true, false, false]) {
        if !upright || *s == 0.0 {
            *v = v.max(s + end);
        }
    }
    let grown = |[top, bottom, left, right]: [f64; 4]| {
        let q = |v: f64| v.ceil() as i64;
        GridRect::new(GridPoint::new(lo.x - q(left), lo.y - q(top)), GridPoint::new(hi.x + q(right), hi.y + q(bottom)))
    };
    Some(Beyond { sheet: grown(sheet), seen: grown(seen), starts })
}

impl Roll {
    /// The roll at `edge` of a sheet of `outline`, for a map on `page`: starting `start` past the page's edge where that is given.
    fn build(edge: RollEdge, surface: &RollSurface, wear: f64, page: GridRect, start: Option<f64>, outline: &[[f64; 2]], parallel: &dyn Parallel) -> Roll {
        let short = shorter(page);
        let Making { wave, dents, u, r0, gap, onset, du, target } = Making::of(edge, surface, short);
        // The sheet's edges: the trimmed outline's bounds, inside the page's margin.
        let (x0, y0, x1, y1) =
            outline.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |(a, b, c, d), p| (a.min(p[0]), b.min(p[1]), c.max(p[0]), d.max(p[1])));
        let short_sheet = (x1 - x0).min(y1 - y0);
        let taper = surface.taper.clamp(-1.0, 1.0) * TAPER;
        let wav = surface.waviness.clamp(0.0, 1.0) * WAVES;
        let [flare_l, flare_r] = surface.end_flare.map(|f| f.clamp(0.0, 1.0));
        let n0 = edge.outward();
        let n = leant(n0, surface.skew);
        let ax = [-n[1], n[0]];
        let p0 = match start {
            // Past the map's own edge, over its middle.
            Some(start) => {
                let (lo, hi) = (page.min(), page.max());
                let (cx, cy) = (0.5 * (lo.x as f64 + hi.x as f64), 0.5 * (lo.y as f64 + hi.y as f64));
                let half = 0.5 * if n0[0] == 0.0 { hi.y as f64 - lo.y as f64 } else { hi.x as f64 - lo.x as f64 };
                [cx + n0[0] * (half + start), cy + n0[1] * (half + start)]
            }
            // As far inside the sheet's edge as the paper the turns take at the middle.
            None => {
                let (cx, cy) = (0.5 * (x0 + x1), 0.5 * (y0 + y1));
                let edge_pt = match edge {
                    RollEdge::Top => [cx, y0],
                    RollEdge::Bottom => [cx, y1],
                    RollEdge::Left => [x0, cy],
                    RollEdge::Right => [x1, cy],
                };
                let lc = wound(r0, gap, onset, du, target, 0.3 * wear).min(0.9 * short_sheet);
                [edge_pt[0] - n[0] * lc, edge_pt[1] - n[1] * lc]
            }
        };
        let local = |p: [f64; 2]| ((p[0] - p0[0]) * ax[0] + (p[1] - p0[1]) * ax[1], (p[0] - p0[0]) * n[0] + (p[1] - p0[1]) * n[1]);
        let (mut amin, mut amax, mut vmax) = (f64::MAX, f64::MIN, 0.0f64);
        for &p in outline {
            let (a, v) = local(p);
            if v > -2.0 * r0 {
                amin = amin.min(a);
                amax = amax.max(a);
            }
            vmax = vmax.max(v);
        }
        if amin > amax {
            (amin, amax) = (-u, u);
        }
        let (a0, a1) = (amin - 6.0 * u, amax + 6.0 * u);
        let cols = (((a1 - a0) / (6.0 * u)).ceil().min(MAX_COLUMNS as f64) as usize).max(2) + 1;
        let cols = cols.min(MAX_COLUMNS);
        let da = (a1 - a0) / (cols - 1) as f64;
        let nu = (((vmax + 4.0 * u) / du).ceil().min(MAX_COLUMN_SAMPLES as f64) as usize + 3).min(MAX_COLUMN_SAMPLES);
        let flat = 0.3 * wear;
        let columns: Vec<usize> = (0..cols).collect();
        let tab: Vec<[f64; 3]> = map(parallel, &columns, |&j| {
            let a = a0 + j as f64 * da;
            let t = (a - a0) / (a1 - a0);
            // Each free end's last 18 % opens wider (D25).
            let (e0, e1) = (smooth(1.0 - t / 0.18), smooth(1.0 - (1.0 - t) / 0.18));
            let fl = 1.0 + 0.6 * (flare_l * e0 * e0 + flare_r * e1 * e1);
            let rr = r0 * (1.0 + taper * (t - 0.5) * 2.0) * (1.0 + wav * fbm2(wave, a / (180.0 * u), 0.3, 3) * 1.6) * fl;
            let ends = e0 + e1;
            let dent = |th: f64| {
                1.0 + wear * 0.07 * fbm2(dents, a / (90.0 * u), th * 0.9, 3) * 1.6
                    + wear * 0.12 * ends * fbm2(dents, a / (45.0 * u) + 50.0, th * 2.2, 2) * 1.6
                    + wear * 0.05 * fbm2(dents, th / TAU * 1.3 + 9.0, a / (500.0 * u), 1)
            };
            let on = onset * (1.0 + 0.3 * fbm2(wave, a / (240.0 * u), 7.0, 1));
            section([rr, gap, on, du], nu, None, &dent, flat)
        })
        .into_iter()
        .flatten()
        .collect();
        // Where each column's paper ends: the torn edge decides.
        let mut ends = vec![0.0f64; cols];
        for &p in outline {
            let (a, v) = local(p);
            let j = (((a - a0) / da).round().max(0.0) as usize).min(cols - 1);
            if let Some(e) = ends.get_mut(j) {
                *e = e.max(v);
            }
        }
        // A column no point of the outline fell in has the paper of the one before it.
        let mut before = 0.0;
        for e in &mut ends {
            if *e <= 0.0 {
                *e = before;
            }
            before = *e;
        }
        Roll { edge, origin: p0, outward: n, axis: ax, radius: r0, a0, da, cols, du, nu, tab, ends }
    }

    /// A flat point's axis coordinate and paper length past the start line.
    pub fn local(&self, p: [f64; 2]) -> (f64, f64) {
        let (dx, dy) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        (dx * self.axis[0] + dy * self.axis[1], dx * self.outward[0] + dy * self.outward[1])
    }

    /// The table at column `j`, sample `k`.
    fn at(&self, j: usize, k: usize) -> [f64; 3] {
        self.tab.get(j * self.nu + k).copied().unwrap_or([0.0; 3])
    }

    /// `(θ, V, Z)` at `(a, u)`, bilinear between the columns and samples.
    fn sample(&self, a: f64, uu: f64) -> [f64; 3] {
        let fa = ((a - self.a0) / self.da).clamp(0.0, (self.cols - 1) as f64);
        let fu = (uu / self.du).clamp(0.0, (self.nu - 1) as f64);
        let (ja, ju) = ((fa.floor() as usize).min(self.cols - 2), (fu.floor() as usize).min(self.nu - 2));
        let (ta, tu) = (fa - ja as f64, fu - ju as f64);
        let (g00, g01, g10, g11) = (self.at(ja, ju), self.at(ja, ju + 1), self.at(ja + 1, ju), self.at(ja + 1, ju + 1));
        let mut o = [0.0; 3];
        for (i, v) in o.iter_mut().enumerate() {
            let l = g00[i] * (1.0 - tu) + g01[i] * tu;
            let r = g10[i] * (1.0 - tu) + g11[i] * tu;
            *v = l * (1.0 - ta) + r * ta;
        }
        o
    }

    /// The turn angle (radians) the paper has reached at `(a, u)`: 0 on the flat sheet.
    pub fn theta(&self, a: f64, uu: f64) -> f64 {
        if uu <= 0.0 { 0.0 } else { self.sample(a, uu)[0] }
    }

    /// The point of the surface at `(a, u)`: `(x, y)` in page quanta and the height `z` above the
    /// table.
    pub fn p3(&self, a: f64, uu: f64) -> [f64; 3] {
        let (along, z) = if uu <= 0.0 {
            (uu, 0.0)
        } else {
            let s = self.sample(a, uu);
            (s[1], s[2])
        };
        [self.origin[0] + self.axis[0] * a + self.outward[0] * along, self.origin[1] + self.axis[1] * a + self.outward[1] * along, z]
    }

    /// Where the flat point `p` lies on the rolled sheet.
    pub fn point(&self, p: [f64; 2]) -> [f64; 3] {
        let (a, uu) = self.local(p);
        if uu <= 0.0 { [p[0], p[1], 0.0] } else { self.p3(a, uu) }
    }

    /// The front face's unit normal at `(a, u)`: the surface's own, from its neighbours, which also
    /// leans along the axis where the radius changes; the section's where that is degenerate.
    pub fn normal(&self, a: f64, uu: f64) -> [f64; 3] {
        let (s, c) = canon_sin_cos(self.theta(a, uu) / TAU);
        let nt = [-s * self.outward[0], -s * self.outward[1], c];
        if uu <= 0.0 {
            return nt;
        }
        let (ha, hu) = (0.5 * self.da, self.du);
        let d = |p: [f64; 3], q: [f64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        let pa = d(self.p3(a + ha, uu), self.p3(a - ha, uu));
        let pv = d(self.p3(a, uu + hu), self.p3(a, (uu - hu).max(0.0)));
        let m = [pa[1] * pv[2] - pa[2] * pv[1], pa[2] * pv[0] - pa[0] * pv[2], pa[0] * pv[1] - pa[1] * pv[0]];
        let l = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt();
        if l < 1e-12 {
            return nt;
        }
        let sg = if m[0] * nt[0] + m[1] * nt[1] + m[2] * nt[2] < 0.0 { -1.0 / l } else { 1.0 / l };
        [m[0] * sg, m[1] * sg, m[2] * sg]
    }

    /// The paper past the start line at axis coordinate `a`: where the torn edge ends that column.
    pub fn paper_end(&self, a: f64) -> f64 {
        let j = (((a - self.a0) / self.da).round().max(0.0) as usize).min(self.cols - 1);
        self.ends.get(j).copied().unwrap_or(0.0)
    }

    /// The axis coordinates the columns span, and their count.
    pub fn span(&self) -> (f64, f64, usize) {
        (self.a0, self.a0 + self.da * (self.cols - 1) as f64, self.cols)
    }

    /// The step between a column's samples, in quanta.
    pub fn sample_step(&self) -> f64 {
        self.du
    }
}

/// The most vertices a rolled mesh has: past it the grid is coarser.
pub const MAX_MESH_VERTICES: usize = 1 << 20;

/// The rolled sheet as a mesh (RP2, X3D): a square grid over the sheet's flat bounds (its last row
/// and column on them, nearer the ones before), each vertex
/// carried onto the first roll whose zone it lies in (flat elsewhere), and two triangles for each
/// cell whose four corners are inside the trimmed outline, as the spike's mesh (its Blender check).
#[derive(Clone, Debug, PartialEq)]
pub struct RolledMesh {
    /// The grid's step, in page quanta.
    pub step: f64,
    /// The grid's vertices in a row; they are held row by row.
    pub columns: usize,
    /// Each vertex on the rolled sheet: `(x, y)` in page quanta and its height over the table.
    pub positions: Vec<[f64; 3]>,
    /// Each vertex's place on the flat sheet, in page quanta: where its picture comes from.
    pub flat: Vec<[f64; 2]>,
    /// Each vertex's unit normal on the front (the map's) face.
    pub normals: Vec<[f64; 3]>,
    /// Three vertex indices each, all wound alike: anticlockwise as the flat sheet is seen (y down), so
    /// each one's signed area in page coordinates is negative.
    pub triangles: Vec<[u32; 3]>,
    /// The faces of the cells the outline cuts, wound alike: those with one to three corners inside it.
    /// For a back end that cuts them along the paper's edge by its picture; `triangles` holds none of them.
    pub rim: Vec<[u32; 3]>,
}

impl RolledMesh {
    /// [`RolledMesh::triangles`] with the cells that lie on the table merged into squares of 2, 4, 8…
    /// cells a side (#809): the same surface with far fewer faces, since the flat sheet is one plane
    /// and its picture runs evenly over it. Where a square meets smaller ones, its faces fan out from
    /// its middle to every corner they have on its sides, so no crack opens between them. The cells
    /// on a roll, and those beside the rim, keep their faces; no more faces than before.
    pub fn merged(&self) -> Vec<[u32; 3]> {
        let nx = self.columns;
        let (cx, cy) = (nx.saturating_sub(1), (self.positions.len() / nx.max(1)).saturating_sub(1));
        let on_table = |v: &u32| {
            let v = *v as usize;
            self.positions.get(v).zip(self.flat.get(v)).is_some_and(|(p, f)| *p == [f[0], f[1], 0.0])
        };
        // The vertices a face has a corner at, and the cells that lie on the table, by their first vertex.
        let mut corner = vec![false; self.positions.len()];
        let mut mark = |v: usize| {
            if let Some(c) = corner.get_mut(v) {
                *c = true;
            }
        };
        let mut out = Vec::new();
        let mut level = vec![false; cx * cy];
        for cell in self.triangles.as_chunks::<2>().0 {
            let v = cell[0][0] as usize;
            match level.get_mut((v / nx.max(1)) * cx + v % nx.max(1)) {
                Some(merges) if cell.iter().flatten().all(on_table) => *merges = true,
                _ => {
                    cell.iter().flatten().for_each(|&v| mark(v as usize));
                    out.extend(cell);
                }
            }
        }
        self.rim.iter().flatten().for_each(|&v| mark(v as usize));
        // Four whole squares make one twice as wide; those that do not are the sheet's squares.
        let mut squares: Vec<(usize, usize, usize)> = Vec::new();
        let (mut side, mut w, mut h) = (1, cx, cy);
        while level.iter().any(|&whole| whole) {
            let (nw, nh) = (w / 2, h / 2);
            let mut next = vec![false; nw * nh];
            for (j, i) in (0..nh).flat_map(|j| (0..nw).map(move |i| (j, i))) {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| (2 * j + b) * w + 2 * i + a);
                if four.iter().all(|&k| level.get(k) == Some(&true)) {
                    for &k in &four {
                        if let Some(whole) = level.get_mut(k) {
                            *whole = false;
                        }
                    }
                    if let Some(whole) = next.get_mut(j * nw + i) {
                        *whole = true;
                    }
                }
            }
            squares.extend(level.iter().enumerate().filter(|(_, whole)| **whole).map(|(k, _)| (k % w * side, k / w * side, side)));
            (level, side, w, h) = (next, side * 2, nw, nh);
        }
        for &(i, j, side) in &squares {
            [(0, 0), (side, 0), (0, side), (side, side)].iter().for_each(|&(a, b)| mark((j + b) * nx + i + a));
        }
        for (i, j, side) in squares {
            let at = |a: usize, b: usize| (j + b) * nx + i + a;
            // Round its sides from its first corner, as the faces are wound.
            let round: Vec<u32> = (0..side)
                .map(|k| at(0, k))
                .chain((0..side).map(|k| at(k, side)))
                .chain((0..side).map(|k| at(side, side - k)))
                .chain((0..side).map(|k| at(side - k, 0)))
                .filter(|&v| corner.get(v) == Some(&true))
                .map(|v| v as u32)
                .collect();
            if let [a, d, c, b] = round[..] {
                out.extend([[a, d, c], [a, c, b]]);
            } else {
                let middle = at(side / 2, side / 2) as u32;
                out.extend(round.iter().zip(round.iter().cycle().skip(1)).map(|(&p, &q)| [middle, p, q]));
            }
        }
        out
    }
}

/// Where each row `y` of the grid crosses the outline's edges (even-odd): the spans inside.
fn inside_row(rings: &[Vec<[f64; 2]>], y: f64) -> Vec<(f64, f64)> {
    let mut xs: Vec<f64> = Vec::new();
    for ring in rings {
        for (k, a) in ring.iter().enumerate() {
            let b = ring.get(k + 1).or(ring.first()).copied().unwrap_or(*a);
            if (a[1] <= y) != (b[1] <= y) {
                xs.push(a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|&[lo, hi]| (lo, hi)).collect()
}

/// The mesh of the sheet with outline `outline` carried onto `rolls`, on a grid of `step` quanta (or
/// coarser, to stay within [`MAX_MESH_VERTICES`]); `None` for an empty outline or a step that is not
/// positive.
pub fn mesh(rolls: &[Roll], outline: &MultiPolygon, step: f64, parallel: &dyn Parallel) -> Option<RolledMesh> {
    let bounds = outline.bounds()?;
    if step.is_nan() || step <= 0.0 {
        return None;
    }
    let (x0, y0) = (bounds.min().x as f64, bounds.min().y as f64);
    let (w, h) = ((bounds.max().x - bounds.min().x) as f64, (bounds.max().y - bounds.min().y) as f64);
    // The grid's vertices along a side of `len` at `step`, saturating.
    let along = |len: f64, step: f64| ((len / step).ceil().min(MAX_MESH_VERTICES as f64) as usize).saturating_add(1);
    // Coarser until the grid fits: its area and its edge rows (a long, thin sheet's are most of it).
    let mut step = step.max((w * h / MAX_MESH_VERTICES as f64).sqrt());
    let mut rounds = 0;
    while along(w, step).saturating_mul(along(h, step)) > MAX_MESH_VERTICES && rounds < 400 {
        step *= 1.05;
        rounds += 1;
    }
    let (nx, ny) = (along(w, step), along(h, step));
    if nx.saturating_mul(ny) > MAX_MESH_VERTICES {
        return None;
    }
    let rings: Vec<Vec<[f64; 2]>> = outline.rings().map(|r| r.points().iter().map(|p| [p.x as f64, p.y as f64]).collect()).collect();
    let rows: Vec<usize> = (0..ny).collect();
    // Per row: each vertex's position, normal and whether it is inside the outline.
    let built = map(parallel, &rows, |&j| {
        let y = y0 + j as f64 * step;
        let spans = inside_row(&rings, y);
        (0..nx)
            .map(|i| {
                let x = x0 + i as f64 * step;
                let inside = spans.iter().any(|&(lo, hi)| x >= lo && x <= hi);
                // The last of a row or column, past the sheet's bounds, lies on them: no face leaves them.
                let p = [x.min(x0 + w), y.min(y0 + h)];
                let on = rolls.iter().find_map(|r| {
                    let (a, u) = r.local(p);
                    (u > 0.0).then(|| (r.p3(a, u), r.normal(a, u)))
                });
                let (q, n) = on.unwrap_or(([p[0], p[1], 0.0], [0.0, 0.0, 1.0]));
                (p, q, n, inside)
            })
            .collect::<Vec<_>>()
    });
    let mut out = RolledMesh {
        step,
        columns: nx,
        positions: Vec::with_capacity(nx * ny),
        flat: Vec::with_capacity(nx * ny),
        normals: Vec::with_capacity(nx * ny),
        triangles: Vec::new(),
        rim: Vec::new(),
    };
    let mut inside = Vec::with_capacity(nx * ny);
    for (p, q, n, k) in built.into_iter().flatten() {
        out.flat.push(p);
        out.positions.push(q);
        out.normals.push(n);
        inside.push(k);
    }
    let id = |i: usize, j: usize| j * nx + i;
    let is_in = |i: usize, j: usize| inside.get(id(i, j)).copied().unwrap_or(false);
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let to = match [is_in(i, j), is_in(i + 1, j), is_in(i + 1, j + 1), is_in(i, j + 1)] {
                [true, true, true, true] => &mut out.triangles,
                [false, false, false, false] => continue,
                _ => &mut out.rim,
            };
            let (a, b, c, d) = (id(i, j) as u32, id(i + 1, j) as u32, id(i + 1, j + 1) as u32, id(i, j + 1) as u32);
            to.push([a, d, c]);
            to.push([a, c, b]);
        }
    }
    Some(out)
}
