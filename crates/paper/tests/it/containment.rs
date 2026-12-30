//! The containment check the sweeps rely on (`assert_inside`): it must refuse every point of the
//! new outline further than its tolerance outside the old one, not only its corners or its mean.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};

use crate::{ROUNDING, assert_inside};

fn region(points: &[(i64, i64)]) -> MultiPolygon {
    let ring: Vec<GridPoint> = points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect();
    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A square 100,000 quanta across whose top edge has a notch `w` wide and `d` deep at x = 40,000.
fn notched(w: i64, d: i64) -> MultiPolygon {
    let (s, x) = (100_000, 40_000);
    region(&[(0, 0), (s, 0), (s, s), (x + w, s), (x + w, s - d), (x, s - d), (x, s), (0, s)])
}

#[test]
#[should_panic(expected = "outside the old outline")]
fn a_filled_wide_notch_is_refused_however_long_the_sliver_beside_it() {
    // The new outline fills a notch 100 wide and 100 deep, and runs 1 quantum outside the old top
    // edge for 60,000 quanta beside it: one piece of difference, every corner of it within 1 of
    // the old edge and its mean width (twice its area over its perimeter) about 1.2, but the
    // notch's middle is 50 quanta from the old outline.
    let (s, x) = (100_000, 40_000);
    let new = region(&[(0, 0), (s, 0), (s, s + 1), (x, s + 1), (x, s), (0, s)]);
    assert_inside(&new, &notched(100, 100), ROUNDING, "a filled notch beside a sliver");
}

#[test]
fn a_filled_narrow_notch_is_within_the_tolerance() {
    // A notch 2 quanta wide and 100 deep, filled: every point of it is within 1 quantum of one of
    // its walls, which are the old outline, so it is inside within 2.
    let s = 100_000;
    let new = region(&[(0, 0), (s, 0), (s, s), (0, s)]);
    assert_inside(&new, &notched(2, 100), ROUNDING, "a filled narrow notch");
}
