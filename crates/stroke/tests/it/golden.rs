//! Golden hashes of the knots of a small fixed corpus, per device default: recorded once on
//! Linux x86_64, so drift on another target (the gate runs these under Wine) or from a change to
//! the Hand's rules fails here. A deliberate change to the rules raises `HAND_VERSION` and records
//! new hashes.

use fantasymapcraft_base::blake3;
use fantasymapcraft_stroke::{Device, HAND_VERSION, HandKnot};

use crate::{gesture, hand, line, ribbon};

fn bytes(knots: &[HandKnot]) -> Vec<u8> {
    let mut out = Vec::new();
    for k in knots {
        out.extend(k.x.to_le_bytes());
        out.extend(k.y.to_le_bytes());
        out.extend(k.u.to_le_bytes());
        out.extend(k.dt_ms.to_le_bytes());
        out.extend(k.pressure.to_le_bytes());
        out.extend(k.tilt_x.to_le_bytes());
        out.extend(k.tilt_y.to_le_bytes());
        out.extend(k.twist.to_le_bytes());
        out.extend(k.speed.to_le_bytes());
    }
    out
}

fn corpus_hash(device: Device) -> String {
    let mut all = Vec::new();
    for (seed, zoom) in [(1, false), (2, true), (3, true)] {
        all.extend(bytes(&ribbon(hand(device), &gesture(seed, device, 240, zoom))));
    }
    all.extend(bytes(&ribbon(hand(device), &line(120, 1500.0, 0.25))));
    blake3::hash(&all).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn the_corpus_gives_the_recorded_knots_on_every_target() {
    assert_eq!(HAND_VERSION, 1, "a new Hand version needs new golden hashes");
    let recorded = [
        (Device::Pen, "40c070ad85e2d094196d3e6a86e9c4dd79ca71e544907ff1a74bb7b6f01457dc"),
        (Device::Mouse, "0114f13d42a386e3c77e29d02306416cbf192ed0816e4c28d5a027aac59284f2"),
        (Device::Touch, "60ff5e7d7284922e9159c9644a0b866305528678c5c4331745b1871956ff9bf0"),
        (Device::Synthetic, "4203ae04e1c5c717dd3e5e2c54e3f2510dbb9d6347d43ed1b15c2a96222d5a90"),
    ];
    let got: Vec<(Device, String)> = recorded.iter().map(|&(device, _)| (device, corpus_hash(device))).collect();
    let want: Vec<(Device, String)> = recorded.iter().map(|&(device, hash)| (device, hash.to_owned())).collect();
    assert_eq!(got, want);
}
