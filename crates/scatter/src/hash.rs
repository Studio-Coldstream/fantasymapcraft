//! The seed hash: a counter-based SplitMix64 of (seed, stream, slot), so a slot's numbers depend
//! on its key alone, never on how many numbers were drawn before it (HP-05 §4.1: sampling that
//! draws in sequence shifts every later number when one changes). Integer arithmetic only.

use fantasymapcraft_base::Seed;

/// SplitMix64's finaliser.
pub(crate) fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// What a number is drawn for: each has its own stream, so one never shifts another.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stream {
    JitterX = 1,
    JitterY = 2,
    Priority = 3,
    Rank = 4,
    Mix = 5,
    Size = 6,
    Rotation = 7,
    Flip = 8,
    Variant = 9,
    Across = 10,
}

/// The word for `stream` at slot (`cell`, `ordinal`) under `seed`.
pub(crate) fn word(seed: Seed, stream: Stream, cell: [i32; 2], ordinal: u32) -> u64 {
    let h = mix(seed.0 ^ mix(stream as u64));
    // The cell's coordinates as their two's-complement bits: distinct cells give distinct words.
    let h = mix(h ^ u64::from(cell[0] as u32));
    let h = mix(h ^ u64::from(cell[1] as u32));
    mix(h ^ u64::from(ordinal))
}

/// A number in `[0, 1)` for `stream` at the slot: the word's top 53 bits over 2⁵³, exact.
pub(crate) fn unit(seed: Seed, stream: Stream, cell: [i32; 2], ordinal: u32) -> f64 {
    (word(seed, stream, cell, ordinal) >> 11) as f64 / (1u64 << 53) as f64
}

/// An integer in `0..n` (0 when `n` is 0) for `stream` at the slot. The bias of a plain remainder
/// is below `n / 2⁶⁴`, far under anything the placement can show.
pub(crate) fn below(seed: Seed, stream: Stream, cell: [i32; 2], ordinal: u32, n: u64) -> u64 {
    if n == 0 { 0 } else { word(seed, stream, cell, ordinal) % n }
}
