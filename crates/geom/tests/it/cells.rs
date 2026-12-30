//! Spatial cells.

use fantasymapcraft_geom::{CellSize, GeomError};

use crate::{Rng, pt, star};

/// A point lies inside its cell, on both sides of the origin.
#[test]
fn every_point_lies_in_its_cell() {
    let mut rng = Rng::new(10);
    for log2 in [0, 3, 10, 20] {
        let size = CellSize::new(log2).unwrap();
        for _ in 0..1000 {
            let p = pt(rng.int(-10_000_000, 10_000_000), rng.int(-10_000_000, 10_000_000));
            let c = size.cell_of(p);
            let s = size.side();
            assert!(c.x * s <= p.x && p.x < (c.x + 1) * s, "{p:?} not in {c:?} at side {s}");
            assert!(c.y * s <= p.y && p.y < (c.y + 1) * s);
        }
    }
    assert_eq!(CellSize::new(63), Err(GeomError::BadCellSize { log2: 63 }));
}

#[test]
fn a_ring_reaches_only_cells_of_its_range() {
    let mut rng = Rng::new(11);
    let size = CellSize::new(12).unwrap();
    for _ in 0..100 {
        let (cx, cy) = (rng.int(-100_000, 100_000), rng.int(-100_000, 100_000));
        let r = star(&mut rng, cx, cy, 20_000);
        let cells = r.cells(size);
        assert!(r.points().iter().all(|&p| cells.contains(size.cell_of(p))));
        let listed: Vec<_> = cells.iter().collect();
        assert!(listed.windows(2).all(|w| (w[0].y, w[0].x) < (w[1].y, w[1].x)), "not in row order");
    }
}

/// Plan P1b's E2 at this layer (the K1 gate): a boolean restricted to the cells an edit touches,
/// spliced back, against the whole-ring boolean, on the plan's case list at every grid offset. The
/// cases, what "equals" covers and the one way the two differ are in `restricted.rs`.
#[test]
fn a_cell_restricted_boolean_equals_the_whole_ring_boolean() {
    crate::restricted::assert_gate();
}
