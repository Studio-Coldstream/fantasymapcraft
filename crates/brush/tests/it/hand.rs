//! The Hand adapter: recipe settings reaching the Hand, the mouse tapers and the set-width rule.

use fantasymapcraft_base::Mu;
use fantasymapcraft_brush::hand::{MouseOutTaper, hand_override, hand_params, speed_sets_pressure};
use fantasymapcraft_brush_model::Device as ModelDevice;
use fantasymapcraft_brush_model::recipe::{Hand, Length, MouseHand};
use fantasymapcraft_stroke::{Device, DeviceDefaults};

use crate::{curve, ribbon, solid_rough, zigzag};

fn hand_with(prediction_ms: Option<u32>, points: &[[f64; 2]]) -> Hand {
    Hand {
        dejitter: None,
        stabiliser: None,
        prediction_ms,
        mouse: MouseHand { speed_to_pressure: curve(points), taper_in: Length::Px(4.0), taper_out: Length::Px(8.0) },
    }
}

/// `prediction_ms` is set exactly where the recipe writes it: absent, each device keeps its own
/// default; written, every device the recipe may tune takes the written value.
#[test]
fn prediction_ms_written_and_absent_resolve_by_the_rule() {
    let absent = hand_with(None, &[[0.0, 0.2], [1.0, 1.0]]);
    assert_eq!(hand_override(&absent, 1.0).prediction_ms, None);
    for d in [Device::Pen, Device::Mouse, Device::Touch, Device::Synthetic] {
        assert_eq!(hand_params(&absent, d, 1.0, |_| {}).prediction_ms, DeviceDefaults::for_device(d).prediction_ms, "{d:?} keeps its own default");
    }
    let written = hand_with(Some(5), &[[0.0, 0.2], [1.0, 1.0]]);
    assert_eq!(hand_override(&written, 1.0).prediction_ms, Some(5));
    for d in [Device::Pen, Device::Mouse, Device::Touch] {
        assert_eq!(hand_params(&written, d, 1.0, |_| {}).prediction_ms, 5, "{d:?} takes the written value");
    }
    assert_eq!(
        hand_params(&written, Device::Synthetic, 1.0, |_| {}).prediction_ms,
        DeviceDefaults::for_device(Device::Synthetic).prediction_ms,
        "an agent takes no recipe settings"
    );
}

/// A mouse ribbon has the Hand's out-taper (`MouseOutTaper`), of the recipe's taper length on the
/// map, thinning the end; touch is checked by the unit test in `hand`.
#[test]
fn mouse_ribbons_have_a_mouse_out_taper() {
    let recipe = solid_rough();
    let params = hand_params(&recipe.hand, Device::Mouse, 0.5, |_| {});
    let taper = MouseOutTaper::new(&params, Device::Mouse, 0.5).unwrap();
    assert_eq!(taper.length(), Mu(params.mouse.out_px * 0.5), "the pixel length times the draw scale");
    let out = taper.as_out_taper();
    assert!((out.factor)(Mu(0.0)) < (out.factor)(out.length), "the factor thins the end and recovers");

    let stored = ribbon(zigzag(6), 0.5, ModelDevice::Mouse);
    let from_ribbon = MouseOutTaper::of_ribbon(&recipe, &stored).unwrap();
    assert_eq!(from_ribbon.length(), taper.length(), "the stored ribbon's taper is the live one's");
}

/// A constant speed-to-pressure curve is a set width; any change in it means speed sets pressure.
#[test]
fn speed_sets_pressure_is_false_exactly_for_a_constant_curve() {
    assert!(!speed_sets_pressure(&hand_with(None, &[[0.0, 0.5], [1.0, 0.5]])));
    assert!(!speed_sets_pressure(&hand_with(None, &[[0.0, 0.0], [0.5, 0.0], [1.0, 0.0]])));
    assert!(speed_sets_pressure(&hand_with(None, &[[0.0, 0.2], [1.0, 1.0]])));
    assert!(speed_sets_pressure(&hand_with(None, &[[0.0, 1.0], [1.0, 0.0]])));
    assert!(speed_sets_pressure(&hand_with(None, &[[0.0, 0.5], [0.5, 0.5], [1.0, 0.1]])));
}
