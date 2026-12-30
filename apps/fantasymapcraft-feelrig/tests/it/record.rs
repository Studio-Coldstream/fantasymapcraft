//! Recordings: read back equal, refused when they are not ours, safe on hostile bytes; and the
//! present-mode refusal.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Sample, Tool};
use fantasymapcraft_brush_model::{Device, StrokeInput};
use feelrig::knobs::Knobs;
use feelrig::land::LandWet;
use feelrig::present::{PresentChoice, check, offered_from_error};
use feelrig::record::{RecordedStroke, Recording, StrokeEnd};
use feelrig::view::{MapRect, View};
use feelrig::{Side, development_recipes};

fn recording() -> Recording {
    let recipes = development_recipes().unwrap();
    let mut r = Recording::new(MapRect { width: 512, height: 384 }, Knobs::defaults(&recipes), [LandWet::Displaced, LandWet::Worker]);
    let samples: Vec<Sample> = (0..40)
        .map(|i| Sample {
            t_ms: 1000.0 + f64::from(i) * 0.7 + 1.0 / 3.0,
            x: 10.0 + f64::from(i) * 1.1,
            y: 20.0 + (f64::from(i) * 0.3).sin(),
            scale: 0.75,
            pressure: (i % 2 == 0).then_some(0.3 + f32::from(i as u8) / 100.0),
            tilt: None,
            twist: None,
            tool: Tool::Mouse,
        })
        .collect();
    r.strokes.push(RecordedStroke {
        side: Side::Raster,
        recipe: "dry".into(),
        view: View::new(300, 200),
        input: StrokeInput { device: Device::Mouse, samples },
        frames: vec![3, 0, 17, 20],
        end: StrokeEnd::Up,
    });
    r
}

#[test]
fn a_written_recording_reads_back_equal() {
    let recipes = development_recipes().unwrap();
    let r = recording();
    let back = Recording::read(&r.to_json().unwrap(), &recipes).unwrap();
    assert_eq!(back, r);
}

#[test]
fn recordings_of_another_version_with_unknown_fields_or_over_their_limits_are_refused() {
    let recipes = development_recipes().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&recording().to_json().unwrap()).unwrap();
    let refused = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut v = json.clone();
        edit(&mut v);
        Recording::read(&serde_json::to_vec(&v).unwrap(), &recipes).is_err()
    };
    assert!(refused(&|v| v["version"] = 2.into()), "another version");
    assert!(refused(&|v| v["format"] = "something-else".into()), "another format");
    assert!(refused(&|v| v["extra"] = 1.into()), "an unknown field");
    assert!(refused(&|v| v["strokes"][0]["view"]["extra"] = 1.into()), "an unknown nested field");
    assert!(refused(&|v| v["knobs"]["speed_to_pressure"] = serde_json::json!([[0.0, 1.0]])), "knobs out of range");
    assert!(refused(&|v| v["strokes"][0]["frames"] = serde_json::json!([1, 2])), "frames that do not add up");
    assert!(refused(&|v| v["strokes"][0]["recipe"] = "unknown".into()), "an unknown recipe");
    // Over the sample limit of one input.
    let many: Vec<serde_json::Value> = std::iter::repeat_n(json["strokes"][0]["input"]["samples"][0].clone(), (1 << 17) + 1).collect();
    assert!(refused(&|v| v["strokes"][0]["input"]["samples"] = serde_json::Value::Array(many.clone())), "too many samples");
    assert!(Recording::read(&vec![b' '; feelrig::record::MAX_BYTES + 1], &recipes).is_err(), "too many bytes");
}

/// D60: a recording says which land wet edge the window called A and which B, so a blind answer
/// can be decoded from the file alone; a recording made before it said so still reads.
#[test]
fn a_recording_names_the_land_wet_edges_and_one_made_before_still_reads() {
    let recipes = development_recipes().unwrap();
    let r = recording();
    let back = Recording::read(&r.to_json().unwrap(), &recipes).unwrap();
    assert_eq!((back.land_variant("A").unwrap(), back.land_variant("b").unwrap()), (LandWet::Displaced, LandWet::Worker));
    assert!(back.land_variant("C").is_err());
    // Land edge v2's A/B names it as `joined`.
    let mut v2 = Recording::new(MapRect { width: 512, height: 384 }, Knobs::defaults(&recipes), [LandWet::Joined, LandWet::Displaced]);
    v2.strokes = r.strokes.clone();
    let v2 = Recording::read(&v2.to_json().unwrap(), &recipes).unwrap();
    assert_eq!(v2.land_ab, Some([LandWet::Joined, LandWet::Displaced]));

    let mut old: serde_json::Value = serde_json::from_slice(&r.to_json().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("land_ab").unwrap();
    let old = Recording::read(&serde_json::to_vec(&old).unwrap(), &recipes).unwrap();
    assert_eq!(old.strokes, r.strokes);
    assert!(old.land_variant("A").is_err(), "an old recording cannot say which edge was A");
}

#[test]
fn hostile_bytes_never_panic_the_recording_reader() {
    let recipes = development_recipes().unwrap();
    let seed = recording().to_json().unwrap();
    hammer(&HammerConfig::new("feelrig recording", 300), &seed, move |bytes| {
        let _ = Recording::read(bytes, &recipes);
    });
}

#[test]
fn an_unsupported_present_mode_is_refused_with_the_offered_list() {
    // The text wgpu's configuration error gives on a Wayland surface (spike S-pen Phase 1).
    let error = "The window's surface couldn't be configured: Validation Error\n\nCaused by:\n  In Surface::configure\n    Requested present mode Immediate is not in the list of supported present modes: [Fifo, Mailbox]";
    let offered = offered_from_error(error).unwrap();
    let refusal = check(PresentChoice::Immediate, &offered).unwrap_err();
    assert!(refusal.contains("immediate") && refusal.contains("fifo") && refusal.contains("mailbox"), "{refusal}");
    assert!(check(PresentChoice::Mailbox, &offered).is_ok());
    assert!(check(PresentChoice::AutoNoVsync, &offered).is_ok(), "wgpu chooses from the list itself");
    assert!(offered_from_error("some other failure").is_none());
    assert!(PresentChoice::parse("vsync-please").is_err());
}
