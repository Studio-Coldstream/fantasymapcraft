use super::*;
use std::collections::BTreeSet;
#[test]
fn the_assembled_registry_holds_every_engine_and_tools_command_once() {
    let engine = Registry::with_all_tools().unwrap();
    let assembled = fantasymapcraft_tools::registry().unwrap();
    let expected = engine
        .all()
        .map(|s| s.id)
        .chain(fantasymapcraft_tools::look::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::map_distance::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::map_ground::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::map_scale::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::object::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::object_edit::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::transform::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::travel_grid::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::symbol::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::symbol::RESTYLE_SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::symbol_list::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::biome::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::realm::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::reference::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::river::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::route::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::line_restyle::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::scatter::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::crop::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::dress::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::world::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::label::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::label_arrange::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::land::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::layer::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::junction::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::erase::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::finish::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::title_borders::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::paper::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::houses::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::surface::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::surface::paint::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::surface::pier::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::walls::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::room_numbers::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::room_carry::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::rooms::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::palette::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::copy_paste::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::measure::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::battle_describe::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::cave::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::to_layer::SPECS.iter().map(|s| s.id))
        .chain(fantasymapcraft_tools::battle::SPECS.iter().map(|s| s.id))
        .collect::<BTreeSet<_>>();
    let actual = assembled.all().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.into_iter().collect::<BTreeSet<_>>(), expected);
}

/// What a person reads of a command, in the lists of commands, its sheet and the tray, is a short plain line that says more than its
/// title: no field's name, no command's id, and not what is written for agents.
#[test]
fn every_command_has_a_plain_line_for_a_person() {
    let registry = fantasymapcraft_tools::registry().unwrap();
    let mut wrong = Vec::new();
    for spec in registry.all() {
        let line = spec.beginner;
        let same = |other: &str| line.trim_end_matches('.').eq_ignore_ascii_case(other.trim_end_matches('.'));
        let named = registry.all().any(|other| line.contains(other.id));
        let plain = !line.contains(['`', '_', '{', '[', '"', '#']) && line.ends_with('.') && line.starts_with(char::is_uppercase);
        if !plain || named || same(spec.title) || same(spec.summary) || line.chars().count() > 100 {
            wrong.push(format!("{}: {line}", spec.id));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
