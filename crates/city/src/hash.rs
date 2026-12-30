//! The seed hash: a counter-based SplitMix64 of (seed, stream, key), as `scatter`'s, so a lot's
//! numbers depend on its key alone and never on how many were drawn before it. Integer arithmetic
//! only. Changing a stream changes every row: it needs a new [`crate::RECIPE_VERSION`].

use fantasymapcraft_base::Seed;
use fantasymapcraft_doc::SlotKey;

/// SplitMix64's finaliser.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// What a number is drawn for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stream {
    /// Whether the lot draws its own kind or takes its run's.
    Own = 1,
    Kind = 2,
    RunKind = 3,
    Scale = 4,
    Gap = 5,
    Stagger = 6,
    Density = 7,
    Yard = 8,
    YardDepth = 9,
    /// Of a back building: whether it is built, how deep the yard before it is, and which side of its lot it stands at.
    Back = 10,
    Court = 11,
    Beside = 12,
    /// Of a cell that may hold a tree: whether it does, its kind and size, and where in the cell it stands.
    Tree = 13,
    TreeKind = 14,
    TreeSize = 15,
    TreeAcross = 16,
    TreeDown = 17,
}

/// The word for `stream` at `key` under `seed`.
fn word(seed: Seed, stream: Stream, key: impl Into<SlotKey>) -> u64 {
    let key = key.into();
    let [a, b] = key.cell.map(|c| u64::from(c.cast_unsigned()));
    let h = mix(seed.0 ^ mix(stream as u64));
    let h = mix(h ^ a);
    let h = mix(h ^ b);
    mix(h ^ u64::from(key.ordinal))
}

/// A number in `[0, 1)`: the word's top 53 bits over 2⁵³, exact.
pub(crate) fn unit(seed: Seed, stream: Stream, key: impl Into<SlotKey>) -> f64 {
    (word(seed, stream, key) >> 11) as f64 / (1u64 << 53) as f64
}

/// An integer in `0..n` (0 when `n` is 0).
pub(crate) fn below(seed: Seed, stream: Stream, key: impl Into<SlotKey>, n: u64) -> u64 {
    if n == 0 { 0 } else { word(seed, stream, key) % n }
}
