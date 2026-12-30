//! What the parts of a symbol are called where it is painted: by what kind of symbol it is, the colour role the part is painted
//! in and how the part is drawn, for one role is a tree's leaves and another symbol's roofs (D284). Properties, a mix, and what
//! the editor says use this one table; commands and pack files keep the roles' own names. A part keeps its name whatever it is
//! painted in, so none is named by a colour.

use fantasymapcraft_derive::SymbolRole;
use fantasymapcraft_derive::pack::{PartKind, Role};

use super::colours::role_name;
use crate::i18n::tr;

/// The kinds of symbol whose parts are called alike.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tree,
    /// A tree without its leaves, or with a few dry ones.
    BareTree,
    Mountain,
    Hill,
    /// Marsh and open ground: strokes on the land.
    Ground,
    /// Reeds, seen from above.
    Reeds,
    Field,
    Boulder,
    Tents,
    /// A place or landmark seen from the side.
    Place,
    /// An animal, a sea monster or a creature.
    Beast,
    Ornament,
    /// A compass with its letters.
    LetteredCompass,
    /// The ornament of a frame's corner.
    Corner,
    /// A building or a piece of a town seen from above.
    Town,
    Prop,
}

fn kind(slot: &str) -> Kind {
    let is = |starts: &[&str]| starts.iter().any(|s| slot.starts_with(s));
    if is(&["tree.bare", "tree.dry"]) {
        Kind::BareTree
    } else if is_tree(slot) {
        Kind::Tree
    } else if is(&["terrain.mountain", "terrain.range"]) {
        Kind::Mountain
    } else if is(&["terrain.hill"]) {
        Kind::Hill
    } else if is(&["terrain.field"]) {
        Kind::Field
    } else if is(&["terrain.boulder", "terrain.rocks"]) {
        Kind::Boulder
    } else if is(&["terrain."]) {
        Kind::Ground
    } else if is(&["landmark.tents"]) {
        Kind::Tents
    } else if is(&["ornament.compass.lettered", "ornament.compass.star"]) {
        Kind::LetteredCompass
    } else if is(&["ornament.corner"]) {
        Kind::Corner
    } else if is(&["ornament.sea.", "ornament.land.", "ornament.creature."]) {
        Kind::Beast
    } else if is(&["ornament.", "compass."]) {
        Kind::Ornament
    } else if is(&["town."]) {
        Kind::Town
    } else if is(&["prop.", "opening."]) {
        Kind::Prop
    } else {
        Kind::Place
    }
}

/// Whether what `slot` shows are trees or hedges, of which many are a wood.
pub(super) fn is_tree(slot: &str) -> bool {
    slot.starts_with("tree.") || matches!(slot, "town.tree" | "town.hedge")
}

/// What the part `part` of a symbol of `slot` that paints `all` is called. In a person's own pack a symbol may paint parts the
/// table has one word for: each is then called by its colour role, so no two are called alike.
pub(super) fn part_name(slot: &str, part: &SymbolRole, all: &[SymbolRole]) -> String {
    let beside = Beside::of(all.iter().map(|p| (p.role, p.drawn)));
    let name = word(slot, part.role, part.drawn, beside);
    let alike = all.iter().any(|other| other.role != part.role && word(slot, other.role, other.drawn, beside) == name);
    if alike { role_name(part.role) } else { name }
}

/// What else a symbol paints that says what a part of it is.
#[derive(Clone, Copy)]
struct Beside {
    /// Anything in the paper's colour.
    paper: bool,
    /// Roofs with a colour of their own: without them, the walls' covers the roofs too.
    roofs: bool,
    /// Leaves with a colour of their own: a marsh of reeds, not of strokes.
    leaves: bool,
    /// Wood with a colour of its own: a bare tree seen from above.
    wood: bool,
}

impl Beside {
    fn of(parts: impl Iterator<Item = (Role, PartKind)>) -> Beside {
        parts.fold(Beside { paper: false, roofs: false, leaves: false, wood: false }, |b, (role, drawn)| Beside {
            paper: b.paper || role == Role::Paper,
            roofs: b.roofs || role == Role::Settlement && drawn == PartKind::Fill,
            leaves: b.leaves || role == Role::Forest && drawn == PartKind::Fill,
            wood: b.wood || role == Role::Wood && drawn == PartKind::Fill,
        })
    }
}

/// The table's word for what is painted in `role` and drawn as `drawn` on a symbol of `slot`, which paints what `beside` says too.
fn word(slot: &str, role: Role, drawn: PartKind, beside: Beside) -> String {
    let filled = drawn == PartKind::Fill;
    let kind = match kind(slot) {
        Kind::Ground if beside.leaves => Kind::Reeds,
        kind => kind,
    };
    let last = slot.rsplit('.').next().unwrap_or_default();
    let name = match (kind, role) {
        (Kind::Tree, Role::Forest | Role::Green) | (Kind::Reeds, Role::Forest) => tr("Leaves"),
        (Kind::Tree, Role::Paper | Role::Wood) => tr("Trunk"),
        (Kind::Tree | Kind::Reeds, Role::ForestShade) if filled || drawn == PartKind::Shade => tr("Leaf shade"),
        (Kind::Reeds, Role::Wood) => tr("Seed heads"),
        (Kind::BareTree, Role::Wood) => tr("Branches"),
        (Kind::BareTree, Role::Ink) if !beside.wood => tr("Branches"),
        (Kind::BareTree, Role::Settlement) => tr("Trunk"),
        (Kind::BareTree, Role::Shade) => tr("Dry leaves"),
        (Kind::Mountain, Role::Ground) => tr("Rock"),
        (Kind::Hill, Role::Ground) => tr("Slope"),
        (Kind::Mountain | Kind::Hill | Kind::Boulder | Kind::Tents, Role::Shade) => tr("Shaded side"),
        (Kind::Ground, Role::Ink) => tr("Strokes"),
        (Kind::Ground, Role::Shade) if !filled => tr("Faint strokes"),
        (Kind::Field, Role::Ink) => tr("Furrows"),
        (Kind::Field, Role::Shade) => tr("Soil"),
        (Kind::Boulder, Role::Paper) => tr("Stone"),
        (Kind::Tents, Role::Paper) => tr("Canvas"),
        (Kind::Place, Role::Settlement) if filled && last == "lighthouse" => tr("Roof and bands"),
        (Kind::Place, Role::Settlement) if filled => tr("Roofs"),
        // With walls of the paper's colour (D302), the land inside them.
        (Kind::Place, Role::Ground) if beside.paper => tr("Ground"),
        (Kind::Place, Role::Ground | Role::Paper) => match last {
            "cave" => tr("Rock"),
            "stones" | "ring" => tr("Stones"),
            "bridge" | "timber" => tr("Bridge"),
            "columns" | "pyramid" | "arches" | "dam" => tr("Stonework"),
            _ if beside.roofs => tr("Walls"),
            _ if slot.starts_with("settlement.") => tr("Houses"),
            _ => tr("Building"),
        },
        (Kind::Beast, Role::Paper) => match last {
            "golem" => tr("Stone"),
            _ => tr("Body"),
        },
        // The rise a cyclops looks over.
        (Kind::Beast, Role::Ground) => tr("Slope"),
        (Kind::Beast, Role::Shade) => tr("Shaded side"),
        (Kind::Beast, Role::Settlement) if filled => match last {
            "camel" | "llama" => tr("Cloth"),
            _ => tr("Coloured details"),
        },
        (Kind::Ornament, Role::Settlement) => tr("North point"),
        (Kind::Ornament, Role::Paper) => tr("Points"),
        (Kind::Ornament, Role::Ground) => tr("Disc"),
        (Kind::Ornament, Role::Ink) => tr("Lines"),
        (Kind::LetteredCompass, Role::Ink) => tr("Letters and lines"),
        (Kind::LetteredCompass, Role::Paper) => tr("Points and ring"),
        (Kind::LetteredCompass, Role::Settlement) if last == "star" => tr("Points"),
        (Kind::LetteredCompass, Role::Settlement) => tr("Ring marks"),
        (Kind::LetteredCompass, Role::Shade) => tr("Shaded side"),
        (Kind::Corner, Role::Ink) => tr("Lines"),
        (Kind::Corner, Role::Settlement) => tr("Block"),
        (Kind::Corner, Role::Paper) => tr("Leaves"),
        (Kind::Corner, Role::Shade) => tr("Leaf shade"),
        (Kind::Town, Role::RoofTile) => tr("Tiled roofs"),
        (Kind::Town, Role::RoofSlate) => tr("Slate roofs"),
        (Kind::Town, Role::Landmark) => match last {
            "cross" => tr("Cross"),
            "abbey" => tr("Church roof"),
            _ if filled => tr("Roof"),
            "tower" => tr("Tower top"),
            _ => tr("Light details"),
        },
        (Kind::Town, Role::Window) => tr("Roof lantern"),
        // Drawn whole in ink.
        (Kind::Town, Role::Ink) if matches!(last, "wall" | "corner") => tr("Wall"),
        (Kind::Town, Role::Street) => match last {
            "mill" => tr("Sails"),
            "bridge" | "gate" => tr("Roadway"),
            _ => tr("Paving"),
        },
        (Kind::Town, Role::Quay) => match last {
            "small" | "medium" | "large" | "row" | "inn" => tr("Chimneys"),
            "quay" => tr("Quay"),
            "wall" | "corner" => tr("Steps"),
            _ => tr("Stonework"),
        },
        (Kind::Town, Role::Green) => tr("Garden"),
        (Kind::Town, Role::Shade) => tr("Shadow"),
        (Kind::Prop, Role::Accent) => match last {
            "rug" | "bed" => tr("Cloth"),
            "fire" | "brazier" => tr("Flames"),
            _ => tr("Coloured details"),
        },
        (Kind::Prop, Role::WallCap) => match last {
            "window" => tr("Glass"),
            "sacks" => tr("Sacking"),
            "rug" => tr("Border"),
            "ladder" => tr("Rope"),
            _ => tr("Light details"),
        },
        (Kind::Prop, Role::Wood) if last == "rug" => tr("Second cloth"),
        (Kind::Prop, Role::Door) if last != "secret" => tr("Posts"),
        (Kind::Prop, Role::Wall) => tr("Dark details"),
        (Kind::Prop, Role::Joint) => {
            if filled {
                tr("Ash")
            } else {
                tr("Small marks")
            }
        }
        // What every kind has: the pencil's roles for strokes it presses harder or draws first are those of roofs and leaves.
        (_, Role::Settlement) => tr("Dark strokes"),
        (_, Role::ForestShade) => tr("Faint lines"),
        (_, Role::Shade) => tr("Shading"),
        (_, Role::Ink) => tr("Outline"),
        _ => return role_name(role),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Every symbol of the packs the app carries has a word of its own for each part it paints, and none of a role that is not
    /// what is drawn: a tree has no roofs, whatever role its darkest strokes are painted in.
    #[test]
    fn each_part_of_a_symbol_has_a_word_of_its_own_that_is_true_of_it() {
        let mut trees = BTreeSet::new();
        for pack in fantasymapcraft_tools::packs::host_packs().unwrap() {
            for symbol in pack.symbols() {
                let slot = symbol.slot().as_str();
                let mut seen: std::collections::BTreeMap<String, Role> = std::collections::BTreeMap::new();
                for part in symbol.parts() {
                    let kinds = [PartKind::Fill, PartKind::Shade, PartKind::Accent, PartKind::Ink];
                    let drawn = kinds.into_iter().find(|k| symbol.parts().iter().any(|p| p.role == part.role && p.kind == *k)).unwrap();
                    let name = word(slot, part.role, drawn, Beside::of(symbol.parts().iter().map(|p| (p.role, p.kind))));
                    assert_eq!(*seen.entry(name.clone()).or_insert(part.role), part.role, "{slot}, {}: two parts called {name}", symbol.id().as_str());
                    if is_tree(slot) {
                        trees.insert(name);
                    }
                }
            }
        }
        let words =
            ["Branches", "Dark strokes", "Dry leaves", "Faint lines", "Leaf shade", "Leaves", "Outline", "Shading", "Shadow", "Trunk"].map(String::from);
        assert_eq!(trees, words.into());
    }

    /// The part a colour for the whole symbol goes to is called by what it is, not by the lines, shades or details over it: a
    /// drawing all in lines aside.
    #[test]
    fn the_part_a_colour_goes_to_is_named_as_a_body() {
        use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
        use fantasymapcraft_doc::{MapKind, RefId, SymbolChoice};
        let packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().to_vec();
        let details =
            ["Outline", "Dark strokes", "Dark details", "Light details", "Coloured details", "Shading", "Shaded side", "Shadow", "Faint lines", "Small marks"];
        for pack in &packs {
            for symbol in pack.symbols() {
                let kinds = [MapKind::World, MapKind::City, MapKind::Battle].map(|k| fantasymapcraft_tools::packs::host_look(k).unwrap());
                let look = kinds.into_iter().find(|l| l.mode == symbol.mode()).unwrap();
                let id = RefId::new(symbol.id().as_str()).unwrap();
                let choice = SymbolChoice::Pinned { pack: fantasymapcraft_tools::symbol::pack_ref(pack).unwrap(), symbol: id };
                let cancel = CancelToken::new();
                let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
                let roles = fantasymapcraft_derive::symbol_roles(&packs, &look, None, &choice, &Default::default(), &mut work).unwrap().unwrap();
                let main = roles.iter().find(|r| r.main).unwrap();
                let name = part_name(symbol.slot().as_str(), main, &roles);
                assert!(roles.len() == 1 || !details.contains(&name.as_str()), "{} {}: {name}", pack.manifest().id.as_str(), symbol.id().as_str());
            }
        }
    }

    /// A symbol of a person's own pack that paints two parts the table has one word for tells them apart.
    #[test]
    fn parts_that_would_be_called_alike_are_called_by_their_roles() {
        let part = |role, drawn| SymbolRole { role, look: None, own: None, drawn, main: false };
        let compass = [part(Role::Ground, PartKind::Fill), part(Role::Paper, PartKind::Fill), part(Role::Ink, PartKind::Ink)];
        let names: BTreeSet<String> = compass.iter().map(|p| part_name("ornament.compass", p, &compass)).collect();
        assert_eq!(names.len(), compass.len(), "{names:?}");
        let marsh = [part(Role::Ground, PartKind::Fill), part(Role::Ink, PartKind::Ink)];
        assert_ne!(part_name("terrain.marsh", &marsh[0], &marsh), part_name("terrain.marsh", &marsh[1], &marsh));
    }
}
