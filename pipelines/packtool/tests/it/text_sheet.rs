//! The `text` specimen sheet: every cell is drawn apart from the others, and what its labels
//! report (the tight curve, the flips, the missing glyphs) comes back for the command to print.

use fantasymapcraft_derive::Item;
use packtool::text_sheet::{self, CELLS};

#[test]
fn the_text_sheet_draws_every_cell_and_returns_what_its_labels_report() {
    let sheet = text_sheet::build().unwrap();
    assert_eq!(sheet.cells.len(), CELLS.len());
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
    let reported = |cell: &str, words: &str| sheet.reports.iter().any(|(c, _, w)| c == cell && w.contains(words));
    assert!(reported(CELLS[1], "too sharply"));
    assert!(reported(CELLS[2], "right to left"));
    assert!(reported(CELLS[5], "lack"));
    assert!(!reported(CELLS[0], ""), "the gentle curves report nothing");
}
