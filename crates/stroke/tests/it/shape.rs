//! Finality, the knot writer's shape and zoom.

use fantasymapcraft_base::Sample;
use fantasymapcraft_stroke::{Device, HandKnot};

use crate::{gesture, hand, ribbon};

/// A knot reported final is in the ribbon unchanged; only the newest knot, and what the pending
/// sample moved, is provisional.
#[test]
fn final_knots_never_change_and_little_is_provisional() {
    for device in Device::ALL {
        let samples = gesture(9, device, 220, true);
        let whole = ribbon(hand(device), &samples);
        let mut h = hand(device);
        let mut finals: Vec<HandKnot> = Vec::new();
        for (i, s) in samples.iter().enumerate() {
            let tail = h.push(&[*s]).unwrap();
            finals.extend(&tail.final_knots);
            assert_eq!(finals[..], whole[..finals.len()], "{device:?}: a final knot changed by sample {i}");
            assert!(tail.provisional.len() <= 2, "{device:?}: {} provisional knots at sample {i}", tail.provisional.len());
            let shown: Vec<i64> = finals.iter().chain(&tail.provisional).map(|k| k.u).collect();
            assert!(shown.is_sorted_by(|a, b| a < b), "{device:?}: u does not rise at sample {i}");
        }
        assert!(finals.len() + 2 >= whole.len(), "{device:?}: knots were held back from drying");
    }
}

#[test]
fn u_rises_and_knots_are_far_fewer_than_samples_of_a_dense_stream() {
    for device in Device::ALL {
        // 1,000 samples a millisecond apart, a tenth of a pixel each.
        let dense: Vec<Sample> = (0..1000).map(|i| crate::at(i as f64, i as f64 * 0.05, 3.0, 0.5)).collect();
        let knots = ribbon(hand(device), &dense);
        assert!(knots.len() > 10 && knots.len() < 40, "{device:?}: {} knots for 100 px", knots.len());
        assert!(knots.is_sorted_by(|a, b| a.u < b.u), "{device:?}");
        assert_eq!(knots[0].u, 0);
        let elapsed: u64 = knots.iter().map(|k| u64::from(k.dt_ms)).sum();
        assert_eq!(elapsed, 999, "{device:?}: the knots' times do not add up to the stroke's");
    }
}

/// The same gesture drawn at twice the zoom: the same knots in screen space, to the grid.
#[test]
fn the_same_gesture_at_two_zooms_has_the_same_shape_on_screen() {
    for device in Device::ALL {
        let near = gesture(4, device, 200, true);
        let far: Vec<Sample> = near.iter().map(|s| Sample { x: s.x * 2.0, y: s.y * 2.0, scale: s.scale * 2.0, ..*s }).collect();
        let (near, far) = (ribbon(hand(device), &near), ribbon(hand(device), &far));
        assert_eq!(near.len(), far.len(), "{device:?}");
        for (a, b) in near.iter().zip(&far) {
            assert!((b.x - 2 * a.x).abs() <= 1 && (b.y - 2 * a.y).abs() <= 1, "{device:?}: {a:?} against {b:?}");
            assert_eq!((a.dt_ms, a.pressure, a.tilt_x, a.tilt_y, a.twist), (b.dt_ms, b.pressure, b.tilt_x, b.tilt_y, b.twist), "{device:?}");
        }
    }
}
