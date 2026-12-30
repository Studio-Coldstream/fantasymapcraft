//! The shared capsule test vectors (`testdata/capsule_vectors.json`), which the wet shader's tests
//! read too: the file is exactly what this table and `capsule_depth` give, on every target.

use fantasymapcraft_brush::{TaperedSeg, capsule_depth};

const FILE: &str = include_str!("../../testdata/capsule_vectors.json");

/// Near the edge of the largest map, in quanta.
const FAR: f64 = 1_048_575_000.0;

fn seg(a: [f64; 2], b: [f64; 2], r0: f64, r1: f64) -> TaperedSeg {
    TaperedSeg { a, b, r0, r1 }
}

/// The cases: a segment and the points probed against it.
fn cases() -> Vec<(&'static str, TaperedSeg, Vec<[f64; 2]>)> {
    vec![
        (
            "B.1 counter-example: inside, though the nearest centre-line point says outside",
            seg([0.0, 0.0], [10.0, 0.0], 1.0, 5.0),
            vec![[0.0, 1.05], [0.0, -1.05], [-0.9, 0.0], [-1.1, 0.0], [5.0, 2.9], [5.0, 3.4], [10.0, 5.5], [15.5, 0.0], [12.0, 3.0], [-3.0, 4.0], [4.0, 0.0]],
        ),
        (
            "no taper (k = 0): a plain capsule",
            seg([-4.0, 2.0], [8.0, 2.0], 2.5, 2.5),
            vec![[0.0, 4.4], [0.0, 4.6], [-6.0, 2.0], [-7.0, 2.0], [9.5, 4.0], [2.0, 2.0], [100.0, -50.0]],
        ),
        (
            "narrowing along an oblique segment",
            seg([3.0, -7.0], [-9.0, 11.0], 6.0, 0.75),
            vec![[0.0, 0.0], [-2.0, 4.0], [-10.0, 11.5], [-9.5, 12.0], [8.0, -9.0], [4.0, 3.0], [-3.0, -4.0], [-9.0, 11.0], [3.0, -7.0]],
        ),
        (
            "just below |k| = 1: the far tangent points",
            seg([0.0, 0.0], [10.0, 0.0], 1.0, 10.999),
            vec![[-1.0, 0.5], [-0.5, 0.0], [0.0, 1.0], [0.3, 1.2], [5.0, 9.0], [-0.99, 0.0], [-1.01, 0.0], [10.0, -11.0]],
        ),
        (
            "k = 1 exactly: the end discs touch inside",
            seg([0.0, 0.0], [10.0, 0.0], 1.0, 11.0),
            vec![[-1.0, 0.0], [-0.5, 0.0], [-1.5, 0.0], [0.0, 1.0], [10.0, 10.5], [21.5, 0.0]],
        ),
        (
            "k > 1: the larger end disc holds the smaller",
            seg([0.0, 0.0], [10.0, 0.0], 1.0, 15.0),
            vec![[0.0, 0.0], [-4.5, 0.0], [-5.5, 0.0], [10.0, 14.0], [0.0, 12.0], [30.0, 0.0]],
        ),
        (
            "k < -1: the first end disc holds the second",
            seg([2.0, 2.0], [2.0, 5.0], 9.0, 0.5),
            vec![[2.0, 5.0], [2.0, 10.5], [2.0, 11.5], [-6.5, 2.0], [2.0, 5.4], [11.0, 11.0]],
        ),
        ("equal depth from both ends with |k| >= 1: the later end is reported", seg([0.0, 0.0], [3.0, 0.0], 1.0, 4.0), vec![[-1.0, 0.0], [-2.0, 0.0]]),
        (
            "a very short segment (L -> 0)",
            seg([5.0, 5.0], [5.000001, 5.0], 2.0, 2.0000005),
            vec![[5.0, 6.9], [5.0, 7.1], [7.0, 5.0], [3.0, 5.0], [5.0000005, 5.0]],
        ),
        ("a zero-length segment: the larger end disc", seg([5.0, 5.0], [5.0, 5.0], 2.0, 3.0), vec![[5.0, 7.5], [5.0, 8.5], [5.0, 5.0]]),
        (
            "zero radius at the start: a cone",
            seg([0.0, 0.0], [8.0, 6.0], 0.0, 4.0),
            vec![[0.0, 0.0], [4.0, 3.0], [1.0, 2.0], [2.0, 0.5], [-0.1, 0.0], [8.0, 6.0]],
        ),
        (
            "far from the origin (the edge of the largest map, in quanta)",
            seg([FAR, -FAR], [FAR + 640.5, -FAR + 480.25], 96.0, 12.5),
            vec![
                [FAR - 95.0, -FAR],
                [FAR - 97.0, -FAR],
                [FAR + 320.0, -FAR + 300.0],
                [FAR + 320.0, -FAR + 330.0],
                [FAR + 650.0, -FAR + 490.0],
                [FAR + 100.0, -FAR - 90.0],
            ],
        ),
        (
            "grid quanta: a brush-sized segment",
            seg([1024.0, 2048.0], [1536.0, 2304.0], 3072.0, 2560.0),
            vec![[1024.0, 5119.0], [1024.0, 5121.0], [-2000.0, 2048.0], [4000.0, 3000.0], [0.0, 0.0]],
        ),
    ]
}

fn bits(v: f64) -> String {
    format!("\"0x{:016x}\"", v.to_bits())
}

fn pair(v: [f64; 2]) -> String {
    format!("[{:?}, {:?}]", v[0], v[1])
}

fn pair_bits(v: [f64; 2]) -> String {
    format!("[{}, {}]", bits(v[0]), bits(v[1]))
}

/// The file's text for the cases.
fn render() -> String {
    let about = "Test vectors for the tapered capsule (FantasyMapCraft brush concept, Appendix B.1): our own work. Each vector is a segment from a to b \
                 with radius r0 at a and r1 at b, a point p, and the pass depth and s* (the distance from a along the segment where the depth is attained) \
                 that fantasymapcraft-brush's capsule_depth gives for them in f64. depth > 0 exactly inside the body. Every number is given as a decimal \
                 (the shortest that reads back exactly) and, under bits, as its IEEE 754 binary64 bit pattern, which is the exact value. A bit pattern is a number in hexadecimal, most significant digit first (f64::to_bits \
                 in Rust), not a dump of bytes, so it reads the same on every machine; code that passes these values to a shader as bytes must serialise \
                 them itself, little-endian (to_le_bytes).";
    let mut rows = Vec::new();
    for (name, s, points) in cases() {
        for p in points {
            let (d, at) = capsule_depth(&s, p);
            rows.push(format!(
                "    {{\n      \"name\": \"{name}\",\n      \"a\": {}, \"b\": {}, \"r0\": {:?}, \"r1\": {:?}, \"p\": {},\n      \"depth\": {d:?}, \"s_star\": {at:?},\n      \"bits\": {{ \"a\": {}, \"b\": {}, \"r0\": {}, \"r1\": {}, \"p\": {}, \"depth\": {}, \"s_star\": {} }}\n    }}",
                pair(s.a),
                pair(s.b),
                s.r0,
                s.r1,
                pair(p),
                pair_bits(s.a),
                pair_bits(s.b),
                bits(s.r0),
                bits(s.r1),
                pair_bits(p),
                bits(d),
                bits(at)
            ));
        }
    }
    format!("{{\n  \"about\": \"{about}\",\n  \"vectors\": [\n{}\n  ]\n}}\n", rows.join(",\n"))
}

/// The recorded depths are the ones this target computes, bit for bit: a platform whose arithmetic
/// drifts, or a change to the formula's operation order, fails here. (On a deliberate change, the
/// new text is printed: it replaces the file.)
#[test]
fn the_vector_file_is_what_capsule_depth_gives() {
    let now = render();
    assert!(now == FILE.replace("\r\n", "\n"), "testdata/capsule_vectors.json differs from the implementation; it would now be:\n{now}");
}

/// The file is JSON a reader can take either way: the decimals are the shortest that round-trip,
/// and agree with the bit patterns to the last place or two (some JSON parsers, `serde_json` by
/// default among them, are one unit in the last place off; the bit patterns are exact).
#[test]
fn the_decimals_and_the_bit_patterns_agree() {
    let file: serde_json::Value = serde_json::from_str(FILE).unwrap();
    let vectors = file["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), cases().iter().map(|c| c.2.len()).sum::<usize>());
    let of_bits = |v: &serde_json::Value| f64::from_bits(u64::from_str_radix(v.as_str().unwrap().trim_start_matches("0x"), 16).unwrap());
    let close = |decimal: &serde_json::Value, bits: &serde_json::Value, what: &str| {
        let (d, b) = (decimal.as_f64().unwrap(), of_bits(bits));
        assert!((d - b).abs() <= b.abs() * 4.0 * f64::EPSILON, "{what}: {d} against {b}");
    };
    for v in vectors {
        for key in ["r0", "r1", "depth", "s_star"] {
            close(&v[key], &v["bits"][key], key);
        }
        for key in ["a", "b", "p"] {
            for i in 0..2 {
                close(&v[key][i], &v["bits"][key][i], key);
            }
        }
    }
}
