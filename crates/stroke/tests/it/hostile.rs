//! The hostile-input sweep: whatever samples arrive, in whatever batches, nothing panics, and what
//! comes out is a ribbon.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Sample, Tilt, Tool};
use fantasymapcraft_stroke::{
    Device, DeviceDefaults, Hand, HandKnot, HandParams, MAX_ADAPTIVE_REF_SPEED, MAX_ADAPTIVE_TAU_MS, MAX_BETA, MAX_CUTOFF_HZ, MAX_FRAME_MS, MAX_PREDICTION_MS,
    MAX_SPACING_PX, MAX_STRING_PX, MAX_TAPER_PX, MIN_ADAPTIVE_REF_SPEED, MIN_CUTOFF_HZ, MIN_DEJITTER, MIN_FRAME_MS, MIN_SPACING_PX, Stabiliser,
};

const ODD: [f64; 12] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0, 0.0, f64::MIN_POSITIVE, 1.0e300, -1.0e300, 1.0e-300, 976_000.0, -976_562.0, 5.0e-324];

/// Bytes as samples, 12 bytes each: mostly a plausible gesture, with odd values where a byte says
/// so, and a flag that ends the current push.
fn samples(bytes: &[u8]) -> Vec<(Sample, bool)> {
    let mut t = 0.0;
    bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| {
            let odd = |pick: u8, v: f64| if pick >= 244 { ODD[usize::from(pick - 244)] } else { v };
            t += f64::from(c[0] & 15) * if c[1] & 64 == 0 { 1.0 } else { 1.0e-7 } - if c[1] == 255 { 40.0 } else { 0.0 };
            let unit = |b: u8| f32::from(b) / 200.0;
            let sample = Sample {
                t_ms: odd(c[2], t),
                x: odd(c[3], f64::from(i16::from_le_bytes([c[4], c[5]])) / 8.0),
                y: odd(c[6], f64::from(i8::from_le_bytes([c[7]])) * 4.0),
                scale: odd(c[8], [0.001, 0.5, 1.0, 300.0][usize::from(c[1] & 3)]),
                pressure: (c[1] & 4 != 0).then(|| unit(c[9])),
                tilt: (c[1] & 8 != 0).then(|| Tilt { x: unit(c[10]) - 0.5, y: unit(c[11]) - 0.5 }),
                twist: (c[1] & 16 != 0).then(|| unit(c[11])),
                tool: Tool::Pen,
            };
            (sample, c[1] & 32 != 0)
        })
        .collect()
}

/// Parameters from bytes: each value at the bottom of its range, at the top, or the device's
/// default, so the sweep also runs the filters at the ends of what `validate` accepts.
fn params(device: Device, bytes: &[u8]) -> HandParams {
    let mut p = DeviceDefaults::for_device(device);
    let byte = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let pick = |i: usize, default: f64, lo: f64, hi: f64| match byte(i) % 4 {
        0 => lo,
        1 => hi,
        _ => default,
    };
    // The least strength gives the highest cutoff there is; 0 is no filter.
    p.dejitter = if byte(0) % 8 == 7 { 0.0 } else { pick(0, p.dejitter, MIN_DEJITTER, 1.0) };
    p.stabiliser = match byte(1) % 6 {
        0 => Stabiliser::None,
        1 => Stabiliser::Pulled { px: f64::MIN_POSITIVE },
        2 => Stabiliser::Pulled { px: MAX_STRING_PX },
        3 => Stabiliser::Adaptive { strength: 0.0 },
        4 => Stabiliser::Adaptive { strength: 1.0 },
        _ => p.stabiliser,
    };
    p.prediction_ms = [0, MAX_PREDICTION_MS, p.prediction_ms][usize::from(byte(2) % 3)];
    p.mouse.in_px = pick(3, p.mouse.in_px, 0.0, MAX_TAPER_PX);
    let t = &mut p.tuning;
    t.min_cutoff_hz = pick(4, t.min_cutoff_hz, MIN_CUTOFF_HZ, MAX_CUTOFF_HZ);
    t.beta = pick(5, t.beta, 0.0, MAX_BETA);
    t.d_cutoff_hz = pick(6, t.d_cutoff_hz, MIN_CUTOFF_HZ, MAX_CUTOFF_HZ);
    t.spacing_px = pick(7, t.spacing_px, MIN_SPACING_PX, MAX_SPACING_PX);
    t.adaptive_tau_ms = pick(8, t.adaptive_tau_ms, 0.0, MAX_ADAPTIVE_TAU_MS);
    t.adaptive_ref_speed = pick(9, t.adaptive_ref_speed, MIN_ADAPTIVE_REF_SPEED, MAX_ADAPTIVE_REF_SPEED);
    t.frame_ms = pick(10, t.frame_ms, MIN_FRAME_MS, MAX_FRAME_MS);
    p
}

fn drive(device: Device, params: HandParams, input: &[(Sample, bool)]) -> Vec<HandKnot> {
    let mut hand = Hand::new(params, device).unwrap().with_speed_to_pressure(Box::new(|v| 1.0e9 / (v - 300.0)));
    let (mut knots, mut batch) = (Vec::new(), Vec::new());
    for (sample, cut) in input {
        batch.push(*sample);
        if *cut {
            // A refused batch is dropped whole; the stroke goes on.
            if let Ok(tail) = hand.push(&batch) {
                knots.extend(tail.final_knots);
                assert!(tail.predicted.iter().all(|p| p.x.is_finite() && p.y.is_finite()), "{device:?}: {:?}", tail.predicted);
            }
            let lag = hand.lag();
            assert!(lag.distance_px.is_finite() && lag.dejitter_px.is_finite() && lag.time_ms.is_finite(), "{device:?}, {params:?}: {lag:?}");
            batch.clear();
        }
    }
    if let Ok(tail) = hand.push(&batch) {
        knots.extend(tail.final_knots);
    }
    knots.extend(hand.flush());
    knots
}

#[test]
fn hostile_samples_never_panic_and_give_a_ribbon() {
    let seed: Vec<u8> =
        (0..40u8).flat_map(|i| [3 + i % 5, 36 * (i % 7), 0, 0, i.wrapping_mul(9), i / 16, 0, i.wrapping_mul(5), 0, 100 + i, 90, 20 + i]).collect();
    hammer(&HammerConfig::new("stroke hand", 3000), &seed, |bytes| {
        let input = samples(bytes);
        for device in Device::ALL {
            // The same bytes are the samples and choose the parameters; the device defaults too.
            for params in [DeviceDefaults::for_device(device), params(device, bytes)] {
                check(device, params, &input);
            }
            // A subnormal strength, or any other below the least, never reaches the filter.
            let mut tiny = params(device, bytes);
            tiny.dejitter = f64::from_bits(1 + u64::from(bytes.first().copied().unwrap_or(0)) * 0x0000_1010_1010_1010);
            assert!(tiny.dejitter > 0.0 && Hand::new(tiny, device).is_err(), "{device:?}: strength {:e} accepted", tiny.dejitter);
        }
    });
}

/// A slow stream at the lowest cutoffs the parameters allow: the tip still follows the pen, and
/// the reported lag is a number.
#[test]
fn the_lowest_cutoffs_still_move_the_tip() {
    let mut p = DeviceDefaults::for_device(Device::Pen);
    (p.dejitter, p.tuning.min_cutoff_hz, p.tuning.beta, p.tuning.d_cutoff_hz) = (1.0, MIN_CUTOFF_HZ, 0.0, MIN_CUTOFF_HZ);
    let mut hand = Hand::new(p, Device::Pen).unwrap();
    let pen =
        |i: u32| Sample { t_ms: f64::from(i) * 8.0, x: f64::from(i) * 50.0, y: 0.0, scale: 1.0, pressure: None, tilt: None, twist: None, tool: Tool::Pen };
    let stream: Vec<Sample> = (0..400).map(pen).collect();
    let tail = hand.push(&stream).unwrap();
    let lag = hand.lag();
    assert!(lag.time_ms.is_finite() && lag.distance_px.is_finite(), "{lag:?}");
    assert!(tail.final_knots.len() > 1, "the tip never left the first sample: {tail:?}");
}

fn check(device: Device, params: HandParams, input: &[(Sample, bool)]) {
    let knots = drive(device, params, input);
    // Each sample gives at most one knot, and the flush one more.
    assert!(knots.len() <= input.len() + 1, "{device:?}: more knots than samples");
    assert!(knots.is_sorted_by(|a, b| a.u < b.u), "{device:?}, {params:?}: u does not rise: {knots:?}");
    assert!(knots.iter().all(|k| k.tilt_x.abs() <= 16384 && k.tilt_y.abs() <= 16384), "{device:?}");
    let limit = fantasymapcraft_base::Limits::default().max_extent_quanta();
    assert!(knots.iter().all(|k| k.x.abs() <= limit && k.y.abs() <= limit), "{device:?}, {params:?}: a knot off the map");
}
