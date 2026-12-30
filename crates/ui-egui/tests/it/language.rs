//! Text that no translation can reach (R8 T1, rule 16): the editor in the pseudo language, which marks each text looked up.

use std::collections::BTreeMap;

use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, press, set_up, until_committed, until_drawn, until_index};

/// What of `text` is in words and outside every mark. Ids (`town.abbey`), colours and the names of keys are no words.
fn unmarked(text: &str) -> Vec<String> {
    let mut depth = 0;
    let outside: String = text
        .chars()
        .map(|c| {
            depth += i32::from(c == '⟦') - i32::from(c == '⟧');
            if depth > 0 || c == '⟧' { ' ' } else { c }
        })
        .collect();
    let word = |w: &&str| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '#');
        let id = w.contains('.') && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ['.', '_', '-'].contains(&c));
        let colour = w.strip_prefix('#').is_some_and(|c| c.len() == 6 && c.chars().all(|c| c.is_ascii_hexdigit()));
        let keys = w.split('+').all(|k| k.chars().count() < 2 || ["Ctrl", "Shift", "Alt", "Tab", "Esc", "Enter"].contains(&k));
        !id && !colour && !keys && w.chars().filter(|c| c.is_alphabetic()).count() > 1
    };
    outside.split_whitespace().filter(word).map(str::to_owned).collect()
}

#[test]
fn words_are_told_from_ids_colours_and_keys() {
    for text in ["⟦Abbey⟧, town.abbey", "#e6dcc4", "⟦Undo⟧ Ctrl+Shift+Z", "25 % · 3"] {
        assert_eq!(unmarked(text), Vec::<String>::new(), "{text}");
    }
    for text in ["Undo/Redo", "Zoom+", "Save_as", "⟦Saved⟧ in maps", "done."] {
        assert!(!unmarked(text).is_empty(), "{text}");
    }
}

/// Adds to `found` each name, description and value shown now that has words outside the marks, with `at`, where it was seen
/// first. Lines of a wrapped text (`TextRun`) repeat their text's.
fn look(h: &Harness<'_, Editor>, at: &str, found: &mut BTreeMap<String, String>) -> usize {
    let (mut stack, mut seen): (Vec<_>, usize) = (h.root().children().collect(), 0);
    while let Some(n) = stack.pop() {
        stack.extend(n.children());
        let node = n.accesskit_node();
        if node.role() == Role::TextRun {
            continue;
        }
        let texts = [node.label(), node.data().description().map(str::to_owned), node.value()];
        for text in texts.into_iter().flatten() {
            seen += usize::from(text.contains('⟦'));
            if !unmarked(&text).is_empty() {
                found.entry(format!("{:?} {text:?}", node.role())).or_insert_with(|| at.to_owned());
            }
        }
    }
    seen
}

/// The names that contain `part`.
fn named(h: &Harness<'_, Editor>, part: &str) -> Vec<String> {
    h.query_all_by_label_contains(part).filter_map(|n| n.accesskit_node().label()).collect()
}

/// Presses the control whose name is or starts with `name`, if it is there.
fn press_named(h: &mut Harness<'_, Editor>, name: &str) -> bool {
    let Some(n) = h.query_all_by_label_contains(name).find(|n| !n.accesskit_node().is_disabled()) else { return false };
    n.click();
    h.run_steps(4);
    true
}

/// In the three modes: the start screen, the menus, every tool in hand, the sheets, a selected symbol, a refusal and the
/// question before closing.
#[test]
fn every_text_of_the_editor_can_be_translated() {
    let (mut found, mut seen) = (BTreeMap::new(), 0);
    for (kind, object) in [(MapKind::World, "settlement.town"), (MapKind::City, "town.inn"), (MapKind::Battle, "prop.chest")] {
        let mut m = Machine::new();
        m.size = Vec2::new(1280.0, 1000.0);
        let mut h = m.editor();
        // The tests' font has no glyph for the marks.
        h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
        h.state_mut().run("settings.set", serde_json::json!({ "key": "general.language", "value": "pseudo" }));
        h.run_steps(2);
        seen += look(&h, "start", &mut found);
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        for menu in ["File", "Edit", "View", "Help"] {
            assert!(press_named(&mut h, &format!("⟦{menu}⟧")), "{menu}");
            seen += look(&h, &format!("{kind:?}, {menu} menu"), &mut found);
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
        for layer in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8] {
            press(&mut h, Modifiers::ALT, layer);
            h.run_steps(3);
            for tool in named(&h, "⟦tool⟧") {
                press_named(&mut h, &tool);
                seen += look(&h, &format!("{kind:?}, {tool}"), &mut found);
                press(&mut h, Modifiers::NONE, Key::Escape);
                h.run_steps(2);
            }
        }
        for (what, modifiers, key) in [("export", CMD, Key::E), ("history", CMD, Key::H), ("search", CMD, Key::K)] {
            press(&mut h, modifiers, key);
            h.run_steps(4);
            seen += look(&h, &format!("{kind:?}, {what}"), &mut found);
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
        for sheet in ["⟦History⟧", "⟦Layers ›⟧"] {
            assert!(press_named(&mut h, sheet), "{sheet}");
            seen += look(&h, &format!("{kind:?}, {sheet}"), &mut found);
        }
        // An object selected, and its properties.
        h.state_mut().run("symbol.place", serde_json::json!({ "slot": object, "x": 0, "y": 0 }));
        until_committed(&mut h);
        press(&mut h, Modifiers::NONE, Key::V);
        until_index(&mut h);
        press(&mut h, CMD, Key::A);
        h.run_steps(3);
        press_named(&mut h, "⟦Properties");
        seen += look(&h, &format!("{kind:?}, selected"), &mut found);
        // A command refused, and the question before closing.
        h.state_mut().run("symbol.place", serde_json::json!({ "slot": "no.such", "x": 0, "y": 0 }));
        h.run_steps(2);
        seen += look(&h, &format!("{kind:?}, refused"), &mut found);
        h.state_mut().request_quit();
        h.run_steps(3);
        seen += look(&h, &format!("{kind:?}, closing"), &mut found);
    }
    assert!(found.is_empty(), "{found:#?}");
    assert!(seen > 1000, "{seen} marked texts looked at");
}

/// Exercise the production font chains of every offered look and style, including Pencil's
/// capitals. Check actual outlines, missing-letter notices and that stored text is preserved.
#[test]
fn every_look_draws_ukrainian_and_expanding_capitals_without_losing_letters() {
    use fantasymapcraft_derive::list::Item;
    use fantasymapcraft_derive::{Budget, CancelToken, InOrder, Lod, NoProgress, Notice, Partition, Trouble, View, Work, build_display_list};
    use fantasymapcraft_engine::{Authority, Caller, Session};
    use serde_json::{Value, json};
    if fantasymapcraft_platform::LABEL_FONTS.is_empty() {
        eprintln!("NOT RUN: all-look font check needs CRAFT_FONTS_DIR; required font builds enforce this input");
        return;
    }
    let registry = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
    let authority = Authority::without_files(Caller::Ui);
    let cancel = CancelToken::new();
    let run = |s: &mut Session, id: &str, params: Value| registry.invoke(s, id, params, &authority, &cancel, &NoProgress).unwrap();
    let draw = |kind: &str, pack: &str, look: &str, style: &str, text: &str| {
        let mut session = Session::new().with_packs(packs.clone()).with_fonts(fantasymapcraft_tools::host_fonts());
        run(&mut session, "map.new", json!({"kind":kind}));
        run(&mut session, "look.apply", json!({"pack":pack,"look":look}));
        run(&mut session, "label.add", json!({"text":text,"style":style,"anchor":{"point":[0,0]}}));
        let (map, view) = session.view();
        let map = map.unwrap();
        assert!(map.objects().iter().any(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Label(label) if label.text == text)));
        let built = build_display_list(
            View { id: view, map, packs: session.packs(), fonts: session.fonts().unwrap(), workers: &InOrder },
            session.look().unwrap(),
            Lod::FULL,
            map.meta().extent,
            &Partition::none(),
            &mut Work::new(Budget::default(), &cancel, &NoProgress),
        )
        .unwrap();
        let mut stack: Vec<_> = built.list.items().iter().collect();
        let mut ink = Vec::new();
        while let Some(item) = stack.pop() {
            match item {
                Item::Group { items, .. } => stack.extend(items.iter()),
                Item::Glyphs { run } => ink.push(run.ink().clone()),
                _ => {}
            }
        }
        (ink, built.notices)
    };
    let mut capitals = 0;
    let mut styles_checked = 0;
    for (mode, kind) in [(MapKind::World, "world"), (MapKind::City, "city"), (MapKind::Battle, "battle")] {
        for offered in fantasymapcraft_tools::look::offered_new(mode, &packs, None) {
            let (pack, look) = (offered.pack.manifest().id.as_str(), offered.look.id.as_str());
            let mut session = Session::new().with_packs(packs.clone()).with_fonts(fantasymapcraft_tools::host_fonts());
            run(&mut session, "map.new", json!({"kind":kind}));
            run(&mut session, "look.apply", json!({"pack":pack,"look":look}));
            let styles = run(&mut session, "look.text_styles", json!({})).value;
            let styles = styles["styles"].as_array().unwrap();
            assert!(!styles.is_empty(), "{pack}/{look}: no styles tested");
            for style in styles {
                let id = style["id"].as_str().unwrap();
                let (ink, notices) = draw(kind, pack, look, id, "Ґ Є І Ї ґ є і ї ß i Є");
                assert!(!ink.is_empty(), "{pack}/{look}/{id}: no letters drawn");
                for notice in &notices {
                    let missing = match notice {
                        Notice::MissingFont { .. } | Notice::NoFonts { .. } => true,
                        Notice::LabelWarnings { labels, .. } | Notice::LabelsPlainer { labels, .. } => {
                            labels.iter().any(|label| matches!(label.trouble, Trouble::Lacks(_)))
                        }
                        _ => false,
                    };
                    assert!(!missing, "{pack}/{look}/{id}: {notice:?}");
                }
                if style["capitals"] == true {
                    let (upper, _) = draw(kind, pack, look, id, "Ґ Є І Ї Ґ Є І Ї SS I Є");
                    assert_eq!(ink, upper, "{pack}/{look}/{id}: expanding Unicode capitals must draw the same outlines");
                    capitals += 1;
                }
                styles_checked += 1;
            }
        }
    }
    assert!(capitals > 0 && styles_checked > capitals);
}
