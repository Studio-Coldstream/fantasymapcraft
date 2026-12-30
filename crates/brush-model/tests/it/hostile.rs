//! The hostile-input sweep of `brush-model`'s stored types: whatever bytes arrive, reading them
//! never panics or hangs, and what is accepted validates and writes back the same.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::Limits;
use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_brush_model::{Outline, Painted, Recipe, Ribbon, StrokeInput};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::outline::{fan, one_owner};
use crate::{ink_mark, painted, ribbon};

fn sweep<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug + 'static>(label: &str, seed: &T, validate: fn(&T) -> bool) {
    let seed = serde_json::to_vec(seed).unwrap();
    hammer(&HammerConfig::new(label, 2000), &seed, move |bytes| {
        if let Ok(v) = serde_json::from_slice::<T>(bytes) {
            assert!(validate(&v), "accepted but invalid: {v:?}");
            let again = serde_json::to_vec(&v).unwrap();
            assert_eq!(serde_json::from_slice::<T>(&again).unwrap(), v, "accepted but does not round-trip");
        }
    });
}

/// [`painted`] with tip tables on its fill and its base run (settled from a four-edge fill).
fn tipped() -> Painted {
    use fantasymapcraft_brush_model::{BaseRun, Entry, EntryContent, PolygonEntry, SettledRun, TipRun, Tips};
    let tips = Tips {
        moved: [0; 2],
        draw_scale: 0.5,
        runs: vec![TipRun { first_segment: 0, brush: crate::brush("land-beach") }, TipRun { first_segment: 2, brush: crate::brush("land-rocky") }],
    };
    let mut p = painted();
    let EntryContent::Polygon(g) = p.entries[0].to_content() else { panic!("a fill") };
    p.entries[0] = Entry::polygon(PolygonEntry { tips: Some(tips.clone()), ..g }).unwrap();
    let runs = &mut p.base.as_mut().unwrap().runs;
    let mut run = runs[0].to_content();
    run.settled = Some(SettledRun { draw_scale: None, segments: 4, tips: Some(tips) });
    runs[0] = BaseRun::new(run).unwrap();
    p.validate(&widest()).unwrap();
    p
}

fn widest() -> Limits {
    Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING).unwrap()
}

#[test]
fn stored_types_from_hostile_bytes_are_refused_or_valid() {
    sweep("brush-model recipe", &ink_mark(8, 1 << 20), |r: &Recipe| r.validate().is_ok());
    sweep("brush-model ribbon", &ribbon(3), |r: &Ribbon| r.validate(&widest()).is_ok());
    sweep("brush-model painted", &painted(), |p: &Painted| p.validate(&widest()).is_ok());
    // With shore tips on a fill and a settled run (R5 CO2a): mangled tables are refused or valid.
    sweep("brush-model painted with tips", &tipped(), |p: &Painted| p.validate(&widest()).is_ok());
    // Triangles that all start at one vertex (fix round 3 of #145): their chunks too.
    let fan = fan(1, 32, false);
    sweep("brush-model outline fan", &Outline::new(fan.clone(), one_owner(&fan)).unwrap(), |o: &Outline| o.validate(&widest()).is_ok());
    let stroke: StrokeInput = serde_json::from_str(
        r#"{"device":"pen","samples":[{"t_ms":0,"x":1,"y":2,"scale":0.5,"pressure":0.3,"tool":"Pen"},{"t_ms":9,"x":3,"y":2.5,"scale":0.5,"tool":"Pen"}]}"#,
    )
    .unwrap();
    sweep("brush-model stroke input", &stroke, |s: &StrokeInput| s.validate(&widest()).is_ok());
}
