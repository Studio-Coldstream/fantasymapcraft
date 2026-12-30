//! Degenerate gestures and refused input (CONCEPT §2.1, G2).

use fantasymapcraft_base::{Explain, Limits, Sample, Tilt};
use fantasymapcraft_stroke::{Device, DeviceDefaults, Hand, HandError, HandOverride, MAX_DURATION_MS, Stabiliser};

use crate::{at, gesture, hand, ribbon, run, with_pressure};

#[test]
fn a_tap_is_one_knot_and_standing_still_adds_none() {
    for device in Device::ALL {
        let tap = ribbon(hand(device), &[at(5.0, 3.0, 4.0, 1.0)]);
        assert_eq!(tap.len(), 1, "{device:?}");
        assert_eq!((tap[0].x, tap[0].y, tap[0].u, tap[0].dt_ms), (3 * 1024, 4 * 1024, 0, 0), "{device:?}");
        let still: Vec<Sample> = (0..50).map(|i| at(5.0 + i as f64 * 8.0, 3.0, 4.0, 1.0)).collect();
        assert_eq!(ribbon(hand(device), &still).len(), 1, "{device:?}");
        assert!(hand(device).flush().is_empty(), "{device:?}: knots without samples");
    }
}

#[test]
fn of_samples_with_one_time_the_last_is_kept() {
    for device in Device::ALL {
        let knots = ribbon(hand(device), &[at(5.0, 3.0, 4.0, 1.0), at(5.0, 30.0, 40.0, 1.0), at(5.0, -7.0, 9.0, 1.0)]);
        assert_eq!(knots.len(), 1, "{device:?}");
        assert_eq!((knots[0].x, knots[0].y), (-7 * 1024, 9 * 1024), "{device:?}");
    }
}

#[test]
fn bad_samples_are_refused_with_a_message_before_anything_changes() {
    let good = gesture(1, Device::Pen, 50, false);
    let next = good[24];
    let far = Limits::default().max_extent_mu() as f64 + 1.0;
    let bad = [
        Sample { x: f64::NAN, ..next },
        Sample { y: f64::INFINITY, ..next },
        Sample { t_ms: f64::NAN, ..next },
        Sample { scale: 0.0, ..next },
        Sample { scale: 1.0e-9, ..next },
        Sample { scale: 1.0e9, ..next },
        Sample { x: far, ..next },
        Sample { y: -far, ..next },
        with_pressure(next, 1.5),
        Sample { tilt: Some(Tilt { x: 0.3, y: 0.0 }), ..next },
        Sample { twist: Some(1.0), ..next },
        Sample { t_ms: good[0].t_ms + MAX_DURATION_MS + 1.0, ..next },
        Sample { t_ms: good[23].t_ms - 1.0, ..next },
    ];
    let mut h = hand(Device::Pen);
    let mut finals = h.push(&good[..24]).unwrap().final_knots;
    for sample in bad {
        // After good samples in the same batch: none of the batch is taken.
        let err = h.push(&[next, sample]).unwrap_err();
        assert!(!err.message().english().is_empty(), "{err:?}");
    }
    finals.extend(h.push(&good[24..]).unwrap().final_knots);
    assert_eq!((finals, h.flush()), run(hand(Device::Pen), &good, &[]));
}

#[test]
fn parameters_outside_their_ranges_are_refused() {
    let base = DeviceDefaults::for_device(Device::Pen);
    let mut cases = vec![base; 16];
    cases[0].dejitter = 1.5;
    cases[1].stabiliser = Stabiliser::Pulled { px: 0.0 };
    cases[2].stabiliser = Stabiliser::Adaptive { strength: f64::NAN };
    cases[3].prediction_ms = 101;
    cases[4].mouse.in_px = -1.0;
    cases[5].tuning.spacing_px = 0.0;
    // A cutoff so low that its time constant in milliseconds is not a finite number, and the
    // filter would never move.
    (cases[6].dejitter, cases[6].tuning.min_cutoff_hz, cases[6].tuning.beta) = (1.0, 1.0e-307, 0.0);
    cases[7].tuning.d_cutoff_hz = f64::MIN_POSITIVE;
    cases[8].tuning.min_cutoff_hz = f64::INFINITY;
    cases[9].tuning.beta = -0.5;
    cases[10].tuning.adaptive_ref_speed = 1.0e-300;
    cases[11].tuning.adaptive_tau_ms = 1.0e300;
    cases[12].tuning.frame_ms = 0.0;
    // A strength so small that the cutoff, which is divided by it, is not a finite number.
    cases[13].dejitter = f64::from_bits(1);
    cases[14].dejitter = f64::MIN_POSITIVE;
    cases[15].dejitter = -0.5;
    for params in cases {
        assert!(matches!(Hand::new(params, Device::Pen), Err(HandError::Parameter { .. })), "{params:?}");
    }
    for device in Device::ALL {
        assert!(Hand::new(DeviceDefaults::for_device(device), device).is_ok(), "{device:?}");
    }
}

/// The precedence: what the brush sets wins over the device default, except for an agent's path.
#[test]
fn a_brush_setting_wins_over_the_device_default_but_an_agents_path_stays_exact() {
    let brush = HandOverride { dejitter: Some(0.9), stabiliser: Some(Stabiliser::Adaptive { strength: 0.7 }), ..HandOverride::default() };
    for device in [Device::Pen, Device::Mouse, Device::Touch] {
        let samples = gesture(8, device, 120, false);
        let default = ribbon(hand(device), &samples);
        let set = ribbon(crate::hand_with(DeviceDefaults::resolve(device, &brush), device), &samples);
        assert_ne!(set, default, "{device:?}");
        assert_eq!(ribbon(crate::hand_with(DeviceDefaults::resolve(device, &HandOverride::default()), device), &samples), default, "{device:?}");
    }
    let samples = gesture(8, Device::Synthetic, 120, false);
    let knots = ribbon(crate::hand_with(DeviceDefaults::resolve(Device::Synthetic, &brush), Device::Synthetic), &samples);
    assert_eq!(knots, ribbon(hand(Device::Synthetic), &samples));
}
