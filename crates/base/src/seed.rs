//! Seeds (architecture §2.4, CONCEPT §2.11).
//!
//! A map has a visible seed, and everything seeded stores its own. A command given no seed derives
//! one from the map seed and its transaction's admission id ([`Seed::for_transaction`]) and returns
//! it as the resolved seed, so a preview and its commit agree; the journal records resolved seeds,
//! so replay never derives them again. No clock or operating-system randomness feeds content.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::blake3;
use crate::ids::TxId;

/// The BLAKE3 key-derivation context of transaction seeds; changing it changes every derived seed.
const TRANSACTION_SEED_CONTEXT: &[u8; 45] = b"FantasyMapCraft 2026-11-21 transaction seeds.";

/// A 64-bit seed. Written in decimal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Seed(pub u64);

impl Seed {
    /// The seed a command of transaction `tx` uses when it is given none: BLAKE3 of the map seed
    /// and the admission id. The same inputs give the same seed on every target and in every
    /// version.
    pub fn for_transaction(map: Seed, tx: TxId) -> Seed {
        let mut material = [0u8; 16];
        for (dst, src) in material.as_chunks_mut::<8>().0.iter_mut().zip([map.0, tx.get()]) {
            *dst = src.to_le_bytes();
        }
        let [h0, h1, h2, h3, h4, h5, h6, h7, ..] = blake3::derive_key(TRANSACTION_SEED_CONTEXT, &material);
        Seed(u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]))
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
