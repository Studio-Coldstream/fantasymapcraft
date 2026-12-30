//! Lattice looks (CONCEPT §2.3, §2.4, §2.6, B.3): the one number stored per lattice point, from
//! which the wet shader and the dry contouring both draw a mark's rough edge and its deposit.
//!
//! **The pass.** At a point `p`, the pass is the segment with the greatest depth
//! `d_seg(p)` ([`fantasymapcraft_brush::capsule_depth`], in `f64`); of equal depths the later segment wins
//! ([`deepest_pass`]). The pass gives `D(p)`, and at its `s*`: the material coordinate `u`, the
//! dynamics' load and roughness (each interpolated linearly along the segment by `s* ÷ L`), and
//! `t`, the signed perpendicular offset of `p` from the segment's line (positive on the left of
//! its direction with y down, that is `e × (p − a)`) divided by the radius at `s*`. A segment
//! without length (a tap) takes the direction `(1, 0)`; a radius of 0 gives `t = 0`.
//!
//! **The value** ([`Look::value`]) is dimensionless. With `h` the lattice pitch:
//!
//! ```text
//! E(p) = ( D(p) + amp · roughness · n(p) ) ÷ h         the rough edge, in cells; n in [−1, 1]
//! value = clamp(E, EMPTY, 1)                           a brush without a deposit
//! value = max(EMPTY, min(E, I))                        a brush with one; I in [0, 1]
//! ```
//!
//! `n` is the world-anchored fractal noise of the recipe's `Rough` term, seeded by the ribbon.
//! The **rough silhouette** is `{value > 0}`, which is `{D + amp · roughness · n > 0}`: for a
//! brush without a deposit it is the one level ([`SILHOUETTE`], tone 1). A deposit brush's levels
//! are `{value ≥ threshold}` for the recipe's thresholds, all above 0; since its value never
//! exceeds `E`, at every lattice point it is at most the value of the same stroke without the
//! deposit, so every level's region of the bilinear reconstruction lies inside that silhouette.
//! Near the edge the value rises from 0 to 1 over one cell, so a level's edge stands at most its
//! threshold of a cell inside the silhouette.
//!
//! **Empty.** [`EMPTY`] is `−1.25`. A point outside the stroke's halo (the body grown by
//! `amp + 1.25·h`, B.3) has `E < −1.25`, so its value would be `EMPTY`: a point that was never
//! computed and one that was agree, and nothing outside the halo is ever stored.
//!
//! **The deposit's ink.** With `x` the brush's load at the point and `T` the paper's tooth there:
//!
//! ```text
//! x = load · Π run_dry(u) · bristles(u, t)
//! I = clamp( x − strength · T · (1 − x), 0, 1 )
//! ```
//!
//! - `load` is the dynamics' `Load` output of the pass.
//! - `RunDry { length }`: `run_dry(u) = max(0, 1 − u ÷ length)`: the brush empties linearly over
//!   the length. It reads `u` only, so a point's value does not change as the stroke grows.
//! - `Bristles { count, wander }`: `count` bristles lie side by side across `t ∈ [−1, 1]`. With
//!   `b` the value noise at `((t + 1) ÷ 2 · count, wander · u ÷ d_ref)` (`d_ref` the brush's
//!   reference diameter: with `wander` 0 a streak never changes along the stroke, with 1 it
//!   changes about once per diameter) and `w` its band weight,
//!   `bristles = 1 − BRISTLE_DEPTH · (1 − (½ + ½ · w · b))`. The wavelength across is two bristle
//!   widths at the pass's radius, `4 · r(s*) ÷ count`; along the stroke `2 · d_ref ÷ wander`; `w`
//!   is the product of the two [`band_weight`]s.
//! - `Tooth { strength, scale }`: `T = ½ + ½ · tooth(p)`, the world-anchored fractal noise (two
//!   octaves, `Smooth`, first cell `scale`) seeded by the value the caller passes (the paper's).
//!   The drier the brush, the more the tooth breaks the ink; a full brush covers it.
//!
//! A term the band limit removes entirely takes its middle value (`b = 0`, `tooth = 0`).
//!
//! **What is refused** ([`Look::new`]): a brush that is not a mark (region edges are not lattice
//! looks); a brush without a lattice, or a ribbon whose pitch is 0; `Feather`; more than one
//! `Rough`, or more than one deposit term of a kind.

use fantasymapcraft_base::{QUANTA_PER_MU, Seed};
use fantasymapcraft_brush_model::recipe::{DepositTerm, EdgeTerm, Kind, RoughStyle};
use fantasymapcraft_brush_model::{BrushModelError, Recipe, Ribbon};

use fantasymapcraft_brush::chain::ChainVertex;
use fantasymapcraft_brush::incremental::capsule;
use fantasymapcraft_brush::{BrushError, TaperedSeg, capsule_depth};

use crate::noise::{Fractal, NoiseKey, Purpose, band_weight};

/// The value of a lattice point no stroke reaches, and the least value stored.
pub const EMPTY: f32 = -1.25;
/// The level of the rough silhouette: a brush without a deposit is drawn where the bilinear
/// reconstruction is above it.
pub const SILHOUETTE: f32 = 0.0;
/// How far beyond `amp` the halo reaches, in cells (B.3: `amp_max + 1.25 · pitch`).
pub const HALO_CELLS: f64 = 1.25;
/// How much of the load the weakest bristle takes away.
pub const BRISTLE_DEPTH: f64 = 0.75;
/// The octaves of the paper's tooth.
pub const TOOTH_OCTAVES: u8 = 2;

/// A segment of a stroke as the lattice reads it: its capsule and the brush's values at its ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LatticeSeg {
    /// The tapered capsule, in quanta.
    pub capsule: TaperedSeg,
    /// The material coordinate at the two ends, in quanta.
    pub u: [f64; 2],
    pub load: [f64; 2],
    pub roughness: [f64; 2],
}

impl LatticeSeg {
    /// The segment between two chain vertices.
    pub fn between(a: &ChainVertex, b: &ChainVertex) -> Self {
        Self { capsule: capsule(a, b), u: [a.u, b.u], load: [a.load, b.load], roughness: [a.roughness, b.roughness] }
    }

    /// A tap: the disc of one vertex.
    pub fn tap(v: &ChainVertex) -> Self {
        Self::between(v, v)
    }
}

/// The deepest pass at a point (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    /// The pass depth `D(p)` in quanta.
    pub depth: f64,
    /// The material coordinate at `s*`, in quanta.
    pub u: f64,
    /// The signed offset across the stroke over the radius at `s*`.
    pub t: f64,
    /// The radius at `s*`, in quanta.
    pub radius: f64,
    pub load: f64,
    pub roughness: f64,
}

fn lerp(ends: [f64; 2], f: f64) -> f64 {
    ends[0] + (ends[1] - ends[0]) * f
}

/// The pass of one segment at `p` with its depth and `s*` already known.
fn pass_of(seg: &LatticeSeg, p: [f64; 2], depth: f64, s: f64) -> Pass {
    let c = &seg.capsule;
    let (dx, dy) = (c.b[0] - c.a[0], c.b[1] - c.a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let (ex, ey, f) = if len > 0.0 { (dx / len, dy / len, s / len) } else { (1.0, 0.0, 0.0) };
    let radius = lerp([c.r0, c.r1], f);
    let across = ex * (p[1] - c.a[1]) - ey * (p[0] - c.a[0]);
    Pass { depth, u: lerp(seg.u, f), t: if radius > 0.0 { across / radius } else { 0.0 }, radius, load: lerp(seg.load, f), roughness: lerp(seg.roughness, f) }
}

/// The deepest pass at `p` among `segments`, given in stroke order: of equal depths the later
/// segment wins (CONCEPT B.6). `None` when there is no segment, or no depth is a number.
pub fn deepest_pass<'a>(segments: impl IntoIterator<Item = &'a LatticeSeg>, p: [f64; 2]) -> Option<Pass> {
    let mut best: Option<(&LatticeSeg, f64, f64)> = None;
    for seg in segments {
        let (depth, s) = capsule_depth(&seg.capsule, p);
        if best.is_none_or(|(_, deepest, _)| depth >= deepest) && !depth.is_nan() {
            best = Some((seg, depth, s));
        }
    }
    best.map(|(seg, depth, s)| pass_of(seg, p, depth, s))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bristles {
    key: NoiseKey,
    count: f64,
    /// `wander ÷ d_ref`, per quantum of `u`.
    along: f64,
    /// The band weight of the variation along the stroke.
    along_weight: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct DepositLook {
    /// The paper's tooth and its strength.
    tooth: Option<(f64, Fractal)>,
    /// The length over which the brush runs dry, in quanta.
    run_dry: Option<f64>,
    bristles: Option<Bristles>,
    levels: Vec<(f32, f64)>,
}

/// A recipe's lattice look made ready for one ribbon (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The lattice pitch `h` in quanta.
    pitch: u32,
    /// The roughness amplitude in quanta, and its noise.
    amp: f64,
    edge: Option<Fractal>,
    deposit: Option<DepositLook>,
}

/// A length of the recipe in quanta at the ribbon's draw scale; refused when it is not finite.
fn quanta(length: fantasymapcraft_brush_model::recipe::Length, draw_scale: f64) -> Result<f64, BrushError> {
    let q = length.to_mu(draw_scale).0 * QUANTA_PER_MU as f64;
    if q.is_finite() && q >= 0.0 { Ok(q) } else { Err(BrushModelError::OutOfRange { field: "draw_scale" }.into()) }
}

impl Look {
    /// The lattice look of `recipe` on `ribbon` (its draw scale, lattice pitch and seed are read),
    /// over paper whose tooth is seeded by `paper`. The recipe is validated first; see the
    /// [module](self) docs for what is refused.
    pub fn new(recipe: &Recipe, ribbon: &Ribbon, paper: Seed) -> Result<Self, BrushError> {
        recipe.validate()?;
        if recipe.kind != Kind::Mark {
            return Err(BrushError::NotALatticeLook);
        }
        if recipe.lattice.is_none() || ribbon.lattice_pitch == 0 {
            return Err(BrushError::NoLattice);
        }
        let scale = ribbon.draw_scale;
        if !(scale.is_finite() && scale > 0.0) {
            return Err(BrushModelError::OutOfRange { field: "draw_scale" }.into());
        }
        let pitch = ribbon.lattice_pitch;
        let h = f64::from(pitch);
        let (mut amp, mut edge) = (0.0, None);
        for term in &recipe.edge {
            match *term {
                EdgeTerm::Rough { amp: a, scale: cell, octaves, style } if edge.is_none() => {
                    amp = quanta(a, scale)?;
                    edge = Some(Fractal::new(NoiseKey::new(ribbon.seed, Purpose::Edge), quanta(cell, scale)?, octaves, style, h));
                }
                EdgeTerm::Rough { .. } => return Err(BrushError::UnsupportedTerm("a second rough edge")),
                EdgeTerm::Feather { .. } => return Err(BrushError::UnsupportedTerm("a feathered edge")),
            }
        }
        let deposit = match &recipe.deposit {
            None => None,
            Some(d) => {
                let d_ref = quanta(recipe.body.size, scale)?;
                let mut look =
                    DepositLook { tooth: None, run_dry: None, bristles: None, levels: d.levels.iter().map(|l| (l.threshold as f32, l.tone)).collect() };
                for term in &d.terms {
                    match *term {
                        DepositTerm::Tooth { strength, scale: cell } if look.tooth.is_none() => {
                            let noise = Fractal::new(NoiseKey::new(paper, Purpose::Tooth), quanta(cell, scale)?, TOOTH_OCTAVES, RoughStyle::Smooth, h);
                            look.tooth = Some((strength, noise));
                        }
                        DepositTerm::RunDry { length } if look.run_dry.is_none() => look.run_dry = Some(quanta(length, scale)?),
                        DepositTerm::Bristles { count, wander } if look.bristles.is_none() => {
                            let (along, along_weight) =
                                if wander > 0.0 && d_ref > 0.0 { (wander / d_ref, band_weight(2.0 * d_ref / wander, h)) } else { (0.0, 1.0) };
                            look.bristles = Some(Bristles { key: NoiseKey::new(ribbon.seed, Purpose::Bristles), count: f64::from(count), along, along_weight });
                        }
                        DepositTerm::Tooth { .. } => return Err(BrushError::UnsupportedTerm("a second tooth term")),
                        DepositTerm::RunDry { .. } => return Err(BrushError::UnsupportedTerm("a second run-dry term")),
                        DepositTerm::Bristles { .. } => return Err(BrushError::UnsupportedTerm("a second bristles term")),
                    }
                }
                Some(look)
            }
        };
        Ok(Self { pitch, amp, edge, deposit })
    }

    /// The lattice pitch `h` in quanta: lattice point `(i, j)` is at `(i·h, j·h)`.
    pub fn pitch(&self) -> u32 {
        self.pitch
    }

    /// The roughness amplitude in quanta.
    pub fn amp(&self) -> f64 {
        self.amp
    }

    /// The halo in quanta: the stroke's ink lies within its body grown by this (B.3).
    pub fn halo(&self) -> f64 {
        self.amp + HALO_CELLS * f64::from(self.pitch)
    }

    /// Whether the brush has a deposit: its levels are `{value ≥ threshold}`; without one, its one
    /// level is the silhouette `{value > 0}`.
    pub fn has_deposit(&self) -> bool {
        self.deposit.is_some()
    }

    /// The levels to draw, lowest first, as `(threshold, tone)`: a level's region is where the
    /// bilinear reconstruction of the samples is at least its threshold. A brush without a deposit
    /// has the one level of its silhouette.
    pub fn levels(&self) -> Vec<(f32, f64)> {
        self.deposit.as_ref().map_or_else(|| vec![(SILHOUETTE, 1.0)], |d| d.levels.clone())
    }

    /// The edge noise `n(p)` at a map position in quanta, in `[−1, 1]`; 0 without a rough edge.
    pub fn edge_noise(&self, p: [f64; 2]) -> f64 {
        self.edge.as_ref().map_or(0.0, |n| n.at(p[0], p[1]))
    }

    /// The paper's tooth `T(p)` at a map position in quanta, in `[0, 1]`; ½ without a tooth term.
    pub fn tooth(&self, p: [f64; 2]) -> f64 {
        let n = self.deposit.as_ref().and_then(|d| d.tooth.as_ref()).map_or(0.0, |(_, n)| n.at(p[0], p[1]));
        0.5 + 0.5 * n
    }

    /// How full the brush still is at material coordinate `u` (quanta): 1 at the start, falling to
    /// 0 over the `RunDry` length, never rising; 1 without the term.
    pub fn run_dry(&self, u: f64) -> f64 {
        match self.deposit.as_ref().and_then(|d| d.run_dry) {
            Some(length) if length > 0.0 => (1.0 - u / length).clamp(0.0, 1.0),
            Some(_) => 0.0,
            None => 1.0,
        }
    }

    /// The bristles' factor on the load at `(u, t)` where the nib's radius is `radius` (quanta), in
    /// `[1 − BRISTLE_DEPTH, 1]`; 1 without the term.
    pub fn bristles(&self, u: f64, t: f64, radius: f64) -> f64 {
        let Some(b) = self.deposit.as_ref().and_then(|d| d.bristles) else { return 1.0 };
        let weight = b.along_weight * band_weight(4.0 * radius / b.count, f64::from(self.pitch));
        let noise = if weight > 0.0 { b.key.value(0, (t + 1.0) * 0.5 * b.count, b.along * u) } else { 0.0 };
        1.0 - BRISTLE_DEPTH * (1.0 - (0.5 + 0.5 * weight * noise))
    }

    /// The value stored at map position `p` (quanta) whose deepest pass is `pass`.
    pub fn value(&self, pass: &Pass, p: [f64; 2]) -> f32 {
        let edge = (pass.depth + self.amp * pass.roughness * self.edge_noise(p)) / f64::from(self.pitch);
        let low = f64::from(EMPTY);
        // A value that is not a number (inputs beyond what the caller bounds) is no ink.
        if edge.is_nan() || edge <= low {
            return EMPTY;
        }
        let Some(deposit) = &self.deposit else { return edge.min(1.0) as f32 };
        let x = (pass.load * self.run_dry(pass.u) * self.bristles(pass.u, pass.t, pass.radius)).clamp(0.0, 1.0);
        let strength = deposit.tooth.as_ref().map_or(0.0, |(s, _)| *s);
        let ink = (x - strength * self.tooth(p) * (1.0 - x)).clamp(0.0, 1.0);
        if ink.is_nan() { EMPTY } else { edge.min(ink) as f32 }
    }
}
