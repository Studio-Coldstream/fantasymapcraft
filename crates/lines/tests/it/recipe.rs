//! Recipe versions (D100): every known version stays evaluable bit for bit, so a stored river
//! keeps its shape whatever later recipes do. Each digest covers 100 seeded rivers (every taper,
//! jaggedness and, for version 2, irregularity) as `Debug` prints them, centreline to outline.

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_lines::{LinesBudget, Mouth, RiverPreset, river};

use fantasymapcraft_geom::GridPoint;

use crate::{Q, Stream, irregular, preset, steps, to_steps};

/// The digest of 100 rivers from `stream`, presets drawn by `draw`.
fn digest(stream: u64, draw: fn(&mut Stream) -> RiverPreset) -> String {
    let mut s = Stream::new(stream);
    let mut h = Hasher::new();
    for i in 0..100 {
        let mouth = if i % 3 == 0 { Mouth::Last } else { Mouth::First };
        let (st, p) = (steps(&mut s), draw(&mut s));
        let r = river(&st, mouth, &p, &Limits::default(), &LinesBudget::default()).unwrap();
        h.update(format!("{r:?}").as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn version_1_rivers_are_unchanged_bit_for_bit() {
    // Recorded on main at 8d8ac00, before recipes were versioned (Linux x86_64).
    assert_eq!(digest(0x5eed_0001, preset), "75d1f51e90d52be05b0a367c24f55ce1efd2131693df2d405d8a24e189247321");
}

#[test]
fn version_2_rivers_are_unchanged_bit_for_bit() {
    // Recorded when version 2 was made (R5 LI1b; Linux x86_64).
    assert_eq!(digest(0x5eed_0003, |s| RiverPreset { recipe: 2, ..irregular(s) }), "7fb12ecd3e5747cfafd689bfb475b93a311eae6360f455f137cbe93e27c384fb");
}

/// How far the direction turns, at most, from one segment of `line` to the next: the sine of the angle, 1 past a right angle.
fn sharpest(line: &[GridPoint]) -> f64 {
    let way = |w: &[GridPoint]| [(w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64];
    let turn = |t: &[GridPoint]| {
        let (a, b) = (way(&t[..2]), way(&t[1..]));
        let sizes = (a[0] * a[0] + a[1] * a[1]).sqrt() * (b[0] * b[0] + b[1] * b[1]).sqrt();
        if a[0] * b[0] + a[1] * b[1] <= 0.0 { 1.0 } else { (a[0] * b[1] - a[1] * b[0]).abs() / sizes }
    };
    line.windows(3).map(turn).fold(0.0, f64::max)
}

/// Version 3 runs a river without an amplitude in one smooth curve through its steps, where version 2 turns a corner at each; any
/// other river is version 2's.
#[test]
fn a_version_3_river_without_an_amplitude_curves_through_its_steps() {
    let at = |x: i64, y: i64| GridPoint::new(x * Q, y * Q);
    let steps_ = [at(0, 0), at(60, 40), at(130, 10), at(180, 70), at(260, 60)];
    let calm = RiverPreset {
        amplitude: Mu(0.0),
        wavelength: Mu(24.0),
        mouth_width: Mu(5.0),
        taper: 0.5,
        jaggedness: 0.2,
        seed: fantasymapcraft_base::Seed(4),
        irregularity: 0.6,
        recipe: 3,
    };
    let make = |st: &[GridPoint], p: &RiverPreset| river(st, Mouth::First, p, &Limits::default(), &LinesBudget::default()).unwrap();
    for mouth in [Mouth::First, Mouth::Last] {
        let r = river(&steps_, mouth, &calm, &Limits::default(), &LinesBudget::default()).unwrap();
        assert!(steps_.iter().all(|s| r.centreline.contains(s)), "through each step");
        let (now, before) = (sharpest(&r.centreline), sharpest(&make(&steps_, &RiverPreset { recipe: 2, ..calm }).centreline));
        assert!(now < 0.25 && before > 3.0 * now, "it turns by {now} at most, version 2 by {before}");
        let far = r.centreline.iter().map(|&p| to_steps(p, &steps_)).fold(0.0, f64::max);
        assert!(far > 0.0 && far < 90.0 * Q as f64 / 3.0, "{far} quanta from its steps");
        assert_eq!((r.outline.polygons().len(), r.meander), (1, Mu(0.0)));
    }
    let mut s = Stream::new(0x5eed_0009);
    for _ in 0..20 {
        let (st, p) = (steps(&mut s), irregular(&mut s));
        let p = RiverPreset { amplitude: Mu(p.amplitude.0.max(0.1)), ..p };
        assert_eq!(make(&st, &RiverPreset { recipe: 2, ..p }), make(&st, &RiverPreset { recipe: 3, ..p }));
    }
}
