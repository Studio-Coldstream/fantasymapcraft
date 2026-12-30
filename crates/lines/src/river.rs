//! The river line tool's river (D56, HP-06 §2): steps and a preset give a centreline that winds
//! along every step, a width profile, two banks and an outline.
//!
//! **How a river is made.**
//!
//! 1. The steps are put mouth first and their corners cut (Chaikin's scheme, each cut at most
//!    half the amplitude), giving the *base*: the line the river winds about.
//! 2. A sine-generated curve (Langbein and Leopold 1966, USGS Professional Paper 422-H) is
//!    walked in a frame of its own: its direction swings as `ω·sin φ` with a seeded `cos 3φ`
//!    harmonic that skews bends (Kinoshita's skew term; his flattening term, `sin 3φ`, is left
//!    out, as it flattens the apexes), and the swing `ω` set from amplitude ÷
//!    wavelength (at most [`MAX_SWING`] turns, where bends overhang). Every half-bend draws its
//!    own swing, length, skew and share of the reach from the seed (a slower drift rides on
//!    top), so bend spacing and reach change from one bend to the next and no two seeds give
//!    the same river. Its drift is taken out with a moving mean one bend long, it is eased to
//!    zero over half a wavelength at each end, and its sideways reach is scaled so the widest
//!    bend reaches exactly the amplitude left after step 1's corner cuts.
//! 3. Each sample is laid across the base: along it by the curve's progress (scaled to end at
//!    the last step), sideways along the base's normal by the curve's reach. A sample is added
//!    at every base vertex the curve passes, so no centreline segment spans a corner and the
//!    whole line, not only its vertices, stays within the amplitude. The river starts and ends
//!    exactly on the first and last steps.
//! 4. The width profile runs from the mouth (`v = 1`) to the source (`v = 0`):
//!    `profile(v)` blends `v`, `v²` and `v⁴` by the taper (0: a straight wedge; 1: thin for most
//!    of its length, the "very long sharp point" of D56; below 0 it blends towards one width all
//!    along, −1), never below the wedge [`TIP`]` · v` (so
//!    the point stays wider than the grid all the way to the source step), times a flare over the last
//!    [`FLARE_LENGTH`] mouth widths that widens the mouth by [`FLARE`]. Both factors grow
//!    toward the mouth, so the width never shrinks downstream. Short of the source no half
//!    width is below two quanta, so the banks stay apart on the grid however narrow the mouth.
//!    The mouth's width is `mouth_width`; the source is a point, or, below a taper of 0, `−taper`
//!    of the mouth's width, the flare going as the taper does, so −1 is as wide everywhere.
//! 5. The banks sit at the half width on either side, each moved in and out by its own seeded
//!    noise of up to [`JAG`] × jaggedness of the half width, so the tip stays sharp.
//! 6. Where a bend is tighter than the half width, a bank point steps backwards along the
//!    river (counted in [`River::relaxed`]). The outline is the union (non-zero winding) of
//!    convex hulls of bank points: of three consecutive pairs where the middle centreline vertex
//!    lies within [`SAG`] of the bank distance of its neighbours' chord, so the hull reaches at
//!    most that share past the banks; elsewhere, as round a corner sampled coarsely for the
//!    river's width, of each two (a strip per segment, within its ends' bank distance of it).
//!    Neighbouring pieces share a bank pair and the wider hulls overlap through the folds of
//!    tight bends, so a bank folding back leaves no pinch; where a fold leaves a gap between
//!    the banks it stands as a hole (version 2 fills it, below).
//!
//! The mouth end is flat across the river, but round and narrower in another river's water ([`crate::confluence`]); where it meets the sea and breaks the coast's ink
//! is LI3's derivation.
//!
//! **Recipes** ([`RiverPreset::recipe`]; D100). A stored river names the recipe that draws it, so
//! a change to the meanders never reshapes a saved river; every known version stays evaluable
//! bit for bit, and an unknown one is refused by name.
//!
//! - **Version 1** (R5 LI1): the six steps above, nothing more. It has no irregularity; one
//!   asked of it is refused.
//! - **Version 2**: version 1 with a seeded *irregularity*
//!   (`0..=1`) that breaks the even meander (D100). In step 2, counting the curve's apexes (where
//!   its direction runs along the base) and the *flanks* between them:
//!   - each flank's swing is lowered by up to [`AMPLITUDE_VARY`] × irregularity, and each
//!     half-bend's length stretched or shortened by up to [`WAVELENGTH_VARY`] × irregularity, by
//!     slow value noise ([`SLOW_AMPLITUDE`] and [`SLOW_WAVELENGTH`] wavelengths to a lattice
//!     step, so neighbouring bends differ a little and bends far apart a lot, not one draw per
//!     bend);
//!   - each apex draws, with chance [`EVENT_RATE`] × irregularity, an event: a *kink*, where
//!     the phase runs up to 1 + [`KINK`] times as fast through the apex, so the bend turns
//!     sharply there (the curve's step shortens as much, so it turns no more per sample), and its
//!     two flanks swing up to [`KINK_SWING`] further (less as the swing nears [`MAX_SWING`]); or
//!     a *straighter stretch*, whose two flanks swing [`STRAIGHT`] less (a kink inside one is
//!     left out).
//!
//!   A flank's swing holds along it and changes only within a quarter flank of an apex, so a
//!   change of swing bends no shoulder and the apexes stay curved. The reach is still scaled so
//!   the widest bend reaches the amplitude, never past it. In step 5 the banks near the mouth
//!   get a finer roughness of their own, up to [`INLET`] × irregularity of the half width,
//!   fading out over [`INLET_LENGTH`] mouth widths and a wavelength. In step 6 the outline keeps
//!   only its outer rings, so it has no holes: where the strip of hulls folds over itself in a
//!   tight bend it can leave a gap between the banks (version 1 keeps those as holes, rarely), and
//!   that gap is the river's water. Where the river's band meets itself (steps or bends that
//!   meet), the land it closes off is drawn as water too. And where two pieces meet only along
//!   the bank pair they share (a hairpin a few quanta wide) and come apart on the grid, joints
//!   join them: a square at each vertex, inside its banks or at least two quanta, its
//!   least doubled for each of up to three rounds while the outline is still in parts; an outline
//!   still in parts after them is refused by name ([`LinesError::InPieces`]), never returned.
//!   Version 2 is kept bit for bit from here on, as version 1 is.
//! - **Version 3** ([`RECIPE_VERSION`], the newest) is version 2 but for a river without an amplitude: its base is not the steps joined by straight lines but
//!   a smooth curve through them, as routes follow but with rounder bends (`curve`), so it runs smoothly along its steps, through
//!   each of them and nowhere farther from the straight way between two than a third of it.

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Quanta, Seed, canon};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon};

use crate::confluence::{self, Entry};
use crate::curve::river_spans;
use crate::error::within;
use crate::noise;
use crate::path::{self, P, Path};
use crate::{LinesBudget, LinesError};

/// The largest meander amplitude, in map units.
pub const MAX_AMPLITUDE_MU: f64 = 10_000.0;
/// The shortest meander wavelength, in map units.
pub const MIN_WAVELENGTH_MU: f64 = 1.0;
/// The longest meander wavelength, in map units.
pub const MAX_WAVELENGTH_MU: f64 = 100_000.0;
/// The narrowest mouth, in map units.
pub const MIN_MOUTH_WIDTH_MU: f64 = 0.01;
/// The widest mouth, in map units.
pub const MAX_MOUTH_WIDTH_MU: f64 = 5_000.0;
/// The steepest swing of the river's direction from the base, in turns (about 108°).
pub const MAX_SWING: f64 = 0.30;
/// The mouth's width over the width just upstream of its flare.
pub const FLARE: f64 = 1.5;
/// The flare's length, in mouth widths.
pub const FLARE_LENGTH: f64 = 1.5;
/// The most a bank moves in or out at full jaggedness, as a share of the half width.
pub const JAG: f64 = 0.6;
/// The slope of the thinnest wedge the profile keeps, as a share of the mouth's half width.
pub const TIP: f64 = 0.06;
/// The newest river recipe, the one new rivers get (see the [module](self) docs).
pub const RECIPE_VERSION: u32 = 3;
/// The first recipe in which a river without an amplitude is a smooth curve through its steps.
pub const SMOOTH_RECIPE: u32 = 3;
/// Version 2: the most the slow factor lowers the swing at full irregularity, as a share of it.
pub const AMPLITUDE_VARY: f64 = 0.75;
/// Version 2: the most the slow factor stretches or shortens a bend at full irregularity, as a
/// share of its length.
pub const WAVELENGTH_VARY: f64 = 0.5;
/// Version 2: the slow amplitude factor's lattice spacing, in (curve) wavelengths.
pub const SLOW_AMPLITUDE: f64 = 1.4;
/// Version 2: the slow wavelength factor's lattice spacing, in (curve) wavelengths.
pub const SLOW_WAVELENGTH: f64 = 1.9;
/// Version 2: the chance, at full irregularity, that an apex has a kink or a straighter stretch.
pub const EVENT_RATE: f64 = 0.45;
/// Version 2: how much faster, at most, the phase runs through a kinked apex.
pub const KINK: f64 = 6.0;
/// Version 2: how much more a kink swings, at most, as a share of the swing (less as the swing
/// nears [`MAX_SWING`], none there).
pub const KINK_SWING: f64 = 0.8;
/// Version 2: how much a straighter stretch lowers the swing, as a share of it.
pub const STRAIGHT: f64 = 0.75;
/// Version 2: the most the inlet's roughness moves a bank at full irregularity, as a share of
/// the half width.
pub const INLET: f64 = 0.7;
/// Version 2: the inlet's length, in mouth widths (a wavelength is added).
pub const INLET_LENGTH: f64 = 2.5;
/// Version 2: a joint square's half side is its vertex's nearer bank distance over this (so its
/// corners stay inside the banks: √2 ÷ 1.5 < 1), or the round's least, whichever is larger.
const JOINT: f64 = 1.5;
/// Version 2: a kink's half width, in half-bends of phase either side of its apex.
const KINK_WIDTH: f64 = 0.3;
/// Version 2: the least share of the half width a bank keeps, its roughness and the inlet's
/// together.
const BANK_FLOOR: f64 = 0.25;

const Q: f64 = QUANTA_PER_MU as f64;
/// The narrowest half width short of the source, in quanta: at least one coordinate of an
/// offset this long rounds off the centreline, so both banks stay apart on the grid and the
/// outline keeps its point all the way to the source step. Version 2: a joint square's least half
/// side in its first round, doubled each round after.
pub const MIN_HALF: f64 = 2.0;
/// The mean swing of a half-bend, as a share of the steepest; each half-bend's own lies within
/// `±(1 − BEND_STRENGTH)` of it.
const BEND_STRENGTH: f64 = 0.7;
/// How much a half-bend's length differs from the wavelength's half, at most, as a share of it.
const BEND_LENGTH: f64 = 0.5;
/// The most a half-bend's reach falls short of the widest, as a share of it (a squash across the
/// base, so kept small: see [`meander`]).
const BEND_REACH: f64 = 0.3;
/// The most skew a bend's third harmonic adds (after Kinoshita), as a share of its swing.
const SKEW: f64 = 0.3;
/// How far a middle centreline vertex may lie from the chord of its neighbours, as a share of
/// the least of the three's bank distances, for the outline to take the hull of all three bank
/// pairs (step 6).
pub const SAG: f64 = 0.25;
/// The points of the round end of a river in another.
const ROUND: u32 = 16;
/// Rounds of corner cutting in the base.
const CUT_ROUNDS: u32 = 4;
/// Samples per meander wavelength.
const SAMPLES_PER_WAVE: f64 = 24.0;
/// A bound on the curve's length over the base's, for the sample estimate made before work.
const SINUOSITY: f64 = 4.0;

/// A saved river preset (D56): the settings that shape a river along its steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverPreset {
    /// How far the river may wander from its steps, `0..=`[`MAX_AMPLITUDE_MU`] map units.
    pub amplitude: Mu,
    /// The length of one meander along the line, [`MIN_WAVELENGTH_MU`]`..=`[`MAX_WAVELENGTH_MU`].
    pub wavelength: Mu,
    /// The river's width where it meets the sea, [`MIN_MOUTH_WIDTH_MU`]`..=`[`MAX_MOUTH_WIDTH_MU`].
    pub mouth_width: Mu,
    /// How long the inland point is, `-1..=1`: 0 narrows evenly, 1 stays thin for most of the way; below 0 the river
    /// starts that share of its mouth's width, −1 as wide as its mouth.
    pub taper: f64,
    /// How rough the banks are, `0..=1`.
    pub jaggedness: f64,
    /// The seed of the meanders and the banks' roughness.
    pub seed: Seed,
    /// How often and how far the meander breaks its even rhythm, `0..=1` (version 2 on; version 1
    /// takes only 0; see the [module](self) docs).
    pub irregularity: f64,
    /// The recipe that draws the river: 1 to [`RECIPE_VERSION`]; any other is refused.
    pub recipe: u32,
}

impl RiverPreset {
    /// `Ok` when every setting is a finite number in its range.
    pub fn check(&self) -> Result<(), LinesError> {
        within("amplitude", self.amplitude.0, 0.0, MAX_AMPLITUDE_MU)?;
        within("wavelength", self.wavelength.0, MIN_WAVELENGTH_MU, MAX_WAVELENGTH_MU)?;
        within("mouth_width", self.mouth_width.0, MIN_MOUTH_WIDTH_MU, MAX_MOUTH_WIDTH_MU)?;
        within("taper", self.taper, -1.0, 1.0)?;
        within("jaggedness", self.jaggedness, 0.0, 1.0)?;
        match self.recipe {
            1 => within("irregularity", self.irregularity, 0.0, 0.0)?,
            2..=RECIPE_VERSION => within("irregularity", self.irregularity, 0.0, 1.0)?,
            version => return Err(LinesError::Recipe { version }),
        };
        Ok(())
    }
}

/// Which end of the steps is the mouth (at the sea or a lake); the other is the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouth {
    First,
    Last,
}

/// A river's derived geometry, mouth first.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    /// The winding centreline, from the mouth (the mouth step) to the source (the source step).
    pub centreline: Vec<GridPoint>,
    /// The width profile's half width at each centreline vertex, before the banks' roughness.
    pub half_widths: Vec<Quanta>,
    /// The left and right bank points of each centreline vertex (left looking upstream), as
    /// laid out, banks folding back in tight bends and all; both end on the source point.
    pub left: Vec<GridPoint>,
    pub right: Vec<GridPoint>,
    /// The region between the banks: simple, flat across the mouth, pointed at the source.
    pub outline: MultiPolygon,
    /// The amplitude the meanders reach: the preset's, less what corner cutting used.
    pub meander: Mu,
    /// Bank points that step backwards where a bend is tighter than the half width (HP-06
    /// §3.2); the outline's overlapping pieces absorb them.
    pub relaxed: u32,
}

/// How far apart the points of a river's curve lie along a line `line` long, both in one unit.
fn apart(line: f64, wavelength: f64) -> f64 {
    (wavelength / SAMPLES_PER_WAVE).min(line / 32.0).max(1.0)
}

fn points(line: f64, apart: f64) -> f64 {
    (line / apart * SINUOSITY).ceil() + 2.0
}

/// The most points a river along a line of `line_mu` map units is laid on before the vertices of its line are added, as [`river`]
/// estimates them before it works.
pub fn most_points(line_mu: f64, wavelength_mu: f64) -> f64 {
    points(line_mu * Q, apart(line_mu * Q, wavelength_mu * Q))
}

/// [`river_into`] by itself.
pub fn river(steps: &[GridPoint], mouth: Mouth, preset: &RiverPreset, limits: &Limits, budget: &LinesBudget) -> Result<River, LinesError> {
    river_into(steps, mouth, preset, [None; 2], limits, budget).map(|(river, _)| river)
}

/// The river along `steps` with its mouth at `mouth`, shaped by `preset`, its mouth and its source in the rivers `into`, where they are
/// in one, and where each enters it when it is narrowed into it ([`crate::confluence`]). Refused, before any
/// work, for a preset out of range, fewer than two distinct steps, more than the budget's steps,
/// a step outside `limits`, or a curve that would need more than the budget's samples; once the
/// base and the curve are drawn (each bounded by the steps and the budget), for a curve that
/// with the base vertices it passes needs more than the budget's samples; then for a bank
/// outside `limits`, a boolean over its budget, an outline that encloses nothing, or (version 2)
/// an outline still in pieces after the budget's joint rounds ([`LinesError::InPieces`]).
pub fn river_into(
    steps: &[GridPoint],
    mouth: Mouth,
    preset: &RiverPreset,
    into: [Option<&River>; 2],
    limits: &Limits,
    budget: &LinesBudget,
) -> Result<(River, [Option<Entry>; 2]), LinesError> {
    preset.check()?;
    if steps.len() > budget.steps() {
        return Err(LinesError::TooManySteps { got: steps.len(), max: budget.steps() });
    }
    for s in steps {
        s.check(limits)?;
    }
    let mut pts: Vec<P> = path::distinct(steps.iter().map(|&p| path::of(p)));
    if mouth == Mouth::Last {
        pts.reverse();
    }
    if pts.len() < 2 {
        return Err(LinesError::TooFewSteps);
    }
    let line: f64 = pts.windows(2).map(|w| path::len(path::sub(w[1], w[0]))).sum();
    let (amplitude, wavelength, mouth_width) = (preset.amplitude.0 * Q, preset.wavelength.0 * Q, preset.mouth_width.0 * Q);
    let h = apart(line, wavelength);
    let max = budget.samples();
    // The curve's own samples, estimated before work; the base's vertices it passes are counted
    // once it is drawn.
    let needed = points(line, h);
    if needed.is_nan() || needed > max as f64 {
        return Err(LinesError::TooLong { needed: if needed < usize::MAX as f64 { needed as usize } else { usize::MAX }, max });
    }

    // 1. The base (at most 2^CUT_ROUNDS points per step), and 2. the curve in its own frame
    // (at most the budget's samples).
    let along = if amplitude == 0.0 && preset.recipe >= SMOOTH_RECIPE {
        let stops = pts.iter().map(|&p| path::grid(p, limits)).collect::<Result<Vec<_>, _>>()?;
        let spans = river_spans(&stops, limits, budget)?;
        path::distinct(spans.iter().flatten().map(|&p| path::of(p)))
    } else {
        path::cut_corners(&pts, amplitude / 2.0, CUT_ROUNDS)
    };
    let base = Path::new(along).ok_or(LinesError::TooFewSteps)?;
    let length = base.length();
    // Version 1 has no irregularity; [`RiverPreset::check`] refused any other version.
    let irregular = (preset.recipe != 1).then_some(preset.irregularity);
    let (xs, ys) = meander(preset.seed, irregular, amplitude / wavelength, wavelength, length, h, max)?;
    let needed = xs.len().saturating_add(passes(&xs, base.stations()));
    if needed > max {
        return Err(LinesError::TooLong { needed, max });
    }
    let (xs, ys) = with_stations(&xs, &ys, base.stations(), max)?;

    // 3. Laid across the base, the reach less the corner cuts' own distance from the steps.
    let frames: Vec<(P, P)> = xs.iter().map(|&x| base.at(x)).collect();
    let reach = if amplitude > 0.0 {
        let cuts = frames.iter().map(|(p, _)| path::to_polyline(*p, &pts)).fold(0.0, f64::max);
        // One quantum is kept for rounding onto the grid.
        (amplitude - cuts - 1.0).max(0.0)
    } else {
        0.0
    };
    let mut centreline: Vec<GridPoint> = Vec::with_capacity(frames.len());
    // Each vertex before rounding, for the banks' directions: vertices a quantum or two apart
    // (at a base corner) would point anywhere once rounded.
    let mut exact: Vec<P> = Vec::with_capacity(frames.len());
    for ((p, t), y) in frames.iter().zip(&ys) {
        let e = path::add(*p, path::scale(path::left(*t), y * reach));
        let g = path::grid(e, limits)?;
        if centreline.last() != Some(&g) {
            centreline.push(g);
            exact.push(e);
        }
    }
    if centreline.len() < 2 {
        return Err(LinesError::TooFewSteps);
    }

    // 4. The width profile by arc length from the mouth.
    let cs: Vec<P> = centreline.iter().map(|&g| path::of(g)).collect();
    let mut cum = Vec::with_capacity(cs.len());
    let mut s = 0.0;
    cum.push(0.0);
    for w in cs.windows(2) {
        s += path::len(path::sub(w[1], w[0]));
        cum.push(s);
    }
    let total = s.max(1.0);
    // How far the width is the same all along: none for a river that comes to a point.
    let even = (-preset.taper).max(0.0);
    let widening = (FLARE - 1.0) * (1.0 - even);
    let base_half = mouth_width / (1.0 + widening) / 2.0;
    let mut half: Vec<f64> = cum
        .iter()
        .enumerate()
        .map(|(i, &d)| {
            let point = even == 0.0 && i + 1 == cum.len();
            if point { 0.0 } else { (base_half * profile(1.0 - d / total, preset.taper, widening) * flare(d, mouth_width, widening)).max(MIN_HALF) }
        })
        .collect();

    // 5. The banks.
    let jag_length = (mouth_width * 0.25).max(1.5 * h);
    let jag = |stream: u64, d: f64| {
        preset.jaggedness
            * JAG
            * (0.65 * noise::value(preset.seed, stream, d / jag_length) + 0.35 * noise::value(preset.seed, stream + 1, d / (0.31 * jag_length)))
    };
    let n = cs.len();
    let tangents: Vec<P> = (0..n)
        .map(|i| {
            let (a, b) = (exact[i.saturating_sub(1)], exact[(i + 1).min(n - 1)]);
            path::unit(path::sub(b, a)).unwrap_or([1.0, 0.0])
        })
        .collect();
    // Version 2: the inlet's roughness, finer than the banks', fading out upstream.
    let inlet_length = (INLET_LENGTH * mouth_width + wavelength).max(1.0);
    let inlet_grain = (mouth_width * 0.18).max(1.2 * h);
    let inlet = |irr: f64, stream: u64, d: f64| {
        irr * INLET
            * noise::smoothstep(1.0 - d / inlet_length)
            * (0.6 * noise::value(preset.seed, stream, d / inlet_grain) + 0.4 * noise::value(preset.seed, stream + 1, d / (0.43 * inlet_grain)))
    };
    let mut banks: Vec<[f64; 2]> = Vec::with_capacity(n);
    for i in 0..n {
        let bank = |stream: u64| {
            if half[i] == 0.0 {
                0.0
            } else if let Some(irr) = irregular {
                (half[i] * (1.0 + jag(stream, cum[i]) + inlet(irr, stream + 20, cum[i])).max(BANK_FLOOR)).max(MIN_HALF)
            } else {
                (half[i] * (1.0 + jag(stream, cum[i]))).max(MIN_HALF)
            }
        };
        banks.push([bank(3), bank(5)]);
    }
    let sides = |i: usize, [l, r]: [f64; 2]| {
        let normal = path::left(tangents[i]);
        [path::add(cs[i], path::scale(normal, l)), path::sub(cs[i], path::scale(normal, r))]
    };
    // Narrower where it ends in another river.
    let mut entries = [None, None];
    for (k, other) in into.into_iter().enumerate() {
        let Some(other) = other else { continue };
        let from = |j: usize| if k == 0 { j } else { n - 1 - j };
        let own: Vec<(P, f64, [P; 2])> = (0..n).map(from).map(|i| (cs[i], half[i], sides(i, banks[i]))).collect();
        if let Some((caps, entry)) = confluence::entry(&own, other) {
            for (j, cap) in caps.into_iter().enumerate() {
                let (i, cap) = (from(j), cap.max(MIN_HALF));
                half[i] = half[i].min(cap);
                banks[i] = banks[i].map(|b| b.min(cap));
            }
            entries[k] = Some(entry);
        }
    }
    let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for (i, bank) in banks.iter().enumerate() {
        let [l, r] = sides(i, *bank);
        left.push(path::grid(l, limits)?);
        right.push(path::grid(r, limits)?);
    }

    // 6. Relaxation and the outline.
    let mut relaxed = 0u32;
    for bank in [&left, &right] {
        let mut last: Option<GridPoint> = None;
        for (i, &b) in bank.iter().enumerate() {
            let forward = last.is_none_or(|l| path::dot(path::sub(path::of(b), path::of(l)), tangents[i]) > 0.0);
            if forward || i + 1 == bank.len() {
                last = Some(b);
            } else {
                relaxed = relaxed.saturating_add(1);
            }
        }
    }
    // The outline's pieces: the hull of three consecutive bank pairs where the middle centreline
    // vertex lies within [`SAG`] of the bank distance of the chord between its neighbours, so the
    // hull reaches at most that much past the banks; else the hulls of each two (a strip per
    // segment, within its ends' bank distance of it), as at a corner sampled coarsely for the
    // river's width. Neighbouring pieces share a bank pair, and the wider hulls overlap through
    // the folds of tight bends.
    let spread = |j: usize| [left[j], right[j]].map(|b| path::len(path::sub(path::of(b), cs[j]))).into_iter().fold(0.0, f64::max);
    let span = |a: usize, b: usize| (a..=b).flat_map(|i| [left[i], right[i]]).collect::<Vec<_>>();
    let thin: Vec<bool> =
        (0..n).map(|i| i + 2 < n && path::to_segment(cs[i + 1], cs[i], cs[i + 2]) <= SAG * spread(i).min(spread(i + 1)).min(spread(i + 2))).collect();
    let mut pieces: Vec<Vec<GridPoint>> = Vec::with_capacity(n);
    for i in 0..n.saturating_sub(1) {
        if thin[i] {
            pieces.push(span(i, i + 2));
        } else if !(i > 0 && thin[i - 1]) {
            // Segment i lies in neither neighbouring hull.
            pieces.push(span(i, i + 1));
        }
    }
    let mut pieces: Vec<Vec<GridPoint>> = pieces.iter().filter_map(|p| hull(p)).collect();
    // An end in another river is round.
    for (_, i) in entries.iter().zip([0, n - 1]).filter(|(entry, _)| entry.is_some()) {
        let round = |k: u32| {
            let (sin, cos) = canon::canon_sin_cos(f64::from(k) / f64::from(ROUND));
            path::grid(path::add(cs[i], path::scale([cos, sin], half[i])), limits)
        };
        pieces.extend(hull(&(0..ROUND).map(round).collect::<Result<Vec<_>, _>>()?));
    }
    let mut outline = MultiPolygon::from_loops(&pieces, limits, &budget.boolean)?;
    if irregular.is_some() && outline.polygons().len() > 1 {
        // Version 2: two pieces that meet only along the bank pair they share (both on one side
        // of it, at a hairpin a few quanta wide) can come apart on the grid. Joints join them: a
        // square at each vertex between two pieces, its half side the vertex's nearer bank
        // distance ÷ [`JOINT`] (inside the banks) but at least [`MIN_HALF`] quanta, that least
        // doubled each round the outline is still in parts, for at most the budget's rounds
        // (`LinesBudget::joint_rounds`, at most `MAX_JOINT_ROUNDS`); still in parts, it is refused.
        let base_pieces = pieces.len();
        for round in 0..budget.joint_rounds() {
            pieces.truncate(base_pieces);
            pieces.reserve(n.saturating_sub(2));
            let least = MIN_HALF * f64::from(1u32 << round);
            for j in 1..n.saturating_sub(1) {
                let reach = path::len(path::sub(path::of(left[j]), cs[j])).min(path::len(path::sub(path::of(right[j]), cs[j])));
                let s = (reach / JOINT).floor().max(least) as i64;
                let c = centreline[j];
                pieces.push(vec![
                    GridPoint::new(c.x - s, c.y - s),
                    GridPoint::new(c.x + s, c.y - s),
                    GridPoint::new(c.x + s, c.y + s),
                    GridPoint::new(c.x - s, c.y + s),
                ]);
            }
            outline = MultiPolygon::from_loops(&pieces, limits, &budget.boolean)?;
            if outline.polygons().len() <= 1 {
                break;
            }
        }
    }
    // Version 2: the outline is its outer rings (see the module docs' recipes), one region or
    // refused.
    let outline = if irregular.is_some() { without_holes(&outline) } else { outline };
    if outline.is_empty() {
        return Err(LinesError::Empty);
    }
    if irregular.is_some() && outline.polygons().len() != 1 {
        return Err(LinesError::InPieces { parts: outline.polygons().len() });
    }
    let half_widths = half.iter().map(|&w| Quanta(canon::to_grid(w).unwrap_or(0))).collect();
    Ok((River { centreline, half_widths, left, right, outline, meander: Mu(reach / Q), relaxed }, entries))
}

/// `region` with every hole filled: its polygons' outer rings, still canonical.
fn without_holes(region: &MultiPolygon) -> MultiPolygon {
    MultiPolygon::new(region.polygons().iter().map(|p| Polygon::new(p.outer().clone(), [])))
}

/// A half-bend's share of the widest reach, at `bend` (twice the phase in turns: whole where the
/// direction runs parallel to the base, at the bend's furthest reach).
fn bend_reach(seed: Seed, bend: f64) -> f64 {
    1.0 - BEND_REACH * (0.5 + 0.5 * noise::value(seed, 12, bend))
}

/// The convex hull of `points`, anticlockwise (y up), or `None` when they are collinear. Exact:
/// grid coordinates are far inside `i64`, and their cross products inside `i128`.
pub(crate) fn hull(points: &[GridPoint]) -> Option<Vec<GridPoint>> {
    let mut pts = points.to_vec();
    pts.sort_by_key(|p| (p.x, p.y));
    pts.dedup();
    let cross = |o: GridPoint, a: GridPoint, b: GridPoint| i128::from(a.x - o.x) * i128::from(b.y - o.y) - i128::from(a.y - o.y) * i128::from(b.x - o.x);
    let mut lower: Vec<GridPoint> = Vec::with_capacity(pts.len());
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<GridPoint> = Vec::with_capacity(pts.len());
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    (lower.len() >= 3).then_some(lower)
}

/// The base vertices strictly between two of the curve's samples `xs`, counted once for each
/// time the curve passes them: the samples [`with_stations`] adds.
fn passes(xs: &[f64], stations: &[f64]) -> usize {
    xs.windows(2)
        .map(|w| {
            let (lo, hi) = if w[0] <= w[1] { (w[0], w[1]) } else { (w[1], w[0]) };
            stations.partition_point(|&c| c < hi).saturating_sub(stations.partition_point(|&c| c <= lo))
        })
        .fold(0usize, usize::saturating_add)
}

/// The curve's samples `xs` (progress along the base) and `ys` (reach) with a sample added at
/// every base vertex the curve passes between two samples, its reach interpolated, so no
/// segment of the centreline spans a corner of the base: each lies along one straight piece.
fn with_stations(xs: &[f64], ys: &[f64], stations: &[f64], max: usize) -> Result<(Vec<f64>, Vec<f64>), LinesError> {
    let (mut ox, mut oy) = (Vec::with_capacity(xs.len()), Vec::with_capacity(ys.len()));
    let push = |x: f64, y: f64, ox: &mut Vec<f64>, oy: &mut Vec<f64>| {
        if ox.len() >= max {
            return Err(LinesError::TooLong { needed: max.saturating_add(1), max });
        }
        ox.push(x);
        oy.push(y);
        Ok(())
    };
    for (i, (&x, &y)) in xs.iter().zip(ys).enumerate() {
        if let (Some(&a), Some(&ya)) = (i.checked_sub(1).and_then(|k| xs.get(k)), i.checked_sub(1).and_then(|k| ys.get(k))) {
            let (lo, hi) = if a <= x { (a, x) } else { (x, a) };
            let from = stations.partition_point(|&c| c <= lo);
            let to = stations.partition_point(|&c| c < hi);
            let between = stations.get(from..to).unwrap_or(&[]);
            let mut add = |c: f64| push(c, ya + (y - ya) * ((c - a) / (x - a)), &mut ox, &mut oy);
            if a <= x {
                between.iter().try_for_each(|&c| add(c))?;
            } else {
                between.iter().rev().try_for_each(|&c| add(c))?;
            }
        }
        push(x, y, &mut ox, &mut oy)?;
    }
    Ok((ox, oy))
}

/// The width profile at `v` (1 at the mouth, 0 at the source): `v`, `v²` and `v⁴` blended by
/// `taper`, and never below `TIP · v`. Each is increasing in `v`, and so is every blend with
/// non-negative weights and the larger of two. Below 0 it grows evenly from the source's share of the
/// mouth's width, which the flare adds `widening` to.
fn profile(v: f64, taper: f64, widening: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if taper < 0.0 {
        let source = -taper * (1.0 + widening);
        return source + (1.0 - source) * v;
    }
    let v2 = v * v;
    let v4 = v2 * v2;
    let blend = if taper <= 0.5 {
        let k = 2.0 * taper;
        v + (v2 - v) * k
    } else {
        let k = 2.0 * taper - 1.0;
        v2 + (v4 - v2) * k
    };
    blend.max(TIP * v)
}

/// The mouth's flare at distance `d` from the mouth: 1 + `widening` there, easing to 1 over
/// [`FLARE_LENGTH`] mouth widths, never smaller upstream.
fn flare(d: f64, mouth_width: f64, widening: f64) -> f64 {
    1.0 + widening * noise::smoothstep(1.0 - d / (FLARE_LENGTH * mouth_width))
}

/// An apex's event in version 2 (see the [module](self) docs).
#[derive(Clone, Copy, PartialEq)]
enum Event {
    None,
    Kink,
    Straight,
}

/// The event at apex `apex` (counted in half-turns of phase) at irregularity `irr`.
fn event(seed: Seed, irr: f64, apex: f64) -> Event {
    let i = if apex.is_finite() { apex as i64 } else { 0 };
    if 0.5 + 0.5 * noise::unit(seed, 30, i) >= EVENT_RATE * irr {
        Event::None
    } else if noise::unit(seed, 31, i) < 0.0 {
        Event::Kink
    } else {
        Event::Straight
    }
}

/// `(1 − u²)²` for `|u| < 1`, else 0: a smooth bump, flat at its ends.
fn bump(u: f64) -> f64 {
    let v = 1.0 - u * u;
    if v > 0.0 { v * v } else { 0.0 }
}

/// A flank's share of the swing (version 2): `flank` counts the stretches between two apexes;
/// the slow factor, sampled per flank from value noise [`SLOW_AMPLITUDE`] wavelengths (twice as
/// many flanks) long, times the kinks' boost at either end, less a straighter stretch's dip.
fn flank_swing(seed: Seed, irr: f64, flank: f64, boost: f64) -> f64 {
    let slow = 1.0 - irr * AMPLITUDE_VARY * (0.5 + 0.5 * noise::value(seed, 32, flank / (2.0 * SLOW_AMPLITUDE)));
    let kinks = [flank, flank + 1.0].iter().filter(|&&k| event(seed, irr, k) == Event::Kink).count();
    let straight = [flank - 1.0, flank].iter().any(|&k| event(seed, irr, k) == Event::Straight);
    if straight { slow * (1.0 - STRAIGHT) } else { slow * (1.0 + boost * kinks as f64) }
}

/// Version 2's shaping at `u` (twice the phase in turns: apexes at whole numbers, flank `m`
/// between apexes `m` and `m + 1`): how much faster the phase runs (1 + a kink's bump, none in a
/// straighter stretch), and the share of the swing kept. Each flank's share
/// ([`flank_swing`]) holds along it and changes only within a quarter flank of an apex, where the
/// direction runs along the base, so a change of swing bends no shoulder and the apexes stay
/// curved. A straighter stretch from apex `m` spans flanks `m` and `m + 1`; a kink at apex `m`
/// swings its two flanks further by `boost`.
fn shaping(seed: Seed, irr: f64, u: f64, boost: f64) -> (f64, f64) {
    let m = u.floor();
    let frac = u - m;
    let here = flank_swing(seed, irr, m, boost);
    let swing = if frac < 0.25 {
        let before = flank_swing(seed, irr, m - 1.0, boost);
        before + (here - before) * noise::smoothstep((frac + 0.25) / 0.5)
    } else if frac > 0.75 {
        let after = flank_swing(seed, irr, m + 1.0, boost);
        here + (after - here) * noise::smoothstep((frac - 0.75) / 0.5)
    } else {
        here
    };
    let mut speed = 1.0;
    for k in [m, m + 1.0] {
        let straight = [k - 2.0, k - 1.0, k].iter().any(|&j| event(seed, irr, j) == Event::Straight);
        if event(seed, irr, k) == Event::Kink && !straight {
            speed += KINK * bump((u - k) / KINK_WIDTH);
        }
    }
    (speed, swing)
}

/// The sine-generated curve along a base of `length` (step 2 of the module docs): its samples'
/// progress along the base, from 0 to `length`, and their sideways reach as a share of the
/// amplitude, in `[-1, 1]`, 0 at both ends. `ratio` is amplitude ÷ wavelength; `irregular` is
/// version 2's irregularity, `None` for version 1.
fn meander(seed: Seed, irregular: Option<f64>, ratio: f64, wavelength: f64, length: f64, h: f64, max: usize) -> Result<(Vec<f64>, Vec<f64>), LinesError> {
    // For a small swing ω (radians) the reach is about ω·Λ/2π, so ω/2π = amplitude ÷ wavelength
    // in turns, capped where bends overhang.
    let swing = ratio.min(MAX_SWING);
    // The curve advances along the base by the mean of cos θ per unit of its length; its own
    // wavelength is stretched by that so its bends are one `wavelength` apart along the base.
    // Averaged over the half-bends' spread of swings (and the slow drift's mean, 0.85).
    let progress = (0..9)
        .map(|j| {
            let s = 0.85 * (BEND_STRENGTH + (1.0 - BEND_STRENGTH) * (f64::from(j) / 4.0 - 1.0));
            // Version 2: the slow factor's mean.
            let s = if let Some(irr) = irregular { s * (1.0 - 0.5 * AMPLITUDE_VARY * irr) } else { s };
            (0..64).map(|k| canon::canon_sin_cos(swing * s * canon::canon_sin_cos(f64::from(k) / 64.0).0).1).sum::<f64>() / 64.0
        })
        .sum::<f64>()
        / 9.0;
    let curve_wave = wavelength / progress.max(0.2);
    let mut phase = noise::unit(seed, 9, 0);
    let (mut x, mut y, mut t) = (0.0f64, 0.0f64, 0.0f64);
    let (mut xs, mut ys) = (vec![0.0], vec![0.0]);
    // Each sample's share of its bend's reach: drawn per half-bend like the swing, because a
    // swing near the cap loops back and reaches about as far whatever its strength. Kept small
    // ([`BEND_REACH`]): it squashes a bend across the base only, and squashed far, an
    // overhanging bend turns into a flat top between two rounded shoulders.
    let mut shares = vec![bend_reach(seed, 2.0 * phase)];
    while x < length {
        if xs.len() >= max {
            return Err(LinesError::TooLong { needed: max.saturating_add(1), max });
        }
        // Each half-bend draws its own swing, length and skew, with a slower drift on top. The
        // swing's lattice points sit where the direction swings furthest (phase ¼, ¾, … turns);
        // the length is held over each half-turn of phase, which bends the curve more or less
        // sharply but never kinks it.
        let bend = 2.0 * phase - 0.5;
        let strength = (BEND_STRENGTH + (1.0 - BEND_STRENGTH) * noise::value(seed, 2, bend)) * (0.85 + 0.15 * noise::value(seed, 10, t / (2.3 * curve_wave)));
        let held = (2.0 * phase).floor();
        let local_wave = curve_wave
            * (1.0 + BEND_LENGTH * noise::unit(seed, 1, if held.is_finite() { held as i64 } else { 0 }))
            * (1.0 + 0.1 * noise::value(seed, 11, t / (1.7 * curve_wave)));
        let skew = SKEW * noise::value(seed, 7, bend * 0.5);
        // Skew only (a cosine of the third harmonic, in phase with the swing's zeros): it leans
        // the bend up- or downstream and keeps its apex curved. A sine of the third harmonic
        // against the swing would hold the direction near the base's round the apex: a flat top.
        let wave = canon::canon_sin_cos(phase).0 + skew * canon::canon_sin_cos(3.0 * phase).1;
        if let Some(irr) = irregular {
            // Version 2: the flanks' swing, the slow wavelength factor held per half-bend as the
            // length is, and the kinks. A kink runs the phase faster and shortens the step by as
            // much, so each sample turns no more than elsewhere.
            let local_wave = local_wave * (1.0 + irr * WAVELENGTH_VARY * noise::value(seed, 33, held / (2.0 * SLOW_WAVELENGTH)));
            let (speed, kept) = shaping(seed, irr, 2.0 * phase, KINK_SWING * (1.0 - swing / MAX_SWING));
            let theta = swing * strength * kept * wave / (1.0 + skew.abs());
            let (sin, cos) = canon::canon_sin_cos(theta);
            let step = h / speed;
            x += cos * step;
            y += sin * step;
            t += step;
            phase += h / local_wave;
        } else {
            let theta = swing * strength * wave / (1.0 + skew.abs());
            let (sin, cos) = canon::canon_sin_cos(theta);
            x += cos * h;
            y += sin * h;
            t += h;
            phase += h / local_wave;
        }
        xs.push(x);
        ys.push(y);
        shares.push(bend_reach(seed, 2.0 * phase));
    }
    // Progress scaled to end on the base's end exactly.
    let end = x.max(1.0);
    for v in &mut xs {
        *v = *v * length / end;
    }
    if let Some(last) = xs.last_mut() {
        *last = length;
    }
    // Drift out: a centred moving mean one bend long.
    let n = ys.len();
    let window = ((curve_wave / h).round_ties_even() as usize).clamp(1, n);
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0);
    let mut acc = 0.0;
    for &v in &ys {
        acc += v;
        prefix.push(acc);
    }
    let ramp = (wavelength * 0.5).min(length * 0.25).max(1.0);
    let mut reach: Vec<f64> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(window / 2);
            let hi = (i + window / 2 + 1).min(n);
            let mean = (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
            let envelope = noise::smoothstep(xs[i] / ramp) * noise::smoothstep((length - xs[i]) / ramp);
            (ys[i] - mean) * envelope * shares[i]
        })
        .collect();
    let widest = reach.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for v in &mut reach {
        *v = if widest > 0.0 { *v / widest } else { 0.0 };
    }
    Ok((xs, reach))
}
