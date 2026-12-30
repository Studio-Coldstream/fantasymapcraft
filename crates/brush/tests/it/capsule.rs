//! The tapered capsule against references that do not share its formula.

use fantasymapcraft_brush::{TaperedSeg, capsule_depth};

/// A fixed pseudo-random sequence (an LCG), so the sample is the same everywhere.
struct Rng(u64);

impl Rng {
    /// The next value in `[lo, hi)`.
    fn next(&mut self, lo: f64, hi: f64) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        lo + (hi - lo) * ((self.0 >> 11) as f64 / (1u64 << 53) as f64)
    }
}

/// `max over s of r(s) − |p − c(s)|` by searching `s` directly: the definition, not the closed
/// form. The function is concave in `s`, so a ternary search finds its maximum.
fn reference(seg: &TaperedSeg, p: [f64; 2]) -> f64 {
    let at = |f: f64| {
        let (cx, cy) = (seg.a[0] + (seg.b[0] - seg.a[0]) * f, seg.a[1] + (seg.b[1] - seg.a[1]) * f);
        seg.r0 + (seg.r1 - seg.r0) * f - ((p[0] - cx) * (p[0] - cx) + (p[1] - cy) * (p[1] - cy)).sqrt()
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..200 {
        let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if at(m1) < at(m2) { lo = m1 } else { hi = m2 }
    }
    at(lo).max(at(0.0)).max(at(1.0))
}

#[test]
fn the_reviews_counter_example_is_inside() {
    let seg = TaperedSeg { a: [0.0, 0.0], b: [10.0, 0.0], r0: 1.0, r1: 5.0 };
    let p = [0.0, 1.05];
    let (depth, s) = capsule_depth(&seg, p);
    // The nearest centre-line point is `a`, whose disc does not reach p ...
    assert!(seg.r0 - 1.05 < 0.0);
    // ... but a disc further along does: the maximiser is past the projection of p.
    assert!(depth > 0.0 && s > 0.0 && s < 10.0, "depth {depth} at {s}");
    assert!((depth - reference(&seg, p)).abs() < 1e-12);
}

/// The closed form is the definition: for segments of every taper, `|k| ≥ 1` and `|k|` near 1
/// included, the depth equals the searched maximum, so `d_seg > 0` is exactly the union of the
/// discs along the segment (the hull of the end discs).
#[test]
fn depth_is_the_deepest_disc_along_the_segment() {
    let mut rng = Rng(0x5eed);
    let (mut inside, mut outside, mut steep, mut clamped, mut free) = (0, 0, 0, 0, 0);
    for i in 0..4000 {
        let a = [rng.next(-50.0, 50.0), rng.next(-50.0, 50.0)];
        let b = [rng.next(-50.0, 50.0), rng.next(-50.0, 50.0)];
        let len = ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
        let r0 = rng.next(0.0, 30.0);
        // A third of the segments sit close to |k| = 1, on both sides of it.
        let r1 = match i % 3 {
            0 => rng.next(0.0, 30.0),
            1 => r0 + len * rng.next(0.98, 1.02),
            _ => (r0 - len * rng.next(0.98, 1.02)).abs(),
        };
        let seg = TaperedSeg { a, b, r0, r1 };
        for _ in 0..8 {
            let p = [rng.next(-90.0, 90.0), rng.next(-90.0, 90.0)];
            let (depth, s) = capsule_depth(&seg, p);
            let want = reference(&seg, p);
            assert!((depth - want).abs() < 1e-7, "{seg:?} at {p:?}: {depth} against {want}");
            assert!((0.0..=len).contains(&s), "s* {s} outside the segment of length {len}");
            if want.abs() > 1e-6 {
                assert_eq!(depth > 0.0, want > 0.0, "{seg:?} at {p:?}");
            }
            inside += usize::from(depth > 0.0);
            outside += usize::from(depth < 0.0);
            steep += usize::from(((r1 - r0) / len).abs() >= 1.0);
            clamped += usize::from(s == 0.0 || s == len);
            free += usize::from(s > 0.0 && s < len);
        }
    }
    // Every branch was exercised.
    assert!(inside > 1000 && outside > 1000 && steep > 1000 && clamped > 1000 && free > 1000, "{inside} {outside} {steep} {clamped} {free}");
}

/// Far from the origin nothing is lost: the formula works on differences, so moving a segment and
/// a point together by a whole number of quanta gives the same bits.
#[test]
fn depth_does_not_depend_on_where_the_segment_is() {
    let seg = TaperedSeg { a: [12.25, -7.5], b: [900.75, 410.0], r0: 64.0, r1: 9.5 };
    for shift in [[1_048_575_000.0, -1_048_575_000.0], [-3_000_000.0, 77_000_000.0]] {
        let moved = TaperedSeg { a: [seg.a[0] + shift[0], seg.a[1] + shift[1]], b: [seg.b[0] + shift[0], seg.b[1] + shift[1]], ..seg };
        for p in [[0.0, 0.0], [400.5, 250.25], [-60.0, -7.5], [905.0, 419.0], [300.0, -200.0]] {
            let q = [p[0] + shift[0], p[1] + shift[1]];
            let (here, there) = (capsule_depth(&seg, p), capsule_depth(&moved, q));
            assert_eq!((here.0.to_bits(), here.1.to_bits()), (there.0.to_bits(), there.1.to_bits()), "{p:?} moved by {shift:?}");
        }
    }
}
