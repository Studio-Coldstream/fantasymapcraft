//! Pressure: a pen's as given, a mouse's from speed with tapers, the start spike.

use fantasymapcraft_stroke::{Device, DeviceDefaults, Hand, taper_in_factor, taper_out_factor};

use crate::{at, gesture, hand, line, ribbon, with_pressure};

#[test]
fn pen_pressure_passes_through_apart_from_quantisation() {
    let samples: Vec<_> = gesture(2, Device::Pen, 120, false).into_iter().map(|s| with_pressure(s, 0.37)).collect();
    let want = (f64::from(0.37_f32) * 65535.0).round_ties_even() as u16;
    let knots = ribbon(hand(Device::Pen), &samples);
    assert!(knots.len() > 5 && knots.iter().all(|k| k.pressure == want), "{knots:?}");
}

#[test]
fn the_first_knot_is_guarded_against_a_start_spike() {
    let spiky: Vec<_> = (0..20).map(|i| with_pressure(at(i as f64 * 8.0, i as f64 * 3.0, 0.0, 1.0), if i == 0 { 0.95 } else { 0.2 })).collect();
    let knots = ribbon(hand(Device::Pen), &spiky);
    assert!(knots[0].pressure <= knots[1].pressure, "the spike reached the first knot: {:?}", &knots[..2]);
    // A tap has only its own pressure to go by.
    let tap = ribbon(hand(Device::Pen), &spiky[..1]);
    assert!(tap[0].pressure > knots[0].pressure);
    // An agent's pressure is exact: no guard.
    let exact = ribbon(hand(Device::Synthetic), &spiky);
    assert_eq!(exact[0].pressure, tap[0].pressure);
}

#[test]
fn mouse_pressure_follows_the_speed_map_and_tapers_in() {
    for device in [Device::Mouse, Device::Touch] {
        let slow = ribbon(hand(device), &line(400, 100.0, 0.5));
        let fast = ribbon(hand(device), &line(400, 2000.0, 0.5));
        let (slow_end, fast_end) = (slow[slow.len() - 1], fast[fast.len() - 1]);
        assert!(fast_end.pressure > slow_end.pressure, "{device:?}: {fast_end:?} against {slow_end:?}");
        assert!(fast_end.speed > slow_end.speed, "{device:?}");
        // The start is thin and fills out; the pressure a sample carries is not used.
        assert!(slow[0].pressure < slow_end.pressure / 4, "{device:?}: {:?}", slow[0]);
        let pressed: Vec<_> = line(400, 100.0, 0.5).into_iter().map(|s| with_pressure(s, 1.0)).collect();
        assert_eq!(ribbon(hand(device), &pressed), slow, "{device:?}");
    }
}

/// The out-taper is the evaluator's: knots near the end keep their pressure, whether the stroke
/// goes on or ends there.
#[test]
fn the_out_taper_is_not_written_into_knots() {
    let steady = |n| {
        let h = Hand::new(DeviceDefaults::for_device(Device::Mouse), Device::Mouse).unwrap().with_speed_to_pressure(Box::new(|_| 0.8));
        ribbon(h, &line(n, 500.0, 0.5))
    };
    let (short, long) = (steady(100), steady(200));
    let (last, middle) = (short[short.len() - 1], short[short.len() / 2]);
    assert_eq!(last.pressure, middle.pressure, "the end of the stroke was tapered in its knots");
    // Ending the stroke changed only its last knot (the flush), and that not in pressure.
    assert_eq!(short[..short.len() - 1], long[..short.len() - 1]);
}

#[test]
fn the_tapers_rise_from_their_end_value_to_one_at_their_length() {
    for factor in [taper_in_factor, taper_out_factor] {
        let steps: Vec<f64> = (0..=40).map(|i| factor(f64::from(i), 32.0)).collect();
        assert!(steps.is_sorted(), "{steps:?}");
        assert!(steps[0] < steps[1] && steps[31] < 1.0, "{steps:?}");
        assert!(steps[32..].iter().all(|&f| f == 1.0), "{steps:?}");
        assert_eq!(factor(0.0, 0.0), 1.0, "a taper of no length is no taper");
    }
}
