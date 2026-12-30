//! The lattice pitch and cell budget of CONCEPT B.3.

use fantasymapcraft_base::Mu;
use fantasymapcraft_brush_model::recipe::Length;
use fantasymapcraft_brush_model::{BrushModelError, Recipe, lattice_pitch, reference_cells};

use crate::ink_mark;

#[test]
fn a_finer_lattice_has_a_finer_pitch_and_more_cells() {
    let d = Mu(6.0);
    let mut last: Option<(u32, u64)> = None;
    for across in [1u16, 2, 3, 8, 13, 64, 200, 1024] {
        let h = lattice_pitch(d, 1.0, across).unwrap();
        let cells = reference_cells(d, h).unwrap();
        assert!(h >= 1, "a pitch is at least one quantum");
        if let Some((h0, c0)) = last {
            assert!(h <= h0 && cells >= c0, "{across} across: pitch {h} after {h0}, cells {cells} after {c0}");
        }
        last = Some((h, cells));
    }
    // The smallest size bounds the pitch too: a brush that can thin to a hair gets a fine lattice.
    assert!(lattice_pitch(d, 0.01, 4).unwrap() < lattice_pitch(d, 1.0, 4).unwrap());
    // A bigger brush, at the same cells across, gets a coarser pitch.
    assert!(lattice_pitch(Mu(60.0), 1.0, 8).unwrap() > lattice_pitch(d, 1.0, 8).unwrap());
}

/// B.3 bounds the pitch by `d_ref / cells_across` and `d_min / 2` on the diameter as given, so a
/// diameter between grid steps must not round up into a coarser pitch.
#[test]
fn the_pitch_never_exceeds_the_formulas_bound() {
    for tenths in 10..400 {
        let d_quanta = f64::from(tenths) / 10.0;
        let d = Mu(d_quanta / 1024.0);
        for (ratio, across) in [(1.0, 1u16), (1.0, 3), (0.5, 1), (0.3, 2), (1.0, 7)] {
            let h = f64::from(lattice_pitch(d, ratio, across).unwrap());
            let bound = (d_quanta / f64::from(across)).min(d_quanta * ratio / 2.0);
            assert!(h <= bound.max(1.0), "{d_quanta} quanta, ratio {ratio}, {across} across: pitch {h} past {bound}");
            assert!(h + 1.0 > bound, "{d_quanta} quanta, ratio {ratio}, {across} across: pitch {h} finer than the formula's");
        }
    }
}

#[test]
fn pitch_follows_the_zoom_for_brushes_sized_on_screen() {
    let r = ink_mark(8, 1 << 20);
    assert!(matches!(r.body.size, Length::Px(_)));
    assert!(r.lattice_pitch(2.0).unwrap() > r.lattice_pitch(0.5).unwrap(), "zoomed out, one pixel is more of the map");
    assert_eq!(crate::land_fill().lattice_pitch(1.0), Ok(0), "no lattice, no pitch");
}

#[test]
fn a_recipe_over_its_cell_budget_is_refused() {
    let at = |across: u16| ink_mark(across, 1).reference_cells().unwrap();
    let budget = at(16);
    assert!(at(32) > budget);
    assert!(ink_mark(16, budget).validate().is_ok(), "exactly at the budget");
    let over = ink_mark(32, budget);
    assert!(matches!(over.validate(), Err(BrushModelError::OverCellBudget { cells, max_cells }) if cells > max_cells));
    let json = serde_json::to_string(&over).unwrap();
    assert!(serde_json::from_str::<Recipe>(&json).is_err(), "a pack cannot bring it in");
}
