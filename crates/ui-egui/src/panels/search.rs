//! Command search (R5 V2g, Ctrl K and the title bar's Search button): a floating popup under
//! that button with a focused text field and results in four groups, in order, omitting empty
//! groups:
//!
//! 1. **Tools**: the editor's interactive tools, with their shortcut key, then the map's brushes: every one that matches.
//! 2. **Commands**: the registry's commands by translated title (with "(not finished)" when not
//!    ready) and dimmed id, plus `Close map` (`file.close`) when a map is open. `"All commands"`
//!    (opening [`Sheet::Commands`]) is always the last result of Commands, so nothing reachable
//!    from the sheet is lost.
//! 3. **On this map**: every non-tombstone object by the name the Layers sheet and status line
//!    give it (label text, symbol/line/realm/land name, fill name), and the map's core layers,
//!    user layers and groups. Each result's second line names its layer and any locked/hidden
//!    state. Things of one tab with one name are one result with their number, which selects them all.
//! 4. **Library**: the Library's symbols (name, slot id and tags, sharing [`super::library`]'s
//!    derivation without starting thumbnail rendering).
//!
//! With an empty field the popup shows all the tools and `"All commands"`. Matching ignores case and
//! requires every typed word to start a word of the result's name, tag or id part (in any order);
//! what is called just what was typed comes first, then results whose primary name starts with it, then the group's own
//! order, and one called just that is the one Enter takes. Each group but Tools shows at most [`MAX_PER_GROUP`] (8) results, with `"and N more: type more to
//! narrow"` when more match.
//!
//! **Keyboard, mouse and accessibility (rule 21).** Opening saves the widget with egui focus and
//! gives real egui focus (`request_focus`) to the search field, locking arrows, Tab and Escape so
//! egui does not steal them: `↑`/`↓` step across all shown results, `Tab`/`Shift+Tab` jump to the
//! next/previous group, `Enter` runs the current result, and `Escape` or a click outside closes
//! the popup and restores focus without changing the map or selection. Hovering the mouse over a
//! result does not move the keyboard choice; clicking a result runs it. The popup exposes
//! `Role::Dialog`, a named `TextInput` with real egui focus, a `ListBox` of `ListBoxOption`s
//! with `selected` and set positions, and announces result counts and group headings through the
//! editor's status-line live region.
//!
//! **Hover preview.** While an unselected object is the current result it is passed to
//! [`crate::canvas::select::Select::set_preview`] so the canvas draws it with the existing hover
//! outline and the status line shows `"shown, not selected"`.
//!
//! **Cost on large maps (100,000 objects).** [`MapNameIndex`] is built once per `(ViewId, Lang)`
//! and only while the popup is open, storing each object's id with the name it has, and each name of a tab once, lowercased, in one
//! contiguous `String` arena. Searching scans the names, of which a large map has far fewer than objects, in one linear pass
//! without allocating, keeping only the top 8 prefix and 8 other matches, formatting display
//! strings solely for those ≤ 8 winners, and caches the result per `(query, ViewId, Lang)` so
//! idle frames do zero work. Closing the popup drops [`Search`] immediately, keeping 0 bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Context, Id, Key, Modifiers, Order, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder, Vec2};
use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{CoreKind, LayerId, Map, NodeKind};
use fantasymapcraft_engine::NotOffered;
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_pack::Mode;
use fantasymapcraft_tools::interact::select::{Extents, anchor};
use fantasymapcraft_tools::object::{fill_hidden, fill_owner, is_tombstone};

use crate::app::{Editor, Focus, Sheet};
use crate::canvas::brush::Brush;
use crate::canvas::select::{label as object_label, shown as layer_shown};
use crate::i18n::{message, tr, trf, trn};
use crate::panels::layers::RowKey;
use crate::panels::library::{OfferedPacks, Offers, SlotEntry, mode_of};
use crate::theme::Tokens;

/// At most this many results are shown per group; any extras are summarised below the group.
pub(crate) const MAX_PER_GROUP: usize = 8;

/// Popup width in screen points (clamped to the viewport when narrower).
const POPUP_WIDTH: f32 = 420.0;

/// Minimum object size in screen points before jumping to an object zooms in.
const MIN_FOCUS_PT: f64 = 40.0;

/// Target screen size in points when zooming in on a tiny object.
const TARGET_FOCUS_PT: f64 = 80.0;

/// Fraction of canvas width/height used when fitting an oversized object.
const FIT_MARGIN: f64 = 0.8;

/// Result groups, in their fixed display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Tools,
    Commands,
    OnMap,
    Library,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Group::Tools => tr("Tools"),
            Group::OnMap => tr("On this map"),
            Group::Commands => tr("Commands"),
            Group::Library => tr("Library"),
        }
    }
}

/// What activating a search result does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    ToolSelect,
    ToolPan,
    ToolEditPoints,
    ToolBrush(Brush),
    ToolEraser,
    /// The side panel's halves.
    ShowLayers,
    ShowProperties,
    ToolEraseBiomes,
    /// A tool of the tabs named: it is taken where one is, on one of them, else on the first of them that the map has, which is entered first.
    ToolOn(&'static [CoreKind], &'static str),
    /// The Area tool on a Battle map's Floors, with planks to draw a bridge of.
    Bridge,
    Object(ObjectId, CoreKind),
    /// Several things of one name, the name.
    Objects(Arc<[ObjectId]>, String),
    CoreLayer(CoreKind),
    UserLayer(LayerId, CoreKind),
    Command(&'static str),
    CloseMap,
    /// An entry of a menu that is no command of the registry.
    Help(&'static str),
    AllCommands,
    Symbol(String),
}

/// One displayed search result row.
#[derive(Clone, Debug)]
struct ResultItem {
    group: Group,
    title: String,
    right: String,
    second: String,
    action: Action,
    /// If this is an object result, its id and status-line text for hover preview.
    preview: Option<(ObjectId, String)>,
}

/// One non-empty group section in the displayed results.
struct GroupSection {
    group: Group,
    /// Starting index of this section's first item in the flattened `0..shown_count` list.
    start: usize,
    items: Vec<ResultItem>,
    /// Number of additional matching items hidden past the per-group cap.
    more: usize,
    /// The item called just what was typed, by its place among them.
    called: Option<usize>,
}

#[derive(Default)]
struct SearchResults {
    groups: Vec<GroupSection>,
    shown_count: usize,
    total_matches: usize,
}

impl SearchResults {
    fn item(&self, index: usize) -> Option<&ResultItem> {
        for section in &self.groups {
            if index >= section.start && index < section.start + section.items.len() {
                return section.items.get(index - section.start);
            }
        }
        None
    }

    /// Where the result that does `action` is.
    fn position(&self, action: &Action) -> Option<usize> {
        self.groups.iter().flat_map(|s| &s.items).position(|i| i.action == *action)
    }

    /// The first result called just what was typed.
    fn called(&self) -> Option<usize> {
        self.groups.iter().find_map(|s| Some(s.start + s.called?))
    }

    fn group_of(&self, index: usize) -> Option<usize> {
        self.groups.iter().position(|s| index >= s.start && index < s.start + s.items.len())
    }
}

/// Flags packed into one byte per object in [`MapNameIndex`].
const FLAG_LOCKED: u8 = 1;
const FLAG_HIDDEN: u8 = 2;
/// Cut away whole by a frame that ends the map.
const FLAG_OUTSIDE: u8 = 4;

/// The things of one tab with one name.
struct Named {
    /// The first of them.
    id: ObjectId,
    count: u32,
    core: CoreKind,
    /// The layer they are in; `None` for more than one.
    node: Option<u32>,
    /// What all of them are.
    flags: u8,
    /// Its line, lowercased: its name and what it is.
    start: u32,
    len: u32,
    /// Its name alone, where it has one.
    name: Option<(u32, u32)>,
}

struct NodeMeta {
    name: String,
}

enum LayerKind {
    Core,
    User { id: LayerId, is_group: bool },
}

struct LayerEntry {
    kind: LayerKind,
    core: CoreKind,
    flags: u8,
    start: u32,
    len: u32,
}

/// Flat per-view index of map object and layer names, built once per `(ViewId, Lang)` while the
/// popup is open and dropped when it closes.
struct MapNameIndex {
    view: ViewId,
    lang: craft_i18n::Lang,
    arena: String,
    nodes: Vec<NodeMeta>,
    named: Vec<Named>,
    /// Every object, with its place in `named`.
    objects: Vec<(ObjectId, u32)>,
    layers: Vec<LayerEntry>,
    /// Whether each object found so far is cut away by the map's frame.
    cut: BTreeMap<ObjectId, bool>,
}

impl MapNameIndex {
    fn build(map: &Map, view: ViewId, lang: craft_i18n::Lang) -> Self {
        let approx_objects = map.objects().len();
        let mut arena = String::new();
        let mut nodes = Vec::new();
        let mut named: Vec<Named> = Vec::new();
        let mut objects = Vec::with_capacity(approx_objects);
        let mut layers = Vec::new();

        for core in map.layers() {
            let core_name = tr(core.kind.english_name());
            let core_flags = (u8::from(core.locked) * FLAG_LOCKED) | (u8::from(!core.visible) * FLAG_HIDDEN);
            if let Some((start, len)) = push_lower(&mut arena, core_name) {
                layers.push(LayerEntry { kind: LayerKind::Core, core: core.kind, flags: core_flags, start, len });
            }

            let single_default_layer = core.nodes.len() == 1;
            let mut places: BTreeMap<String, u32> = BTreeMap::new();
            for node in &core.nodes {
                let node_idx = u32::try_from(nodes.len()).unwrap_or(u32::MAX);
                let shown = crate::app::worked::layer_name(core, node);
                nodes.push(NodeMeta { name: shown.clone() });

                let node_locked = core.is_locked(node.id);
                let node_hidden = !layer_shown(core, node);
                let node_flags = (u8::from(node_locked) * FLAG_LOCKED) | (u8::from(node_hidden) * FLAG_HIDDEN);
                let is_group = matches!(node.kind, NodeKind::Group);
                let duplicate_default = single_default_layer && !is_group && node.name.eq_ignore_ascii_case(core.kind.english_name()) && node_flags == 0;
                if !duplicate_default && let Some((start, len)) = push_lower(&mut arena, &shown) {
                    layers.push(LayerEntry { kind: LayerKind::User { id: node.id, is_group }, core: core.kind, flags: node_flags, start, len });
                }

                for &id in node.objects() {
                    let Some(object) = map.object(id).filter(|o| !is_tombstone(o)) else { continue };
                    let owner_locked = fill_owner(map, object).and_then(|f| map.object(f)).is_some_and(|f| f.locked());
                    let locked = object.locked() || node_locked || owner_locked;
                    let hidden = node_hidden || fill_hidden(map, object);
                    let flags = (u8::from(locked) * FLAG_LOCKED) | (u8::from(hidden) * FLAG_HIDDEN);
                    let label = object_label(map, id, Some(core.kind));
                    let there = places.get(&label).copied();
                    if let Some((place, n)) = there.and_then(|place| named.get_mut(place as usize).map(|n| (place, n))) {
                        n.count = n.count.saturating_add(1);
                        n.flags &= flags;
                        n.node = n.node.filter(|node| *node == node_idx);
                        objects.push((id, place));
                    } else if let Some((start, len)) = push_lower(&mut arena, &label)
                        && let Ok(place) = u32::try_from(named.len())
                    {
                        let name = Some(crate::i18n::object_name(object)).filter(|name| !name.is_empty()).and_then(|name| push_lower(&mut arena, &name));
                        named.push(Named { id, count: 1, core: core.kind, node: Some(node_idx), flags, start, len, name });
                        objects.push((id, place));
                        places.insert(label, place);
                    }
                }
            }
        }

        MapNameIndex { view, lang, arena, nodes, named, objects, layers, cut: BTreeMap::new() }
    }

    fn text(&self, start: u32, len: u32) -> &str {
        let s = start as usize;
        let e = s.saturating_add(len as usize);
        self.arena.get(s..e).unwrap_or("")
    }
}

fn push_lower(arena: &mut String, text: &str) -> Option<(u32, u32)> {
    let start = u32::try_from(arena.len()).ok()?;
    for ch in text.chars() {
        for low in ch.to_lowercase() {
            arena.push(low);
        }
    }
    let len = u32::try_from(arena.len().saturating_sub(start as usize)).ok()?;
    Some((start, len))
}

#[derive(Clone, PartialEq, Eq)]
struct LibraryKey {
    mode: Mode,
    packs: Vec<(String, u32, [u8; 32])>,
    lang: craft_i18n::Lang,
    offers: Offers,
}

impl LibraryKey {
    fn of(mode: Mode, offered: &OfferedPacks, lang: craft_i18n::Lang) -> Self {
        let packs = offered
            .packs
            .iter()
            .map(|p| {
                let m = p.manifest();
                (m.id.as_str().to_owned(), m.version, p.content_hash())
            })
            .collect();
        LibraryKey { mode, packs, lang, offers: offered.offers.clone() }
    }
}

struct LibraryIndex {
    key: LibraryKey,
    slots: Vec<IndexedSlot>,
}

struct IndexedSlot {
    entry: SlotEntry,
    label_lower: String,
    fields_lower: Vec<String>,
}

impl LibraryIndex {
    fn build(key: LibraryKey, offered: &OfferedPacks) -> Self {
        let slots = offered
            .slots(key.mode, None)
            .into_iter()
            .map(|entry| {
                let label_lower = entry.label.to_lowercase();
                let mut fields_lower = Vec::with_capacity(2 + entry.tags.len() + entry.shown_tags.len());
                fields_lower.push(label_lower.clone());
                fields_lower.push(entry.slot.to_lowercase());
                for tag in &entry.tags {
                    fields_lower.push(tag.to_lowercase());
                }
                for tag in &entry.shown_tags {
                    let low = tag.to_lowercase();
                    if !fields_lower.contains(&low) {
                        fields_lower.push(low);
                    }
                }
                fields_lower.extend(entry.words.iter().map(|w| w.to_lowercase()));
                IndexedSlot { entry, label_lower, fields_lower }
            })
            .collect();
        LibraryIndex { key, slots }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ResultsKey {
    query: String,
    view: Option<ViewId>,
    lang: craft_i18n::Lang,
    mode: Option<Mode>,
    packs: Vec<(String, u32, [u8; 32])>,
    not_offered: NotOffered,
}

/// The open command search popup's state; kept on [`Editor`] only while open.
pub(crate) struct Search {
    query: String,
    entered: bool,
    return_to: Option<Option<Id>>,
    return_region: Option<Focus>,
    current: usize,
    /// The result that was current was not found again when the results were made anew for a
    /// changed map: Enter does nothing until the user moves or types.
    lost: bool,
    /// An input method is composing text in the field, so the keys are its own.
    composing: bool,
    /// This frame's keys are an input method's.
    keys_theirs: bool,
    scroll_to_current: bool,
    map_index: Option<MapNameIndex>,
    library_index: Option<LibraryIndex>,
    results_key: Option<ResultsKey>,
    results: SearchResults,
    said: Option<String>,
    last_group: Option<Group>,
    announced_for: Option<(String, Option<ViewId>, usize)>,
}

impl Search {
    fn new(return_to: Option<Option<Id>>, return_region: Option<Focus>) -> Self {
        Search {
            query: String::new(),
            entered: false,
            return_to,
            return_region,
            current: 0,
            lost: false,
            composing: false,
            keys_theirs: false,
            scroll_to_current: false,
            map_index: None,
            library_index: None,
            results_key: None,
            results: SearchResults::default(),
            said: None,
            last_group: None,
            announced_for: None,
        }
    }
}

/// One editor tool entry offered in Group 1 (**Tools**).
struct ToolDef {
    name: &'static str,
    key_id: Option<&'static str>,
    action: Action,
}

/// The names that tools had before (D284), in lower case: a search for one still finds its tool.
fn old_name(action: &Action) -> &'static str {
    match action {
        Action::ToolOn(_, "world.dress") => "dress",
        Action::ToolOn(_, "label.arrange") => "find room for names",
        Action::ToolOn(_, "label.add") => "label",
        Action::ToolOn(_, "land.fill_polygon") => "fill land polygon",
        Action::ToolOn(_, "battle.room") => "hut house cottage barn building hall",
        Action::ToolOn([CoreKind::BattleWater], "surface.draw") => "pond lake",
        Action::ToolOn([CoreKind::BattleGround], "surface.draw") => "clearing yard",
        Action::Bridge => "crossing footbridge boards jetty",
        Action::ShowLayers => "all layers panel tree",
        Action::ShowProperties => "settings panel",
        Action::ToolBrush(Brush::Sea) => "sea brush water land erase",
        Action::ToolEraser | Action::ToolEraseBiomes => "erase rub out remove delete clear wipe biomes",
        _ => "",
    }
}

/// Whether `word` (already lowercased, non-empty) starts any word of `field` (already lowercased),
/// or starts `field` itself. Word boundaries are non-alphanumeric separators (whitespace, `.`,
/// `_`, `-`, `,`, etc.).
fn field_matches_word(field: &str, word: &str) -> bool {
    if field.starts_with(word) {
        return true;
    }
    if field.is_ascii() && word.is_ascii() {
        let bytes = field.as_bytes();
        let needle = word.as_bytes();
        let Some(&first) = needle.first() else { return true };
        let alnum = first.is_ascii_alphanumeric();
        let mut prev_sep = false;
        for (i, &b) in bytes.iter().enumerate() {
            let is_alnum = b.is_ascii_alphanumeric();
            let boundary = if alnum { prev_sep && is_alnum } else { prev_sep };
            if boundary && b == first && bytes.get(i..).is_some_and(|tail| tail.starts_with(needle)) {
                return true;
            }
            prev_sep = !is_alnum;
        }
        return false;
    }
    let Some(first) = word.chars().next() else { return true };
    let alnum = first.is_alphanumeric();
    let mut prev_sep = false;
    for (i, ch) in field.char_indices() {
        let is_alnum = ch.is_alphanumeric();
        let boundary = if alnum { prev_sep && is_alnum } else { prev_sep };
        if boundary && ch == first && field.get(i..).is_some_and(|tail| tail.starts_with(word)) {
            return true;
        }
        prev_sep = !is_alnum;
    }
    false
}

/// Whether every word in `words` starts a word in at least one of `fields` (all lowercased).
fn matches_words(fields: &[&str], words: &[&str]) -> bool {
    words.iter().all(|w| fields.iter().any(|f| field_matches_word(f, w)))
}

/// Whether every word in `words` starts a word in `text` (both lowercased).
fn text_matches_words(text: &str, words: &[&str]) -> bool {
    words.iter().all(|w| field_matches_word(text, w))
}

/// How a name answers to all that was typed, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Match {
    /// It is called just that.
    Whole,
    /// It begins with it.
    Start,
    Words,
}

impl Match {
    /// How `name` answers to `typed` (both lowercased).
    fn of(name: &str, typed: &str) -> Match {
        match name.strip_prefix(typed) {
            Some("") => Match::Whole,
            Some(_) => Match::Start,
            None => Match::Words,
        }
    }
}

/// Collects up to `cap` winners in one linear pass without sorting the full input: what is called just what was typed first, then
/// items whose primary name starts with it, then all other matches, preserving input order within each tier.
struct TopMatches<T> {
    cap: usize,
    /// By [`Match`].
    tiers: [Vec<T>; 3],
    total: usize,
}

impl<T> TopMatches<T> {
    fn new(cap: usize) -> Self {
        TopMatches { cap, tiers: [const { Vec::new() }; 3], total: 0 }
    }

    fn push(&mut self, how: Match, item: T) {
        self.total = self.total.saturating_add(1);
        let [whole, start, words] = &mut self.tiers;
        let tier = match how {
            Match::Whole => whole,
            Match::Start => start,
            Match::Words => words,
        };
        if tier.len() < self.cap {
            tier.push(item);
        }
    }

    /// The winners, how many more there are, and which of them is called just what was typed.
    fn finish(self) -> (Vec<T>, usize, Option<usize>) {
        let called = self.tiers.first().is_some_and(|whole| !whole.is_empty()).then_some(0);
        let mut best: Vec<T> = self.tiers.into_iter().flatten().collect();
        best.truncate(self.cap);
        let more = self.total.saturating_sub(best.len());
        (best, more, called)
    }
}

/// Computes the target zoom scale when centring on an object of extent `(w_mu, h_mu)` inside a
/// canvas of size `(cw, ch)` at current scale `current_scale`: leaves zoom unchanged unless the
/// object would be under ~40 points or larger than the canvas.
fn focus_scale(w_mu: f64, h_mu: f64, cw: f64, ch: f64, current_scale: f64) -> f64 {
    if (w_mu <= 0.0 && h_mu <= 0.0) || cw <= 0.0 || ch <= 0.0 || !current_scale.is_finite() || current_scale <= 0.0 {
        return current_scale;
    }
    let w_pt = w_mu * current_scale;
    let h_pt = h_mu * current_scale;
    let fit_x = if w_mu > 0.0 { (cw * FIT_MARGIN) / w_mu } else { f64::INFINITY };
    let fit_y = if h_mu > 0.0 { (ch * FIT_MARGIN) / h_mu } else { f64::INFINITY };
    let fit = fit_x.min(fit_y);
    if w_pt > cw || h_pt > ch {
        fit
    } else if w_pt.max(h_pt) < MIN_FOCUS_PT {
        let target = TARGET_FOCUS_PT / w_mu.max(h_mu);
        target.min(fit)
    } else {
        current_scale
    }
}

/// Formats layer and locked/hidden state for an object result's second line.
fn object_second_line(core: CoreKind, node_name: &str, flags: u8) -> String {
    let core_name = tr(core.english_name());
    let mut out = if node_name.is_empty() || node_name.eq_ignore_ascii_case(core.english_name()) || node_name == core_name {
        core_name.to_owned()
    } else {
        trf("{core} › {layer}", &[("core", core_name), ("layer", node_name)])
    };
    append_state_flags(&mut out, flags);
    out
}

fn append_state_flags(out: &mut String, flags: u8) {
    if flags & FLAG_LOCKED != 0 {
        out.push_str(&format!(" · {}", tr("locked")));
    }
    if flags & FLAG_HIDDEN != 0 {
        out.push_str(&format!(" · {}", tr("hidden")));
    }
    if flags & FLAG_OUTSIDE != 0 {
        out.push_str(&format!(" · {}", tr("outside the frame")));
    }
}

/// Accessible name for one search result option: starts with its visible title (rule 21), then
/// its secondary info and group heading.
fn option_accessible_name(item: &ResultItem) -> String {
    let mut parts: Vec<&str> = vec![item.title.as_str()];
    if !item.right.is_empty() {
        parts.push(item.right.as_str());
    }
    if !item.second.is_empty() {
        parts.push(item.second.as_str());
    }
    parts.push(item.group.title());
    parts.join(", ")
}

fn search_field_id() -> Id {
    Id::unique("command-search-input")
}

fn option_id(index: usize) -> Id {
    Id::unique(("command-search-option", index))
}

impl Editor {
    /// Opens the Ctrl K command search popup (or refocuses it when already open).
    pub(crate) fn open_search(&mut self) {
        if self.session.map().is_none() || self.screen_shown() || self.prompt.is_some() {
            return;
        }
        // Opening search dismisses the brush picker so two popups never fight for focus.
        self.canvas.picker = None;
        let (return_to, return_region) = match self.search.take() {
            Some(prev) => (prev.return_to, prev.return_region),
            None => (None, self.canvas.region_focus),
        };
        self.search = Some(Search::new(return_to, return_region));
    }

    /// Closes the command search popup, dropping its map-name index and clearing any hover preview.
    /// When `restore_focus` is true, returns real egui focus to what held it before opening.
    pub(crate) fn close_search(&mut self, ctx: &Context, restore_focus: bool) {
        let Some(search) = self.search.take() else { return };
        self.canvas.select.set_preview(None);
        if restore_focus {
            self.put_back_focus(ctx, &search);
        }
        if self.said.as_ref().map(|(s, _)| s) == search.said.as_ref() {
            self.say(tr("Search closed."));
        }
    }

    /// Real egui focus goes back to what held it before `search` opened.
    fn put_back_focus(&mut self, ctx: &Context, search: &Search) {
        match (search.return_to.flatten(), search.return_region) {
            (Some(id), _) => ctx.memory_mut(|m| m.request_focus(id)),
            (None, Some(region)) => self.focus = Some(region),
            (None, None) => self.focus = Some(Focus::Canvas),
        }
    }

    /// Does what was chosen in `search`, now closed. A command that opened nothing (it was refused, or done at once)
    /// leaves the keyboard where it was before the search.
    fn do_chosen(&mut self, ctx: &Context, search: &Search, action: Action) {
        let command = matches!(action, Action::Command(_) | Action::ToolOn(..) | Action::Bridge);
        self.execute_search_action(action);
        if command && self.focus.is_none() && self.prompt.is_none() && !self.screen_shown() {
            self.put_back_focus(ctx, search);
        }
    }

    /// Runs before panels and canvas each frame while search is open: consumes Escape before any
    /// canvas or sheet handler can act on it, and closes if a prompt or start screen appeared.
    pub(crate) fn search_pre_frame(&mut self, ctx: &Context) {
        if self.search.is_none() {
            return;
        }
        if self.session.map().is_none() || self.screen_shown() || self.prompt.is_some() {
            self.close_search(ctx, false);
            return;
        }
        // While an input method composes in the field, and in the frame it starts or ends, every
        // key is its own: they choose among its candidates, or cancel what it composes.
        let mut theirs = false;
        if let Some(search) = self.search.as_mut() {
            theirs = search.composing;
            ctx.input(|i| {
                for event in &i.events {
                    if let egui::Event::Ime(event) = event {
                        theirs = true;
                        search.composing = matches!(event, egui::ImeEvent::Preedit { text, .. } if !text.is_empty());
                    }
                }
            });
            search.keys_theirs = theirs;
        }
        if !theirs && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close_search(ctx, true);
        }
    }

    /// The tools available on the current map, in Group 1's display order.
    fn search_tools(&self) -> Vec<ToolDef> {
        let cores = self.cores();
        let has = |c: CoreKind| cores.contains(&c);
        let mut tools = vec![
            ToolDef { name: "Select", key_id: Some("tool.select"), action: Action::ToolSelect },
            ToolDef { name: "Pan", key_id: None, action: Action::ToolPan },
        ];
        if cores.iter().any(|core| Brush::eraser_of(*core).is_some()) {
            tools.push(ToolDef { name: "Eraser", key_id: Some("tool.eraser"), action: Action::ToolEraser });
        }
        if has(CoreKind::WorldLand) {
            tools.push(ToolDef { name: "Land brush", key_id: Some("tool.land_brush"), action: Action::ToolBrush(Brush::Land) });
            // Found by what it makes and by the name it had.
            tools.push(ToolDef { name: "Eraser: sea, bays and lakes", key_id: None, action: Action::ToolBrush(Brush::Sea) });
            tools.push(ToolDef { name: "Generate", key_id: Some("tool.generate"), action: Action::ToolOn(&[CoreKind::WorldLand], "world.generate") });
            tools.push(ToolDef { name: "Decorate", key_id: None, action: Action::ToolOn(&[CoreKind::WorldLand], "world.dress") });
            tools.push(ToolDef { name: "Outline to land", key_id: Some("tool.outline"), action: Action::ToolOn(&[CoreKind::WorldLand], "land.outline") });
        }
        if self.session.map().is_some() {
            tools.push(ToolDef { name: "Layers", key_id: None, action: Action::ShowLayers });
            tools.push(ToolDef { name: "Properties", key_id: Some("edit.rename"), action: Action::ShowProperties });
            tools.push(ToolDef { name: "Edit points", key_id: Some("edit.points"), action: Action::ToolEditPoints });
        }
        if has(CoreKind::WorldPlaces) {
            tools.push(ToolDef { name: "Road", key_id: None, action: Action::ToolOn(&[CoreKind::WorldPlaces], "route.draw") });
        }
        if has(CoreKind::CityStreets) {
            tools.push(ToolDef { name: "Street", key_id: None, action: Action::ToolOn(&[CoreKind::CityStreets], "route.draw") });
        }
        if has(CoreKind::CityBuildings) {
            tools.push(ToolDef { name: "Houses", key_id: None, action: Action::ToolOn(&[CoreKind::CityBuildings, CoreKind::CityStreets], "houses.row") });
        }
        if has(CoreKind::CityGround) {
            tools.push(ToolDef { name: "Area", key_id: None, action: Action::ToolOn(&[CoreKind::CityGround], "surface.draw") });
        }
        if has(CoreKind::WorldWater) || has(CoreKind::CityWater) {
            tools.push(ToolDef { name: "River by points", key_id: None, action: Action::ToolOn(&[CoreKind::WorldWater, CoreKind::CityWater], "river.draw") });
        }
        if has(CoreKind::WorldRealms) {
            tools.push(ToolDef { name: "Realm", key_id: None, action: Action::ToolOn(&[CoreKind::WorldRealms], "realm.draw") });
        }
        if has(CoreKind::WorldNames) || has(CoreKind::CityNames) {
            tools.push(ToolDef { name: "Name", key_id: None, action: Action::ToolOn(&[CoreKind::WorldNames, CoreKind::CityNames], "label.add") });
            tools.push(ToolDef { name: "Tidy names", key_id: None, action: Action::ToolOn(&[CoreKind::WorldNames, CoreKind::CityNames], "label.arrange") });
        }
        if has(CoreKind::BattleWalls) {
            // Walls and what goes in them are drawn on Walls alone.
            const WALLS: &[CoreKind] = &[CoreKind::BattleWalls];
            const ROOMS: &[CoreKind] = &[CoreKind::BattleWalls, CoreKind::BattleFloors];
            for (name, tabs, id) in [
                ("Room", ROOMS, "battle.room"),
                ("Wall", WALLS, "battle.wall"),
                ("Door or window", WALLS, "battle.opening"),
                ("Join rooms", ROOMS, "battle.merge"),
                ("Cut a room", ROOMS, "battle.cut"),
                ("Split a room", ROOMS, "battle.split"),
                ("Restyle rooms and walls", ROOMS, "battle.restyle"),
                ("Delete rooms, walls and doors", ROOMS, "battle.delete"),
            ] {
                tools.push(ToolDef { name, key_id: None, action: Action::ToolOn(tabs, id) });
            }
        }
        if has(CoreKind::BattleGround) {
            tools.push(ToolDef { name: "Cave", key_id: None, action: Action::ToolOn(&[CoreKind::BattleGround], "battle.cave") });
            tools.push(ToolDef { name: "Area", key_id: None, action: Action::ToolOn(&[CoreKind::BattleGround], "surface.draw") });
            tools.push(ToolDef { name: "Pool", key_id: None, action: Action::ToolOn(&[CoreKind::BattleWater], "surface.draw") });
            tools.push(ToolDef { name: "Table", key_id: None, action: Action::ToolOn(&[CoreKind::BattleProps], "symbol.table_set") });
        }
        if has(CoreKind::BattleNotes) {
            tools.push(ToolDef { name: "Note", key_id: None, action: Action::ToolOn(&[CoreKind::BattleNotes], "label.add") });
            tools.push(ToolDef { name: "Number rooms", key_id: None, action: Action::ToolOn(&[CoreKind::BattleNotes], "battle.number_rooms") });
        }
        if has(CoreKind::WorldLand) {
            tools.push(ToolDef { name: "Land by points", key_id: None, action: Action::ToolOn(&[CoreKind::WorldLand], "land.fill_polygon") });
        }
        if has(CoreKind::WorldTerrain) || has(CoreKind::CityGround) || has(CoreKind::BattleProps) {
            tools.push(ToolDef {
                name: "Fill with symbols",
                key_id: None,
                action: Action::ToolOn(
                    &[CoreKind::WorldTerrain, CoreKind::CityGround, CoreKind::BattleProps, CoreKind::BattleTerrain, CoreKind::BattleTrees],
                    "scatter.fill",
                ),
            });
        }
        tools
    }

    /// Recomputes `search.results` when the query, view, language or packs changed.
    fn refresh_search_results(&mut self, ctx: &Context, search: &mut Search) {
        let lang = crate::i18n::lang();
        let (map_opt, view) = self.session.view();
        let view_opt = map_opt.map(|_| view);
        let mode = map_opt.map(|m| mode_of(m.kind()));
        let packs = self.session.packs();
        let pack_sig: Vec<(String, u32, [u8; 32])> = packs
            .iter()
            .map(|p| {
                let m = p.manifest();
                (m.id.as_str().to_owned(), m.version, p.content_hash())
            })
            .collect();

        let key = ResultsKey { query: search.query.clone(), view: view_opt, lang, mode, packs: pack_sig, not_offered: self.session.not_offered().clone() };
        if search.results_key.as_ref() == Some(&key) {
            return;
        }
        // The same query on a changed map keeps the result that was current, wherever it is now.
        let kept = search.results_key.as_ref().filter(|old| old.query == key.query).and_then(|_| search.results.item(search.current)).map(|i| i.action.clone());
        search.results_key = Some(key);
        self.make_search_results(ctx, search, (map_opt, view), lang, mode);
        let found = kept.as_ref().map(|action| search.results.position(action));
        // What is called just what was typed, wherever it is, else the first that this map can take.
        let usable = |i: &ResultItem| match &i.action {
            Action::Command(id) => self.registry.get(id).is_none_or(|spec| self.not_for(spec).is_none()),
            action => *action != Action::AllCommands,
        };
        let first = || search.results.groups.iter().flat_map(|s| &s.items).position(usable);
        search.current = found.flatten().or_else(|| search.results.called()).or_else(first).unwrap_or(0);
        search.lost = matches!(found, Some(None));
    }

    /// Makes the results of `search`'s query.
    fn make_search_results(&self, ctx: &Context, search: &mut Search, (map_opt, view): (Option<&Map>, ViewId), lang: craft_i18n::Lang, mode: Option<Mode>) {
        let map_open = map_opt.is_some();
        let trimmed = search.query.trim();
        let mut groups: Vec<GroupSection> = Vec::new();
        let mut shown_count: usize = 0;
        let mut total_matches: usize = 0;

        let tools = self.search_tools();
        if trimmed.is_empty() {
            // Empty field: tools + the last command "All commands".
            let tool_items: Vec<ResultItem> = tools
                .into_iter()
                .map(|tool| ResultItem {
                    group: Group::Tools,
                    title: tr(tool.name).to_owned(),
                    right: tool.key_id.and_then(|id| self.keys.chord(ctx, id)).unwrap_or_default(),
                    second: String::new(),
                    action: tool.action,
                    preview: None,
                })
                .collect();
            if !tool_items.is_empty() {
                let count = tool_items.len();
                groups.push(GroupSection { group: Group::Tools, start: shown_count, items: tool_items, more: 0, called: None });
                shown_count += count;
                total_matches += count;
            }
            let all_cmd = ResultItem {
                group: Group::Commands,
                title: tr("All commands").to_owned(),
                right: String::new(),
                second: String::new(),
                action: Action::AllCommands,
                preview: None,
            };
            groups.push(GroupSection { group: Group::Commands, start: shown_count, items: vec![all_cmd], more: 0, called: None });
            shown_count += 1;
            total_matches += 1;
            search.results = SearchResults { groups, shown_count, total_matches };
            return;
        }

        let query_lower = trimmed.to_lowercase();
        let words: Vec<&str> = query_lower.split_whitespace().collect();
        let whole = words.join(" ");

        // 1. Tools
        {
            // Every one: a tool with the word is what is looked for first.
            let mut top = TopMatches::new(usize::MAX);
            // Found when looked for: what takes the colour of the land away.
            let biomes = self.cores().contains(&CoreKind::WorldLand);
            let erasers = biomes.then_some(ToolDef { name: "Erase ground colours", key_id: None, action: Action::ToolEraseBiomes });
            // By what it makes: the Area tool, with the tab and the ground it takes for that.
            let bridge = self.cores().contains(&CoreKind::BattleFloors);
            let bridge = bridge.then_some(ToolDef { name: "Bridge: an area of planks on Floors", key_id: None, action: Action::Bridge });
            for tool in tools.into_iter().chain(erasers).chain(bridge) {
                let title = tr(tool.name);
                let title_lower = title.to_lowercase();
                let english_lower = tool.name.to_lowercase();
                if matches_words(&[&title_lower, &english_lower, old_name(&tool.action)], &words) {
                    let starts = Match::of(&title_lower, &whole);
                    let right = tool.key_id.and_then(|id| self.keys.chord(ctx, id)).unwrap_or_default();
                    top.push(
                        starts,
                        ResultItem { group: Group::Tools, title: title.to_owned(), right, second: String::new(), action: tool.action, preview: None },
                    );
                }
            }
            // The brushes, after the tools named so.
            let cores = self.cores();
            let brush_tag_shown = tr("Brush").to_lowercase();
            let spray_tag_shown = tr("Spray").to_lowercase();
            for brush in Brush::ALL {
                // The erasers are among the tools; a kind is found only where the bar offers it.
                if brush.is_eraser() || brush.entry() != brush && !self.has_kinds(brush) {
                    continue;
                }
                let Some(core) = cores.iter().copied().find(|c| brush.is_for(*c)) else { continue };
                let name = tr(brush.name());
                let name_lower = name.to_lowercase();
                let english_lower = brush.name().to_lowercase();
                let core_name = tr(core.english_name());
                let core_lower = core_name.to_lowercase();
                let core_en = core.english_name().to_lowercase();
                let mut fields: Vec<&str> = vec![&name_lower, &english_lower, &core_lower, &core_en, &brush_tag_shown, "brush"];
                if brush.sprays() {
                    fields.push(&spray_tag_shown);
                    fields.push("spray");
                }
                if brush == Brush::OpenTrees {
                    // What they were called.
                    fields.push("open trees");
                }
                // What people look for that is not its name.
                fields.push(match brush {
                    Brush::Biome => "biome",
                    Brush::Ground => "grass earth dirt mud path trail road track bog swamp marsh mire stone",
                    Brush::Water => "stream river brook pool pond lake shallow deep ford",
                    Brush::Cliff => "rock crag mountain ridge",
                    Brush::Rocks => "stone boulder",
                    Brush::Forests => "tree wood forest",
                    Brush::Scatter => "asset symbol",
                    _ => "",
                });
                if matches_words(&fields, &words) {
                    top.push(
                        Match::of(&name_lower, &whole),
                        ResultItem {
                            group: Group::Tools,
                            title: name.to_owned(),
                            right: String::new(),
                            second: trf("Brush · {layer}", &[("layer", core_name)]),
                            action: Action::ToolBrush(brush),
                            preview: None,
                        },
                    );
                }
            }
            let total = top.total;
            let (items, more, called) = top.finish();
            if !items.is_empty() {
                let n = items.len();
                groups.push(GroupSection { group: Group::Tools, start: shown_count, items, more, called });
                shown_count += n;
                total_matches += total;
            }
        }

        // 2. Commands (registry commands + Close map; "All commands" always last when Commands shows)
        {
            let cap_other = MAX_PER_GROUP.saturating_sub(1);
            let mut top = TopMatches::new(cap_other);
            if map_open {
                let title = tr("Close map");
                let title_lower = title.to_lowercase();
                if matches_words(&[&title_lower, "close map", "file.close"], &words) {
                    top.push(
                        Match::of(&title_lower, &whole),
                        ResultItem {
                            group: Group::Commands,
                            title: title.to_owned(),
                            right: String::new(),
                            second: String::new(),
                            action: Action::CloseMap,
                            preview: None,
                        },
                    );
                }
            }
            let packages = [("file.packages", "Asset packages", "packs symbols papers looks download install add")];
            for (id, name, also) in packages.into_iter().chain(super::help::ENTRIES).filter(|(id, ..)| *id != "help.update" || self.may_update()) {
                let title = tr(name);
                let (title_lower, english_lower) = (title.to_lowercase(), name.to_lowercase());
                if matches_words(&[&title_lower, &english_lower, id, also], &words) {
                    let item = ResultItem {
                        group: Group::Commands,
                        title: title.to_owned(),
                        right: String::new(),
                        second: String::new(),
                        action: Action::Help(id),
                        preview: None,
                    };
                    top.push(Match::of(&title_lower, &whole), item);
                }
            }
            for spec in self.registry.all().copied() {
                if !map_open && spec.id != "map.new" {
                    continue;
                }
                let base_title = tr(spec.title);
                let title_lower = base_title.to_lowercase();
                let english_lower = spec.title.to_lowercase();
                let id_lower = spec.id.to_lowercase();
                if matches_words(&[&title_lower, &english_lower, &id_lower], &words) {
                    let title = self.command_title(&spec);
                    top.push(
                        Match::of(&title_lower, &whole),
                        ResultItem {
                            group: Group::Commands,
                            title,
                            right: String::new(),
                            second: String::new(),
                            action: Action::Command(spec.id),
                            preview: None,
                        },
                    );
                }
            }
            let all_title = tr("All commands");
            let all_lower = all_title.to_lowercase();
            let all_matches = matches_words(&[&all_lower, "all commands", "edit.commands"], &words);
            if top.total > 0 || all_matches {
                let other_total = top.total;
                let (mut items, more, called) = top.finish();
                let called = called.or((all_lower == whole).then_some(items.len()));
                items.push(ResultItem {
                    group: Group::Commands,
                    title: all_title.to_owned(),
                    right: String::new(),
                    second: String::new(),
                    action: Action::AllCommands,
                    preview: None,
                });
                let n = items.len();
                let group_total = other_total.saturating_add(1);
                groups.push(GroupSection { group: Group::Commands, start: shown_count, items, more, called });
                shown_count += n;
                total_matches += group_total;
            }
        }

        // 3. On this map (objects and layers, from the once-per-view index)
        if let Some(map) = map_opt {
            if search.map_index.as_ref().is_none_or(|idx| idx.view != view || idx.lang != lang) {
                search.map_index = Some(MapNameIndex::build(map, view, lang));
            }
            if let Some(idx) = &mut search.map_index {
                enum Hit {
                    Named(usize),
                    Layer(usize),
                }
                let mut top = TopMatches::new(MAX_PER_GROUP);
                for (i, named) in idx.named.iter().enumerate() {
                    let text = idx.text(named.start, named.len);
                    if text_matches_words(text, &words) {
                        let name = named.name.map_or("", |(start, len)| idx.text(start, len));
                        top.push(if name == whole { Match::Whole } else { Match::of(text, &whole) }, Hit::Named(i));
                    }
                }
                for (i, layer) in idx.layers.iter().enumerate() {
                    let text = idx.text(layer.start, layer.len);
                    if text_matches_words(text, &words) {
                        top.push(Match::of(text, &whole), Hit::Layer(i));
                    }
                }
                let total = top.total;
                let (hits, more, called) = top.finish();
                let one = |i: usize| idx.named.get(i).filter(|n| n.count == 1).map(|n| n.id);
                let found = hits.iter().filter_map(|h| if let Hit::Named(i) = h { one(*i) } else { None });
                let asked: BTreeSet<ObjectId> = found.filter(|id| !idx.cut.contains_key(id)).collect();
                let cut = self.cut_by_frame(&asked);
                idx.cut.extend(asked.into_iter().map(|id| (id, cut.contains(&id))));
                let mut items = Vec::with_capacity(hits.len());
                for hit in hits {
                    match hit {
                        Hit::Named(i) => {
                            let Some(obj) = idx.named.get(i) else { continue };
                            let title = object_label(map, obj.id, Some(obj.core));
                            let node_name = obj.node.and_then(|node| idx.nodes.get(node as usize)).map_or("", |n| n.name.as_str());
                            let second = object_second_line(obj.core, node_name, obj.flags | (u8::from(idx.cut.get(&obj.id) == Some(&true)) * FLAG_OUTSIDE));
                            if obj.count > 1 {
                                let ids = idx.objects.iter().filter(|(_, place)| *place as usize == i).map(|(id, _)| *id).collect();
                                items.push(ResultItem {
                                    group: Group::OnMap,
                                    // By its name alone: the number says that they are things of the map.
                                    title: map.object(obj.id).map_or_else(|| title.clone(), |o| crate::i18n::object_name(o)),
                                    right: message(&Message::plural("{n} on this map", "{n} on this map", u64::from(obj.count))),
                                    second,
                                    action: Action::Objects(ids, title),
                                    preview: None,
                                });
                                continue;
                            }
                            let preview_text = format!("{title} · {}", tr(obj.core.english_name()));
                            items.push(ResultItem {
                                group: Group::OnMap,
                                title,
                                right: String::new(),
                                second,
                                action: Action::Object(obj.id, obj.core),
                                preview: Some((obj.id, preview_text)),
                            });
                        }
                        Hit::Layer(i) => {
                            let Some(layer) = idx.layers.get(i) else { continue };
                            let core_name = tr(layer.core.english_name());
                            let (title, mut second, action) = match layer.kind {
                                LayerKind::Core => (core_name.to_owned(), tr("Main layer").to_owned(), Action::CoreLayer(layer.core)),
                                LayerKind::User { id, is_group } => {
                                    let name = map.layer(layer.core).and_then(|c| c.node(id).map(|n| crate::app::worked::layer_name(c, n))).unwrap_or_default();
                                    let desc =
                                        if is_group { trf("Group in {core}", &[("core", core_name)]) } else { trf("Layer in {core}", &[("core", core_name)]) };
                                    (name, desc, Action::UserLayer(id, layer.core))
                                }
                            };
                            append_state_flags(&mut second, layer.flags);
                            items.push(ResultItem { group: Group::OnMap, title, right: String::new(), second, action, preview: None });
                        }
                    }
                }
                if !items.is_empty() {
                    let n = items.len();
                    groups.push(GroupSection { group: Group::OnMap, start: shown_count, items, more, called });
                    shown_count += n;
                    total_matches += total;
                }
            }
        }

        // 4. Library (symbols)
        if let Some(mode) = mode {
            // What the Symbols sheet offers.
            let offered = self.offered_packs();
            let lib_key = LibraryKey::of(mode, &offered, lang);
            if search.library_index.as_ref().is_none_or(|idx| idx.key != lib_key) {
                search.library_index = Some(LibraryIndex::build(lib_key, &offered));
            }
            let mut top = TopMatches::new(MAX_PER_GROUP);
            if let Some(lib) = &search.library_index {
                for slot in &lib.slots {
                    let fields: Vec<&str> = slot.fields_lower.iter().map(String::as_str).collect();
                    if matches_words(&fields, &words) {
                        top.push(
                            Match::of(&slot.label_lower, &whole),
                            ResultItem {
                                group: Group::Library,
                                title: slot.entry.label.clone(),
                                right: String::new(),
                                second: match &slot.entry.of {
                                    Some(of) => trf("From {name}", &[("name", of)]),
                                    None => slot.entry.group.title().to_owned(),
                                },
                                action: Action::Symbol(slot.entry.slot.clone()),
                                preview: None,
                            },
                        );
                    }
                }
            }
            let total = top.total;
            let (items, more, called) = top.finish();
            if !items.is_empty() {
                let n = items.len();
                groups.push(GroupSection { group: Group::Library, start: shown_count, items, more, called });
                shown_count += n;
                total_matches += total;
            }
        }

        search.results = SearchResults { groups, shown_count, total_matches };
    }

    /// Executes the chosen search result action after closing the popup.
    fn execute_search_action(&mut self, action: Action) {
        // A name being typed when search opened is added first; refused, it stays and says why.
        if !self.end_label_draft() {
            return;
        }
        match action {
            Action::ToolSelect => self.choose_select(),
            Action::ToolPan => self.choose_pan(),
            Action::ToolEditPoints => self.enter_point_editing(),
            Action::ToolBrush(brush) => self.choose_brush(brush),
            Action::ToolEraser => self.take_eraser(),
            Action::ShowLayers => self.open_layers(),
            Action::ShowProperties => self.open_properties(),
            Action::ToolEraseBiomes => {
                self.set_wash(Brush::Biome, None);
                self.choose_brush(Brush::Biome);
            }
            Action::ToolOn(tabs, id) => {
                if !self.active_core().is_some_and(|core| tabs.contains(&core))
                    && let Some(tab) = tabs.iter().find_map(|core| self.tab_with(*core))
                {
                    self.enter_layer(tab, Focus::Canvas);
                }
                self.activate_tool(id);
            }
            Action::Bridge => {
                if let Some(tab) = self.tab_with(CoreKind::BattleFloors) {
                    self.enter_layer(tab, Focus::Canvas);
                }
                self.steps.area = Some(fantasymapcraft_doc::SurfaceKind::Planks);
                self.activate_tool("surface.draw");
                self.say(tr("Area on Floors, of planks: drag from bank to bank for a bridge. Escape cancels."));
            }
            Action::Object(id, core) => self.go_to_object(id, core),
            Action::Objects(ids, name) => {
                self.focus = Some(Focus::Canvas);
                self.show_told(&name, &ids);
            }
            Action::CoreLayer(core) => {
                if let Some(i) = self.tab_with(core) {
                    self.enter_layer(i, Focus::Canvas);
                }
            }
            Action::UserLayer(layer_id, core) => {
                let name = self.session.view().0.and_then(|m| m.layer(core)).and_then(|c| c.node(layer_id).map(|n| crate::app::worked::layer_name(c, n)));
                if let Some(i) = self.tab_with(core) {
                    self.enter_layer(i, Focus::Canvas);
                }
                self.layers.current = Some(RowKey::Node(layer_id));
                let worked = self.work_in(core, layer_id).map(|said| format!(" {said}")).unwrap_or_default();
                if let Some(name) = name {
                    self.say(trf("Entered {layer} in {core}.", &[("layer", &name), ("core", tr(core.english_name()))]) + &worked);
                }
            }
            Action::Command(id) => self.start_command(id),
            Action::CloseMap => self.command("file.close"),
            Action::Help(id) => self.command(id),
            Action::AllCommands => self.open_sheet(Sheet::Commands),
            Action::Symbol(slot) => {
                if self.mixing() {
                    self.toggle_fill_slot(slot);
                } else {
                    self.arm_symbol(slot);
                }
            }
        }
    }

    /// Those of `ids` that the map's frame cuts away whole (`tools::interact::select::cut_away`).
    fn cut_by_frame(&self, ids: &BTreeSet<ObjectId>) -> BTreeSet<ObjectId> {
        let Some(map) = self.session.view().0.filter(|m| fantasymapcraft_derive::map_end(m).is_some()) else { return BTreeSet::new() };
        // What finishes the map is not cut by its frame.
        let finish = map.layers().iter().filter(|c| matches!(c.kind, CoreKind::WorldFinish | CoreKind::CityFinish));
        let finish: BTreeSet<ObjectId> = finish.flat_map(|c| &c.nodes).flat_map(|n| n.objects()).copied().collect();
        let (mut cut, mut asked) = (BTreeSet::new(), BTreeSet::new());
        for &id in ids.difference(&finish) {
            match self.canvas.select.cut_away(id) {
                Some(true) => drop(cut.insert(id)),
                Some(false) => {}
                None => drop(asked.insert(id)),
            }
        }
        if !asked.is_empty()
            && let Ok(inputs) = fantasymapcraft_tools::interact::select::Inputs::of_session(&self.session)
        {
            let cancel = fantasymapcraft_derive::CancelToken::new();
            let mut work =
                fantasymapcraft_derive::Work::new(fantasymapcraft_tools::interact::select::allowance(), &cancel, &fantasymapcraft_derive::NoProgress);
            cut.extend(fantasymapcraft_tools::interact::select::cut_away(&inputs, &asked, &mut Extents::default(), &mut work));
        }
        cut
    }

    /// Selects `id` and brings it into view, wherever it is.
    pub(super) fn show_object(&mut self, id: ObjectId) {
        let core = self.session.view().0.and_then(|m| m.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).map(|c| c.kind));
        match core {
            Some(core) => self.go_to_object(id, core),
            None => self.say_gone(),
        }
    }

    /// What was to be shown was deleted since it was named.
    fn say_gone(&mut self) {
        self.focus = Some(Focus::Canvas);
        self.say(tr("It is no longer on the map."));
    }

    /// Where the letters of `id` in the layer `core` are drawn, if it is a name with any: wherever the view is, without what else is drawn
    /// of it (its pointer line).
    fn letters_of(&self, id: ObjectId, core: CoreKind) -> Option<fantasymapcraft_tools::interact::select::Letters> {
        use fantasymapcraft_tools::interact::select::{Inputs, allowance, letters_of};
        let map = self.session.view().0?;
        matches!(map.object(id)?.payload(), fantasymapcraft_doc::Payload::Label(_)).then_some(())?;
        let node = map.layer(core)?.nodes.iter().find(|n| n.objects().contains(&id))?.id;
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let mut work = fantasymapcraft_derive::Work::new(allowance(), &cancel, &fantasymapcraft_derive::NoProgress);
        letters_of(&Inputs::of_session(&self.session).ok()?, [(core, node, id)], &mut work).remove(&id)
    }

    /// Centres the canvas on `id` (zooming only when the object would be under ~40 points or
    /// larger than the canvas), and selects it when unlocked and visible (entering its layer when
    /// "Switch layer when I select something" is on).
    fn go_to_object(&mut self, id: ObjectId, core: CoreKind) {
        let Some(map) = self.session.view().0.cloned() else { return };
        let Some(object) = map.object(id) else { return self.say_gone() };

        // Centre (and conditionally zoom) on the object's bounds or anchor.
        let letters = self.letters_of(id, core).map(|l| l.bounds);
        let bounds: Option<GridRect> = letters.or_else(|| self.canvas.select.object_bounds(id)).or_else(|| {
            let mut ext = Extents::default();
            ext.extent(object).or_else(|| anchor(&map, object, &mut ext).map(|p| GridRect::new(p, p)))
        });
        if let Some(rect) = bounds {
            let (lo, hi) = (rect.min().to_mu(), rect.max().to_mu());
            let centre = [(lo.0.0 + hi.0.0) * 0.5, (lo.1.0 + hi.1.0) * 0.5];
            let w_mu = (hi.0.0 - lo.0.0).abs();
            let h_mu = (hi.1.0 - lo.1.0).abs();
            let screen = self.canvas.screen_rect();
            let scale = focus_scale(w_mu, h_mu, f64::from(screen.width()), f64::from(screen.height()), self.canvas.view_scale());
            self.canvas.look_at(Some((centre, scale)));
            self.canvas.cursor = centre;
        }

        let named = object_label(&map, id, Some(core));
        let place = map.layer(core).and_then(|c| c.nodes.iter().find(|n| n.objects().contains(&id)).map(|n| (c, n)));
        let locked = object.locked()
            || fill_owner(&map, object).and_then(|f| map.object(f)).is_some_and(|f| f.locked())
            || place.is_some_and(|(c, n)| c.is_locked(n.id));
        let hidden = place.is_some_and(|(c, n)| !layer_shown(c, n)) || fill_hidden(&map, object);
        if locked {
            self.focus = Some(Focus::Canvas);
            return self.say(trf("{name} is locked, so it is not selected.", &[("name", &named)]));
        }
        if hidden {
            self.focus = Some(Focus::Canvas);
            return self.say(trf("{name} is hidden, so it is not selected.", &[("name", &named)]));
        }
        if self.cut_by_frame(&BTreeSet::from([id])).contains(&id) {
            self.focus = Some(Focus::Canvas);
            return self.say(trf("{name} lies outside the frame, where only the paper is seen, so it is not selected.", &[("name", &named)]));
        }

        // Put away non-Select tools so selection outlines and actions work immediately.
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.leave_sheet_tool();
        self.canvas.pan = false;
        // A Battle map's plan is its rooms.
        let rooms: Vec<u64> = match object.payload() {
            fantasymapcraft_doc::Payload::WallPlan(plan) => plan.rooms.iter().map(|r| r.id).collect(),
            _ => Vec::new(),
        };
        if rooms.is_empty() {
            self.canvas.select.replace(&map, &[id]);
        } else {
            self.canvas.select.select_rooms(&map, &rooms, &[]);
        }
        self.canvas.points.undismiss();
        let named = if rooms.is_empty() { named } else { crate::canvas::rooms::rooms_label(&map, &rooms) };
        let mut said = trf("Selected {name}.", &[("name", &named)]);
        if self.layers.switch_on_select
            && let Some(i) = self.tab_with(core)
            && i != self.layer
        {
            self.enter_layer_for_selection(i, Focus::Canvas);
            if let Some(entered) = self.said() {
                said = format!("{said} {entered}");
            }
        }
        self.focus = Some(Focus::Canvas);
        self.say(said);
    }

    /// Draws the floating Ctrl K command search popup while open.
    pub(crate) fn search_ui(&mut self, ctx: &Context) {
        let Some(mut search) = self.search.take() else { return };
        if self.session.map().is_none() || self.screen_shown() || self.prompt.is_some() {
            self.canvas.select.set_preview(None);
            return;
        }

        let enter = !search.entered;
        if enter {
            search.return_to = Some(search.return_to.unwrap_or_else(|| ctx.memory(|m| m.focused())));
            search.entered = true;
        }

        // Ensure results are current before reading navigation keys so Enter/Up/Down/Tab act on
        // the up-to-date list.
        self.refresh_search_results(ctx, &mut search);

        // Consume navigation and confirmation keys before TextEdit runs, keeping real egui focus
        // on the search field, but for those of an input method ([`Editor::search_pre_frame`]).
        let (enter_key, up_key, down_key, shift_tab, tab_key) = ctx.input_mut(|i| {
            if search.keys_theirs {
                return (false, false, false, false, false);
            }
            let enter_k = i.consume_key(Modifiers::NONE, Key::Enter);
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            let stab = i.consume_key(Modifiers::SHIFT, Key::Tab);
            let tab = i.consume_key(Modifiers::NONE, Key::Tab);
            (enter_k, up, down, stab, tab)
        });
        let moved_nav = up_key || down_key || shift_tab || tab_key;
        if moved_nav {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }

        let mut group_jumped = false;
        let shown_count = search.results.shown_count;
        if shown_count > 0 {
            if search.current >= shown_count {
                search.current = 0;
            }
            if down_key {
                search.current = (search.current + 1) % shown_count;
                search.scroll_to_current = true;
            } else if up_key {
                search.current = if search.current == 0 { shown_count - 1 } else { search.current - 1 };
                search.scroll_to_current = true;
            } else if (tab_key || shift_tab) && !search.results.groups.is_empty() {
                let ng = search.results.groups.len();
                let g = search.results.group_of(search.current).unwrap_or(0);
                let next_g = if shift_tab { (g + ng - 1) % ng } else { (g + 1) % ng };
                if let Some(section) = search.results.groups.get(next_g) {
                    search.current = section.start;
                    search.scroll_to_current = true;
                    group_jumped = true;
                }
            }
        } else {
            search.current = 0;
        }

        if moved_nav {
            search.lost = false;
        }
        if enter_key
            && !search.lost
            && let Some(item) = search.results.item(search.current)
        {
            let action = item.action.clone();
            self.canvas.select.set_preview(None);
            self.do_chosen(ctx, &search, action);
            return;
        }

        let t = Tokens::get(ctx);
        let viewport = ctx.viewport_rect();
        let width = POPUP_WIDTH.min((viewport.width() - 16.0).max(240.0));
        let anchor = self.search_anchor.unwrap_or_else(|| Rect::from_min_size(Pos2::new(viewport.center().x - width * 0.5, 40.0), Vec2::new(width, 0.0)));
        let pos = Pos2::new((anchor.right() - width).max(8.0), anchor.bottom() + 4.0);
        let max_list_h = (viewport.bottom() - pos.y - 96.0).clamp(160.0, 440.0);

        let field_id = search_field_id();
        let mut chosen: Option<Action> = None;
        let mut query_changed = false;
        let mut option_ids: Vec<Id> = Vec::with_capacity(shown_count);

        let area = egui::Area::new(Id::unique("command-search")).order(Order::Foreground).fixed_pos(pos).constrain(true).show(ctx, |ui| {
            egui::Frame::new().fill(t.raised).stroke(Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(10.0).show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(egui::accesskit::Role::Dialog);
                    n.set_label(tr("Search"));
                    n.set_description(tr("Search tools, map, commands and library; Escape closes."));
                });
                ui.set_width(width);

                let has_field_focus = ui.memory(|m| m.has_focus(field_id));
                let ring = if has_field_focus || enter { Stroke::new(2.0, t.marker) } else { Stroke::new(1.0, t.field_border) };
                let frame = egui::Frame::new().fill(t.field).stroke(ring).corner_radius(t.r()).inner_margin(egui::Margin::symmetric(8, 6));
                let field = crate::theme::add_field(
                    ui,
                    crate::theme::text_field(&mut search.query)
                        .id(field_id)
                        .frame(frame)
                        .hint_text(tr("Search tools, map, commands, library…"))
                        .desired_width(width),
                );
                if enter || moved_nav {
                    field.request_focus();
                }
                if enter || field.has_focus() || moved_nav {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(field_id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: true, escape: true });
                    });
                }
                query_changed = field.changed();
                if query_changed {
                    self.refresh_search_results(ctx, &mut search);
                    search.scroll_to_current = true;
                }
                ui.ctx().accesskit_node_builder(field.id, |n| {
                    n.set_label(tr("Search tools, map, commands and library"));
                    n.set_description(tr("Up and Down move through results, Tab moves to the next group, Enter chooses, Escape closes."));
                });

                ui.add_space(6.0);
                if search.results.shown_count == 0 {
                    let empty_msg = trf("Nothing matches “{query}”.", &[("query", search.query.trim())]);
                    ui.label(RichText::new(empty_msg).color(t.text_dim));
                } else {
                    egui::ScrollArea::vertical().max_height(max_list_h).auto_shrink([false, true]).show(ui, |ui| {
                        ui.scope_builder(UiBuilder::new().id_salt("command-search-results"), |ui| {
                            ui.ctx().accesskit_node_builder(ui.unique_id(), |b| {
                                b.set_role(egui::Role::ListBox);
                                b.set_label(tr("Search results"));
                            });
                            let total_shown = search.results.shown_count;
                            for (gi, section) in search.results.groups.iter().enumerate() {
                                if gi > 0 {
                                    ui.add_space(6.0);
                                }
                                ui.label(RichText::new(section.group.title()).strong().color(t.text_dim));
                                ui.add_space(2.0);
                                for (offset, item) in section.items.iter().enumerate() {
                                    let flat = section.start + offset;
                                    let is_current = flat == search.current;
                                    let oid = option_id(flat);
                                    option_ids.push(oid);
                                    let row_h = if item.second.is_empty() { 26.0 } else { 44.0 };
                                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
                                    let r = ui.interact(rect, oid, Sense::CLICK);
                                    let named = option_accessible_name(item);
                                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &named));
                                    ui.ctx().accesskit_node_builder(oid, |b| {
                                        b.set_selected(is_current);
                                        b.set_position_in_set(flat + 1);
                                        b.set_size_of_set(total_shown);
                                    });
                                    if is_current && search.scroll_to_current {
                                        search.scroll_to_current = false;
                                        r.scroll_to_me(None);
                                    }
                                    // Hovering paints a subtle tint without moving keyboard choice.
                                    let p = ui.painter();
                                    if is_current {
                                        p.rect_filled(rect, t.r(), t.accent);
                                        p.rect_stroke(rect.shrink(0.5), t.r(), Stroke::new(1.5, t.marker), StrokeKind::Inside);
                                        p.line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(3.0, t.on_accent));
                                    } else if r.hovered() {
                                        p.rect_filled(rect, t.r(), t.hover);
                                    }
                                    let primary_col = if is_current { t.on_accent } else { t.text };
                                    let dim_col = if is_current { t.on_accent } else { t.text_dim };

                                    let mut right_w = 0.0;
                                    if !item.right.is_empty() {
                                        let rg = egui::WidgetText::from(RichText::new(&item.right).color(dim_col)).into_galley(
                                            ui,
                                            Some(egui::TextWrapMode::Extend),
                                            f32::INFINITY,
                                            egui::TextStyle::Body,
                                        );
                                        right_w = rg.size().x + 12.0;
                                        let ry = if item.second.is_empty() { rect.center().y - rg.size().y * 0.5 } else { rect.top() + 5.0 };
                                        p.galley(Pos2::new(rect.right() - rg.size().x - 8.0, ry), rg, dim_col);
                                    }
                                    let title_w = (rect.width() - 16.0 - right_w).max(24.0);
                                    let title_text = if is_current {
                                        RichText::new(&item.title).color(primary_col).strong()
                                    } else {
                                        RichText::new(&item.title).color(primary_col)
                                    };
                                    let tg =
                                        egui::WidgetText::from(title_text).into_galley(ui, Some(egui::TextWrapMode::Truncate), title_w, egui::TextStyle::Body);
                                    let ty = if item.second.is_empty() { rect.center().y - tg.size().y * 0.5 } else { rect.top() + 3.0 };
                                    p.galley(Pos2::new(rect.left() + 8.0, ty), tg, primary_col);

                                    if !item.second.is_empty() {
                                        let sg = egui::WidgetText::from(RichText::new(&item.second).color(dim_col)).into_galley(
                                            ui,
                                            Some(egui::TextWrapMode::Truncate),
                                            (rect.width() - 16.0).max(24.0),
                                            egui::TextStyle::Body,
                                        );
                                        p.galley(Pos2::new(rect.left() + 8.0, rect.top() + 23.0), sg, dim_col);
                                    }
                                    if r.clicked() {
                                        chosen = Some(item.action.clone());
                                    }
                                }
                                if section.more > 0 {
                                    let more_text = trn("and {n} more: type more to narrow", "and {n} more: type more to narrow", section.more as u64);
                                    ui.label(RichText::new(more_text).color(t.text_dim));
                                }
                            }
                        });
                    });
                }

                ui.add_space(6.0);
                ui.label(RichText::new(tr("Up/Down move · Tab next group · Enter choose · Escape close")).color(t.text_dim));
            });
        });

        if let Some(action) = chosen {
            self.canvas.select.set_preview(None);
            self.do_chosen(ctx, &search, action);
            return;
        }

        // A pointer press outside both the popup and the Search button closes it and restores focus.
        let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
        let on_anchor = self.search_anchor.is_some_and(|r| pointer_pos.is_some_and(|p| r.contains(p)));
        let outside = ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer() && !on_anchor;
        let focus = ctx.memory(|m| m.focused());
        let left = !enter && !moved_nav && focus.is_some_and(|f| f != field_id && !option_ids.contains(&f));
        if outside || left {
            self.search = Some(search);
            self.close_search(ctx, outside);
            if !outside {
                // The keyboard went elsewhere, so a name being typed beneath ends as it would have.
                self.end_label_draft();
            }
            return;
        }

        // Update hover preview on the map when an unselected object is the current result.
        let preview = search.results.item(search.current).and_then(|item| item.preview.as_ref()).filter(|(id, _)| !self.canvas.select.contains(*id)).cloned();
        if self.canvas.select.set_preview(preview) {
            ctx.request_repaint();
        }

        // Live region announcements: result count + group heading when results change, and group
        // heading when stepping into another group.
        let cur_view = self.session.view().0.map(|_| self.session.view().1);
        let announce_key = (search.query.clone(), cur_view, search.results.total_matches);
        let cur_item = search.results.item(search.current);
        let cur_group = cur_item.map(|i| i.group);
        if search.announced_for.as_ref() != Some(&announce_key) {
            search.announced_for = Some(announce_key);
            search.last_group = cur_group;
            let text = match cur_item {
                None => trf("Nothing matches “{query}”.", &[("query", search.query.trim())]),
                Some(item) => {
                    let count = message(&Message::plural("{n} result", "{n} results", search.results.total_matches as u64));
                    trf("{count}. {group}: {title}.", &[("count", &count), ("group", item.group.title()), ("title", &item.title)])
                }
            };
            self.say(text);
        } else if (group_jumped || (moved_nav && cur_group != search.last_group))
            && let Some(item) = cur_item
        {
            search.last_group = cur_group;
            self.say(trf("{group}: {title}.", &[("group", item.group.title()), ("title", &item.title)]));
        }

        search.said = self.said.as_ref().map(|(s, _)| s.clone());
        self.search = Some(search);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_prefix_matching_ignores_case_order_and_splits_id_parts() {
        assert!(matches_words(&["set layer opacity", "layer.set_opacity"], &["op"]));
        assert!(matches_words(&["set layer opacity", "layer.set_opacity"], &["opacity", "set"]));
        assert!(matches_words(&["set layer opacity", "layer.set_opacity"], &["layer.set"]));
        assert!(!matches_words(&["set layer opacity", "layer.set_opacity"], &["pacity"]), "mid-word does not match");
        assert!(!matches_words(&["set layer opacity", "layer.set_opacity"], &["set", "missing"]));
        assert!(matches_words(&["terrain.range.left", "range left", "fills areas"], &["area", "left"]));
    }

    #[test]
    fn top_matches_puts_whole_prefix_first_and_caps_count() {
        let mut top = TopMatches::new(3);
        let names = ["old ironhold", "ironhold keep", "new ironhold", "ironhold", "west ironhold"];
        for (i, n) in names.iter().enumerate() {
            top.push(Match::of(n, "ironhold"), i);
        }
        let (winners, more, called) = top.finish();
        assert_eq!(winners, vec![3, 1, 0], "the one called just that, then prefix matches, then the rest in group order");
        assert_eq!((more, called), (2, Some(0)), "two more past the cap of 3");
    }

    #[test]
    fn focus_scale_zooms_only_below_40pt_or_over_canvas() {
        // 100 mu at scale 1.0 => 100 pt inside 800x600 canvas: unchanged.
        assert_eq!(focus_scale(100.0, 60.0, 800.0, 600.0, 1.0), 1.0);
        // 10 mu at scale 1.0 => 10 pt (< 40 pt): zooms in.
        let zoomed_in = focus_scale(10.0, 10.0, 800.0, 600.0, 1.0);
        assert!(zoomed_in > 1.0 && zoomed_in * 10.0 >= MIN_FOCUS_PT);
        // 1200 mu at scale 1.0 => 1200 pt (> 800 pt canvas): zooms out to fit.
        let zoomed_out = focus_scale(1200.0, 400.0, 800.0, 600.0, 1.0);
        assert!(zoomed_out < 1.0 && zoomed_out * 1200.0 <= 800.0);
        // Point-only (0x0) extent: keeps current zoom.
        assert_eq!(focus_scale(0.0, 0.0, 800.0, 600.0, 2.5), 2.5);
    }
}
