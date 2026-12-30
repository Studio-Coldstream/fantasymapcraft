//! Brush recipes read from a pack are `brush-model` recipes, checked on the way in (architecture
//! §6.5), and looks and paper presets refuse what their maps could not take.

use fantasymapcraft_pack::{PackError, PackLimits, read_look, read_paper, read_recipe};

use crate::{BRUSH, LOOK, PAPER, edit};

fn limits() -> PackLimits {
    PackLimits::default()
}

/// The land brush as a rough ink mark with a lattice of `cells_across` and `max_cells`.
fn ink_mark(cells_across: u16, max_cells: u64) -> Vec<u8> {
    let mark = edit(BRUSH, "kind = \"region\"", "kind = \"mark\"");
    let mark = edit(&mark, "max_cells = 1", &format!("max_cells = {max_cells}"));
    edit(&mark, "compose = \"unite\"", &format!("compose = \"layer\"\nlattice = {{ cells_across = {cells_across} }}"))
}

#[test]
fn the_cell_budget_bounds_the_lattice() {
    // A finer lattice needs more cells over the reference stroke: the budget that admits a coarse
    // one refuses a fine one.
    let coarse = read_recipe(&ink_mark(4, 1 << 24), &limits()).unwrap();
    let cells = coarse.reference_cells().unwrap();
    assert!(read_recipe(&ink_mark(4, cells), &limits()).is_ok());
    let fine = read_recipe(&ink_mark(64, cells), &limits());
    assert!(matches!(fine, Err(PackError::Parse { detail, .. }) if detail.contains("too fine")));
}

#[test]
fn a_rough_mark_needs_a_lattice() {
    let mark = edit(BRUSH, "kind = \"region\"", "kind = \"mark\"");
    assert!(matches!(read_recipe(&mark, &limits()), Err(PackError::Parse { detail, .. }) if detail.contains("needs a lattice")));
    assert!(read_recipe(BRUSH, &limits()).is_ok());
}

#[test]
fn the_term_set_is_closed() {
    let wet = edit(BRUSH, "[[edge]]", "[[edge]]\npooling = { strength = 0.5 }\n\n[[edge]]");
    assert!(matches!(read_recipe(&wet, &limits()), Err(PackError::Parse { .. })));
    let later = edit(BRUSH, "format = 1", "format = 2");
    assert!(read_recipe(&later, &limits()).is_err());
}

#[test]
fn looks_keep_to_their_mode() {
    let battle_with_paper = edit(LOOK, "mode = \"world\"", "mode = \"battle\"");
    assert!(read_look(&battle_with_paper, &limits()).is_err());
    let foreign_layer = edit(LOOK, "[styles.\"world.water\"]", "[styles.\"city.water\"]");
    assert!(read_look(&foreign_layer, &limits()).is_err());
    let empty_style = edit(LOOK, "fill = \"#9fb8b0c0\"", "");
    assert!(read_look(&empty_style, &limits()).is_err());
    let bad_colour = edit(LOOK, "#9fb8b0c0", "#9fb8b0c");
    assert!(read_look(&bad_colour, &limits()).is_err());
}

#[test]
fn paper_presets_keep_the_documents_ranges() {
    assert!(read_paper(PAPER, &limits()).is_ok());
    for (from, to) in
        [("age = 0.4", "age = 1.5"), ("turns = 0.8", "turns = 2.0"), ("cols = 2", "cols = 17"), ("edges = { left = true, right = true }", "edges = {}")]
    {
        assert!(read_paper(&edit(PAPER, from, to), &limits()).is_err(), "{to}");
    }
}

/// Past its cap, a table stops reading: the entry after it is refused as one too many, before
/// any of it (here, a bad colour) is read.
#[test]
fn a_look_stops_reading_styles_at_its_cap() {
    let mut text = String::from("id = \"x\"\nname = \"X\"\nmode = \"world\"\n");
    for i in 0..64u8 {
        let (a, b) = (char::from(b'a' + i / 26), char::from(b'a' + i % 26));
        text += &format!("[styles.\"world.{a}{b}\"]\nfill = \"#000000\"\n");
    }
    assert!(read_look(text.as_bytes(), &limits()).is_ok());
    text += "[styles.\"world.zz\"]\nfill = \"not a colour\"\n";
    let over = read_look(text.as_bytes(), &limits());
    assert!(matches!(over, Err(PackError::Parse { detail, .. }) if detail.contains("more than 64")));
}
