//! The `lines` review sheet: every river preset and route style is drawn, each in its own cell.

use fantasymapcraft_derive::Item;
use packtool::lines_sheet::{self, IRREGULARITIES, RIVERS, ROUTES, SEEDS};

#[test]
fn the_lines_sheet_draws_every_preset_and_style_in_its_own_cell() {
    let sheet = lines_sheet::build().unwrap();
    assert_eq!(sheet.cells.len(), RIVERS.len() + SEEDS.2.len() + ROUTES.len() + lines_sheet::natural().count() * (IRREGULARITIES.len() + 1));
    for (i, (_, a)) in sheet.cells.iter().enumerate() {
        for (_, b) in &sheet.cells[i + 1..] {
            assert!(a.max().x <= b.min().x || b.max().x <= a.min().x || a.max().y <= b.min().y || b.max().y <= a.min().y, "two cells overlap");
        }
    }
    for item in sheet.list.items() {
        if let Item::Path { geom, .. } = item {
            let bounds = geom.bounds().unwrap();
            assert!(sheet.area.contains(bounds.min()) && sheet.area.contains(bounds.max()), "a drawing leaves the sheet");
        }
    }
}
