//! Folds (recipe 5; D239, N-W-26): the creases of a sheet folded `cols` times across and `rows`
//! times down, ported from the R3.3a spike (`plan/spikes/vector-paper`, our own code) and made
//! canonical. The spike's gradients become stepped translucent bands.
//!
//! - **Creases**: `cols` near-vertical and `rows` near-horizontal lines, evenly spaced but each a
//!   little off and a little tilted.
//! - **Facets**: each panel shaded towards its creases, dark on both sides of a valley fold and
//!   light on both sides of a mountain fold, alternating, fading out by the panel's middle.
//! - **The crease itself**: a dark line with a light lip beside it.
//! - **Wear along it**: runs of grime just off the line and of rubbed-off highlight on the lip,
//!   where a noise along the crease says so; more grime the older the sheet.
//! - **Crossings**: a soft grime spot where two creases cross.
//!
//! The strength follows the sheet's age (`0.6 + 0.4 × age`). Worn-through holes at the crossings
//! (the spike's) would cut the sheet and are not made yet.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor` and this crate's noise.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;

use crate::noise::{Stream, derive, fbm1};
use crate::stain::{At, Mark, around};

const FOLDS: u64 = 26;
const CREASE_WEAR: u64 = 27;

/// The facets' and creases' inks: a warm shadow, a pale highlight and grime.
pub const FOLD_DARK: [u8; 3] = [120, 72, 30];
pub const FOLD_LIGHT: [u8; 3] = [255, 252, 240];
pub const FOLD_GRIME: [u8; 3] = [100, 56, 24];

/// The most creases each way (the document's own bound).
const MAX_CREASES: u64 = 16;
/// The most wear segments along one crease: past it they lengthen (a very long, thin page).
const MAX_SEGMENTS: u64 = 2048;
/// Bands each side of a crease that shade its facets.
const FACET_BANDS: u32 = 8;
/// The group steps of the crease bands (each band its own colour) and of a crossing's nested
/// spots (one each), past the facets'.
const CREASE_STEP: u32 = FACET_BANDS;
const CROSS_STEP: u32 = FACET_BANDS + 1;
/// A group's step, ink and opacity.
type Key = (u32, [u8; 3], f64);
/// Points around a crossing's spot.
const SPOT_POINTS: u32 = 24;

/// The most points folds are built from, for a caller's budget: per crease, [`FACET_BANDS`] facet
/// bands each side and five crease bands (four points each), and two wear strips of four points per
/// segment; per crossing, four spots.
pub const MAX_FOLD_POINTS: u64 =
    2 * MAX_CREASES * ((2 * FACET_BANDS as u64 + 5) * 4 + 2 * 4 * MAX_SEGMENTS) + MAX_CREASES * MAX_CREASES * 4 * SPOT_POINTS as u64;

/// The most points the folds of a page folded `cols` times across and `rows` times down are built
/// from, counted as [`MAX_FOLD_POINTS`] is.
pub(crate) fn points(cols: u8, rows: u8, page: GridRect) -> u64 {
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    // The wear segments of the longest crease: a page's length, past it at both ends and tilted.
    let segments = ((w.max(h) / w.min(h) * 1000.0 + 100.0) / 3.0).ceil().clamp(1.0, MAX_SEGMENTS as f64) as u64;
    let (cols, rows) = (u64::from(cols), u64::from(rows));
    (cols + rows) * ((2 * u64::from(FACET_BANDS) + 5) * 4 + 2 * 4 * segments) + cols * rows * 4 * u64::from(SPOT_POINTS)
}

/// A crease from `a` to `b` (quanta from the page's corner), past the page at both ends.
#[derive(Clone, Copy, Debug)]
struct Crease {
    a: [f64; 2],
    b: [f64; 2],
}

impl Crease {
    /// Its unit normal and length.
    fn frame(&self) -> ([f64; 2], f64) {
        let d = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        ([-d[1] / len, d[0] / len], len)
    }

    /// The strip between offsets `from` and `to` (quanta, along the normal), from `t0` to `t1`
    /// of the way along.
    fn strip(&self, at: &At, from: f64, to: f64, t0: f64, t1: f64) -> Result<Vec<GridPoint>, GeomError> {
        let (n, _) = self.frame();
        let along = |t: f64, o: f64| at.point(self.a[0] + (self.b[0] - self.a[0]) * t + n[0] * o, self.a[1] + (self.b[1] - self.a[1]) * t + n[1] * o);
        Ok(vec![along(t0, from)?, along(t1, from)?, along(t1, to)?, along(t0, to)?])
    }
}

/// Where two creases cross, if they do (as lines; both span the page).
fn crossing(p: &Crease, q: &Crease) -> Option<[f64; 2]> {
    let (r, s) = ([p.b[0] - p.a[0], p.b[1] - p.a[1]], [q.b[0] - q.a[0], q.b[1] - q.a[1]]);
    let den = r[0] * s[1] - r[1] * s[0];
    if den == 0.0 {
        return None;
    }
    let t = ((q.a[0] - p.a[0]) * s[1] - (q.a[1] - p.a[1]) * s[0]) / den;
    Some([p.a[0] + r[0] * t, p.a[1] + r[1] * t])
}

/// A draw of mean 0 and spread 1: the sum of four uniform draws, centred and scaled.
fn spread(s: &mut Stream) -> f64 {
    let sum = s.unit() + s.unit() + s.unit() + s.unit();
    (sum - 2.0) * 3.0f64.sqrt()
}

/// The folds of a sheet on `page` folded `cols` times across and `rows` times down, at `age`,
/// seeded by `seed`: none without folds. Crate-private: [`crate::sheet`] checks the parameters
/// and the page against the limits first.
pub(crate) fn folds(cols: u8, rows: u8, age: f64, page: GridRect, seed: u64, limits: &Limits) -> Result<Vec<Mark>, GeomError> {
    if cols == 0 && rows == 0 {
        return Ok(Vec::new());
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = w.min(h) / 1000.0;
    let at = At { origin: page.min(), w, h };
    let f = 0.6 + 0.4 * age;
    let ext = 40.0 * u;
    let mut draw = Stream::new(derive(seed, FOLDS));
    // The creases across, then down, each with the half-widths of the panels either side.
    let mut creases: Vec<(Crease, bool, f64, f64)> = Vec::new();
    for (count, across) in [(cols, true), (rows, false)] {
        let (span, depth) = if across { (w, h) } else { (h, w) };
        let n = f64::from(count) + 1.0;
        for i in 1..=u32::from(count) {
            let at_ = span * f64::from(i) / n + spread(&mut draw) * 5.0 * u;
            let tilt = spread(&mut draw) * 4.0 * u;
            let crease = if across {
                Crease { a: [at_ - tilt, -ext], b: [at_ + tilt, depth + ext] }
            } else {
                Crease { a: [-ext, at_ - tilt], b: [depth + ext, at_ + tilt] }
            };
            creases.push((crease, across, span / n * 0.5, span / n * 0.5));
        }
    }
    // Groups, in drawing order: facets, crease bands, grime, rubbed highlight, crossings. A group
    // is one mark, so what it holds is a union: shading meant to stack (a facet's or a crossing's
    // nested bands) goes in a group per step (`step`), and only one step's loops are joined.
    let mut groups: Vec<(Key, Vec<Vec<GridPoint>>)> = Vec::new();
    let mut group = |step: u32, ink: [u8; 3], alpha: f64, lp: Vec<GridPoint>| match groups.iter_mut().find(|(k, _)| *k == (step, ink, alpha)) {
        Some((_, loops)) => loops.push(lp),
        None => groups.push(((step, ink, alpha), vec![lp])),
    };
    let mut k_across = 0u32;
    let mut k_down = 0u32;
    for &(crease, across, left, right) in &creases {
        let k = if across { &mut k_across } else { &mut k_down };
        // Alternate valley (dark both sides) and mountain (light both sides) folds.
        let valley = *k % 2 == 0;
        *k += 1;
        let (ink, alpha) = match (valley, across) {
            (true, true) => (FOLD_DARK, 0.10 * f),
            (false, true) => (FOLD_LIGHT, 0.14 * f),
            (true, false) => (FOLD_DARK, 0.05 * f),
            (false, false) => (FOLD_LIGHT, 0.08 * f),
        };
        // Bands each side, stacked: the full alpha at the crease, fading in even steps towards
        // the panel's middle.
        for b in 0..FACET_BANDS {
            let share = f64::from(FACET_BANDS - b) / f64::from(FACET_BANDS);
            let step = alpha / f64::from(FACET_BANDS);
            group(b, ink, step, crease.strip(&at, -left * share, 0.0, 0.0, 1.0)?);
            group(b, ink, step, crease.strip(&at, 0.0, right * share, 0.0, 1.0)?);
        }
    }
    for &(crease, ..) in &creases {
        for (from, to, ink, alpha) in [
            (-1.9, 0.0, FOLD_DARK, 0.05),
            (-0.6, 0.0, FOLD_DARK, 0.17),
            (0.0, 0.6, FOLD_LIGHT, 0.35),
            (0.0, 1.9, FOLD_LIGHT, 0.1),
            (0.0, 4.0, FOLD_LIGHT, 0.05),
        ] {
            group(CREASE_STEP, ink, alpha * f, crease.strip(&at, from * u, to * u, 0.0, 1.0)?);
        }
    }
    let wear = derive(seed, CREASE_WEAR);
    let (grime_alpha, rub_alpha) = (0.22 * f * (0.3 + 0.7 * age), 0.35 * f);
    for (k, &(crease, ..)) in creases.iter().enumerate() {
        let (_, len) = crease.frame();
        let n = ((len / (3.0 * u)).floor() as u64).clamp(1, MAX_SEGMENTS);
        let lattice = ((len / (14.0 * u)).floor() as i64).max(1);
        let seed_k = derive(wear, k as u64);
        // Runs of segments where the noise says grime (or rub), each one strip.
        let mut run: Option<(u64, bool)> = None;
        for i in 0..=n {
            let state = (i < n)
                .then(|| {
                    let v = fbm1(seed_k, (i as f64 + 0.5) / n as f64 * lattice as f64, lattice, 3);
                    if v > 0.2 - 0.25 * age {
                        Some(true)
                    } else if v < -0.28 {
                        Some(false)
                    } else {
                        None
                    }
                })
                .flatten();
            match (run, state) {
                (Some((_, was)), Some(now)) if was == now => {}
                _ => {
                    if let Some((start, grime)) = run.take() {
                        let (t0, t1) = (start as f64 / n as f64, i as f64 / n as f64);
                        if grime {
                            group(CREASE_STEP, FOLD_GRIME, grime_alpha, crease.strip(&at, -1.45 * u, 0.25 * u, t0, t1)?);
                        } else {
                            group(CREASE_STEP, FOLD_LIGHT, rub_alpha, crease.strip(&at, 0.7 * u, 1.9 * u, t0, t1)?);
                        }
                    }
                    run = state.map(|g| (i, g));
                }
            }
        }
    }
    let cross_alpha = 0.25 * f * (0.3 + 0.7 * age) / 4.0;
    for (p, _, _, _) in creases.iter().filter(|c| c.1) {
        for (q, _, _, _) in creases.iter().filter(|c| !c.1) {
            if let Some([x, y]) = crossing(p, q) {
                for (k, share) in [1.0, 0.7, 0.45, 0.2].into_iter().enumerate() {
                    group(CROSS_STEP + k as u32, FOLD_GRIME, cross_alpha, around(&at, x, y, SPOT_POINTS, |_| 16.0 * u * share)?);
                }
            }
        }
    }
    let budget = BooleanBudget::default();
    let mut marks = Vec::new();
    for ((_, ink, alpha), loops) in groups {
        let region = MultiPolygon::from_loops(&loops, limits, &budget)?;
        if region.is_empty() {
            continue;
        }
        let [r, g, b] = ink;
        let a = (alpha * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
        marks.push(Mark { region, colour: Colour([r, g, b, a]) });
    }
    Ok(marks)
}
