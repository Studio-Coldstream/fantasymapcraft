//! The hostile-input sweep of `base`'s serialized values: whatever bytes arrive, reading them never
//! panics or hangs, and what is accepted keeps its invariants.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Quanta};

/// Every seed and every mutation of it: `Limits` is refused or keeps its extent inside the range
/// of the boolean kernel (`±(2³⁰ − 1)` quanta), and checking coordinates against it never panics. The second seed
/// is the input that crashed `check_coordinate` before deserialization was checked
/// (`-i64::MIN` overflowed).
#[test]
fn limits_from_hostile_bytes_are_refused_or_valid() {
    let seeds: [&[u8]; 2] = [br#"{"max_extent_mu":1000000}"#, br#"{"max_extent_mu":-9223372036854775808}"#];
    for seed in seeds {
        hammer(&HammerConfig::new("base Limits", 2000), seed, |bytes| {
            if let Ok(limits) = serde_json::from_slice::<Limits>(bytes) {
                let max = limits.max_extent_quanta();
                assert!(max > 0 && max < 1 << 30, "accepted extent {max} quanta");
                for q in [i64::MIN, -max - 1, -max, 0, max, max + 1, i64::MAX] {
                    let _ = limits.check_coordinate(Quanta(q));
                }
            }
        });
    }
}
