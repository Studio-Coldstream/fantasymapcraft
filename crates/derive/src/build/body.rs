//! Which part of a symbol a colour given to the whole of it paints (#787, #1017): what a person would call its body, a
//! tree's leaves, a house's roofs, an animal's hide, a chest's wood.
//!
//! **Chosen when a colour is given, never when one is drawn.** A placed symbol, a fill's mix and a quarter store their colours by
//! role, and drawing reads those alone, so a change here changes no map there is, only what the next colour given paints.
//!
//! **How.** A pack says how each part is drawn ([`PartKind`]), and a body is a *filled* one: the roles alone do not tell, for
//! Pencil presses its doors, eyes and trunks in `settlement`, which is Parchment's roofs, and in both what is not a tree, a
//! roof or land is filled in the `paper`. Where one role is a body in one kind of symbol and a detail in another, the slot says ([`OF_SLOT`]).

use fantasymapcraft_pack::{PartKind, Role as R, Symbol};

/// What the body is painted in where the start of the slot tells, however it is drawn. A symbol of such a slot that does not paint
/// that role goes by its filled parts, as any other.
const OF_SLOT: &[(&str, R)] = &[
    // The leaf: the other roles are the jambs and the sill of the wall it stands in.
    ("opening.door", R::Wood),
    ("opening.double", R::Wood),
    // The pane, for the same reason.
    ("opening.window", R::WallCap),
    // All lines, not the small block they go round.
    ("ornament.corner.stepped", R::Ink),
    // An animal's hide, not the cloth or the load on its back; a compass's points and ring; the leaves of a corner.
    ("ornament.", R::Paper),
    // The bed clothes, of which one sees most, and a rug's own cloth, not its border or its back.
    ("prop.bed", R::Accent),
    ("prop.rug", R::Accent),
    // A mountain's rock, a hill's slope.
    ("terrain.", R::Ground),
    // The roadway, not the water it crosses.
    ("town.bridge", R::Street),
    // Drawn whole in ink, outline and all: else it would be the shadow or the steps beside it.
    ("town.wall", R::Ink),
    // No part of a tree without leaves is filled: its branches, and the few dry leaves of one that has some.
    // One seen from above is its boughs' wood.
    ("tree.bare", R::Wood),
    ("tree.bare", R::Ink),
    ("tree.dry", R::Shade),
];

/// The roles a body is filled in, the likelier first where a symbol fills several: a mill's cap before the roof of its shed, a
/// chest's wood before its bands. One not named here comes after them, in the mode's order; then the paper, which is walls or a
/// hide, and the ground, on which those may stand.
const FILLED: &[R] =
    &[R::Forest, R::Settlement, R::Landmark, R::RoofTile, R::RoofSlate, R::Green, R::Quay, R::Stone, R::Wood, R::Metal, R::WallCap, R::Door, R::Accent];

/// Lines, shades and shadows, and what is a body only where nothing else is filled.
const BESIDE: &[R] = &[R::Ink, R::WaterInk, R::Shade, R::ForestShade, R::Shadow, R::Paper, R::Ground];

/// The role of `symbol`'s body, one of those its parts paint. `None` for a symbol without parts.
pub(super) fn body(symbol: &Symbol) -> Option<R> {
    let paints = |role: &R| symbol.parts().iter().any(|p| p.role == *role);
    let fills = |role: &R| symbol.parts().iter().any(|p| p.role == *role && p.kind == PartKind::Fill);
    let slot = symbol.slot().as_str();
    let told = OF_SLOT.iter().filter(|(start, _)| slot.starts_with(start)).map(|(_, role)| role).find(|r| paints(r));
    let (all, beside) = (symbol.mode().roles(), |r: &&R| !BESIDE.contains(r));
    let filled = || FILLED.iter().chain(all.iter().filter(beside)).chain(&[R::Paper, R::Ground]).find(|r| fills(r));
    // Nothing filled: an accent (the top of a town tower), else the first it paints, a field's soil or a marsh's strokes.
    let any = || all.iter().filter(beside).chain(&[R::Ground]).chain(all).find(|r| paints(r));
    told.or_else(filled).or_else(any).copied()
}
