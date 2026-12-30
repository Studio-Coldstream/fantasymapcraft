//! The age tint: the sheet's colour from fresh cream to old brown (the R3.3a spike's ramp; warm
//! amber, never grey-olive, which brown at low strength on cream reads as), and a look's paper
//! colour aged along the same ramp (D105).

use fantasymapcraft_base::canon::round_half_even;
use fantasymapcraft_pack::Colour;

/// The ramp's stops: (tint, sRGB).
const STOPS: [(f64, [f64; 3]); 4] = [(0.0, [248.0, 243.0, 228.0]), (0.35, [241.0, 228.0, 195.0]), (0.7, [222.0, 198.0, 152.0]), (1.0, [178.0, 142.0, 98.0])];

fn channel(v: f64) -> u8 {
    // Within 0..=255 by construction; the clamp keeps the cast exact whatever the stops.
    round_half_even(v.clamp(0.0, 255.0)) as u8
}

/// The ramp's sRGB at `tint` (0 to 1; outside, or not a number, is held at the ends), interpolated
/// between the stops, unrounded.
fn ramp(tint: f64) -> [f64; 3] {
    let t = if tint.is_finite() { tint.clamp(0.0, 1.0) } else { 0.0 };
    let mut out = STOPS[STOPS.len() - 1].1;
    for pair in STOPS.windows(2) {
        let [(a, ca), (b, cb)] = [pair[0], pair[1]];
        if t <= b {
            let f = (t - a) / (b - a);
            out = [ca[0] + (cb[0] - ca[0]) * f, ca[1] + (cb[1] - ca[1]) * f, ca[2] + (cb[2] - ca[2]) * f];
            break;
        }
    }
    out
}

/// The opaque sheet colour at `tint` (0 to 1; outside is held at the ends), interpolated in sRGB
/// between the ramp's stops: the sheet's own colour, for a look that gives the paper none.
pub fn tint_colour(tint: f64) -> Colour {
    let out = ramp(tint);
    Colour([channel(out[0]), channel(out[1]), channel(out[2]), 255])
}

/// `base` (a look's paper colour) aged by `tint` (0 to 1, as [`tint_colour`] takes it; D105):
/// each channel scaled by how far the ramp has darkened from its fresh stop, so a tint of 0 gives
/// `base` exactly and a higher tint never a lighter channel. Its alpha is kept.
pub fn aged_colour(base: Colour, tint: f64) -> Colour {
    let (fresh, now) = (STOPS[0].1, ramp(tint));
    let [r, g, b, a] = base.0;
    let scale = |c: u8, i: usize| channel(f64::from(c) * now[i] / fresh[i]);
    Colour([scale(r, 0), scale(g, 1), scale(b, 2), a])
}
