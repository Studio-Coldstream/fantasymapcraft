//! Walls in the paper's colour (D302), in both World hands: a drawing with them is the one without them but for the role that fills
//! them, and a Pencil castle, tower or ruin stands on a mound of which nothing is filled. The ground inside a Pencil town's wall
//! stays the land's.

use std::borrow::Cow;

use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, Polygon, boolean};
use fantasymapcraft_pack::{Geometry, PartKind, Role, Symbol, SymbolPart};
use packtool::generators::{self, Params, Theme};
use packtool::policy::Repo;

/// The theme's slot `id` drawn with its walls as every drawing had them: neither key in its parameters.
fn before(theme: &Theme, id: &str) -> Theme {
    let mut slot = theme.slot(id).unwrap().clone();
    let Params::Given(table) = &mut slot.params else { panic!("a theme file's slot") };
    table.remove("walls");
    table.remove("rise");
    Theme { slots: Cow::Owned(vec![slot]), ..theme.clone() }
}

fn region(p: &SymbolPart) -> &MultiPolygon {
    match &p.geometry {
        Geometry::Fill(r) => r,
        Geometry::Line(_) => panic!("filled parts only"),
    }
}

fn area_of(a: &MultiPolygon, b: &MultiPolygon, how: BoolOp) -> i128 {
    boolean(a, b, how, &Limits::default(), &BooleanBudget::default()).unwrap().twice_area()
}

fn is_fill(p: &SymbolPart, role: Role) -> bool {
    (p.role, p.kind) == (role, PartKind::Fill)
}

/// Every other part of the two is the same, so the two are painted alike wherever land and paper have one colour.
#[test]
fn walls_in_the_papers_colour_change_nothing_else() {
    let mut walled = 0;
    for id in ["parchment", "pencil"] {
        let theme = generators::theme(&Repo::here().unwrap(), id).unwrap();
        for slot in theme.slots.iter() {
            let Params::Given(table) = &slot.params else { continue };
            if !table.contains_key("walls") {
                continue;
            }
            walled += 1;
            let (open, seeds) = (table.contains_key("rise"), (1..=8).map(Seed).collect::<Vec<_>>());
            let old = generators::generate(&before(&theme, &slot.id), Some(&slot.id), &seeds).unwrap();
            for (a, b) in old.iter().zip(generators::generate(&theme, Some(&slot.id), &seeds).unwrap()) {
                let (name, a, b): (String, &Symbol, &Symbol) = (format!("{id} {} seed {}", slot.id, b.seed.0), &a.symbol, &b.symbol);
                assert!(a.size() == b.size() && a.anchor() == b.anchor() && a.footprint() == b.footprint(), "{name}");
                let ground = a.parts().iter().find(|p| is_fill(p, Role::Ground)).unwrap();
                let paper = b.parts().iter().find(|p| is_fill(p, Role::Paper)).unwrap();
                let land = b.parts().iter().find(|p| p.role == Role::Ground);
                let standing = id == "pencil" && ["place.hamlet", "place.city", "settlement.walled"].contains(&&*slot.id);
                assert_eq!(land.is_some(), standing, "{name}: what still takes the land's colour");
                // A mound is no part of the walls, and its second line goes with its fill.
                let kept = |p: &&SymbolPart| !is_fill(p, Role::Ground) && !is_fill(p, Role::Paper) && !(open && p.role == Role::ForestShade);
                assert!(a.parts().iter().filter(kept).eq(b.parts().iter().filter(kept)), "{name}: a line or a shade changed");
                if let Some(land) = land {
                    // Between them the two fill what the one did, and beyond it only the notches in its towers.
                    let both = boolean(region(land), region(paper), BoolOp::Union, &Limits::default(), &BooleanBudget::default()).unwrap();
                    let filled = MultiPolygon::new(region(ground).polygons().iter().map(|p| Polygon::new(p.outer().clone(), [])));
                    // (To the booleans' rounding, where houses meet their ground.)
                    let hair = region(ground).twice_area() / 100_000;
                    assert!(area_of(region(ground), &both, BoolOp::Difference) <= hair, "{name}: a hole where the land was masked");
                    assert!(area_of(&both, &filled, BoolOp::Difference) <= hair, "{name}: filled past its old outline");
                    assert!(area_of(region(land), region(paper), BoolOp::Difference) > 0, "{name}: no ground of the land's colour");
                } else if open {
                    assert!(area_of(region(ground), region(paper), BoolOp::Difference) > 0, "{name}: the mound is filled");
                } else {
                    assert_eq!(region(ground), region(paper), "{name}");
                }
            }
        }
    }
    assert!(walled > 12, "{walled} slots");
}

/// A Pencil castle's walls have no holes: its notches show the tower's top, not the grass behind it.
#[test]
fn a_castles_notches_do_not_show_the_ground() {
    let theme = generators::theme(&Repo::here().unwrap(), "pencil").unwrap();
    for c in generators::generate(&theme, Some("landmark.castle"), &(1..=12).map(Seed).collect::<Vec<_>>()).unwrap() {
        let walls = c.symbol.parts().iter().find(|p| is_fill(p, Role::Paper)).unwrap();
        assert!(region(walls).polygons().iter().all(|p| p.holes().is_empty()), "seed {}", c.seed.0);
    }
}
