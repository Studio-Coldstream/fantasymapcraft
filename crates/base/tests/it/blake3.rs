//! BLAKE3 against its published test vectors: `blake3/test_vectors.json` beside this file is
//! `test_vectors/test_vectors.json` of BLAKE3-team/BLAKE3 657284b, copied unchanged
//! (CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception; notices in `third_party/blake3/`).
//! Every case is checked in the three modes over the full extended output, with the input written
//! whole and in uneven pieces, so chunk, block and tree boundaries fall inside writes.

use fantasymapcraft_base::blake3::{Hasher, KEY_LEN, OUT_LEN, hash};
use serde::Deserialize;

#[derive(Deserialize)]
struct Vectors {
    key: String,
    context_string: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    input_len: usize,
    hash: String,
    keyed_hash: String,
    derive_key: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The extended output of `hasher` after writing `input` in pieces of `piece` bytes (all at once
/// for `None`), as hex of `len` bytes.
fn output(mut hasher: Hasher, input: &[u8], piece: Option<usize>, len: usize) -> String {
    match piece {
        None => {
            hasher.update(input);
        }
        Some(n) => {
            for part in input.chunks(n) {
                hasher.update(part);
            }
        }
    }
    let mut out = vec![0u8; len];
    hasher.finalize_xof(&mut out);
    let short = hasher.finalize();
    assert_eq!(out.get(..OUT_LEN), Some(&short[..]), "the default output is the extended output's prefix");
    hex(&out)
}

#[test]
fn matches_the_published_vectors() {
    let vectors: Vectors = serde_json::from_str(include_str!("blake3/test_vectors.json")).expect("the vectors parse");
    let key: [u8; KEY_LEN] = vectors.key.as_bytes().try_into().expect("a 32-byte key");
    assert!(vectors.cases.len() > 30, "every case is read");
    for case in &vectors.cases {
        let input: Vec<u8> = (0..case.input_len).map(|i| (i % 251) as u8).collect();
        let len = case.hash.len() / 2;
        for piece in [None, Some(1), Some(63), Some(1000), Some(1025)] {
            let at = format!("input of {} bytes in pieces of {piece:?}", case.input_len);
            assert_eq!(output(Hasher::new(), &input, piece, len), case.hash, "hash, {at}");
            assert_eq!(output(Hasher::new_keyed(&key), &input, piece, len), case.keyed_hash, "keyed hash, {at}");
            assert_eq!(output(Hasher::new_derive_key(vectors.context_string.as_bytes()), &input, piece, len), case.derive_key, "derive key, {at}");
        }
        assert_eq!(hex(&hash(&input)), case.hash.get(..2 * OUT_LEN).expect("long enough"), "one-shot hash, {} bytes", case.input_len);
    }
}
