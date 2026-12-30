//! The tip: prediction, the flush transition and the lag (CONCEPT §2.7, §2.8).

use fantasymapcraft_base::Sample;
use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_stroke::{Device, DeviceDefaults, HandKnot, HandParams, Point};

use crate::{at, gesture, hand, hand_with, line, ribbon};

fn pen(change: impl FnOnce(&mut HandParams)) -> HandParams {
    let mut params = DeviceDefaults::for_device(Device::Pen);
    change(&mut params);
    params
}

/// The predicted point after `samples`, and the newest knot.
fn predicted(params: HandParams, samples: &[Sample]) -> (Vec<Point>, HandKnot) {
    let mut h = hand_with(params, Device::Pen);
    let tail = h.push(samples).unwrap();
    let newest = *tail.provisional.last().unwrap();
    (tail.predicted, newest)
}

fn reach(p: &[Point], from: HandKnot) -> f64 {
    let (dx, dy) = (p[0].x - from.x as f64 / 1024.0, p[0].y - from.y as f64 / 1024.0);
    (dx * dx + dy * dy).sqrt()
}

#[test]
fn prediction_is_bounded_by_its_setting_and_by_one_frame() {
    // 500 px/s at one map unit per pixel.
    let samples = line(60, 500.0, 1.0);
    let (at_16, tip) = predicted(pen(|p| p.prediction_ms = 16), &samples);
    let (at_8, _) = predicted(pen(|p| p.prediction_ms = 8), &samples);
    let (at_100, _) = predicted(pen(|p| p.prediction_ms = 100), &samples);
    let (at_0, _) = predicted(pen(|p| p.prediction_ms = 0), &samples);
    assert!(at_0.is_empty());
    assert_eq!(at_16.len(), 1);
    assert!(at_16[0].x > tip.x as f64 / 1024.0, "the prediction is not ahead of the tip");
    assert!(reach(&at_8, tip) < reach(&at_16, tip));
    assert_eq!(at_100, at_16, "prediction reached past one frame");
    // No further than the pen travels in a frame (and a grid quantum for the rounded tip).
    assert!(reach(&at_16, tip) <= 500.0 * 0.016 + 0.001, "{}", reach(&at_16, tip));
    let short_frame = pen(|p| p.tuning.frame_ms = 4.0);
    assert!(reach(&predicted(short_frame, &samples).0, tip) < reach(&at_8, tip));
}

#[test]
fn prediction_never_reaches_the_knots() {
    let samples = gesture(6, Device::Pen, 150, true);
    assert_eq!(ribbon(hand_with(pen(|p| p.prediction_ms = 0), Device::Pen), &samples), ribbon(hand(Device::Pen), &samples));
}

#[test]
fn an_overshoot_is_retracted_in_the_call_that_sees_the_reversal() {
    for device in [Device::Pen, Device::Mouse, Device::Touch] {
        let mut samples = line(40, 800.0, 1.0);
        let mut h = hand(device);
        let before = h.push(&samples).unwrap();
        let tip = before.provisional.last().unwrap().x as f64 / 1024.0;
        assert!(before.predicted.iter().all(|p| p.x > tip) && !before.predicted.is_empty(), "{device:?}: nothing to retract");
        let last = samples[39];
        samples.push(at(last.t_ms + 8.0, last.x - 6.0, last.y, 1.0));
        let after = h.push(&samples[40..]).unwrap();
        let tip = after.provisional.last().unwrap().x as f64 / 1024.0;
        assert!(after.predicted.iter().all(|p| p.x <= tip), "{device:?}: still predicting ahead: {:?}", after.predicted);
    }
}

#[test]
fn flush_ends_on_the_last_real_sample_within_the_reported_lag() {
    for device in Device::ALL {
        for seed in 0..8 {
            let samples = gesture(20 + seed, device, 90, seed % 2 == 1);
            let last = samples[samples.len() - 1];
            let mut h = hand(device);
            let tail = h.push(&samples).unwrap();
            let lag = h.lag();
            let shown = tail.provisional.last().or(tail.final_knots.last()).copied().unwrap();
            let knots = h.flush();
            let end = knots[knots.len() - 1];
            assert_eq!((end.x, end.y), (to_grid(last.x * 1024.0).unwrap(), to_grid(last.y * 1024.0).unwrap()), "{device:?}, seed {seed}");
            let (dx, dy) = ((end.x - shown.x) as f64, (end.y - shown.y) as f64);
            let moved_px = (dx * dx + dy * dy).sqrt() / 1024.0 / last.scale;
            let rounding_px = 2.0 / 1024.0 / last.scale;
            assert!(moved_px <= lag.distance_px + rounding_px, "{device:?}, seed {seed}: moved {moved_px} px, lag {lag:?}");
            if device == Device::Synthetic {
                assert_eq!(lag.distance_px, 0.0, "an agent's path is not filtered");
            }
        }
    }
}

/// The latency shape (not its values): more de-jitter, more lag; more speed, less delay.
#[test]
fn lag_grows_with_dejitter_strength_and_its_delay_falls_with_speed() {
    let lag = |strength: f64, px_per_s: f64| {
        let mut h = hand_with(pen(|p| p.dejitter = strength), Device::Pen);
        h.push(&line(150, px_per_s, 0.5)).unwrap();
        h.lag()
    };
    let (none, light, heavy) = (lag(0.0, 300.0), lag(0.2, 300.0), lag(0.8, 300.0));
    assert_eq!((none.distance_px, none.time_ms), (0.0, 0.0));
    assert!(light.distance_px > 0.0 && heavy.distance_px > light.distance_px, "{light:?} {heavy:?}");
    assert!(heavy.time_ms > light.time_ms, "{light:?} {heavy:?}");
    let (slow, fast) = (lag(0.5, 50.0), lag(0.5, 2000.0));
    assert!(fast.time_ms < slow.time_ms, "{slow:?} {fast:?}");
    // The device defaults differ as the table says: a mouse is steadied more than a pen.
    let of = |device| {
        let mut h = hand(device);
        h.push(&line(150, 300.0, 0.5)).unwrap();
        h.lag()
    };
    assert!(of(Device::Mouse).distance_px > of(Device::Pen).distance_px);
    assert!(of(Device::Mouse).distance_px > of(Device::Touch).distance_px, "the mouse's string adds to its lag");
}
