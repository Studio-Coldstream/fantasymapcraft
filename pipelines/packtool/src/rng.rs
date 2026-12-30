//! A generator's seeded number stream: the same generator id and seed give the same numbers on
//! every target.
//!
//! The state starts from BLAKE3 key derivation over the seed, with the generator's id in the
//! context, so two generators given one seed draw unrelated streams; it then steps by SplitMix64
//! (Steele, Lea and Flood), integer arithmetic only. [`Stream::unit`] turns 53 of a step's bits
//! into a float in `[0, 1)` by one exact division, so no rounding differs between targets.

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3::Hasher;

/// The key-derivation context's prefix; the generator's id follows it.
const CONTEXT: &str = "FantasyMapCraft 2026-11-25 packtool generator stream: ";

/// A seeded stream of numbers (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Stream {
    state: u64,
}

impl Stream {
    /// The stream of generator `id` for `seed`.
    pub fn new(id: &str, seed: Seed) -> Stream {
        let mut hasher = Hasher::new_derive_key(format!("{CONTEXT}{id}").as_bytes());
        hasher.update(&seed.0.to_le_bytes());
        let [h0, h1, h2, h3, h4, h5, h6, h7, ..] = hasher.finalize();
        Stream { state: u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]) }
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `[0, 1)`: the top 53 bits over 2⁵³, exact.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A number in `[lo, hi)` (`lo + (hi − lo) · unit`).
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}
