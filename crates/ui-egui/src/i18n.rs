//! The editor's words, through `craft-i18n` (AGENTS.md rule 16): every string the editor shows is
//! its English text, which is also the translation key: its own strings ([`tr`], [`trf`]), the
//! engine's messages ([`message`]: the key looked up, then its placeholders filled) and text that
//! comes as data, such as pack item names and schema descriptions ([`tr_text`]). The translations are
//! this repository's `i18n/<locale>.json`, built in by `platform`; what has none is shown in English.

use std::collections::BTreeMap;
use std::sync::{OnceLock, PoisonError, RwLock};

use craft_i18n::{I18n, Lang};
use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_engine::settings::Language;
use fantasymapcraft_platform::TRANSLATIONS;

#[path = "../../../i18n/plural.rs"]
mod plural;

fn i18n() -> &'static I18n {
    // Each locale owns its immutable number format. Mutating a shared I18n format when
    // speaking would make simultaneous editors, worker threads and tests change one another.
    static CATALOGS: OnceLock<(I18n, Vec<(Lang, I18n)>)> = OnceLock::new();
    let (base, localized) = CATALOGS.get_or_init(|| {
        let offered = ["de", "es", "fi", "fr", "sv", "uk", "zh-hans"];
        let base = I18n::new(TRANSLATIONS, &offered).0;
        let localized = ["en", "pseudo", "de", "es", "fi", "fr", "sv", "uk", "zh-hans"]
            .into_iter()
            .filter_map(|code| {
                let language = base.from_code(code)?;
                // Every instance receives the same embedded order, so its Lang identities agree.
                let catalog = I18n::new(TRANSLATIONS, &offered).0;
                catalog.set_format(craft_i18n::Format::from_tag(if code == "pseudo" { "en" } else { code }));
                Some((language, catalog))
            })
            .collect();
        (base, localized)
    });
    localized.iter().find(|(language, _)| *language == lang()).map_or(base, |(_, catalog)| catalog)
}

thread_local! {
    /// The editor runs on one thread, and tests run many editors at once, each on its own.
    static LANG: std::cell::Cell<Lang> = const { std::cell::Cell::new(Lang::EN) };
}

/// The language this thread's text is in: the editor's, set each frame from the settings. Text cached from lookups is kept
/// with the language it was looked up in, so a change of language makes it again (the Symbols sheet's search text, for one).
pub(crate) fn lang() -> Lang {
    LANG.get()
}

/// Sets this thread's language.
pub(crate) fn speak(lang: Lang) {
    LANG.set(lang);
}

/// The language a setting names; English where there is no translation.
pub(crate) fn chosen(language: Language) -> Lang {
    match language {
        Language::System => i18n().system_lang(),
        Language::En => Lang::EN,
        Language::De => i18n().from_code("de").unwrap_or(Lang::EN),
        Language::Es => i18n().from_code("es").unwrap_or(Lang::EN),
        Language::Fi => i18n().from_code("fi").unwrap_or(Lang::EN),
        Language::Fr => i18n().from_code("fr").unwrap_or(Lang::EN),
        Language::Sv => i18n().from_code("sv").unwrap_or(Lang::EN),
        Language::Uk => i18n().from_code("uk").unwrap_or(Lang::EN),
        Language::ZhHans => i18n().from_code("zh-hans").unwrap_or(Lang::EN),

        Language::Pseudo => i18n().from_code("pseudo").unwrap_or(Lang::EN),
    }
}

/// Available catalogs, each named in its own language; absent rows still show English.
pub(crate) fn offered() -> Vec<(Language, &'static str)> {
    let mut all = vec![(Language::System, "System language"), (Language::En, "English")];
    for language in [Language::De, Language::Es, Language::Fi, Language::Fr, Language::Sv, Language::Uk, Language::ZhHans] {
        let lang = chosen(language);
        if lang != Lang::EN {
            all.push((language, i18n().name(lang)));
        }
    }
    if chosen(Language::Pseudo) != Lang::EN {
        all.push((Language::Pseudo, "Marked text (for testing)"));
    }
    if all.len() > 2 || i18n().languages().len() > 1 { all } else { Vec::new() }
}

/// Runs `f` with this thread's language `lang`.
#[cfg(test)]
pub(crate) fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    let before = LANG.replace(lang);
    let out = f();
    LANG.set(before);
    out
}

/// `source` in the editor's language.
pub fn tr(source: &'static str) -> &'static str {
    expanded_static(i18n().t(lang(), source))
}

/// `source` with a context that distinguishes its meaning; falls back to the plain row.
pub fn trc(context: &str, source: &'static str) -> &'static str {
    expanded_static(i18n().tc(lang(), context, source))
}

/// `source` in the editor's language with its `{name}` placeholders filled in. Without the direction marks `craft_i18n::fmt` puts round
/// a name in Hebrew or Arabic letters: files are named by some of these texts, and no language offered is written right to left.
pub fn trf(source: &'static str, args: &[(&str, &str)]) -> String {
    craft_i18n::fmt_plain(tr(source), args)
}

/// A displayed count in an independent field; never use for ids, seeds or editable syntax.
pub fn integer(count: u64) -> String {
    i18n().format().integer(count)
}

/// A counted caption. Even identical English forms have distinct locale plural forms.
pub fn trn(one: &'static str, other: &'static str, count: u64) -> String {
    message(&Message::plural(one, other, count))
}

/// English text that arrives as data (a pack item's name, a schema's description), in the
/// editor's language.
pub fn tr_text(source: &str) -> String {
    let text = i18n().t(lang(), source);
    if lang() == Lang::PSEUDO { expanded(text) } else { text.to_owned() }
}

/// The marked English remains intact so accessibility inspection can identify the source.
/// Padding is also marked and stays on each line. Template fields do not add padding: they
/// will contain a person's name or an already translated value, never text to translate twice.
fn expanded(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let mut in_field = false;
            let count = line
                .chars()
                .filter(|&c| {
                    match c {
                        '{' => in_field = true,
                        '}' => {
                            in_field = false;
                            return false;
                        }
                        _ => {}
                    }
                    !in_field && !['⟦', '⟧'].contains(&c)
                })
                .count();
            if count == 0 { line.to_owned() } else { format!("{line}⟦{}⟧", "x".repeat(count.div_ceil(3))) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn expanded_static(text: &'static str) -> &'static str {
    if lang() != Lang::PSEUDO {
        return text;
    }
    static CACHE: OnceLock<RwLock<BTreeMap<&'static str, &'static str>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(RwLock::default).write().unwrap_or_else(PoisonError::into_inner);
    if let Some(&found) = cache.get(text) {
        return found;
    }
    let found: &'static str = Box::leak(expanded(text).into_boxed_str());
    cache.insert(text, found);
    found
}

/// The shared object name in the editor's language. Derived fill names translate each slot
/// label through the same data lookup as Symbols, and a symbol still named by its slot has that
/// slot's label; hand-given names and label text stay literal.
pub(crate) fn object_name(object: &fantasymapcraft_doc::Object) -> String {
    use fantasymapcraft_doc::{Payload, SymbolChoice};
    if let Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } = object.payload()
        && slot.as_str() == object.name()
    {
        return crate::panels::library::slot_label(slot.as_str());
    }
    // One drawing placed for itself is named by its slot too, though it does not hold which that is.
    if let Payload::Instance { choice: SymbolChoice::Pinned { .. }, .. } = object.payload()
        && let Some(label) = crate::panels::library::label_if_slot(object.name())
    {
        return label;
    }
    let name = fantasymapcraft_tools::object::resolved_name(object);
    if matches!(object.payload(), fantasymapcraft_doc::Payload::FillArea(_)) && fantasymapcraft_tools::object::is_no_name(object.payload(), object.name()) {
        name.split(", ").map(tr_text).collect::<Vec<_>>().join(", ")
    } else {
        name.into_owned()
    }
}

/// A message from the engine (English-keyed too), in the editor's language: its key (or plural
/// form) looked up, then its placeholders filled as `Message::english` fills them (a value is
/// never read as a template).
pub fn message(m: &Message) -> String {
    filled(m, |_, _, _| None)
}

/// [`message`], each placeholder filled by `of` where it gives words, told its name, what is before it and the value it has.
fn filled(m: &Message, of: impl Fn(&str, &mut String, &str) -> Option<String>) -> String {
    filled_in(m, |key| key, of)
}

fn counted_template(catalog: &I18n, language: Lang, one: &str, other: Option<(&str, u64)>) -> String {
    match other {
        Some((other, count)) => {
            let (key_one, key_other) = plural::key_forms(one, other);
            let key = format!("{key_one}|{key_other}");
            if language != Lang::PSEUDO && catalog.get(language, "@plural", &key).is_some() {
                catalog.trn(language, count, &key_one, &key_other)
            } else {
                catalog.trn(language, count, one, other)
            }
        }
        None => catalog.t(language, one).to_owned(),
    }
}

/// [`filled`] with the template `words` gives for the message's own.
fn filled_in(m: &Message, words: impl Fn(&str) -> &str, of: impl Fn(&str, &mut String, &str) -> Option<String>) -> String {
    filled_using(m, words, of, i18n(), lang())
}

fn filled_using(m: &Message, words: impl Fn(&str) -> &str, of: impl Fn(&str, &mut String, &str) -> Option<String>, catalog: &I18n, language: Lang) -> String {
    let one = words(m.key());
    let other = m.plural_form().map(|p| (words(p.other.as_ref()), p.count));
    let translated = match other {
        Some((other, _)) => {
            let (key_one, key_other) = plural::key_forms(one, other);
            catalog.get(language, "@plural", &format!("{key_one}|{key_other}")).is_some()
                || catalog.get(language, "@plural", &format!("{one}|{other}")).is_some()
        }
        None => catalog.get(language, "", one).is_some(),
    };
    let template = counted_template(catalog, language, one, other);
    // Only the English fallback gets the window's package wording. Translations own their words.
    let template = if translated { template } else { in_packages(&template) };
    let template = if language == Lang::PSEUDO { expanded(&template) } else { template };
    let mut out = String::with_capacity(template.len());
    let mut rest = template.as_str();
    while let Some(open) = rest.find('{') {
        let (before, from_open) = rest.split_at(open);
        out.push_str(before);
        let value = from_open.find('}').and_then(|close| {
            let name = from_open.get(1..close)?;
            let (_, arg) = m.args().find(|(n, _)| *n == name)?;
            Some((name, arg, close))
        });
        match value {
            Some((name, arg, close)) => {
                // Resolve ids and other semantic values before presentation formatting: a
                // grouped identifier must not stop matching its object's canonical id.
                let value = match arg {
                    Arg::Text(s) | Arg::Literal(s) => s.to_string(),
                    Arg::Int(n) => n.to_string(),
                    Arg::Number(x) => x.to_string(),
                };
                let words = of(name, &mut out, &value).or_else(|| known(name, &value)).unwrap_or_else(|| argument(catalog, arg));
                out.push_str(&words);
                rest = from_open.get(close + 1..).unwrap_or_default();
            }
            None => {
                out.push('{');
                rest = from_open.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// Localize only a displayed numeric argument, after semantic lookup.
fn argument(catalog: &I18n, arg: &Arg) -> String {
    match arg {
        Arg::Text(s) | Arg::Literal(s) => s.to_string(),
        Arg::Int(n) => catalog.format().integer(*n),
        Arg::Number(x) => {
            // With as many decimals as it has: rounding is up to who made the message. Not in groups, as it may be a measure to type in a
            // field, where a comma is a decimal one: "at most 1,500" would be read as one and a half.
            let decimals = x.to_string().split_once('.').map_or(0, |(_, fraction)| fraction.len());
            catalog.format().number_ungrouped(*x, decimals)
        }
    }
}

/// What commands and makers call a pack is a package to the person at the map: the English text of a message with the one word in place of
/// the other. A file's name (`pack.toml`), a field's (`` `pack` ``) and a value's place stay.
fn in_packages(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let part_of_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '`' | '-' | '{' | '}' | '[');
    while let Some(at) = rest.to_ascii_lowercase().find("pack") {
        let (before, from) = rest.split_at(at);
        let end = if from.get(4..5).is_some_and(|s| s.eq_ignore_ascii_case("s")) { 5 } else { 4 };
        let (word, after) = from.split_at(end);
        let mut next = after.chars();
        let whole = !before.chars().next_back().or(out.chars().next_back().filter(|_| before.is_empty())).is_some_and(part_of_name)
            && match next.next() {
                Some('.') => !next.next().is_some_and(char::is_alphanumeric),
                Some(c) => !part_of_name(c),
                None => true,
            };
        out.push_str(before);
        out.push_str(word.get(..4).unwrap_or(word));
        if whole {
            out.push_str("age");
        }
        out.push_str(word.get(4..).unwrap_or_default());
        rest = after;
    }
    out.push_str(rest);
    out
}

/// What the packages there are, or were since the program started, are called, by id: messages are worded on other threads than the window's too.
static PACKAGES: std::sync::RwLock<std::collections::BTreeMap<String, String>> = std::sync::RwLock::new(std::collections::BTreeMap::new());

/// Messages call each package in `names` by its name from now on, and no more by its id.
pub(crate) fn name_packages(names: impl IntoIterator<Item = (String, String)>) {
    if let Ok(mut had) = PACKAGES.write() {
        had.extend(names);
    }
}

/// What the package `id` is called, where it is known, else its id: all there is to tell it by.
pub(crate) fn package_name(id: &str) -> String {
    PACKAGES.read().ok().and_then(|names| names.get(id).map(|name| tr_text(name))).unwrap_or_else(|| id.to_owned())
}

/// `value`, the packages a message names, by their names where they are known.
fn packages_named(value: &str) -> String {
    let named = |id: &str| PACKAGES.read().ok()?.get(id).map(|name| format!("“{}”", tr_text(name)));
    value
        .split(' ')
        .map(|word| {
            let id = word.trim_end_matches(',');
            named(id).map_or_else(|| word.to_owned(), |name| format!("{name}{}", word.get(id.len()..).unwrap_or_default()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the window calls the thing a message names by an id of the packs: the style "Water", not `names.water`. Commands and agents
/// have the id.
fn known(name: &str, value: &str) -> Option<String> {
    let id = value.contains('.') && !value.contains(' ');
    match name {
        "style" if id => Some(tr_text(&fantasymapcraft_tools::label::style_name(value))),
        "slot" | "symbol" if id => Some(crate::panels::library::slot_label(value)),
        "pack" | "packs" => Some(packages_named(value)),
        "role" => Some(crate::panels::colours::role_name(fantasymapcraft_pack::Role::parse(value).ok()?)),
        _ => None,
    }
}

/// What the engine says that names a command, or what only a program would do about it, and what the window says instead: what
/// to do there. The command line and agents have the first. Translation keys, both, with the same places.
const IN_THE_WINDOW: [(&str, &str); 50] = [
    ("It has the colours of river {id}, which it joins.", "It has the colours of {id}."),
    (
        "The symbol scale was held to ×{scale}: a new map starts with one from 0.25 to 64.",
        "On a map of this size symbols do not start as large beside the page as usual. Symbol scale changes that.",
    ),
    (
        "{name} ({id}) no longer meets the water it joins: following it does not fit in one edit. Give its end again with river.edit, or change the water in smaller steps.",
        "{name} no longer meets the water it flowed into. Select it, press E and drag its end there.",
    ),
    (
        "{name} ({id}) and {more} other rivers no longer meet the water they join: following them does not fit in one edit. Give their ends again with river.edit, or change the water in smaller steps.",
        "{name} and {more} other rivers no longer meet the water they flowed into. Select each, press E and drag its end there.",
    ),
    (
        "Rivers that join other water may no longer meet it: looking at them all does not fit in one edit. Look at their ends, or change the water in smaller steps.",
        "Some rivers may no longer meet the water they flow into. Where one does not, select it, press E and drag its end there.",
    ),
    (
        "Fill {fill} was left as it stands: re-arranging it does not fit in this edit. Re-arrange it on its own (scatter.rederive); until then the next edit near it tries again.",
        "{fill} was left as it stands: it was too much to arrange again in this step. “Arrange again” in its Properties does it.",
    ),
    (
        "What a fill keeps off is said by its `roads` and `water`, `places`, `keep_on_land`, `bound` and `avoid` (scatter.update).",
        "What it keeps off is in its Properties: Beside roads and water, and Clear of places and names.",
    ),
    ("Most of those in {fills}. To place symbols among theirs, give an `avoid` without them or their layer ([] for nothing).", "Most of those in {fills}."),
    (
        "Fill {fill} is switched off, so only the link was stored: switch it on (scatter.adapt) or derive it again (scatter.rederive) to re-arrange it.",
        "{fill} is not arranged again, as it is switched off: switch it on under Layers.",
    ),
    (
        "Say what the map measures first (map.set_distance), or give the cell's size in map units (`size`).",
        "Say what the map measures first: Scale bar and frame in the Finish layer, or give the cell's size in map units.",
    ),
    (
        "The map does not say what it measures yet. Set that first (map.set_distance), such as 500 miles across.",
        "The map does not say what it measures yet. Set that first, such as 500 miles across: Scale bar and frame in the Finish layer.",
    ),
    (
        "No loaded package has a symbol called {item}: symbol.list names those there are, and with `pack` those of another look's package.",
        "No package here has a symbol called {item}: choose another in Symbols.",
    ),
    ("Object {id} ({name}) needs {bytes} restore bytes; limit is {limit}.", "{name} is too large to delete in one step that can be undone."),
    (
        "These objects together need {bytes} restore bytes; limit is {limit}. Delete them in smaller batches.",
        "These are too many to delete in one step that can be undone: delete some of them at a time.",
    ),
    (
        "This job needs {needed} more bytes of memory than the map's budget of {budget} bytes leaves free. Ask for something smaller, or save the map and open it again, which frees its undo history.",
        "There is not enough memory left for this. Try something smaller, or save the map and open it again: that frees what Undo keeps.",
    ),
    (
        "Biome {id} would have more than {max} points, so the stroke was not painted. Paint with a wider brush or a simpler stroke.",
        "{id} would become too detailed, so the stroke was not painted. Paint with a wider brush or a simpler stroke.",
    ),
    // What is locked: where it is unlocked.
    ("Object {id} is locked.", "{id} is locked. Unlock it in Layers first."),
    (
        "Object {id} is one of the symbols of fill {fill}, which is locked.",
        "{id} is one of the symbols of {fill}, which is locked. Unlock that in Layers first.",
    ),
    (
        "Object {id} is in the {core} layer, which is locked. Unlock the layer first.",
        "{id} is in the {core} layer, which is locked. Unlock the layer in Layers first.",
    ),
    (
        "Object {id} is in the group “{name}”, which is locked. Unlock the group first.",
        "{id} is in the group “{name}”, which is locked. Unlock the group in Layers first.",
    ),
    (
        "Object {id} is in the layer “{name}”, which is locked. Unlock the layer first.",
        "{id} is in the layer “{name}”, which is locked. Unlock the layer in Layers first.",
    ),
    ("Object {id} is locked. Unlock it to duplicate it.", "{id} is locked. Unlock it in Layers to duplicate it."),
    ("Object {id} is locked. Unlock it to group it.", "{id} is locked. Unlock it in Layers to group it."),
    ("Object {id} is locked. Unlock it to move it.", "{id} is locked. Unlock it in Layers to move it."),
    ("Object {id} is locked. Unlock it to move it to another layer.", "{id} is locked. Unlock it in Layers to move it to another layer."),
    ("Object {id} is locked. Unlock it to rename it.", "{id} is locked. Unlock it in Layers to rename it."),
    (
        "Object {id} is water that goes with what is moved, and it is locked. Unlock it to move them to another layer.",
        "{id} is water that goes with what is moved, and it is locked. Unlock it in Layers to move them to another layer.",
    ),
    ("Fill {id} is locked.", "{id} is locked. Unlock it in Layers first."),
    ("Instance {id} is locked.", "{id} is locked. Unlock it in Layers first."),
    (
        "Fill {id} ({name}) cannot be deleted because one of its symbols is locked.",
        "{name} cannot be deleted because one of its symbols is locked. Unlock that in Layers first.",
    ),
    (
        "Road {id} is locked, and no junction of it is within reach of the end.",
        "{id} is locked, and no junction of it is within reach of the end. Unlock it in Layers to join it.",
    ),
    (
        "Road {id} is in a layer that is locked, and no junction of it is within reach of the end.",
        "{id} is in a layer that is locked, and no junction of it is within reach of the end. Unlock the layer in Layers to join it.",
    ),
    (
        "Road {id} would leave junction {junction}, which goes, but the road is locked.",
        "{id} would leave a road junction, which goes, but the road is locked. Unlock it in Layers first.",
    ),
    (
        "Road {id} would leave junction {junction}, which goes, but the road's layer is locked.",
        "{id} would leave a road junction, which goes, but the road's layer is locked. Unlock the layer in Layers first.",
    ),
    (
        "Junction {id} would be left with fewer than two road steps and removed, but it is locked.",
        "A road junction would be left with fewer than two roads and go, but it is locked. Unlock it in Layers first.",
    ),
    (
        "Junction {id} would be left with fewer than two road steps and removed, but its layer is locked.",
        "A road junction would be left with fewer than two roads and go, but its layer is locked. Unlock the layer in Layers first.",
    ),
    ("Layer {layer} is locked.", "The layer {layer} is locked. Unlock it in Layers first."),
    ("Layer {name} ({id}) is locked.", "The layer “{name}” is locked. Unlock it in Layers first."),
    ("Group {name} ({id}) is locked.", "The group “{name}” is locked. Unlock it in Layers first."),
    ("The {core} layer is locked.", "The {core} layer is locked. Unlock it in Layers first."),
    ("The layer “{name}” is locked.", "The layer “{name}” is locked. Unlock it in Layers first."),
    ("The group “{name}” is locked.", "The group “{name}” is locked. Unlock it in Layers first."),
    (
        "The layer “{name}” is in the group “{locked}”, which is locked.",
        "The layer “{name}” is in the group “{locked}”, which is locked. Unlock the group in Layers first.",
    ),
    (
        "The group “{name}” is in the group “{locked}”, which is locked.",
        "The group “{name}” is in the group “{locked}”, which is locked. Unlock that in Layers first.",
    ),
    (
        "The layer {layer} is locked: nothing is erased there.",
        "The layer {layer} is locked: nothing is erased there. Unlock it in Layers, or work in another layer.",
    ),
    ("The Floors layer is locked: its rooms cannot be changed.", "The Floors layer is locked: its rooms cannot be changed. Unlock it in Layers first."),
    (
        "The Openings layer is locked: its doors and windows cannot be changed.",
        "The Openings layer is locked: its doors and windows cannot be changed. Unlock it in Layers first.",
    ),
    ("The rooms and walls are locked.", "The rooms and walls are locked. Unlock them in Layers first."),
    (
        "The Buildings layer is locked, so its houses cannot change. Unlock it first.",
        "The Buildings layer is locked, so its houses cannot change. Unlock it in Layers first.",
    ),
    (
        "The {layer} layer is locked, so landmarks cannot be placed. Unlock it first.",
        "The {layer} layer is locked, so landmarks cannot be placed. Unlock it in Layers first.",
    ),
];

/// The window's words for the engine's template `key`, where it has its own.
fn in_the_window(key: &str) -> &str {
    IN_THE_WINDOW.iter().find(|(engine, _)| *engine == key).map_or(key, |(_, window)| window)
}

/// The most things of a list a message names before "and n more".
const NAMED: usize = 3;

/// [`message`] for the person at `map`: things by their names, not by the numbers commands know them by. "Object 12 is joined to
/// junction 7" is "“Mill road, road” is joined to a road junction", and a number after a name is left out. A number that is no
/// object of the map stays.
pub fn message_about(m: &Message, map: &fantasymapcraft_doc::Map) -> String {
    let object = |value: &str| value.trim().parse().ok().and_then(fantasymapcraft_base::ObjectId::from_raw).and_then(|id| map.object(id));
    let said = filled_in(m, in_the_window, |name, before, value| {
        // What counts, and what is a number of its own.
        if matches!(name, "count" | "max" | "n" | "need" | "place") {
            return None;
        }
        if name == "layer" {
            let id = value.trim().parse().ok().and_then(fantasymapcraft_base::ObjectId::from_raw).map(fantasymapcraft_doc::LayerId)?;
            return map.layers().iter().find_map(|c| c.node(id).map(|n| crate::app::worked::layer_name(c, n))).map(|name| format!("“{}”", tr_text(&name)));
        }
        let ends = |before: &str, word: &str| before.to_lowercase().ends_with(word);
        let capital = |before: &str, word: &str, words: &str| {
            let first = before[..before.len() - word.len()].trim_end().chars().last().is_none_or(|c| matches!(c, '.' | ':' | ';'));
            let mut chars = words.chars();
            if first { chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default() } else { words.to_owned() }
        };
        if value.contains(',') {
            let all: Option<Vec<String>> = value.split(',').map(|v| Some(format!("“{}”", object_name(object(v)?)))).collect();
            let all = all?;
            let named = all.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
            let more = all.len().saturating_sub(NAMED);
            return Some(if more == 0 { named } else { trf("{names} and {n} more", &[("names", &named), ("n", &integer(more as u64))]) });
        }
        // After the thing's own name its number is left out below.
        let o = object(value).filter(|_| !before.ends_with('('))?;
        if matches!(o.payload(), fantasymapcraft_doc::Payload::Junction(_)) && ends(before, "junction ") {
            let words = capital(before, "junction ", tr("a road junction"));
            before.truncate(before.len() - "junction ".len());
            return Some(words);
        }
        if ends(before, "object ") {
            before.truncate(before.len() - "object ".len());
        }
        Some(format!("“{}”", object_name(o)))
    });
    // “Rand” (753): the number of a thing just named.
    let mut out = String::with_capacity(said.len());
    let mut rest = said.as_str();
    while let Some(open) = rest.find(" (") {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let inside = after.get(2..).and_then(|a| a.split_once(')'));
        match inside {
            Some((number, tail)) if object(number).is_some() => rest = tail,
            _ => {
                out.push_str(" (");
                rest = after.get(2..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text` without the exact versions of files it names (`sha256.` and hexadecimal digits), which say nothing to a reader:
/// the window shows this and has the whole on hover; the command line and MCP keep them.
pub(crate) fn without_hashes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut parts = text.split(" sha256.");
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let rest = part.trim_start_matches(|c: char| c.is_ascii_hexdigit());
        if part.len() - rest.len() < 8 {
            out.push_str(" sha256.");
            out.push_str(part);
        } else {
            out.push_str(rest);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_messages_numbers_follow_its_language_but_literal_fields_do_not() {
        let m = Message::new("Measure: {measure}; count: {count}; field: {fixed}")
            .with("measure", Arg::Number(1.5))
            .with("count", Arg::Int(12345))
            .with("fixed", Arg::Literal("1.5".to_owned()));
        static TABLES: &craft_i18n::Embedded = &[("de", "", "\tTEST\tTEST\n")];
        let (german_catalog, errors) = craft_i18n::I18n::new(TABLES, &["de"]);
        assert!(errors.is_empty());
        german_catalog.set_format(craft_i18n::Format::from_tag("de"));
        let german_lang = german_catalog.from_code("de").unwrap();
        let english = super::message(&m);
        let shown = |m: &Message| super::filled_using(m, |key| key, |_, _, _| None, &german_catalog, german_lang);
        let german = shown(&m);
        assert_ne!(german, english);
        assert!(german.contains("1,5") && german.ends_with("field: 1.5"), "{german}");
        let plural = Message::plural("{n} item", "{n} items", 12345);
        assert_ne!(super::message(&plural), shown(&plural));
        for size in [0.5, 1500.0, 12345.25] {
            let most = Message::new("{size}").with("size", Arg::Number(size));
            for said in [super::message(&most), shown(&most)] {
                assert_eq!(crate::panels::form::number(&said, ""), Some(size), "a field takes {said} as it was said");
            }
        }
        let named = super::filled_using(
            &Message::new("Thing: {id}").with("id", Arg::Int(12345)),
            |key| key,
            |name, _, raw| (name == "id" && raw == "12345").then(|| "a named object".to_owned()),
            &german_catalog,
            german_lang,
        );
        assert!(named.ends_with("a named object"), "numeric presentation must follow name lookup: {named}");
    }

    /// Files and layers are named by these templates, and a map's file may have a name in any script.
    #[test]
    fn a_name_set_into_a_text_gets_no_marks_that_nobody_sees() {
        for name in ["מפה", "خريطة", "Kell"] {
            assert_eq!(super::trf("{name} (my edits)", &[("name", name)]), format!("{name} (my edits)"));
        }
    }

    #[test]
    fn longer_test_text_keeps_fields_and_inserted_names_literal() {
        super::with_lang(craft_i18n::Lang::PSEUDO, || {
            let source = "Layer: {layer}";
            let text = super::trf(source, &[("layer", "{other}"), ("other", "must not replace the name")]);
            assert!(text.contains("{other}"));
            assert!(!text.contains("must not replace"));
            assert!(super::tr("Properties").chars().count() > "⟦Properties⟧".chars().count());
            assert!(super::tr_text(source).contains("{layer}"));
            let lines = super::tr("First line\nSecond line");
            assert!(lines.lines().all(|line| line.ends_with('⟧') && line.contains('x')));
        });
    }

    #[test]
    fn every_offered_catalog_is_valid_and_missing_words_stay_english() {
        assert!(super::i18n().check_all().is_empty());
        use super::Language::{De, Es, Fi, Fr, Sv, Uk, ZhHans};
        for (language, code) in [(De, "de"), (Es, "es"), (Fi, "fi"), (Fr, "fr"), (Sv, "sv"), (Uk, "uk"), (ZhHans, "zh-hans")] {
            let lang = super::chosen(language);
            assert_eq!(lang, super::i18n().from_code(code).unwrap_or(craft_i18n::Lang::EN));
            let listed = super::offered().iter().any(|(offered, _)| *offered == language);
            assert_eq!(listed, lang != craft_i18n::Lang::EN, "untranslated choices must not be offered");
            super::with_lang(lang, || assert_eq!(super::tr("A missing row, deliberately absent."), "A missing row, deliberately absent."));
        }
    }

    #[test]
    fn plural_rows_follow_ukrainian_and_chinese_categories() {
        // Artificial tokens test routing without adding translations to an app catalog.
        static TABLES: &craft_i18n::Embedded = &[
            ("uk", "", "@plural\t{n} item|{n} items\tONE {n}|FEW {n}|MANY {n}\n@plural\tOne item{n}|{n} items\tONE {n}|FEW {n}|MANY {n}\n"),
            ("zh-hans", "", "@plural\t{n} item|{n} items\tALL {n}\n"),
        ];
        let (i18n, errors) = craft_i18n::I18n::new(TABLES, &["uk", "zh-hans"]);
        assert!(errors.is_empty());
        assert!(i18n.check_all().is_empty());
        let uk = i18n.from_code("uk").unwrap();
        let zh = i18n.from_code("zh-hans").unwrap();
        let singular = Message::plural("One item", "{n} items", 1);
        assert_eq!(super::filled_using(&singular, |key| key, |_, _, _| None, &i18n, craft_i18n::Lang::EN), "One item");
        for (n, category) in [(0, "MANY"), (1, "ONE"), (2, "FEW"), (5, "MANY"), (11, "MANY"), (21, "ONE"), (22, "FEW")] {
            let m = Message::plural("{n} item", "{n} items", n);
            let shown = |language| super::filled_using(&m, |key| key, |_, _, _| None, &i18n, language);
            assert!(shown(uk).starts_with(category));
            assert!(shown(zh).starts_with("ALL"));
            let spelled_out = Message::plural("One item", "{n} items", n);
            assert!(super::filled_using(&spelled_out, |key| key, |_, _, _| None, &i18n, uk).starts_with(category));
        }
    }

    /// What the window says in the engine's place names no command and nothing but the engine's own values; and the engine still
    /// says what it replaces, so none is left behind when a message is worded anew.
    #[test]
    fn the_windows_words_name_no_command_and_replace_what_is_said() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let engine_says = [
            include_str!("../../engine/src/tools/map.rs"),
            include_str!("../../tools/src/battle.rs"),
            include_str!("../../tools/src/copy_paste.rs"),
            include_str!("../../tools/src/erase.rs"),
            include_str!("../../tools/src/finish.rs"),
            include_str!("../../tools/src/houses.rs"),
            include_str!("../../tools/src/houses/landmarks.rs"),
            include_str!("../../tools/src/houses/quarter.rs"),
            include_str!("../../tools/src/joins.rs"),
            include_str!("../../tools/src/river.rs"),
            include_str!("../../tools/src/junction.rs"),
            include_str!("../../tools/src/label_arrange.rs"),
            include_str!("../../tools/src/layer.rs"),
            include_str!("../../engine/src/error.rs"),
            include_str!("../../tools/src/biome.rs"),
            include_str!("../../tools/src/layer/group.rs"),
            include_str!("../../tools/src/line.rs"),
            include_str!("../../tools/src/object.rs"),
            include_str!("../../tools/src/object_edit.rs"),
            include_str!("../../tools/src/rooms.rs"),
            include_str!("../../tools/src/scatter.rs"),
            include_str!("../../tools/src/scatter/adapt.rs"),
            include_str!("../../tools/src/scatter/commands.rs"),
            include_str!("../../tools/src/scatter/sources.rs"),
            include_str!("../../tools/src/symbol.rs"),
            include_str!("../../tools/src/to_layer.rs"),
            include_str!("../../tools/src/travel_grid.rs"),
            include_str!("../../tools/src/walls.rs"),
        ];
        let places = |text: &str| text.split('{').skip(1).map(|p| p.split('}').next().unwrap().to_owned()).collect::<Vec<_>>();
        for (engine, window) in super::IN_THE_WINDOW {
            assert!(engine_says.iter().any(|source| source.contains(engine)), "said no more: {engine}");
            assert!(!registry.all().any(|s| window.contains(s.id)), "{window}");
            assert!(places(window).iter().all(|p| places(engine).contains(p)), "{window}");
        }
        // Whatever is refused for a lock says in the window how that is undone.
        let texts = engine_says.iter().flat_map(|source| source.split('"').skip(1).step_by(2));
        let refused = texts.filter(|text| [" is locked.", " are locked."].iter().any(|end| text.ends_with(end)) || text.contains(" locked: "));
        for text in refused.filter(|text| !text.starts_with("Instances {ids}") && !text.starts_with("{n}")) {
            assert!(super::in_the_window(text).contains("nlock"), "{text}");
        }
    }

    #[test]
    fn a_font_is_named_without_the_digits_of_its_version() {
        let said = "2 labels are not drawn: their style's fonts are not loaded: Lex Regular sha256.618509bb0a1f, Lex Bold sha256.0123456789abcdef. More.";
        assert_eq!(super::without_hashes(said), "2 labels are not drawn: their style's fonts are not loaded: Lex Regular, Lex Bold. More.");
        for kept in ["The file sha256.txt is missing.", "Absent 1"] {
            assert_eq!(super::without_hashes(kept), kept);
        }
    }

    use fantasymapcraft_base::{Arg, Explain, Message};

    /// Without a catalog, an engine message reads exactly as its English, placeholders, counts and
    /// a value that looks like a template included.
    #[test]
    fn an_engine_message_reads_as_its_english_until_a_catalog_is_embedded() {
        let m = Message::new("Dropped {name} from {where}.").with("name", Arg::Literal("{where}".into())).with("where", Arg::Text("History".into()));
        assert_eq!(super::message(&m), m.english());
    }

    /// A style, a kind of symbol and a colour role are told by the names the window has for them, not by the ids of the packs; commands
    /// have the ids, and what only looks like one stays.
    #[test]
    fn a_message_names_no_id_of_a_pack() {
        let layer = fantasymapcraft_doc::CoreKind::WorldNames;
        let hard = fantasymapcraft_derive::Notice::LowContrast { layer, style: "names.water".to_owned(), hundredths: 180 }.message();
        assert!(hard.english().contains("names.water"));
        let said = super::message(&hard);
        assert!(said.contains("style Water ") && !said.contains("names."), "{said}");
        let slot = Message::new("No loaded package has a symbol for slot {slot}.").with("slot", Arg::Literal("terrain.mountain.low.fine".into()));
        assert!(!super::message(&slot).contains("terrain."), "{}", super::message(&slot));
        let family = Message::new("{family} {style} is not loaded.").with("family", Arg::Literal("Lex".into())).with("style", Arg::Literal("Bold".into()));
        assert_eq!(super::message(&family), "Lex Bold is not loaded.");
    }

    /// A pack is a package in the window, and goes by its name there; what files and fields are called stays.
    #[test]
    fn a_pack_is_a_package_to_the_person_at_the_map() {
        let said = |text: &'static str| {
            super::message(&Message::new(text).with("pack", Arg::Literal("anna.desert".into())).with("packs", Arg::Literal("world-pencil, anna.desert".into())))
        };
        super::name_packages([("anna.desert", "Desert"), ("world-pencil", "Pencil")].map(|(id, name)| (id.to_owned(), name.to_owned())));
        assert_eq!(said("This is not a FantasyMapCraft pack."), "This is not a FantasyMapCraft package.");
        assert_eq!(said("Pack {pack} has it; other packs, {packs}, have not."), "Package “Desert” has it; other packages, “Pencil”, “Desert”, have not.");
        assert_eq!(said("The pack has no pack.toml, and `pack` is unpacked."), "The package has no pack.toml, and `pack` is unpacked.");
        assert_eq!(super::message(&Message::plural("One pack.", "{n} packs.", 2)), "2 packages.");
        let named = Message::plural("Pack: {name}.", "Packs: {name}.", 2).with("name", Arg::Literal("Pack {n}.toml".into()));
        assert_eq!(super::message(&named), "Packages: Pack {n}.toml.", "inserted names are never rewritten or parsed as template text");
    }

    /// To the person at the map a thing goes by its name; a number that is none of the map's stays, and counts do.
    #[test]
    fn things_are_told_by_their_names() {
        use fantasymapcraft_doc::Payload;
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut s = fantasymapcraft_engine::Session::new();
        let mut run = |tool: &str, params: serde_json::Value| {
            let ui = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
            registry.invoke(&mut s, tool, params, &ui, &fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress).unwrap();
        };
        run("map.new", serde_json::json!({ "kind": "world" }));
        run("route.draw", serde_json::json!({ "class": "road", "name": "Mill road", "steps": [[-100, 0], [100, 0]] }));
        run("route.draw", serde_json::json!({ "class": "trail", "steps": [[0, -100], [0, 0]], "ends": { "last": { "snap": { "reach": 20 } } } }));
        let map = s.map().unwrap().clone();
        let find = |is: &dyn Fn(&fantasymapcraft_doc::Object) -> bool| map.objects().iter().find(|o| is(o)).unwrap().id();
        let (road, meet) = (find(&|o| o.name() == "Mill road"), find(&|o| matches!(o.payload(), Payload::Junction(_))));
        let lit = |v: u64| Arg::Literal(v.to_string());
        let said = |m: Message| super::message_about(&m, &map);
        let joined = Message::new("Object {id} is joined to junction {junction}; select all its lines or move a point.")
            .with("id", lit(road.raw()))
            .with("junction", lit(meet.raw()));
        assert_eq!(said(joined), "“Mill road” is joined to a road junction; select all its lines or move a point.");
        assert_eq!(said(Message::new("Junction {id} is hidden.").with("id", lit(meet.raw()))), "A road junction is hidden.");
        let long =
            Message::new("{name} ({id}) is locked, so it stays as it was.").with("name", Arg::Literal("Mill road".to_owned())).with("id", lit(road.raw()));
        assert_eq!(said(long), "Mill road is locked, so it stays as it was.");
        let named = Message::new("Names too long: {names}.").with("names", Arg::Text(format!("\"Mill\" ({}), \"Vale\" (7)", road.raw())));
        assert_eq!(said(named), "Names too long: \"Mill\", \"Vale\" (7).");
        assert_eq!(
            said(Message::new("Fill {fill} has {count} symbols.").with("fill", lit(999_999)).with("count", lit(road.raw()))),
            format!("Fill 999999 has {} symbols.", road.raw())
        );
    }
}

#[cfg(test)]
mod plural_preparation_tests {
    #[test]
    fn words_counted_messages_use_the_locales_plural_categories() {
        static CATALOG: &craft_i18n::Embedded = &[("ru", "@plural\tKept {n} note.|Kept {n} notes.\tone {n}|few {n}|many {n}\n", "")];
        let (i18n, problems) = craft_i18n::I18n::new(CATALOG, &["ru"]);
        assert!(problems.is_empty(), "{problems:?}");
        let lang = i18n.from_code("ru").unwrap();
        for (n, category) in [(1, "one"), (2, "few"), (5, "many"), (21, "one")] {
            let shown = super::counted_template(&i18n, lang, "Kept {n} note.", Some(("Kept {n} notes.", n)));
            assert_eq!(shown, format!("{category} {n}"));
        }
    }
}
