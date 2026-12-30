use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_base::{Limits, Mu, Sample, Tilt, Tool};

#[test]
fn extents_stay_inside_the_boolean_kernels_range() {
    let fits = |l: Limits| i32::try_from(l.max_extent_quanta()).is_ok();
    assert!(fits(Limits::default()));
    let mut mu = 1;
    while let Ok(l) = Limits::default().with_max_extent_mu(mu) {
        assert!(fits(l), "{mu} mu");
        mu *= 2;
    }
    assert!(mu > 1_000_000, "the default extent is accepted");
    for bad in [0, -5, i64::MIN, i64::MAX, MAX_EXTENT_MU_CEILING + 1] {
        assert!(Limits::default().with_max_extent_mu(bad).is_err(), "{bad}");
        // A file cannot bring in what the setter refuses.
        let json = format!(r#"{{"max_extent_mu":{bad}}}"#);
        assert!(serde_json::from_str::<Limits>(&json).is_err(), "{json}");
    }
    let edge = Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING).unwrap();
    assert_eq!(serde_json::from_str::<Limits>(&serde_json::to_string(&edge).unwrap()).unwrap(), edge, "valid limits round-trip");
    // The extreme accepted coordinate converts onto the grid and back exactly.
    let l = Limits::default();
    let edge = Mu(l.max_extent_mu() as f64).to_quanta().unwrap();
    assert!(l.check_coordinate(edge).is_ok());
    assert_eq!(edge.to_mu(), Mu(l.max_extent_mu() as f64));
}

#[test]
fn samples_with_impossible_values_are_refused() {
    let ok =
        Sample { t_ms: 16.6, x: -120.5, y: 3.25, scale: 0.5, pressure: Some(0.4), tilt: Some(Tilt { x: 0.1, y: -0.05 }), twist: Some(0.9), tool: Tool::Pen };
    assert!(ok.check().is_ok());
    assert!(Sample { pressure: None, tilt: None, twist: None, tool: Tool::Mouse, ..ok }.check().is_ok());
    let bad = [
        Sample { x: f64::NAN, ..ok },
        Sample { t_ms: f64::INFINITY, ..ok },
        Sample { scale: 0.0, ..ok },
        Sample { scale: -1.0, ..ok },
        Sample { pressure: Some(1.5), ..ok },
        Sample { pressure: Some(f32::NAN), ..ok },
        Sample { twist: Some(-0.1), ..ok },
        Sample { tilt: Some(Tilt { x: 0.3, y: 0.0 }), ..ok },
    ];
    for s in bad {
        assert!(s.check().is_err(), "{s:?}");
    }
}

/// The boundaries of `Sample::check`, field by field: the valid edges pass (pressure 0 and 1,
/// twist 0 and just under 1, tilt a quarter turn either way on both axes) and one step past
/// each refused edge fails as out of range (pressure below 0, twist at 1, tilt past flat in y).
#[test]
fn sample_check_boundaries() {
    use fantasymapcraft_base::sample::BadSample;
    let ok = Sample { t_ms: 16.0, x: 1.0, y: 2.0, scale: 0.5, pressure: Some(0.5), tilt: Some(Tilt { x: 0.0, y: 0.0 }), twist: Some(0.5), tool: Tool::Pen };
    for (what, s) in [
        ("pressure 0", Sample { pressure: Some(0.0), ..ok }),
        ("pressure 1", Sample { pressure: Some(1.0), ..ok }),
        ("twist 0", Sample { twist: Some(0.0), ..ok }),
        ("twist just under 1", Sample { twist: Some(1.0 - f32::EPSILON), ..ok }),
        ("tilt y a quarter turn", Sample { tilt: Some(Tilt { x: 0.0, y: 0.25 }), ..ok }),
        ("tilt y minus a quarter turn", Sample { tilt: Some(Tilt { x: 0.0, y: -0.25 }), ..ok }),
        ("tilt x a quarter turn", Sample { tilt: Some(Tilt { x: -0.25, y: 0.0 }), ..ok }),
    ] {
        assert_eq!(s.check(), Ok(()), "{what} is a valid edge");
    }
    for (what, s) in [
        ("pressure below 0", Sample { pressure: Some(-0.1), ..ok }),
        ("pressure not a number", Sample { pressure: Some(f32::NAN), ..ok }),
        ("twist at 1", Sample { twist: Some(1.0), ..ok }),
        ("tilt y past flat", Sample { tilt: Some(Tilt { x: 0.0, y: 0.26 }), ..ok }),
        ("tilt y past flat the other way", Sample { tilt: Some(Tilt { x: 0.0, y: -0.26 }), ..ok }),
    ] {
        assert_eq!(s.check(), Err(BadSample::OutOfRange), "{what} is past its edge");
    }
}
