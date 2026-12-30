//! Canonical noise (CONCEPT §2.3, §2.11, B.3, B.6): seeded value noise built from an integer hash
//! and polynomials only, so derived looks are the same bits on every target.
//!
//! **The hash.** A [`NoiseKey`] is 64 bits derived once with `base`'s BLAKE3 (key derivation under
//! this module's context) from a seed and a purpose, so two purposes of one seed, or one purpose
//! of two seeds, are unrelated fields. A noise cell `(octave, x, y)` is then hashed from the key
//! with three rounds of the SplitMix64 finaliser (Steele, Lea and Flood's mixing function with
//! Stafford's constants; integer shifts, xors and wrapping multiplications only). BLAKE3 per cell
//! would be the same on every target too, but costs a compression per corner, and a frame hashes
//! tens of thousands of corners inside a 2 ms budget (CONCEPT §2.11).
//!
//! **Value noise.** [`NoiseKey::value`] gives each integer cell corner a value in `[−1, 1]` (the
//! hash's top 53 bits, exact in `f64`) and interpolates the four corners of the cell around
//! `(x, y)` with the quintic fade `6t⁵ − 15t⁴ + 10t³`, evaluated as `t·t·t·(t·(t·6 − 15) + 10)`,
//! and `a + f·(b − a)`, first along x and then along y. The result is clamped to `[−1, 1]`.
//!
//! **Fractal sums.** A [`Fractal`] sums `octaves` octaves. Octave `k` has noise cells of side
//! `cell ÷ 2ᵏ`; its **wavelength** is taken as two of its cells (the shortest period value noise
//! on that grid can hold). The three styles are weightings and shapings of the same octaves:
//!
//! - `Smooth`: amplitude `2⁻ᵏ`, the octave's value as it is;
//! - `Ragged`: amplitude `(3/4)ᵏ`, the value as it is: more of the fine octaves;
//! - `Rocky`: amplitude `2⁻ᵏ`, the value ridged, `1 − 2·|v|`: sharp crests.
//!
//! The sum is divided by the sum of all the amplitudes, so it stays in `[−1, 1]`.
//!
//! **Band limit** (B.3). A lattice of pitch `h` cannot hold what is finer than a few cells, so each
//! octave is multiplied by [`band_weight`] of its wavelength: 0 for a wavelength of `4h` or less,
//! 1 from `8h`, and the smoothstep `3s² − 2s³` of `s = (λ − 4h) ÷ 4h` between. An octave of weight
//! 0 is not evaluated. Fading takes amplitude away and puts none back: a fully faded sum is 0.
//!
//! **Anchors** (§2.3). The caller chooses the coordinates: map position (in quanta) for edge
//! roughness, keyed by the ribbon's seed, and for the paper's tooth, keyed by a seed the caller
//! passes; `(u, t)` for a deposit's bristles, keyed by the ribbon's seed.

use fantasymapcraft_base::{Seed, blake3};
use fantasymapcraft_brush_model::recipe::RoughStyle;

/// The BLAKE3 key-derivation context of noise keys; changing it changes every derived look.
const NOISE_CONTEXT: &[u8; 38] = b"FantasyMapCraft 2026-11-21 brush noise";

/// What a noise field is for: fields of different purposes are unrelated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A mark's edge roughness, world-anchored, seeded per ribbon.
    Edge,
    /// The paper's tooth, world-anchored, seeded by the paper.
    Tooth,
    /// A deposit's bristles, anchored on `(u, t)`, seeded per ribbon.
    Bristles,
    /// A region's rough edge, world-anchored, seeded per owner: a field of its own, so a seed
    /// used for a mark and for land does not repeat one pattern in both.
    RegionEdge,
}

/// The key of one noise field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoiseKey(u64);

/// The SplitMix64 finaliser: a bijection of `u64` that mixes every input bit into every output bit.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The quintic fade, 0 at 0 and 1 at 1 with zero first and second derivatives at both.
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, f: f64) -> f64 {
    a + f * (b - a)
}

impl NoiseKey {
    /// The key of `seed`'s field for `purpose`.
    pub fn new(seed: Seed, purpose: Purpose) -> Self {
        let tag: u8 = match purpose {
            Purpose::Edge => 1,
            Purpose::Tooth => 2,
            Purpose::Bristles => 3,
            Purpose::RegionEdge => 4,
        };
        let mut material = [0u8; 9];
        for (dst, src) in material.iter_mut().zip(seed.0.to_le_bytes().into_iter().chain([tag])) {
            *dst = src;
        }
        let [h0, h1, h2, h3, h4, h5, h6, h7, ..] = blake3::Hasher::new_derive_key(NOISE_CONTEXT).update(&material).finalize();
        Self(u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]))
    }

    /// The key's 64 bits: what the GPU's copy of the hash (`gpu`'s WGSL noise) is seeded with.
    pub fn bits(self) -> u64 {
        self.0
    }

    /// The value of cell corner `(x, y)` of `octave`, in `[−1, 1]`.
    fn corner(self, octave: u32, x: i64, y: i64) -> f64 {
        // Two's-complement reinterpretation: every corner has its own 64 bits.
        let h = mix(mix(mix(self.0 ^ u64::from(octave)) ^ x as u64) ^ y as u64);
        // The top 53 bits as an exact f64 in [0, 2⁵³), scaled to [−1, 1).
        (h >> 11) as f64 / 4_503_599_627_370_496.0 - 1.0
    }

    /// Value noise at `(x, y)`, in units of the noise cell, in `[−1, 1]`. `octave` selects an
    /// unrelated field of the same key. A coordinate that is not finite gives 0.
    pub fn value(self, octave: u32, x: f64, y: f64) -> f64 {
        if !(x.is_finite() && y.is_finite()) {
            return 0.0;
        }
        let (x0, y0) = (x.floor(), y.floor());
        // Beyond ±2⁶³ the cast saturates; the fraction is 0 there anyway.
        let (ix, iy) = (x0 as i64, y0 as i64);
        let (fx, fy) = (fade(x - x0), fade(y - y0));
        let (ix1, iy1) = (ix.wrapping_add(1), iy.wrapping_add(1));
        let low = lerp(self.corner(octave, ix, iy), self.corner(octave, ix1, iy), fx);
        let high = lerp(self.corner(octave, ix, iy1), self.corner(octave, ix1, iy1), fx);
        lerp(low, high, fy).clamp(-1.0, 1.0)
    }
}

/// How much of a noise octave of wavelength `wavelength` a lattice of pitch `pitch` keeps (same
/// unit): 0 up to `4·pitch`, 1 from `8·pitch`, smooth between. 0 when either is not a positive
/// number.
pub fn band_weight(wavelength: f64, pitch: f64) -> f64 {
    if !(wavelength > 0.0 && pitch > 0.0) {
        return 0.0;
    }
    let s = (wavelength / pitch - 4.0) / 4.0;
    if s.is_nan() || s <= 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        s * s * (3.0 - 2.0 * s)
    }
}

/// The most octaves a fractal sum has (the recipe's bound).
pub const MAX_OCTAVES: usize = 8;

/// A band-limited fractal sum of value noise (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fractal {
    key: NoiseKey,
    style: RoughStyle,
    /// Per octave: the side of its noise cell and its share of the sum (amplitude × band weight ÷
    /// the sum of all amplitudes). Unused octaves have share 0.
    octaves: [(f64, f64); MAX_OCTAVES],
    /// Where the field starts (see [`Fractal::moved`]).
    origin: [f64; 2],
}

impl Fractal {
    /// A sum of `octaves` octaves (at most [`MAX_OCTAVES`] are used) whose first has noise cells of
    /// side `cell`, sampled on a lattice of pitch `pitch` (the same unit as the coordinates).
    pub fn new(key: NoiseKey, cell: f64, octaves: u8, style: RoughStyle, pitch: f64) -> Self {
        let gain = if style == RoughStyle::Ragged { 0.75 } else { 0.5 };
        let mut table = [(0.0, 0.0); MAX_OCTAVES];
        let (mut side, mut amplitude, mut total) = (cell, 1.0, 0.0);
        for slot in table.iter_mut().take(usize::from(octaves)) {
            *slot = (side, amplitude * band_weight(2.0 * side, pitch));
            total += amplitude;
            side *= 0.5;
            amplitude *= gain;
        }
        for slot in &mut table {
            slot.1 = if total > 0.0 { slot.1 / total } else { 0.0 };
        }
        Self { key, style, octaves: table, origin: [0.0; 2] }
    }

    /// The same field moved by `by` (the coordinates' unit): its value at `p` is the one it had at
    /// `p − by`. What was drawn with a field keeps its detail when both move by the same.
    pub fn moved(self, by: [f64; 2]) -> Self {
        Self { origin: [self.origin[0] + by[0], self.origin[1] + by[1]], ..self }
    }

    /// How far the field was moved from where it is made.
    pub fn origin(&self) -> [f64; 2] {
        self.origin
    }

    /// The field's key.
    pub fn key(&self) -> NoiseKey {
        self.key
    }

    /// The field's style.
    pub fn style(&self) -> RoughStyle {
        self.style
    }

    /// Octave `k`'s noise cell side and share of the sum (see [`Fractal::octave_share`]); `None`
    /// past [`MAX_OCTAVES`].
    pub fn octave(&self, k: usize) -> Option<(f64, f64)> {
        self.octaves.get(k).copied()
    }

    /// The share of octave `k` in the sum: 0 when the band limit removed it.
    pub fn octave_share(&self, k: usize) -> f64 {
        self.octaves.get(k).map_or(0.0, |o| o.1)
    }

    /// Whether the band limit removed every octave: the sum is 0 everywhere.
    pub fn is_silent(&self) -> bool {
        self.octaves.iter().all(|o| o.1 <= 0.0)
    }

    /// The sum at `(x, y)`, in `[−1, 1]`.
    pub fn at(&self, x: f64, y: f64) -> f64 {
        let [x, y] = [x - self.origin[0], y - self.origin[1]];
        let mut sum = 0.0;
        for (k, &(side, share)) in (0u32..).zip(&self.octaves) {
            if share > 0.0 {
                let v = self.key.value(k, x / side, y / side);
                sum += share * if self.style == RoughStyle::Rocky { 1.0 - 2.0 * v.abs() } else { v };
            }
        }
        sum.clamp(-1.0, 1.0)
    }
}
