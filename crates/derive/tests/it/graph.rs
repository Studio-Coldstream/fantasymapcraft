//! The derivation graph: acyclic, every derivation after what it reads.

use fantasymapcraft_derive::{DeriveError, Graph, Spec};

const fn spec(id: &'static str, reads: &'static [&'static str]) -> Spec {
    Spec { id, version: 1, reads }
}

#[test]
fn cycles_are_refused() {
    let two = [spec("coast", &["realm.clip"]), spec("realm.clip", &["coast"])];
    assert!(matches!(Graph::new(&two), Err(DeriveError::Cycle { .. })));
    let own = [spec("coast", &["coast"])];
    assert!(matches!(Graph::new(&own), Err(DeriveError::Cycle { .. })));
    // A cycle further along a chain is still found.
    let long = [spec("a", &[]), spec("b", &["a", "d"]), spec("c", &["b"]), spec("d", &["c"])];
    assert!(matches!(Graph::new(&long), Err(DeriveError::Cycle { .. })));
}

#[test]
fn unknown_inputs_and_duplicates_are_refused() {
    assert!(matches!(Graph::new(&[spec("coast", &["outline.missing"])]), Err(DeriveError::UnknownInput { .. })));
    assert!(matches!(Graph::new(&[spec("coast", &[]), spec("coast", &[])]), Err(DeriveError::DuplicateDerivation { .. })));
}

#[test]
fn order_puts_inputs_first_whatever_the_listing() {
    let specs = [spec("label", &["coast", "realm.clip"]), spec("realm.clip", &["coast"]), spec("coast", &[]), spec("display_list", &["label", "realm.clip"])];
    let mut reversed = specs;
    reversed.reverse();
    let g = Graph::new(&specs).unwrap();
    assert_eq!(g.order(), Graph::new(&reversed).unwrap().order());
    let at = |id: &str| g.order().iter().position(|&o| o == id).unwrap();
    for s in &specs {
        for r in s.reads {
            assert!(at(r) < at(s.id), "{r} must come before {}", s.id);
        }
    }
    // Everything downstream of the coast, and nothing upstream of it.
    let after_coast = g.dependents("coast");
    assert_eq!(after_coast.len(), 3);
    assert!(g.dependents("display_list").is_empty());
}
