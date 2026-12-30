//! The Layers panel (R5 V3e; 03b §13, mockup 13; the V3 brief's C12): the map's layer tree, one
//! row per core layer, user layer, group and object, opened by "Layers ›" at the right end of the context bar.
//!
//! **Rows.** Core layers top first, each with its object count, eye and lock. Inside an expanded
//! core layer its user layers and groups, top first (a group whose only child is a user layer of its
//! own name shows as one row, D54's group made by `layer.group`), and inside an expanded user layer
//! its objects, top first: the first [`LISTED`], up to [`SELECTED_EXTRA`] selected tail rows,
//! then "and N more", saying where the rest are listed. A fill holding a selected symbol qualifies.
//! Each fill is one object row with its live symbols as expandable children, bounded the same way;
//! its symbol count says when more children are available through List objects with include_children.
//! A collapsed fill stays closed and says it holds the selection. A selection change scrolls its
//! listed object or owning fill into view once, without focus. Rows are cached per view, history,
//! expansion, language and selection generation; selection alone reuses the order index.
//! A click on an object row selects it, entering its layer while "Switch layer when I select
//! something" is on (D21, D159); a click on a core row enters that layer, and so does a click on a
//! layer or group of it; the triangle of a row only opens it, so the lit row and the layers' tab are of one layer.
//! A click on a layer makes it the one worked in there ([`crate::app::worked`]): its row says "working here" where the tab has several, and "used for Props" while another tab is open.
//!
//! **Keyboard** (03b §13, rule 21). The tree is one Tab stop, its current row (roving focus, as a
//! tree view does): Up and Down move egui's focus between rows, Home and End to the first and last,
//! Right opens a row or goes to its first child, Left closes it or goes to its parent; Enter or
//! Space acts as a click. The current row's eye and lock are the next Tab stops. F2 renames in
//! place (Enter keeps, Escape cancels), Ctrl Shift ↑ ↓ moves the row among its siblings
//! (`layer.reorder`), Delete removes the layer (`layer.remove`, its refusals said); the keymap
//! sends those to the tree while a row has the keyboard (`crate::keys`). While a row (or its
//! eye or lock) has the keyboard, the selection's own keys act on the map's selection as on the
//! canvas (#655): R, Shift R, + and − turn and resize the selected symbols and Alt+arrows nudge
//! them, read by the canvas on its one path, while the plain arrows stay the tree's and a text
//! field holding the keyboard (the rename) keeps its keys. A drag of a row onto a sibling's
//! upper or lower half moves it there, one command at the release, so one undo step.
//!
//! **Names** (rule 21). Each row is an AccessKit `TreeItem` named by its visible label, then what it
//! is, its count, and visible or hidden, locked or unlocked; expanded, selected (the current row; for
//! an object, whether it is in the selection) and its level are its states. Every change runs one
//! registered command (rule 14) and is said in the status line's live region.
//!
//! **The layer section and Group** (R5 V3f, row 16b; 03b Q6, Q7). Under the row actions, the
//! current layer or group row's section: its **opacity**, a slider and a typed percent sent as one
//! `layer.set_opacity` when the pointer or a held arrow key lets go (a drag is one undo step; a
//! typed value is sent at once), and, when it holds fills, the **adapt chip**: Adapts, Frozen or Mixed
//! for its fills and those of the layers in it, a switch (`scatter.adapt` on the layer) whose word
//! the row also shows and says. The context bar shows the opacity of the layer new content in the
//! active core layer goes into (`Editor::context_opacity`). Rows carry no opacity control, only
//! a percent below 100 in their spoken name (Q7). "Group" beside "+ Layer" is Ctrl G
//! (`app`'s `actions`).
//!
//! Not here: thumbnails (V3g) and the dimming toggle (V3h: no switch is shown until it works,
//! rule 15).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Color32, Id, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use fantasymapcraft_base::{MapId, ObjectId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::{CoreKind, CoreLayer, LayerId, LayerNode, Map, NodeKind, Payload};
use fantasymapcraft_tools::object::{ListOrder, fill_owner, is_tombstone};
use serde_json::{Value, json};

use crate::app::to_layer::To;
use crate::app::worked::layer_name;
use crate::app::{Editor, Focus, Sheet};
use crate::i18n::{tr, trf};
use crate::panels::form::{self, Folds};
use crate::panels::properties::SideHalf;
use crate::theme::Tokens;

/// The most objects listed under one user layer; the rest are counted.
pub const LISTED: usize = 200;
/// Extra selected rows after the ordinary prefix, in the same order.
const SELECTED_EXTRA: usize = 20;
/// A row's height, in points.
const ROW: f32 = 24.0;
/// Each level's indent, in points.
const INDENT: f32 = 14.0;
/// The eye's and the lock's width.
const BUTTON: f32 = 24.0;
/// The widest the context bar's "Opacity of …" may be before it is cut short.
const BAR_LABEL: f32 = 180.0;
/// The opacity slider's width on a tight context bar.
pub(super) const TIGHT_RAIL: f32 = 40.0;

/// A row of the tree, the same every frame while what it shows is on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum RowKey {
    Core(CoreKind),
    /// A user layer or group.
    Node(LayerId),
    Object(ObjectId),
    /// A room, a wall that stands on its own, and a door or window of a Battle map's plan, by its id there.
    Room(u64),
    Wall(u64),
    Opening(u64),
    /// "And N more" under a user layer.
    More(LayerId),
}

/// The opacity the other layers are drawn at when dimmed, at first (design 03-editor §4).
const DIM_PERCENT: u8 = 45;
/// The dimming slider's range: never hidden, never as strong as the active layer.
const DIM_RANGE: std::ops::RangeInclusive<u8> = 10..=90;

/// The sheet's state, kept while the editor runs.
#[derive(Debug)]
pub(crate) struct Layers {
    /// "Switch layer when I select something" (D21): on, kept until the editor closes.
    pub(crate) switch_on_select: bool,
    /// "Dim other layers" (R5 V3h; D21: off), the opacity they are drawn at, and the value a
    /// dragged slider holds until it is let go; kept until the editor closes.
    pub(crate) dim: bool,
    pub(crate) dim_percent: u8,
    dim_held: Option<u8>,
    expanded: BTreeSet<RowKey>,
    /// The row that is the tree's Tab stop.
    pub(crate) current: Option<RowKey>,
    /// The core layer that was active when the current row was last brought to it.
    lit: Option<CoreKind>,
    /// A thing whose row was pressed and that cannot be selected, its core layer and the selection's generation then.
    refused: Option<(ObjectId, CoreKind, u64)>,
    /// The row that had the keyboard last frame: the keymap's F2, Delete and Ctrl Shift ↑ ↓ are
    /// the tree's then.
    focused: Option<RowKey>,
    /// The row being renamed, its typed text, and whether its field still has to take the keyboard.
    renaming: Option<(RowKey, String, bool)>,
    /// A row to give the keyboard to when it is drawn.
    focus_row: Option<RowKey>,
    /// The row being dragged, from one frame to the next.
    carried: Option<RowKey>,
    /// Escape ended the drag: until the pointer is up nothing is dragged.
    put_back: bool,
    /// What it does where it is, worked out once for each row it is over.
    landing: Option<(Over, Landing)>,
    /// Whether the layers of the tab one is in are to be scrolled to, all of them where they fit.
    show_tab: bool,
    /// How high those rows were last, all of them in sight: a thing made since, which has a row of its own, puts none of them out of it.
    tab_seen: Option<f32>,
    /// Display ordering, invalidated by a new view or retained history length.
    ordered: OrderCache,
    /// Row construction follows view, history, expansion and selection, never idle frames.
    rows: Option<RowCache>,
    /// Selection last handled by the sheet; scrolling never requests focus.
    scrolled: Option<(u64, Arc<BTreeSet<ObjectId>>)>,
    /// Each user layer's live counts and fills, for the view they were counted in.
    counted: Option<(ViewId, Arc<Counts>, Arc<Fills>)>,
    /// An opacity being dragged or stepped by keys and not sent yet.
    opacity: Option<Held>,
    /// A control whose gesture began on another layer than it shows now: what it reports is
    /// ignored until the pointer or key lets go.
    void: Option<Control>,
}

#[derive(Debug)]
struct RowCache {
    view: ViewId,
    history: usize,
    selection: u64,
    language: craft_i18n::Lang,
    worked: BTreeSet<LayerId>,
    tab: Option<CoreKind>,
    expanded: BTreeSet<RowKey>,
    rows: Arc<Vec<Row>>,
    selected: Arc<BTreeSet<ObjectId>>,
    holds: Arc<BTreeSet<ObjectId>>,
}

type Orders = BTreeMap<LayerId, Vec<ObjectId>>;

#[derive(Debug, Default)]
struct OrderCache {
    value: Option<(ViewId, usize, Orders)>,
}
impl OrderCache {
    fn get(&mut self, view: ViewId, history_len: usize, build: impl FnOnce() -> Orders) -> &Orders {
        if self.value.as_ref().is_none_or(|(v, len, _)| *v != view || *len != history_len) {
            self.value = None;
        }
        &self.value.get_or_insert_with(|| (view, history_len, build())).2
    }
}

/// Which opacity control: the layer section's or the context bar's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Section,
    Bar,
}

/// An opacity held by a control until its gesture ends.
#[derive(Clone, Copy, Debug)]
struct Held {
    map: MapId,
    layer: LayerId,
    value: u8,
    by: Control,
    /// The frame that control last drew it: a held value its control stopped drawing (the sheet
    /// closed, the panels hidden) is dropped, never sent later.
    frame: u64,
}

/// Each user layer's objects by its id, counting each fill and its symbols once, with
/// tombstones left out: the count the tree and the tab strip both show.
pub(crate) type Counts = BTreeMap<LayerId, usize>;

/// Each user layer's fill areas that adapt and that are frozen, by its id.
type Fills = BTreeMap<LayerId, (usize, usize)>;

/// `map`'s [`Counts`] and [`Fills`], in one walk.
fn live_counts(map: &Map) -> (Counts, Fills) {
    let (mut out, mut fills) = (Counts::new(), Fills::new());
    for core in map.layers() {
        for node in &core.nodes {
            let objects = || node.objects().iter().filter_map(|id| map.object(*id));
            // Of a Battle map's plan its rooms and the walls that stand on their own: what one counts. Its doors are the Openings'.
            let each = |o: &Arc<fantasymapcraft_doc::Object>| match o.payload() {
                Payload::WallPlan(p) => p.rooms.len() + p.walls.iter().filter(|w| w.free).count(),
                _ => 1,
            };
            out.insert(node.id, objects().filter(|o| !is_tombstone(o) && fill_owner(map, o).is_none()).map(each).sum());
            let mut f = (0, 0);
            for o in objects() {
                if let Payload::FillArea(a) = o.payload() {
                    if a.adapts { f.0 += 1 } else { f.1 += 1 }
                }
            }
            if f != (0, 0) {
                fills.insert(node.id, f);
            }
        }
    }
    (out, fills)
}

/// What a layer's fills do when what they keep to or off changes (D110, Q6): the chip's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Adapt {
    Adapts,
    Frozen,
    Mixed,
}

impl Adapt {
    /// From how many fills adapt and how many are frozen; `None` with no fill.
    fn of((on, off): (usize, usize)) -> Option<Adapt> {
        match (on > 0, off > 0) {
            (true, false) => Some(Adapt::Adapts),
            (false, true) => Some(Adapt::Frozen),
            (true, true) => Some(Adapt::Mixed),
            (false, false) => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Adapt::Adapts => tr("Adapts"),
            Adapt::Frozen => tr("Frozen"),
            Adapt::Mixed => tr("Mixed"),
        }
    }

    /// As a row's name says it, with what it is about.
    fn spoken(self) -> &'static str {
        match self {
            Adapt::Adapts => tr("fills adapt"),
            Adapt::Frozen => tr("fills frozen"),
            Adapt::Mixed => tr("fills mixed"),
        }
    }
}

impl Layers {
    /// The thing chosen last that could not be selected, and its core layer, while nothing was selected since: the selection's
    /// `generation` is as it was.
    pub(super) fn refused(&self, generation: u64) -> Option<(ObjectId, CoreKind)> {
        self.refused.filter(|(.., of)| *of == generation).map(|(id, core, _)| (id, core))
    }
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            switch_on_select: true,
            dim: false,
            dim_percent: DIM_PERCENT,
            dim_held: None,
            expanded: BTreeSet::new(),
            current: None,
            lit: None,
            refused: None,
            focused: None,
            renaming: None,
            focus_row: None,
            carried: None,
            put_back: false,
            landing: None,
            show_tab: false,
            tab_seen: None,
            ordered: OrderCache::default(),
            rows: None,
            scrolled: None,
            counted: None,
            opacity: None,
            void: None,
        }
    }
}

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Core,
    Layer,
    /// A group; `Some` when it shows as one row with its own same-named layer, whose objects it lists.
    Group(Option<LayerId>),
    Object,
    More,
}

/// One row as drawn this frame.
#[derive(Debug)]
struct Row {
    key: RowKey,
    kind: Kind,
    core: CoreKind,
    depth: usize,
    /// The row Left goes to.
    parent: Option<RowKey>,
    /// What the row shows: its name, then a dimmer word or count.
    label: String,
    meta: String,
    /// Its accessible name: the label, then what it is and its states.
    name: String,
    expandable: bool,
    /// The eye's and the lock's states, where the row has them.
    visible: Option<bool>,
    locked: Option<bool>,
    /// What it is in is hidden, or locked, whatever it says of itself.
    within: Within,
}

/// What a row has from the rows it is in: the names of those that hide it and that lock it.
#[derive(Clone, Debug, Default)]
struct Within {
    hidden: Option<String>,
    locked: Option<String>,
}

impl Within {
    /// What the content of a row called `name` has, itself hidden or locked as given, in what has this.
    fn inside(&self, name: &str, (hidden, locked): (bool, bool)) -> Within {
        let by = |outer: &Option<String>, own: bool| outer.clone().or_else(|| own.then(|| name.to_owned()));
        Within { hidden: by(&self.hidden, hidden), locked: by(&self.locked, locked) }
    }
}

/// What is on core layer `core`, whose layers hold `live`: how many things, and what they are in words. A Battle map's rooms count on
/// Floors as well as on Walls, wherever the plan they are in lies; its doors and windows on Openings, and Walls says how many it has.
pub(super) fn on_layer(map: &Map, core: CoreKind, live: usize) -> (usize, String) {
    let (rooms, walls, openings) =
        fantasymapcraft_tools::rooms::plan_of(map).map_or((0, 0, 0), |p| (p.rooms.len(), p.walls.iter().filter(|w| w.free).count(), p.openings.len()));
    let (rooms, walls, openings, others) = match core {
        CoreKind::BattleFloors => (rooms, 0, 0, live),
        CoreKind::BattleWalls => (rooms, walls, 0, live.saturating_sub(rooms + walls)),
        CoreKind::BattleOpenings => (0, 0, openings, live),
        CoreKind::BattleGrid => return (live, super::map_cells(map)),
        _ => return (live, objects_text(live)),
    };
    let n = rooms + walls + openings + others;
    let said = |one, many, n: usize| (n > 0).then(|| crate::i18n::message(&fantasymapcraft_base::Message::plural(one, many, n as u64)));
    let each = [
        said("{n} room", "{n} rooms", rooms),
        said("{n} wall on its own", "{n} walls on their own", walls),
        said("{n} door or window", "{n} doors and windows", openings),
        (others > 0).then(|| objects_text(others)),
    ];
    let words: Vec<String> = each.into_iter().flatten().collect();
    let words = if words.is_empty() { objects_text(0) } else { words.join(", ") };
    let doors = fantasymapcraft_tools::rooms::plan_of(map).filter(|_| core == CoreKind::BattleWalls).map_or(0, |p| p.openings.len());
    let with = said("with {n} door or window", "with {n} doors and windows", doors);
    (n, with.map_or_else(|| words.clone(), |with| format!("{words}, {with}")))
}

/// "1 object", "3 objects".
pub(super) fn objects_text(n: usize) -> String {
    if n == 1 { tr("1 object").to_owned() } else { trf("{n} objects", &[("n", &crate::i18n::integer(n as u64))]) }
}

fn words(visible: bool, locked: bool) -> (&'static str, &'static str) {
    (if visible { tr("visible") } else { tr("hidden") }, if locked { tr("locked") } else { tr("unlocked") })
}

/// `node` and every node inside it (a parent comes before its children in the flat list, so one
/// pass finds them all).
fn subtree(core: &CoreLayer, node: LayerId) -> BTreeSet<LayerId> {
    let mut inside = BTreeSet::new();
    for x in &core.nodes {
        if x.id == node || x.parent.is_some_and(|p| inside.contains(&p)) {
            inside.insert(x.id);
        }
    }
    inside
}

/// The objects in the layers of `inside` (a node's [`subtree`]).
fn count(inside: &BTreeSet<LayerId>, live: &Counts) -> usize {
    inside.iter().filter_map(|id| live.get(id)).sum()
}

/// What the fills in the layers of `inside` (a node's [`subtree`]) do; `None` with no fill.
fn adapt_of(inside: &BTreeSet<LayerId>, fills: &Fills) -> Option<Adapt> {
    Adapt::of(inside.iter().filter_map(|id| fills.get(id)).fold((0, 0), |a, f| (a.0 + f.0, a.1 + f.1)))
}

/// The child of group `group` that it shows as one row with: its only child, a user layer of its name.
fn merged(core: &CoreLayer, group: &LayerNode) -> Option<LayerId> {
    let mut kids = core.nodes.iter().filter(|n| n.parent == Some(group.id));
    match (kids.next(), kids.next()) {
        (Some(only), None) if matches!(only.kind, NodeKind::Layer { .. }) && only.name == group.name => Some(only.id),
        _ => None,
    }
}

/// Builds the tree's rows, top first, as `expanded` opens them.
struct Rows<'a> {
    map: &'a Map,
    ordered: &'a BTreeMap<LayerId, Vec<ObjectId>>,
    expanded: &'a BTreeSet<RowKey>,
    live: &'a Counts,
    fills: &'a Fills,
    selected: &'a BTreeSet<ObjectId>,
    holds: &'a BTreeSet<ObjectId>,
    /// The layers one works in, of the tabs that have several.
    worked: &'a BTreeSet<LayerId>,
    /// The tab one is in.
    tab: Option<CoreKind>,
    out: Vec<Row>,
}

/// The tree's rows for `map`.
fn rows(
    ordered: &BTreeMap<LayerId, Vec<ObjectId>>,
    map: &Map,
    expanded: &BTreeSet<RowKey>,
    live: &Counts,
    fills: &Fills,
    selection: (&BTreeSet<ObjectId>, &BTreeSet<ObjectId>),
    (worked, tab): (&BTreeSet<LayerId>, Option<CoreKind>),
) -> Vec<Row> {
    let (selected, holds) = selection;
    let mut b = Rows { map, ordered, expanded, live, fills, selected, holds, worked, tab, out: Vec::new() };
    for kind in map.kind().core_kinds().iter().rev() {
        // One the map does not have yet is there as its tab is: empty.
        let Some(core) = map.layer(*kind) else {
            let (name, (v, l)) = (tr(kind.english_name()), words(true, false));
            b.out.push(Row {
                key: RowKey::Core(*kind),
                kind: Kind::Core,
                core: *kind,
                depth: 0,
                parent: None,
                label: name.to_owned(),
                meta: 0.to_string(),
                name: trf(
                    "{name}, main layer, {objects}, {visible}, {locked}",
                    &[("name", name), ("objects", &objects_text(0)), ("visible", v), ("locked", l)],
                ),
                expandable: false,
                visible: Some(true),
                locked: Some(false),
                within: Within::default(),
            });
            continue;
        };
        let (n, holds) = on_layer(map, core.kind, core.nodes.iter().filter_map(|n| live.get(&n.id)).sum());
        let name = tr(core.kind.english_name());
        let (v, l) = words(core.visible, core.locked);
        let n_text = if core.kind == CoreKind::BattleGrid { holds.clone() } else { crate::i18n::integer(n as u64) };
        let key = RowKey::Core(core.kind);
        b.out.push(Row {
            key,
            kind: Kind::Core,
            core: core.kind,
            depth: 0,
            parent: None,
            label: name.to_owned(),
            meta: n_text.clone(),
            name: trf("{name}, main layer, {objects}, {visible}, {locked}", &[("name", name), ("objects", &holds), ("visible", v), ("locked", l)]),
            expandable: true,
            visible: Some(core.visible),
            locked: Some(core.locked),
            within: Within::default(),
        });
        if expanded.contains(&key) {
            b.children(core, None, 1, key, &Within::default().inside(name, (!core.visible, core.locked)));
        }
    }
    b.out
}

impl Rows<'_> {
    /// The rows of the nodes whose parent is `parent`, top first, and what each opens.
    fn children(&mut self, core: &CoreLayer, parent: Option<LayerId>, depth: usize, up: RowKey, within: &Within) {
        for node in core.nodes.iter().rev().filter(|n| n.parent == parent) {
            let key = RowKey::Node(node.id);
            let (v, l) = words(node.visible && within.hidden.is_none(), node.locked || within.locked.is_some());
            let inner = within.inside(&node.name, (!node.visible || node.opacity == 0, node.locked));
            let inside = subtree(core, node.id);
            let count = count(&inside, self.live);
            let has = |id: LayerId| self.live.get(&id).is_some_and(|n| *n > 0);
            let (mut n, mut objects) = (crate::i18n::integer(count as u64), objects_text(count));
            // The adapt chip's word on the row and in its name (Q6); an opacity below full only in
            // its name (Q7).
            if let Some(a) = adapt_of(&inside, self.fills) {
                n = format!("{n} · {}", a.word());
                objects = format!("{objects}, {}", a.spoken());
            }
            if node.opacity < FULL_OPACITY {
                objects = format!("{objects}, {}", trf("{n} % opacity", &[("n", &node.opacity.to_string())]));
            }
            let shown = layer_name(core, node);
            // On another tab than the one that is open nobody works now: what is made there goes there.
            let used = if crate::app::tab_of(core.kind) == self.tab {
                tr("working here").to_owned()
            } else {
                trf("used for {tab}", &[("tab", tr(core.kind.english_name()))])
            };
            let args = [("name", shown.as_str()), ("used", used.as_str()), ("objects", objects.as_str()), ("visible", v), ("locked", l)];
            let (kind, meta, name, expandable) = match &node.kind {
                NodeKind::Group => {
                    let one = merged(core, node);
                    let open = match one {
                        Some(l) => has(l),
                        None => core.nodes.iter().any(|c| c.parent == Some(node.id)),
                    };
                    if one.is_some_and(|l| self.worked.contains(&l)) {
                        let name = trf("{name}, group, {used}, {objects}, {visible}, {locked}", &args);
                        (Kind::Group(one), trf("group, {used} · {n}", &[("used", &used), ("n", &n)]), name, open)
                    } else {
                        (Kind::Group(one), trf("group · {n}", &[("n", &n)]), trf("{name}, group, {objects}, {visible}, {locked}", &args), open)
                    }
                }
                NodeKind::Layer { .. } if self.worked.contains(&node.id) => {
                    (Kind::Layer, format!("{used} · {n}"), trf("{name}, layer, {used}, {objects}, {visible}, {locked}", &args), has(node.id))
                }
                NodeKind::Layer { .. } => (Kind::Layer, n.clone(), trf("{name}, layer, {objects}, {visible}, {locked}", &args), has(node.id)),
            };
            self.out.push(Row {
                key,
                kind,
                core: core.kind,
                depth,
                parent: Some(up),
                label: shown,
                meta,
                name,
                expandable,
                visible: Some(node.visible),
                locked: Some(node.locked),
                within: within.clone(),
            });
            if !self.expanded.contains(&key) {
                continue;
            }
            match kind {
                Kind::Group(None) => self.children(core, Some(node.id), depth + 1, key, &inner),
                Kind::Group(Some(layer)) => {
                    if let Some(layer) = core.node(layer) {
                        let inner = inner.inside(&layer.name, (!layer.visible || layer.opacity == 0, layer.locked));
                        self.objects(core, layer, depth + 1, key, &inner);
                    }
                }
                _ => self.objects(core, node, depth + 1, key, &inner),
            }
        }
    }

    /// The rows of a Battle map's plan: each room, and each wall that stands on its own, with the doors and windows in it; at most
    /// [`LISTED`]. How many are left out.
    fn plan(&mut self, core: CoreKind, plan: &fantasymapcraft_doc::WallPlan, depth: usize, up: RowKey, within: &Within) -> usize {
        let view = fantasymapcraft_tools::rooms::seen_of(plan);
        let state = if within.locked.is_some() { tr("locked") } else { tr("unlocked") };
        // Each opening under one of them: a door between two rooms under the lower id, as its name says.
        let mut inside: BTreeMap<RowKey, Vec<u64>> = BTreeMap::new();
        for o in &view.openings {
            let host = view.opening_place(o.id).map(|(room, wall)| room.map_or(RowKey::Wall(wall), |(room, _)| RowKey::Room(room)));
            inside.entry(host.unwrap_or(RowKey::Wall(o.wall))).or_default().push(o.id);
        }
        let rooms = plan.rooms.iter().map(|r| (RowKey::Room(r.id), crate::canvas::rooms::room_label_in(self.map, &view, r.id)));
        let walls = plan.walls.iter().filter(|w| w.free).map(|w| (RowKey::Wall(w.id), crate::canvas::rooms::wall_label(self.map, w.id)));
        let row = |key, depth, parent, label: String, meta: String, expandable| {
            let name = trf("{label}, {locked}", &[("label", &label), ("locked", state)]);
            let name = if within.hidden.is_some() { format!("{name}, {}", tr("hidden")) } else { name };
            let name = if meta.is_empty() { name } else { format!("{name}, {meta}") };
            let within = within.clone();
            Row { key, kind: Kind::Object, core, depth, parent: Some(parent), label, meta, name, expandable, visible: None, locked: None, within }
        };
        let mut left = 0;
        for (i, (key, label)) in rooms.chain(walls).enumerate() {
            let doors = inside.get(&key).map(Vec::as_slice).unwrap_or_default();
            if i >= LISTED {
                left += 1;
                continue;
            }
            let plural = fantasymapcraft_base::Message::plural("{n} door or window", "{n} doors and windows", doors.len() as u64);
            let meta = if doors.is_empty() { String::new() } else { crate::i18n::message(&plural) };
            self.out.push(row(key, depth, up, label, meta, !doors.is_empty()));
            if self.expanded.contains(&key) {
                for &door in doors {
                    let label = crate::canvas::select::opening_label_in(&view, door);
                    self.out.push(row(RowKey::Opening(door), depth + 1, key, label, String::new(), false));
                }
            }
        }
        left
    }

    /// The object rows of user layer `node`, top first: the first [`LISTED`], then how many more.
    fn objects(&mut self, core: &CoreLayer, node: &LayerNode, depth: usize, up: RowKey, within: &Within) {
        let (mut listed, mut more, mut extra) = (0usize, 0usize, 0usize);
        let ordered = self.ordered.get(&node.id).map(Vec::as_slice).unwrap_or_default();
        let top: Vec<_> = ordered.iter().copied().filter(|id| self.map.object(*id).is_some_and(|o| fill_owner(self.map, o).is_none())).collect();
        let mut children: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
        for &id in ordered {
            if let Some(fill) = self.map.object(id).filter(|o| !is_tombstone(o)).and_then(|o| fill_owner(self.map, o)) {
                children.entry(fill).or_default().push(id);
            }
        }
        for id in top {
            // A tombstone stands for a deleted symbol of a fill: not an object to the user.
            let Some(object) = self.map.object(id).filter(|o| !is_tombstone(o)) else { continue };
            if listed >= LISTED {
                if extra == SELECTED_EXTRA || !(self.selected.contains(&id) || self.holds.contains(&id)) {
                    more += 1;
                    continue;
                }
                extra += 1;
            }
            listed += 1;
            // A plan is its rooms and walls.
            if let Payload::WallPlan(plan) = object.payload() {
                more += self.plan(core.kind, plan, depth, up, &within.inside(object.name(), (false, object.locked())));
                continue;
            }
            let label = crate::canvas::select::label(self.map, id, Some(core.kind));
            // Locked or hidden as the canvas has it: itself, or a layer, group or core layer it is in.
            let (own, hidden) = (object.locked(), !crate::canvas::select::shown(core, node) || matches!(object.payload(), Payload::FillArea(f) if f.hidden));
            let state = if own || core.is_locked(node.id) { tr("locked") } else { tr("unlocked") };
            let meta = children.get(&id).map_or_else(String::new, |c| {
                let n = c.iter().filter(|id| self.map.object(**id).is_some_and(|o| !is_tombstone(o))).count();
                if n > LISTED {
                    let extra = c.iter().skip(LISTED).filter(|id| self.selected.contains(id)).take(SELECTED_EXTRA).count();
                    let key = if extra == 0 { "{n} symbols; first {shown} shown" } else { "{n} symbols; {shown} shown" };
                    trf(key, &[("n", &crate::i18n::integer(n as u64)), ("shown", &crate::i18n::integer((LISTED + extra) as u64))])
                } else {
                    crate::i18n::message(&fantasymapcraft_base::Message::plural("{n} symbol", "{n} symbols", n as u64))
                }
            });
            self.out.push(Row {
                key: RowKey::Object(id),
                kind: Kind::Object,
                core: core.kind,
                depth,
                parent: Some(up),
                name: {
                    let name = if hidden {
                        trf("{label}, {locked}, hidden", &[("label", &label), ("locked", state)])
                    } else {
                        trf("{label}, {locked}", &[("label", &label), ("locked", state)])
                    };
                    let name = if meta.is_empty() { name } else { trf("{name}, {symbols}", &[("name", &name), ("symbols", &meta)]) };
                    if self.holds.contains(&id) { trf("{name}, holds a selected symbol", &[("name", &name)]) } else { name }
                },
                label,
                meta: meta.clone(),
                expandable: matches!(object.payload(), Payload::FillArea(_)) && children.get(&id).is_some_and(|c| !c.is_empty()),
                visible: match object.payload() {
                    Payload::FillArea(f) => Some(!f.hidden),
                    _ => None,
                },
                locked: Some(own),
                within: within.clone(),
            });
            let inner = within.inside(object.name(), (matches!(object.payload(), Payload::FillArea(f) if f.hidden), own));
            if self.expanded.contains(&RowKey::Object(id)) {
                let mut extra = 0;
                for (i, &child) in children.get(&id).into_iter().flatten().enumerate() {
                    if i >= LISTED {
                        if extra == SELECTED_EXTRA || !self.selected.contains(&child) {
                            continue;
                        }
                        extra += 1;
                    }
                    let Some(object) = self.map.object(child).filter(|o| !is_tombstone(o)) else { continue };
                    let label = crate::canvas::select::label(self.map, child, Some(core.kind));
                    let own = object.locked();
                    let state = if own || core.is_locked(node.id) || self.map.object(id).is_some_and(|o| o.locked()) { tr("locked") } else { tr("unlocked") };
                    self.out.push(Row {
                        key: RowKey::Object(child),
                        kind: Kind::Object,
                        core: core.kind,
                        depth: depth + 1,
                        parent: Some(RowKey::Object(id)),
                        name: if hidden {
                            trf("{label}, {locked}, hidden", &[("label", &label), ("locked", state)])
                        } else {
                            trf("{label}, {locked}", &[("label", &label), ("locked", state)])
                        },
                        label,
                        meta: String::new(),
                        expandable: false,
                        visible: None,
                        locked: Some(own),
                        within: inner.clone(),
                    });
                }
            }
        }
        if more > 0 {
            let label = trf("and {n} more", &[("n", &crate::i18n::integer(more as u64))]);
            // No search finds objects yet: List objects, in All commands, lists every one (rule 15).
            let name = trf("{more}: List objects, in All commands, lists them all", &[("more", &label)]);
            self.out.push(Row {
                key: RowKey::More(node.id),
                kind: Kind::More,
                core: core.kind,
                depth,
                parent: Some(up),
                label: name.clone(),
                meta: String::new(),
                name,
                expandable: false,
                visible: None,
                locked: None,
                within: Within::default(),
            });
        }
    }
}

/// The eye, drawn: an open eye, struck through when hidden (its shape says it, not its colour).
pub(super) fn eye(p: &egui::Painter, c: Pos2, on: bool, colour: Color32) {
    let s = Stroke::new(1.5, colour);
    p.add(egui::Shape::ellipse_stroke(c, Vec2::new(7.0, 4.0), s));
    p.circle_filled(c, 2.0, colour);
    if !on {
        p.line_segment([c + Vec2::new(-7.0, 6.0), c + Vec2::new(7.0, -6.0)], Stroke::new(2.0, colour));
    }
}

/// The tree's id.
const TREE: &str = "all-layers-tree";

/// The id of the row `key`.
fn row_id(key: RowKey) -> Id {
    Id::unique(TREE).with(key)
}

/// The lock, drawn: a filled body when locked, an outline with its shackle lifted open when not.
pub(super) fn padlock(p: &egui::Painter, c: Pos2, on: bool, colour: Color32) {
    let s = Stroke::new(1.5, colour);
    let body = Rect::from_min_max(c + Vec2::new(-5.0, -1.0), c + Vec2::new(5.0, 6.0));
    if on {
        p.rect_filled(body, 1.0, colour);
    } else {
        p.rect_stroke(body, 1.0, s, egui::StrokeKind::Inside);
    }
    let lift = if on { 0.0 } else { 3.0 };
    let top = c + Vec2::new(0.0, -4.0 - lift);
    let arc: Vec<Pos2> = (0..=8).map(|i| top + Vec2::angled(std::f32::consts::PI + std::f32::consts::PI * i as f32 / 8.0) * 3.5).collect();
    p.add(egui::Shape::line(arc, s));
    p.line_segment([top + Vec2::new(3.5, 0.0), c + Vec2::new(3.5, -1.0)], s);
    p.line_segment([top + Vec2::new(-3.5, 0.0), top + Vec2::new(-3.5, if on { 3.0 } else { 1.0 })], s);
}

/// A row's chevron, drawn: pointing right when closed, down when open.
pub(super) fn chevron(p: &egui::Painter, c: Pos2, open: bool, colour: Color32) {
    let pts = if open {
        vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(4.0, -2.0), c + Vec2::new(0.0, 3.0)]
    } else {
        vec![c + Vec2::new(-2.0, -4.0), c + Vec2::new(3.0, 0.0), c + Vec2::new(-2.0, 4.0)]
    };
    p.add(egui::Shape::convex_polygon(pts, colour, Stroke::NONE));
}

/// A layer's or group's opacity, as an opacity control shows it.
struct Opacity<'a> {
    id: LayerId,
    name: &'a str,
    now: u8,
    /// Locked (itself, a group it is in or its core layer): shown, not changed.
    locked: bool,
}

/// What a row's click or Enter asks for.
enum Act {
    Toggle(RowKey),
    Activate(RowKey),
    Eye(RowKey, bool),
    Lock(RowKey, bool),
    /// The row, the typed text, and whether the row takes the keyboard back (left by Enter).
    Rename(RowKey, String, bool),
    CancelRename,
    /// A dragged row let go.
    Land(Landing),
}

/// What is dragged, over which row and its upper half or lower, on what map and with what selected.
type Over = (RowKey, Option<RowKey>, bool, ViewId, u64);

/// What a dragged row does where it is let go, with the words that say so while it is dragged.
#[derive(Debug)]
enum Landing {
    /// Things go into a layer.
    Goes { ids: Vec<ObjectId>, to: To, words: String },
    /// A layer or group goes above another beside it, or below.
    Beside { id: LayerId, other: LayerId, above: bool, words: String },
    /// It cannot be let go there, and why.
    Not(String),
    /// Nothing happens there: what is carried, or that it is there already.
    Idle(String),
}

impl Landing {
    fn words(&self) -> &str {
        match self {
            Landing::Goes { words, .. } | Landing::Beside { words, .. } | Landing::Not(words) | Landing::Idle(words) => words,
        }
    }
}

/// `words` beside the pointer at `at`, clear of the row it points at.
fn at_pointer(ctx: &egui::Context, t: &Tokens, at: Pos2, words: &str) {
    /// How wide it gets, in points.
    const WIDE: f32 = 260.0;
    let low = at.y + 90.0 > ctx.content_rect().bottom();
    let (pivot, down) = if low { (egui::Align2::LEFT_BOTTOM, -ROW) } else { (egui::Align2::LEFT_TOP, ROW) };
    let area = egui::Area::new(Id::unique("dragged row")).order(egui::Order::Tooltip).pivot(pivot).fixed_pos(at + Vec2::new(12.0, down));
    area.interactable(false).show(ctx, |ui| {
        egui::Frame::new().fill(t.card).stroke(Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(6.0).show(ui, |ui| {
            ui.set_max_width(WIDE);
            ui.add(egui::Label::new(RichText::new(words).color(t.text)).wrap().selectable(false));
        });
    });
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
}

impl Editor {
    /// Opens the Layers panel.
    pub(crate) fn open_layers(&mut self) {
        self.ready_layers();
        self.open_sheet(Sheet::Layers);
        self.say_layers();
    }

    /// The Layers panel's current row is the active core layer's (opened) unless it has one in that layer.
    pub(super) fn ready_layers(&mut self) {
        self.layers.show_tab = true;
        if self.light_active()
            && let Some(row) = self.layers.current
        {
            self.layers.expanded.insert(row);
        }
        let map = self.session.view().0;
        let current = self.layers.current.filter(|k| map.is_some_and(|m| self.row_core(m, *k).is_some()));
        if current.is_none()
            && let Some(core) = self.active_core()
        {
            self.layers.current = Some(RowKey::Core(core));
            self.layers.expanded.insert(RowKey::Core(core));
        }
        self.layers.renaming = None;
    }

    /// Brings the current row to the active core layer, where that is another than it was and the row is not in it. Whether it did.
    fn light_active(&mut self) -> bool {
        let active = self.active_core();
        if self.layers.lit == active && self.sheet == Some(Sheet::Layers) {
            return false;
        }
        self.layers.lit = active;
        let there = self.layers.current.zip(self.session.view().0).and_then(|(k, map)| self.row_core(map, k));
        // A Battle map's Openings are worked on from the Walls tab: a row of theirs stays lit there.
        if active.is_none() || there.and_then(crate::app::tab_of) == active {
            return false;
        }
        self.layers.current = active.map(RowKey::Core);
        true
    }

    /// How the Layers panel is used by keyboard.
    pub(super) fn say_layers(&mut self) {
        let chord = |id| self.keys.chord_words(id).unwrap_or_default();
        let (rename, up, down) = (chord("edit.rename"), chord("layers.move_up"), chord("layers.move_down"));
        self.say(trf(
            "Layers: Up and Down move, Right opens, {rename} renames, {up} and {down} move a layer.",
            &[("rename", &rename), ("up", &up), ("down", &down)],
        ));
    }

    /// Each user layer's objects, tombstones left out ([`Counts`]), counted once per view.
    pub(crate) fn object_counts(&mut self) -> Arc<Counts> {
        self.counted().0
    }

    /// [`Counts`] and [`Fills`], counted once per view.
    fn counted(&mut self) -> (Arc<Counts>, Arc<Fills>) {
        let (map, view) = self.session.view();
        match (&self.layers.counted, map) {
            (Some((v, c, f)), _) if *v == view => (c.clone(), f.clone()),
            (_, Some(map)) => {
                let (counts, fills) = live_counts(map);
                let (counts, fills) = (Arc::new(counts), Arc::new(fills));
                self.layers.counted = Some((view, counts.clone(), fills.clone()));
                (counts, fills)
            }
            (_, None) => Default::default(),
        }
    }

    /// Whether a row of the tree had the keyboard last frame: F2, Delete and Ctrl Shift ↑ ↓ are
    /// its, and the selection's nudge and turn/resize keys act from it as from the canvas (#655).
    pub(crate) fn tree_has_keyboard(&self) -> bool {
        self.sheet == Some(Sheet::Layers) && self.layers.focused.is_some() && self.layers.renaming.is_none()
    }

    /// The core layer row `key` is in on `map`, if it is there.
    fn row_core(&self, map: &Map, key: RowKey) -> Option<CoreKind> {
        match key {
            RowKey::Core(k) => (k.map_kind() == map.kind()).then_some(k),
            RowKey::Node(id) | RowKey::More(id) => map.layers().iter().find(|c| c.node(id).is_some()).map(|c| c.kind),
            RowKey::Object(id) => crate::app::cores_of(map, &[id]).first().map(|c| c.1),
            RowKey::Room(_) | RowKey::Wall(_) | RowKey::Opening(_) => Some(CoreKind::BattleWalls),
        }
    }

    /// A node's name and whether it is a group.
    fn node_named(map: &Map, id: LayerId) -> Option<(String, bool, CoreKind)> {
        map.layers().iter().find_map(|c| c.node(id).map(|n| (layer_name(c, n), matches!(n.kind, NodeKind::Group), c.kind)))
    }

    /// F2 on the tree: renames the row with the keyboard in place.
    pub(crate) fn rename_row(&mut self) {
        let (Some(key), Some(map)) = (self.layers.focused, self.session.view().0.cloned()) else { return };
        let (old, locked) = match key {
            RowKey::Core(_) => return self.say(tr("Main layers keep their names; rename a layer or group inside one.")),
            RowKey::More(_) => return self.say(tr("This row counts the objects not listed; it has no name to change.")),
            RowKey::Room(_) | RowKey::Wall(_) | RowKey::Opening(_) => {
                return self.say(tr("Rooms, walls and doors have no names of their own: they are called by what they are."));
            }
            RowKey::Node(id) => {
                let Some(core) = map.layers().iter().find(|c| c.node(id).is_some()) else { return };
                (core.node(id).map(|n| layer_name(core, n)).unwrap_or_default(), core.is_locked(id))
            }
            RowKey::Object(id) => {
                let Some(o) = map.object(id) else { return };
                let in_locked = map.layers().iter().any(|c| c.nodes.iter().any(|n| n.objects().contains(&id) && c.is_locked(n.id)));
                (crate::i18n::object_name(o), o.locked() || in_locked)
            }
        };
        if locked {
            return self.warn(trf("“{name}” is locked, so it cannot be renamed: unlock it first.", &[("name", &old)]));
        }
        self.say(trf("Renaming “{name}”: Enter keeps, Escape cancels.", &[("name", &old)]));
        self.layers.renaming = Some((key, old, true));
    }

    /// Delete on the tree: removes the layer or group (`layer.remove`), or deletes the object.
    pub(crate) fn delete_row(&mut self) {
        let (Some(key), Some(map)) = (self.layers.focused, self.session.view().0.cloned()) else { return };
        // The keyboard goes to the row above it once it is gone.
        let before = self.rows_now().and_then(|r| r.iter().position(|r| r.key == key).and_then(|i| r.get(i.saturating_sub(1))).map(|r| r.key));
        match key {
            RowKey::Core(_) => self.warn(tr("Main layers cannot be deleted.")),
            RowKey::More(_) => self.say(tr("This row counts the objects not listed; it has nothing of its own to delete.")),
            RowKey::Room(id) | RowKey::Wall(id) | RowKey::Opening(id) => {
                let (what, name) = match key {
                    RowKey::Room(_) => ("room", crate::canvas::rooms::room_label(&map, id)),
                    RowKey::Wall(_) => ("wall", crate::canvas::rooms::wall_label(&map, id)),
                    _ => ("opening", crate::canvas::select::opening_label(&map, id)),
                };
                if self.edit("battle.delete", json!({ what: id })).is_some() {
                    // Said here, so the canvas's pruning does not name it again.
                    self.props.acted = true;
                    self.say_edit(trf("Deleted “{name}”.", &[("name", &name)]));
                    self.layers.current = before;
                    self.layers.focus_row = before;
                }
            }
            RowKey::Node(id) => {
                let Some(core) = map.layers().iter().find(|c| c.node(id).is_some()) else { return };
                let name = core.node(id).map(|n| layer_name(core, n)).unwrap_or_default();
                // What `layer.remove` refuses, said in words before it is sent.
                let args = [("name", name.as_str()), ("core", tr(core.kind.english_name()))];
                let why = if core.insert_into == id {
                    Some(trf("“{name}” is the layer {core} began with, so it cannot be deleted.", &args))
                } else if core.node(id).is_some_and(|n| !n.objects().is_empty()) || core.nodes.iter().any(|n| n.parent == Some(id)) {
                    Some(trf("“{name}” is not empty, so it cannot be deleted: delete or move what is in it first.", &args))
                } else {
                    None
                };
                if let Some(why) = why {
                    return self.warn(why);
                }
                if self.edit("layer.remove", json!({ "layer": id.0.raw() })).is_some() {
                    // It was the one worked in: said with it.
                    let lost = self.lost_layers(true).map(|lost| format!(" {lost}")).unwrap_or_default();
                    self.say_edit(trf("Deleted “{name}”.", &[("name", &name)]) + &lost);
                    self.layers.current = before;
                    self.layers.focus_row = before;
                }
            }
            RowKey::Object(id) => {
                // That object alone, by its id: the selection on the map stays as it is.
                let core = self.row_core(&map, key);
                let name = crate::canvas::select::label(&map, id, core);
                if self.edit("object.delete", json!({ "ids": [id.raw()] })).is_some() {
                    if self.canvas.select.contains(id) {
                        let rest: Vec<ObjectId> = self.canvas.select.ids().into_iter().filter(|o| *o != id).collect();
                        self.canvas.select.replace(&map, &rest);
                    }
                    // Said here, so the canvas's pruning does not name it again.
                    self.props.acted = true;
                    self.say_edit(trf("Deleted “{name}”.", &[("name", &name)]));
                    self.layers.current = before;
                    self.layers.focus_row = before;
                }
            }
        }
    }

    /// Ctrl Shift ↑ (`up`) or ↓ on the tree: moves the row's layer or group above the sibling over it
    /// or below the one under it (`layer.reorder`).
    pub(crate) fn move_row(&mut self, up: bool) {
        let (Some(key), Some(map)) = (self.layers.focused, self.session.view().0.cloned()) else { return };
        let RowKey::Node(id) = key else {
            return self.say(tr("Only layers and groups move by these keys. A thing goes to another layer by Layer in Properties."));
        };
        let Some(core) = map.layers().iter().find(|c| c.node(id).is_some()) else { return };
        let Some(parent) = core.node(id).map(|n| n.parent) else { return };
        let siblings: Vec<&LayerNode> = core.nodes.iter().filter(|n| n.parent == parent).collect();
        let Some(i) = siblings.iter().position(|n| n.id == id) else { return };
        let other = if up { siblings.get(i + 1) } else { i.checked_sub(1).and_then(|j| siblings.get(j)) };
        let Some(other) = other.map(|n| n.id) else {
            let name = siblings.get(i).map(|n| layer_name(core, n)).unwrap_or_default();
            let said = if up {
                trf("“{name}” is at the top already.", &[("name", &name)])
            } else {
                trf("“{name}” is at the bottom already.", &[("name", &name)])
            };
            return self.say(said);
        };
        self.reorder(&map, id, other, up);
    }

    /// Runs `layer.reorder` for `id` beside `other`, above it or below, and says so.
    fn reorder(&mut self, map: &Map, id: LayerId, other: LayerId, above: bool) {
        let (Some((name, _, _)), Some((beside, _, _))) = (Self::node_named(map, id), Self::node_named(map, other)) else { return };
        // A drop beside the row's own place changes nothing: nothing is sent or said.
        if let Some(core) = map.layers().iter().find(|c| c.node(id).is_some()) {
            let parent = core.node(id).map(|n| n.parent);
            let order: Vec<LayerId> = core.nodes.iter().filter(|n| Some(n.parent) == parent).map(|n| n.id).collect();
            let at = |x: LayerId| order.iter().position(|n| *n == x);
            if let (Some(a), Some(b)) = (at(id), at(other))
                && (if above { a == b + 1 } else { a + 1 == b })
            {
                return;
            }
        }
        let place = if above { "above" } else { "below" };
        if self.edit("layer.reorder", json!({ "layer": id.0.raw(), "sibling": other.0.raw(), "place": place })).is_some() {
            let said = if above {
                trf("Moved “{name}” above “{other}”.", &[("name", &name), ("other", &beside)])
            } else {
                trf("Moved “{name}” below “{other}”.", &[("name", &name), ("other", &beside)])
            };
            self.say_edit(said);
        }
    }

    pub(crate) fn reset_layer_ordering(&mut self) {
        self.layers.counted = None;
        self.layers.ordered = OrderCache::default();
        self.layers.rows = None;
        self.layers.scrolled = None;
    }

    /// The rows as the newest map gives them.
    fn rows_now(&mut self) -> Option<Arc<Vec<Row>>> {
        let (counts, fills) = self.counted();
        let (map, view) = self.session.view();
        let map = map?;
        let history = self.session.history();
        let worked: BTreeSet<LayerId> = map.layers().iter().filter(|c| crate::app::worked::several(c)).map(|c| self.worked.within(c)).collect();
        let selection = self.canvas.select.generation();
        let tab = self.active_core();
        if let Some(cache) = &self.layers.rows
            && cache.view == view
            && cache.history == history.len()
            && cache.selection == selection
            && cache.language == crate::i18n::lang()
            && cache.worked == worked
            && cache.tab == tab
            && cache.expanded == self.layers.expanded
        {
            return Some(cache.rows.clone());
        }
        let ordered = self.layers.ordered.get(view, history.len(), || {
            let mut ordering = ListOrder::default();
            map.layers().iter().flat_map(|c| &c.nodes).map(|n| (n.id, ordering.layer(map, n, Some(history)))).collect()
        });
        let selected: BTreeSet<_> = self.canvas.select.ids().into_iter().collect();
        let holds: BTreeSet<_> = selected.iter().filter_map(|id| map.object(*id).and_then(|o| fill_owner(map, o))).collect();
        let rows = Arc::new(rows(ordered, map, &self.layers.expanded, &counts, &fills, (&selected, &holds), (&worked, tab)));
        self.layers.rows = Some(RowCache {
            view,
            history: history.len(),
            selection,
            language: crate::i18n::lang(),
            worked,
            tab,
            expanded: self.layers.expanded.clone(),
            rows: rows.clone(),
            selected: Arc::new(selected),
            holds: Arc::new(holds),
        });
        Some(rows)
    }

    /// The panel: its head, the rows with what goes for the whole view after them, which scroll, and below those, always in sight, what
    /// is done with the row that is lit.
    pub(super) fn layers_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.side_header(ui, SideHalf::Layers);
        let Some(map) = self.session.view().0.cloned() else {
            ui.label(RichText::new(tr("Open or make a map to see its layers.")).color(t.text_dim));
            return;
        };
        // Over the rows it is about, where nothing scrolls it away.
        ui.label(RichText::new(tr("Drag things onto a layer to move them.")).color(t.text_dim).small());
        let list = |e: &mut Self, ui: &mut Ui| e.layers_list(ui, &t, &map);
        self.sheet_with_foot(ui, &Sheet::Layers, list, |e, ui| {
            let all = e.rows_now().unwrap_or_default();
            e.row_actions(ui, &t, &map, &all);
        });
    }

    /// Escape while a row of Layers is dragged puts it back: nothing is done where it is let go.
    pub(super) fn escape_dragged_row(&mut self, ctx: &egui::Context) {
        // egui ends a drag at Escape by itself, as if it were let go there. Let go in the same frame, it is put back too: so what was carried is
        // looked at before that is cleared.
        if self.layers.carried.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ctx.stop_dragging();
            (self.layers.carried, self.layers.landing, self.layers.put_back) = (None, None, true);
            self.say(tr("Put back: nothing moved."));
        }
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.layers.carried = None;
        }
    }

    fn layers_list(&mut self, ui: &mut Ui, t: &Tokens, map: &Map) {
        let to_active = self.light_active();
        let all = self.rows_now().unwrap_or_default();
        let cache = self.layers.rows.as_ref();
        let selected = cache.map(|c| c.selected.clone());
        let holds = cache.map(|c| c.holds.clone());
        let tree = Id::unique(TREE);
        let tree_focused = ui.memory(|m| m.focused()).is_some_and(|id| {
            self.layers.rows.as_ref().is_some_and(|c| c.rows.iter().any(|r| row_id(r.key) == id)) || self.layers.focused.is_some_and(|k| row_id(k) == id)
        });
        let generation = self.canvas.select.generation();
        let changed = self.layers.scrolled.as_ref().is_none_or(|(g, _)| *g != generation);
        let scroll = if changed {
            let selection = selected.clone().unwrap_or_default();
            let part = self.canvas.select.rooms().first().map(|r| RowKey::Room(*r)).or(self.canvas.select.wall().map(|(_, w)| RowKey::Wall(w)));
            let different = part.is_some() || self.layers.scrolled.as_ref().is_none_or(|(_, old)| **old != *selection);
            self.layers.scrolled = Some((generation, selection));
            if different && !tree_focused && self.layers.renaming.is_none() && self.layers.focus_row.is_none() {
                all.iter()
                    .find(|r| Some(r.key) == part || matches!(r.key, RowKey::Object(id) if selected.as_ref().is_some_and(|s| s.contains(&id))))
                    .or_else(|| all.iter().find(|r| matches!(r.key, RowKey::Object(id) if holds.as_ref().is_some_and(|s| s.contains(&id)))))
                    .map(|r| r.key)
            } else {
                None
            }
        } else {
            None
        };
        let scroll = scroll.or(self.layers.current.filter(|_| to_active && !tree_focused));
        // The current row is one on the map; else the active core layer's.
        if self.layers.current.is_none_or(|k| !all.iter().any(|r| r.key == k)) {
            let had_focus = self.layers.current.is_some_and(|k| ui.memory(|m| m.has_focus(row_id(k))));
            self.layers.current = self.active_core().map(RowKey::Core).filter(|k| all.iter().any(|r| r.key == *k)).or(all.first().map(|r| r.key));
            if had_focus {
                self.layers.focus_row = self.layers.current;
            }
        }
        // A rename whose row is no longer shown (deleted, or closed under it by an agent) ends.
        if self.layers.renaming.as_ref().is_some_and(|(k, _, _)| !all.iter().any(|r| r.key == *k)) {
            self.layers.renaming = None;
            self.say(tr("The row being renamed is no longer shown; the typed name was discarded."));
        }
        let mut acts = Vec::new();
        let mut focused = None;
        let mut moved: Option<usize> = None;
        let mut rects: Vec<(usize, Rect, egui::layers::ShapeIdx)> = Vec::new();
        // Where the layers of the tab one is in are, from its own row to its lowest layer's.
        let tab = self.active_core();
        let mut of_tab: Option<Rect> = None;
        let mut dragged: Option<(usize, bool)> = None;
        let start = self.take_focus(Focus::SheetStart);
        // Each row's place among its siblings (n of N), so a reader counts per level, not the flat list.
        let mut siblings: BTreeMap<Option<RowKey>, usize> = BTreeMap::new();
        let place: Vec<usize> = all
            .iter()
            .map(|r| {
                let n = siblings.entry(r.parent).or_default();
                *n += 1;
                *n
            })
            .collect();
        let was = self.layers.focused;
        let (rooms, wall, opening) = (self.canvas.select.rooms(), self.canvas.select.wall(), self.canvas.select.opening());
        ui.scope_builder(UiBuilder::new().id_salt("all-layers"), |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |b| {
                b.set_role(egui::Role::Tree);
                b.set_label(tr("Layers of the map"));
            });
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, row) in all.iter().enumerate() {
                let id = row_id(row.key);
                let current = self.layers.current == Some(row.key);
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::hover());
                if Some(row.core) == tab && matches!(row.kind, Kind::Core | Kind::Layer | Kind::Group(_)) {
                    of_tab = Some(of_tab.map_or(rect, |r| r.union(rect)));
                }
                let body = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - BUTTON * 2.0, rect.max.y));
                // The tree is one Tab stop: its current row. The others still take a click or drag.
                let mut sense = Sense::CLICK | Sense::DRAG;
                if current {
                    sense |= Sense::FOCUSABLE;
                }
                if row.kind == Kind::More {
                    sense = if current { Sense::FOCUSABLE } else { Sense::hover() };
                }
                let r = ui.interact(body, id, sense);
                let selected = match row.key {
                    RowKey::Object(o) => selected.as_ref().is_some_and(|s| s.contains(&o)) || holds.as_ref().is_some_and(|s| s.contains(&o)),
                    RowKey::Room(id) => rooms.contains(&id),
                    RowKey::Wall(id) => wall.is_some_and(|(_, w)| w == id),
                    RowKey::Opening(id) => opening.is_some_and(|(_, o)| o == id),
                    _ => current,
                };
                let expanded = self.layers.expanded.contains(&row.key);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &row.name));
                ui.ctx().accesskit_node_builder(id, |b| {
                    b.set_selected(selected);
                    b.set_level(row.depth + 1);
                    b.set_position_in_set(place.get(i).copied().unwrap_or(1));
                    b.set_size_of_set(siblings.get(&row.parent).copied().unwrap_or(1));
                    if row.expandable {
                        b.set_expanded(expanded);
                    }
                });
                if scroll == Some(row.key) {
                    r.scroll_to_me(None);
                }
                if current && start {
                    r.request_focus();
                }
                if self.layers.focus_row == Some(row.key) {
                    self.layers.focus_row = None;
                    r.request_focus();
                    r.scroll_to_me(None);
                }
                let has_focus = r.has_focus();
                if has_focus {
                    if was != Some(row.key) {
                        // Arrived by the arrows, Home or End (rule 21): seen, not only focused.
                        r.scroll_to_me(None);
                    }
                    focused = Some(row.key);
                    self.canvas.region_focus = Some(Focus::SheetStart);
                    // The arrows are the tree's: egui would move focus with them.
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: false, tab: false })
                    });
                    // Enter and Space click the row (egui's own keyboard click).
                    let keys = ui.input(|inp| {
                        let plain = !inp.modifiers.any();
                        let k = |key| plain && inp.key_pressed(key);
                        [
                            k(egui::Key::ArrowUp),
                            k(egui::Key::ArrowDown),
                            k(egui::Key::Home),
                            k(egui::Key::End),
                            k(egui::Key::ArrowRight),
                            k(egui::Key::ArrowLeft),
                        ]
                    });
                    let [up, down, home, end, right, left] = keys;
                    if up {
                        moved = Some(i.saturating_sub(1));
                    } else if down {
                        moved = Some((i + 1).min(all.len().saturating_sub(1)));
                    } else if home {
                        moved = Some(0);
                    } else if end {
                        moved = Some(all.len().saturating_sub(1));
                    } else if right && row.expandable {
                        if expanded {
                            moved = Some((i + 1).min(all.len().saturating_sub(1)));
                        } else {
                            acts.push(Act::Toggle(row.key));
                        }
                    } else if left {
                        if row.expandable && expanded {
                            acts.push(Act::Toggle(row.key));
                        } else if let Some(p) = row.parent.and_then(|p| all.iter().position(|r| r.key == p)) {
                            moved = Some(p);
                        }
                    }
                }
                // What is being dragged is taken off its place: dimmed, with a broken line round it.
                let carried = self.layers.carried.is_some_and(|k| {
                    k == row.key || matches!((k, row.key), (RowKey::Object(a), RowKey::Object(b)) if [a, b].iter().all(|id| self.canvas.select.contains(*id)))
                });
                // Painted: the current row barred and tinted, the keyboard's ringed, never colour alone.
                let p = ui.painter();
                let under = p.add(egui::Shape::Noop);
                if carried {
                    let r = body.shrink(1.5);
                    let round = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                    p.extend(egui::Shape::dashed_line(&round, Stroke::new(1.0, t.text_dim), 4.0, 3.0));
                } else if current || r.hovered() {
                    p.rect_filled(rect, 0.0, t.hover);
                }
                if selected {
                    p.line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(3.0, t.marker));
                }
                if has_focus && !carried {
                    p.rect_stroke(body.shrink(1.0), 2.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
                }
                let x = rect.left() + 6.0 + INDENT * row.depth as f32;
                let toggle_at = Rect::from_center_size(Pos2::new(x + 6.0, rect.center().y), Vec2::splat(ROW));
                if row.expandable {
                    chevron(p, toggle_at.center(), expanded, t.text);
                }
                let text_x = x + 16.0;
                let renaming = self.layers.renaming.as_ref().is_some_and(|(k, _, _)| *k == row.key);
                if renaming {
                    let field_rect = Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(body.right() - 4.0, rect.bottom()));
                    let fid = tree.with(("rename", row.key));
                    let mut child = ui.new_child(UiBuilder::new().max_rect(field_rect).id_salt(("rename", row.key)));
                    if let Some((_, text, take)) = self.layers.renaming.as_mut() {
                        let field = child.add(crate::theme::text_field(text).id(fid).desired_width(field_rect.width()));
                        let named = trf("Name of “{name}”", &[("name", &row.label)]);
                        child.ctx().accesskit_node_builder(field.id, |b| {
                            b.set_label(named);
                            b.set_description(tr("Enter keeps, Escape cancels."));
                        });
                        if *take {
                            *take = false;
                            field.request_focus();
                            let mut state = egui::text_edit::TextEditState::load(child.ctx(), fid).unwrap_or_default();
                            let all_text = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
                            state.cursor.set_char_range(Some(all_text));
                            state.store(child.ctx(), fid);
                        } else if field.has_focus() {
                            self.canvas.region_focus = Some(Focus::SheetStart);
                        } else {
                            // Enter or Escape gives the keyboard back to the row; Tab or a click
                            // elsewhere commits and leaves it where the user put it.
                            let (enter, escape) = child.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                            acts.push(if escape { Act::CancelRename } else { Act::Rename(row.key, text.clone(), enter) });
                        }
                    }
                } else {
                    // Cut short to the row, never drawn over the eye and the lock.
                    let room = (body.right() - text_x - 4.0).max(0.0);
                    let away = carried || row.within.hidden.is_some() || row.visible == Some(false);
                    let mut text = RichText::new(&row.label).color(if away { t.text_dim } else { t.text });
                    if matches!(row.kind, Kind::Core) || selected {
                        text = text.strong();
                    }
                    let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Truncate), room, egui::TextStyle::Body);
                    let end = text_x + galley.size().x;
                    let p = ui.painter();
                    p.galley(Pos2::new(text_x, rect.center().y - galley.size().y / 2.0), galley, t.text);
                    let left = body.right() - end - 12.0;
                    if !row.meta.is_empty() && left > 8.0 {
                        let meta = RichText::new(&row.meta).color(t.text_dim).small();
                        let meta = egui::WidgetText::from(meta).into_galley(ui, Some(egui::TextWrapMode::Truncate), left, egui::TextStyle::Small);
                        p.galley(Pos2::new(end + 8.0, rect.center().y - meta.size().y / 2.0), meta, t.text_dim);
                    }
                }
                if r.clicked() {
                    let on_toggle = r.interact_pointer_pos().is_some_and(|q| q.x < text_x - 2.0);
                    if row.expandable && on_toggle {
                        // Opened or closed only: the row that is lit stays the one what is below the list is about.
                        acts.push(Act::Toggle(row.key));
                    } else {
                        acts.push(Act::Activate(row.key));
                        self.layers.current = Some(row.key);
                        r.request_focus();
                    }
                }
                if r.double_clicked() && matches!(row.key, RowKey::Node(_) | RowKey::Object(_)) {
                    self.layers.focused = Some(row.key);
                    self.rename_row();
                }
                rects.push((i, rect, under));
                if !matches!(row.key, RowKey::Core(_) | RowKey::More(_)) {
                    if r.dragged() {
                        dragged = Some((i, false));
                    } else if r.drag_stopped() {
                        dragged = Some((i, true));
                    }
                }
                // The eye and the lock: buttons named by what they switch, their state toggled.
                let mut bx = rect.right() - BUTTON * 2.0;
                for (which, on) in [(0u8, row.visible), (1, row.locked)] {
                    let Some(on) = on else {
                        bx += BUTTON;
                        continue;
                    };
                    let b = Rect::from_min_size(Pos2::new(bx, rect.top()), Vec2::new(BUTTON, ROW));
                    bx += BUTTON;
                    let bid = id.with(which);
                    // A child of its row's node, so a screen reader finds the switches in the row.
                    let in_row = ui.new_child(UiBuilder::new().max_rect(b).accessibility_parent(id));
                    let r = in_row.interact(b, bid, if current { Sense::click() } else { Sense::CLICK });
                    let (label, tip) = if which == 0 {
                        (
                            trf("Visible, {name}", &[("name", &row.label)]),
                            if on { trf("Hide {name}", &[("name", &row.label)]) } else { trf("Show {name}", &[("name", &row.label)]) },
                        )
                    } else {
                        (
                            trf("Locked, {name}", &[("name", &row.label)]),
                            if on { trf("Unlock {name}", &[("name", &row.label)]) } else { trf("Lock {name}", &[("name", &row.label)]) },
                        )
                    };
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &label));
                    // What it is in decides: greyed, and drawn as it is then.
                    let by = if which == 0 { &row.within.hidden } else { &row.within.locked };
                    let tip = by.as_ref().map_or(tip.clone(), |by| {
                        let words = if which == 0 { "{by} is hidden, and so is all in it. {tip}" } else { "{by} is locked, and so is all in it. {tip}" };
                        trf(words, &[("by", by), ("tip", &tip)])
                    });
                    let r = r.on_hover_text(tip);
                    let still = if by.is_some() { t.hint } else { t.text };
                    let colour = if r.hovered() || r.has_focus() { t.marker } else { still };
                    if which == 0 {
                        eye(ui.painter(), b.center(), on && by.is_none(), colour);
                    } else {
                        padlock(ui.painter(), b.center(), on || by.is_some(), colour);
                    }
                    if r.has_focus() {
                        // The row's switches are the row's: F2, Delete and Ctrl Shift ↑ ↓ act on it.
                        focused = Some(row.key);
                        self.canvas.region_focus = Some(Focus::SheetStart);
                        ui.painter().rect_stroke(b.shrink(1.0), 2.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
                    }
                    if r.clicked() {
                        // The layer that is lit is the one one is in, whichever others are hidden or locked.
                        if self.active_core().is_some_and(|c| Some(c) == crate::app::tab_of(row.core)) {
                            self.layers.current = Some(row.key);
                        }
                        acts.push(if which == 0 { Act::Eye(row.key, !on) } else { Act::Lock(row.key, !on) });
                    }
                }
            }
        });
        let grown = self.layers.tab_seen.zip(of_tab).is_some_and(|(was, now)| now.height() > was);
        self.layers.show_tab |= grown;
        let seen = of_tab.filter(|r| self.layers.show_tab || r.top() >= ui.clip_rect().top() - 1.0 && r.bottom() <= ui.clip_rect().bottom() + 1.0);
        self.layers.tab_seen = seen.map(|r| r.height());
        // The one just added is drawn once its row is there.
        if self.layers.show_tab && self.layers.current.is_none_or(|k| all.iter().any(|r| r.key == k)) {
            self.layers.show_tab = false;
            if let Some(rows) = of_tab.filter(|r| r.height() <= ui.clip_rect().height()) {
                ui.scroll_to_rect(rows, None);
            }
        }
        let up = ui.input(|i| !i.pointer.primary_down() && !i.pointer.primary_released());
        self.layers.put_back &= !up;
        let dragged = dragged.filter(|_| !self.layers.put_back);
        self.layers.carried = dragged.filter(|(_, done)| !done).and_then(|(i, _)| all.get(i)).map(|r| r.key);
        if let Some((from, done)) = dragged
            && let Some(at) = ui.ctx().pointer_latest_pos()
            && let Some(src) = all.get(from)
        {
            let over = rects.iter().find(|(j, r, _)| *j != from && r.contains(Pos2::new(r.center().x, at.y)) && ui.clip_rect().contains(at));
            let over = over.and_then(|(j, r, under)| Some((all.get(*j)?, *r, *under)));
            let above = over.as_ref().is_some_and(|(_, r, _)| at.y < r.center().y);
            let is: Over = (src.key, over.as_ref().map(|(row, ..)| row.key), above, self.session.view().1, self.canvas.select.generation());
            let landing = match self.layers.landing.take() {
                Some((was, landing)) if was == is => landing,
                _ => self.landing(map, src, over.as_ref().map(|(row, ..)| *row), above),
            };
            if done {
                acts.push(Act::Land(landing));
            } else {
                if let Some((_, r, under)) = over {
                    match &landing {
                        // What a thing is let go over takes it in: filled and marked whole, not at an edge.
                        Landing::Goes { .. } => {
                            ui.painter().set(under, egui::Shape::rect_filled(r, 2.0, t.marker.gamma_multiply(0.22)));
                            ui.painter().rect_stroke(r, 2.0, Stroke::new(2.0, t.marker), egui::StrokeKind::Inside);
                        }
                        Landing::Beside { .. } => {
                            let y = if above { r.top() } else { r.bottom() };
                            ui.painter().line_segment([Pos2::new(r.left(), y), Pos2::new(r.right(), y)], Stroke::new(3.0, t.marker));
                        }
                        Landing::Not(_) | Landing::Idle(_) => {}
                    }
                }
                at_pointer(ui.ctx(), t, at, landing.words());
                self.layers.landing = Some((is, landing));
            }
        }
        self.layers.focused = focused;
        if let Some(to) = moved.and_then(|i| all.get(i)) {
            self.layers.current = Some(to.key);
            ui.memory_mut(|m| m.request_focus(row_id(to.key)));
            self.layers.focused = Some(to.key);
            // Scrolled into view when it is drawn next (rule 21: seen, not only focused).
            self.layers.focus_row = Some(to.key);
        }
        for act in acts {
            self.act(map, act);
        }
        ui.add_space(8.0);
        self.layer_section(ui, map, &all);
        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new(tr("View")).strong());
        if ui.checkbox(&mut self.layers.switch_on_select, tr("Switch layer when I select something")).changed() {
            let on = if self.layers.switch_on_select { tr("on") } else { tr("off") };
            self.say(trf("Switch layer when I select something: {on}.", &[("on", on)]));
        }
        let mut dim = self.layers.dim;
        if ui.checkbox(&mut dim, tr("Dim other layers")).changed() {
            self.command("view.dim_layers");
        }
        if self.layers.dim {
            self.dim_strength(ui, t);
        }
        ui.label(RichText::new(tr("Kept until the editor closes.")).color(t.text_dim));
        ui.add_space(8.0);
        let rename = self.keys.chord(ui.ctx(), "edit.rename").unwrap_or_default();
        let (up, down) = (self.keys.chord(ui.ctx(), "layers.move_up").unwrap_or_default(), self.keys.chord(ui.ctx(), "layers.move_down").unwrap_or_default());
        let hint = trf(
            "{rename} renames · {up} and {down} move · drag a layer above or below another to reorder",
            &[("rename", &rename), ("up", &up), ("down", &down)],
        );
        ui.label(RichText::new(hint).color(t.text_dim));
    }

    /// How strongly the other layers step back (R5 V3h): the opacity they are drawn at, by a slider
    /// or typed, taken when the slider or the typed percent is let go (by pointer or arrow keys),
    /// so a drag draws the map again once.
    fn dim_strength(&mut self, ui: &mut Ui, t: &Tokens) {
        let mut value = self.layers.dim_held.unwrap_or(self.layers.dim_percent);
        let (slider, typed) = ui
            .horizontal(|ui| {
                ui.label(tr("Other layers at"));
                // A rail and a fill from theme tokens, 3:1 against the sheet (rule 21).
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                let slider = ui.add(egui::Slider::new(&mut value, DIM_RANGE).show_value(false).trailing_fill(true));
                let typed = ui.add(egui::DragValue::new(&mut value).range(DIM_RANGE).suffix(" %").update_while_editing(false));
                (slider, typed)
            })
            .inner;
        // Names that start with the visible label (rule 21).
        ui.ctx().accesskit_node_builder(slider.id, |b| {
            b.set_label(tr("Other layers at"));
            b.set_value(format!("{value} %"));
        });
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(tr("Other layers at, in percent")));
        let arrows = ui.input(|i| [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown].iter().any(|k| i.key_down(*k)));
        let held = |r: &egui::Response| (r.has_focus() && arrows) || r.is_pointer_button_down_on() || r.dragged();
        if held(&slider) || held(&typed) {
            self.layers.dim_held = Some(value);
            return;
        }
        self.layers.dim_held = None;
        if value != self.layers.dim_percent {
            self.layers.dim_percent = value;
            self.say(trf("Other layers at {n} %.", &[("n", &value.to_string())]));
        }
    }

    /// "+ Layer in …", "Group" (the map's selection, Ctrl G) and "Delete": the current row's core
    /// layer or group, the selection, and the current row.
    fn row_actions(&mut self, ui: &mut Ui, t: &Tokens, map: &Map, all: &[Row]) {
        let Some(row) = self.layers.current.and_then(|k| all.iter().find(|r| r.key == k)) else { return };
        let core = map.layer(row.core);
        // A layer goes into the current group, or beside the current layer, or at a core layer's top.
        let parent = match (row.kind, row.key, core) {
            (Kind::Group(None), RowKey::Node(id), _) => Some(id),
            (_, RowKey::Node(id), Some(c)) => c.node(id).and_then(|n| n.parent),
            _ => None,
        };
        let into = parent.and_then(|p| core.and_then(|c| c.node(p)).map(|n| n.name.clone())).unwrap_or_else(|| tr(row.core.english_name()).to_owned());
        let (kind, key) = (row.core, row.key);
        let (any, deletable) = (!self.canvas.select.is_empty(), !matches!(key, RowKey::Core(_) | RowKey::More(_)));
        ui.horizontal_wrapped(|ui| {
            if ui.button(trf("+ Layer in {into}", &[("into", &into)])).clicked() {
                self.add_layer(kind, parent, &into);
            }
            let group = self.keys.button(ui, any, RichText::new(tr("Group")), "edit.group");
            if group.gained_focus() {
                group.scroll_to_me(None);
            }
            if group.on_disabled_hover_text(tr("Select objects on the map to group them.")).clicked() {
                self.group_selection();
            }
            if ui.add_enabled(deletable, egui::Button::new(tr("Delete"))).on_disabled_hover_text(tr("Main layers cannot be deleted.")).clicked() {
                let was = self.layers.focused;
                self.layers.focused = Some(key);
                self.delete_row();
                self.layers.focused = was;
            }
        });
        let why = match (any, deletable) {
            (false, false) => tr("Group is for what is selected on the map; the map's own layers stay."),
            (false, true) => tr("Group is for what is selected on the map."),
            (true, false) => tr("The map's own layers cannot be deleted."),
            (true, true) => return,
        };
        ui.label(RichText::new(why).small().color(t.text_dim));
    }

    /// Adds a user layer into `parent` (a group) or at core layer `core`'s top, makes it the current
    /// row and starts its rename.
    fn add_layer(&mut self, core: CoreKind, parent: Option<LayerId>, into: &str) {
        // Added in the layer the keyboard is at, that is the one entered.
        self.enter_core(core);
        let name = tr(crate::app::NEW_LAYER);
        let mut params = json!({ "core": core.id(), "name": name });
        if let Some(p) = parent {
            params["parent"] = json!(p.0.raw());
        }
        let Some(value) = self.edit("layer.add", params) else { return };
        let made = value.get("ids").and_then(|i| i.get("layer")).and_then(Value::as_u64).and_then(ObjectId::from_raw);
        self.layers.expanded.insert(RowKey::Core(core));
        if let Some(p) = parent {
            self.layers.expanded.insert(RowKey::Node(p));
        }
        if let Some(id) = made.map(LayerId) {
            self.layers.show_tab = true;
            // The new one is the one worked in; said below, once.
            self.work_in(core, id);
            self.say_edit(self.added_words(core, name, into));
            let key = RowKey::Node(id);
            self.layers.current = Some(key);
            self.layers.renaming = Some((key, name.to_owned(), true));
        }
    }

    /// Runs what a row asked for.
    fn act(&mut self, map: &Map, act: Act) {
        match act {
            Act::Toggle(key) => {
                if !self.layers.expanded.remove(&key) {
                    self.layers.expanded.insert(key);
                }
            }
            Act::Activate(key) => self.activate_row(map, key),
            Act::Eye(key, on) => self.flag(map, key, "layer.set_visible", on),
            Act::Lock(key, on) => self.flag(map, key, "layer.set_locked", on),
            Act::CancelRename => {
                if let Some((key, _, _)) = self.layers.renaming.take() {
                    self.layers.focus_row = Some(key);
                    self.say(tr("Rename cancelled."));
                }
            }
            Act::Rename(key, text, back) => {
                self.layers.renaming = None;
                if back {
                    self.layers.focus_row = Some(key);
                }
                let name = text.trim();
                match key {
                    RowKey::Node(id) => {
                        let Some((old, group, _)) = Self::node_named(map, id) else { return };
                        if name.is_empty() || name == old {
                            return self.say(trf("“{name}” keeps its name.", &[("name", &old)]));
                        }
                        // A group shown as one row with its layer keeps that layer's name, so it
                        // shows as two rows from now on (departure 3, said).
                        let inner = map.layers().iter().find_map(|c| c.node(id).and_then(|g| merged(c, g)).and_then(|l| c.node(l)).map(|l| l.name.clone()));
                        if self.edit("layer.rename", json!({ "layer": id.0.raw(), "name": name })).is_some() {
                            let said = if let Some(inner) = inner {
                                trf(
                                    "Renamed the group “{old}” to “{name}”; the layer inside it keeps the name “{inner}”.",
                                    &[("old", &old), ("name", name), ("inner", &inner)],
                                )
                            } else if group {
                                trf("Renamed the group “{old}” to “{name}”.", &[("old", &old), ("name", name)])
                            } else {
                                trf("Renamed the layer “{old}” to “{name}”.", &[("old", &old), ("name", name)])
                            };
                            self.say_edit(said);
                        }
                    }
                    RowKey::Object(id) if !name.is_empty() => self.rename_object(id, name),
                    _ => {}
                }
            }
            Act::Land(landing) => match landing {
                Landing::Goes { ids, to, .. } => self.move_to_layer(&ids, to),
                Landing::Beside { id, other, above, .. } => self.reorder(map, id, other, above),
                Landing::Not(why) => self.warn(why),
                Landing::Idle(_) => {}
            },
        }
    }

    /// What the row `src` does let go over the row `on`, in its upper half (`above`) or its lower: a thing goes into the layer that is or that has
    /// it, with what else is selected if it is; a layer or group goes beside one that is beside it already.
    fn landing(&self, map: &Map, src: &Row, on: Option<&Row>, above: bool) -> Landing {
        let id = match src.key {
            RowKey::Object(id) => id,
            RowKey::Node(id) => {
                let Some(on) = on else { return Landing::Idle(src.label.clone()) };
                let RowKey::Node(other) = on.key else { return Self::stays_beside(&src.label) };
                if on.parent != src.parent {
                    return Self::stays_beside(&src.label);
                }
                let words =
                    trf(if above { "Move “{name}” above “{other}”" } else { "Move “{name}” below “{other}”" }, &[("name", &src.label), ("other", &on.label)]);
                return Landing::Beside { id, other, above, words };
            }
            _ => return Landing::Not(tr(crate::app::to_layer::ROOMS_STAY).to_owned()),
        };
        let ids = if self.canvas.select.contains(id) { self.canvas.select.ids() } else { vec![id] };
        let Some((on, core)) = on.and_then(|on| Some((on, self.row_core(map, on.key)?))) else { return Landing::Idle(Self::what_goes(map, &ids)) };
        let layer = map.layer(core).and_then(|c| match on.key {
            // A group shown as one row with its layer is that layer.
            RowKey::Node(id) => c.node(id).and_then(|n| if matches!(n.kind, NodeKind::Group) { merged(c, n) } else { Some(id) }),
            RowKey::More(id) => Some(id),
            RowKey::Object(o) => c.nodes.iter().find(|n| n.objects().contains(&o)).map(|n| n.id),
            _ => Some(self.worked.within(c)),
        });
        if layer.is_none() && matches!(on.key, RowKey::Node(_)) {
            return Landing::Not(tr("A group holds layers, not things: let it go over one of its layers.").to_owned());
        }
        if layer.and_then(|l| map.layer(core)?.node(l)).is_some_and(|n| ids.iter().all(|id| n.objects().contains(id))) {
            return Landing::Idle(trf("Already in {place}", &[("place", &crate::app::to_layer::place_name(map, core, layer))]));
        }
        let to = To { core, layer, new: false };
        match self.would_move(map, &ids, to) {
            Ok(words) => Landing::Goes { ids, to, words },
            Err(why) => Landing::Not(why),
        }
    }

    /// Why a layer or group called `name` is not let go elsewhere.
    fn stays_beside(name: &str) -> Landing {
        Landing::Not(trf("“{name}” stays: a layer or group is dragged above or below one beside it, in the same tab and group.", &[("name", name)]))
    }

    /// Enters the core layer `core` where another is active; the tree keeps the keyboard.
    fn enter_core(&mut self, core: CoreKind) {
        if let Some(i) = self.tab_with(core).filter(|i| *i != self.layer) {
            self.enter_layer(i, Focus::Canvas);
            self.focus = None;
        }
    }

    /// Enter or a click on a row: a core row enters its layer, an object row selects the object
    /// (entering its layer while switching on select is on), a layer or group row opens or closes and
    /// enters the core layer it is in.
    fn activate_row(&mut self, map: &Map, key: RowKey) {
        match key {
            RowKey::Core(kind) => {
                if let Some(i) = self.tab_with(kind) {
                    self.enter_layer(i, Focus::Canvas);
                    // The tree keeps the keyboard.
                    self.focus = None;
                } else if kind == CoreKind::BattleGrid {
                    self.say(tr("The grid is only seen: the switch beside Snap to grid shows and hides it."));
                } else {
                    self.say(trf("{layer} has no tab of its own: what is in it is listed here.", &[("layer", tr(kind.english_name()))]));
                }
            }
            RowKey::Object(id) => {
                let Some(core) = self.row_core(map, key) else { return };
                let named = crate::canvas::select::label(map, id, Some(core));
                // As an object node refuses them (V2e): locked or hidden, itself or where it is.
                let place = map.layer(core).and_then(|c| c.nodes.iter().find(|n| n.objects().contains(&id)).map(|n| (c, n)));
                let locked = map.object(id).is_some_and(|o| o.locked() || fill_owner(map, o).and_then(|f| map.object(f)).is_some_and(|f| f.locked()))
                    || place.is_some_and(|(c, n)| c.is_locked(n.id));
                let hidden = place.is_some_and(|(c, n)| !crate::canvas::select::shown(c, n))
                    || map.object(id).is_some_and(|o| fantasymapcraft_tools::object::fill_hidden(map, o));
                if locked || hidden {
                    // It was chosen all the same: Properties says why it cannot be changed, not what was selected before.
                    self.canvas.select.replace(map, &[]);
                    self.layers.refused = Some((id, core, self.canvas.select.generation()));
                }
                if locked {
                    return self.say(trf("{name} is locked, so it is not selected.", &[("name", &named)]));
                }
                if hidden {
                    return self.say(trf("{name} is hidden, so it is not selected.", &[("name", &named)]));
                }
                self.canvas.select.replace(map, &[id]);
                self.canvas.points.undismiss();
                let mut said = trf("Selected {name}.", &[("name", &named)]);
                if self.layers.switch_on_select
                    && let Some(i) = self.tab_with(core)
                    && i != self.layer
                {
                    self.enter_layer_for_selection(i, Focus::Canvas);
                    self.focus = None;
                    if let Some(entered) = self.said() {
                        said = format!("{said} {entered}");
                    }
                }
                self.say(said);
            }
            RowKey::Node(id) => {
                if !self.layers.expanded.remove(&key) {
                    self.layers.expanded.insert(key);
                }
                if let Some(core) = self.row_core(map, key) {
                    self.enter_core(core);
                    // A group shown as one row with its layer is that layer.
                    let core = map.layer(core);
                    let layer = core.and_then(|c| c.node(id)).and_then(|n| core.and_then(|c| merged(c, n))).unwrap_or(id);
                    self.layers.show_tab = true;
                    if let Some(said) = core.and_then(|c| self.work_in(c.kind, layer)) {
                        self.say(said);
                    }
                }
            }
            RowKey::Room(id) | RowKey::Wall(id) | RowKey::Opening(id) => {
                let Some(plan) = fantasymapcraft_tools::rooms::plan_object(map) else { return };
                let said = match key {
                    RowKey::Room(_) => self.canvas.select.pick_room(map, plan, id, false),
                    RowKey::Wall(_) => self.canvas.select.pick_wall(map, plan, id),
                    _ => self.canvas.select.select_opening(map, plan, id),
                };
                if self.layers.switch_on_select
                    && let Some(i) = self.tab_with(CoreKind::BattleWalls)
                    && !self.active_core().is_some_and(|c| c == CoreKind::BattleFloors && matches!(key, RowKey::Room(_)))
                    && i != self.layer
                {
                    self.enter_layer_for_selection(i, Focus::Canvas);
                    self.focus = None;
                }
                self.say(said);
            }
            RowKey::More(_) => {}
        }
    }

    /// The eye or the lock of a row: `layer.set_visible` or `layer.set_locked` on a core layer, a
    /// user layer or group; `object.set_locked` on an object.
    fn flag(&mut self, map: &Map, key: RowKey, tool: &str, on: bool) {
        let visible = tool == "layer.set_visible";
        let (params, name) = match key {
            RowKey::Core(k) => (json!({ "core": k.id(), "on": on }), tr(k.english_name()).to_owned()),
            RowKey::Node(id) => {
                let Some((name, _, _)) = Self::node_named(map, id) else { return };
                (json!({ "layer": id.0.raw(), "on": on }), name)
            }
            RowKey::Object(id) if visible => {
                let name = crate::canvas::select::label(map, id, self.row_core(map, key));
                if self.edit("scatter.update", json!({ "fill": id.raw(), "visible": on })).is_some() {
                    self.say_edit(if on { trf("Showed “{name}”.", &[("name", &name)]) } else { trf("Hid “{name}”.", &[("name", &name)]) });
                }
                return;
            }
            RowKey::Object(id) if !visible => {
                let core = self.row_core(map, key);
                let name = crate::canvas::select::label(map, id, core);
                if self.edit("object.set_locked", json!({ "ids": [id.raw()], "locked": on })).is_some() {
                    self.say_edit(if on { trf("Locked “{name}”.", &[("name", &name)]) } else { trf("Unlocked “{name}”.", &[("name", &name)]) });
                }
                return;
            }
            _ => return,
        };
        if self.edit(tool, params).is_some() {
            let said = match (visible, on) {
                (true, true) => trf("Showed “{name}”.", &[("name", &name)]),
                (true, false) => trf("Hid “{name}”.", &[("name", &name)]),
                (false, true) => trf("Locked “{name}”.", &[("name", &name)]),
                (false, false) => trf("Unlocked “{name}”.", &[("name", &name)]),
            };
            self.say_edit(said);
        }
    }

    /// The current row's section (V3f): a layer's or group's opacity and, with fills in it, the
    /// adapt chip; nothing for a core layer, an object or "and N more".
    fn layer_section(&mut self, ui: &mut Ui, map: &Map, all: &[Row]) {
        let Some(row) = self.layers.current.and_then(|k| all.iter().find(|r| r.key == k)) else { return };
        let (RowKey::Node(id), Some(core)) = (row.key, map.layer(row.core)) else { return };
        let Some(node) = core.node(id) else { return };
        let t = Tokens::get(ui.ctx());
        let (name, locked) = (layer_name(core, node), core.is_locked(id));
        ui.add_space(8.0);
        ui.separator();
        let head = if matches!(node.kind, NodeKind::Group) { trf("Group · {name}", &[("name", &name)]) } else { trf("Layer · {name}", &[("name", &name)]) };
        ui.label(RichText::new(head).strong());
        ui.horizontal(|ui| {
            ui.label(tr("Opacity"));
            let of = Opacity { id, name: &name, now: node.opacity, locked };
            self.opacity_control(ui, of, Control::Section, trf("Opacity, {name}", &[("name", &name)]));
        });
        self.node_size_row(ui, &t, map, id);
        let fills = self.counted().1;
        if let Some(adapt) = adapt_of(&subtree(core, id), &fills) {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Re-arrange around roads and rivers"));
                self.adapt_chip(ui, id, &name, adapt, locked);
            });
        }
        if locked {
            ui.label(RichText::new(trf("“{name}” is locked: unlock it to change these.", &[("name", &name)])).color(t.text_dim));
        }
    }

    /// An opacity slider and its typed percent for a layer or group, named `named` (its first word
    /// the visible label beside it). What a pointer drag or a held arrow key shows is kept as `by`'s
    /// until the pointer or key lets go or the slider loses the keyboard, then sent as one
    /// `layer.set_opacity`; a typed value or a screen reader's step is sent at once. A held value
    /// belongs to its control and layer: the control showing another layer mid-gesture, another
    /// map, or a frame it was not drawn drops it unsent.
    fn opacity_control(&mut self, ui: &mut Ui, of: Opacity<'_>, by: Control, named: String) {
        let Opacity { id, name, now, locked } = of;
        let map = self.session.view().0.map(|m| m.meta().id);
        let frame = ui.ctx().cumulative_frame_nr();
        if let Some(h) = self.layers.opacity
            && h.by == by
        {
            if Some(h.map) != map || h.frame + 1 < frame {
                self.layers.opacity = None;
            } else if h.layer != id {
                // The control shows another layer now (the active core layer changed): neither
                // layer gets this gesture.
                self.layers.opacity = None;
                self.layers.void = Some(by);
            }
        }
        let shown = self.layers.opacity.filter(|h| h.layer == id && Some(h.map) == map).map_or(now, |h| h.value);
        let mut value = shown;
        let t = Tokens::get(ui.ctx());
        let slider = ui
            .scope(|ui| {
                // A rail and a fill from theme tokens, 3:1 against the sheet and the bar (rule 21).
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                ui.add_enabled(!locked, egui::Slider::new(&mut value, 0..=FULL_OPACITY).show_value(false).trailing_fill(true))
            })
            .inner;
        let typed_named = trf("{named} in percent", &[("named", &named)]);
        let typed = ui.scope(|ui| {
            form::as_field(ui, &t);
            ui.add_enabled(!locked, egui::DragValue::new(&mut value).range(0..=FULL_OPACITY).suffix(" %").update_while_editing(false))
        });
        let typed = typed.inner;
        let percent = format!("{value} %");
        ui.ctx().accesskit_node_builder(slider.id, |b| {
            b.set_label(named);
            b.set_value(percent);
        });
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(typed_named));
        for r in [&slider, &typed] {
            if r.has_focus() {
                self.canvas.region_focus = Some(if by == Control::Bar { Focus::ContextBar } else { Focus::SheetStart });
            }
        }
        // An arrow held on the focused slider steps it like a drag: one step when it lets go.
        let keys = slider.has_focus() && ui.input(|i| i.key_down(egui::Key::ArrowLeft) || i.key_down(egui::Key::ArrowRight));
        let held = keys || [&slider, &typed].iter().any(|r| r.is_pointer_button_down_on() || r.dragged());
        if self.layers.void == Some(by) {
            if !held {
                self.layers.void = None;
            }
            return;
        }
        let Some(map) = map else { return };
        if value != shown {
            self.layers.opacity = Some(Held { map, layer: id, value, by, frame });
        } else if let Some(h) = self.layers.opacity.as_mut().filter(|h| h.by == by && h.layer == id) {
            h.frame = frame;
        }
        if held {
            return;
        }
        if let Some(h) = self.layers.opacity.filter(|h| h.by == by && h.layer == id) {
            self.layers.opacity = None;
            if h.value != now && self.edit("layer.set_opacity", json!({ "layer": id.0.raw(), "opacity": h.value })).is_some() {
                self.say_edit(trf("Opacity of “{name}”: {n} %.", &[("name", name), ("n", &h.value.to_string())]));
            }
        }
    }

    /// The adapt chip (Q6): the word for what the fills in layer or group `id` do, a switch named
    /// by it, its state checked, unchecked or mixed; pressed, `scatter.adapt` lets them all adapt,
    /// or freezes them when they all adapt.
    fn adapt_chip(&mut self, ui: &mut Ui, id: LayerId, name: &str, adapt: Adapt, locked: bool) {
        // Framed in every state, so it reads as a control, its word the state (never colour alone).
        let word = RichText::new(adapt.word()).strong();
        let word = if adapt == Adapt::Adapts { word.color(Tokens::get(ui.ctx()).on_accent) } else { word };
        let r = ui.add_enabled(!locked, egui::Button::new(word).selected(adapt == Adapt::Adapts));
        let on = adapt != Adapt::Adapts;
        let (label, tip) = (
            trf("{word}, the fills in {name}", &[("word", adapt.word()), ("name", name)]),
            if on { tr("Press to let them all re-arrange around roads and rivers.") } else { tr("Press to freeze them as they are.") },
        );
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, !locked, adapt == Adapt::Adapts, &label));
        ui.ctx().accesskit_node_builder(r.id, |b| {
            b.set_toggled(match adapt {
                Adapt::Adapts => egui::accesskit::Toggled::True,
                Adapt::Frozen => egui::accesskit::Toggled::False,
                Adapt::Mixed => egui::accesskit::Toggled::Mixed,
            });
            b.set_description(tip);
        });
        if r.gained_focus() {
            r.scroll_to_me(None);
        }
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if r.on_hover_text(tip).clicked() && self.edit("scatter.adapt", json!({ "layer": id.0.raw(), "on": on })).is_some() {
            self.say_edit(if on {
                trf("The fills in “{name}” adapt now: they re-arrange around roads and rivers.", &[("name", name)])
            } else {
                trf("The fills in “{name}” are frozen now: they stay as they are.", &[("name", name)])
            });
        }
    }

    pub(crate) fn properties_node_size(&mut self, ui: &mut Ui, t: &Tokens) {
        let Some(map) = self.session.view().0 else { return };
        let map = map.clone();
        let selected = match self.layers.current {
            Some(RowKey::Node(id)) if map.layers().iter().any(|c| c.node(id).is_some()) => Some(id),
            _ => None,
        };
        let layer = selected.or_else(|| self.active_core().and_then(|k| self.worked_on(&map, k)));
        if let Some(id) = layer {
            let Some(node) = map.layers().iter().find_map(|c| c.node(id)) else { return };
            // Folded at first: it is not about what is selected, nor about the tool.
            let words = if node.kind == NodeKind::Group { "Whole group: {name}" } else { "Whole layer: {name}" };
            let name = map.layers().iter().find_map(|c| c.node(id).map(|n| layer_name(c, n))).unwrap_or_default();
            let title = trf(words, &[("name", &name)]);
            form::section(ui, t, ("whole layer", &title), Folds::Closed, None, |ui| self.node_size_row(ui, t, &map, id));
        }
    }

    /// The size of everything in the layer or group `id`, as a row: a factor, typed and applied.
    fn node_size_row(&mut self, ui: &mut Ui, t: &Tokens, map: &Map, id: LayerId) {
        let Some(core) = map.layers().iter().find(|c| c.node(id).is_some()) else { return };
        let Some(node) = core.node(id) else { return };
        let (now, locked) = (node.size_multiplier.unwrap_or(1.0), core.is_locked(id));
        let field_id = egui::Id::unique(("node-size", map.meta().id, id));
        let (loaded, mut typed) = ui.ctx().data_mut(|d| d.get_temp::<(f64, String)>(field_id)).unwrap_or_else(|| (now, form::percent(now)));
        if loaded != now && !ui.memory(|m| m.has_focus(field_id)) {
            typed = form::percent(now);
        }
        let about = tr("Of everything in it: 100 % is as it was made.");
        form::row(ui, t, form::Row { label: tr("Size of all"), note: Some(about), ..Default::default() }, |ui, _| {
            if locked {
                ui.disable();
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = form::GAP;
                let field = ui.add(crate::theme::text_field(&mut typed).id(field_id).desired_width(form::VALUE));
                if field.has_focus() {
                    form::keep_percent(&mut typed);
                }
                ui.ctx().accesskit_node_builder(field.id, |n| {
                    n.set_label(trf("Size of all, {name}", &[("name", &layer_name(core, node))]));
                    n.set_description(tr("From 10 to 1000 %, of all in this layer or group. Enter or Apply confirms it."))
                });
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let apply = ui.button(tr("Apply"));
                ui.ctx().accesskit_node_builder(apply.id, |n| n.set_label(tr("Apply the size of all")));
                if field.has_focus() || apply.has_focus() {
                    self.canvas.region_focus = Some(crate::app::Focus::SheetStart);
                }
                if apply.clicked() || enter {
                    // Applied as it is shown it stays, whatever is rounded away there.
                    let value = if typed.trim() == form::percent(now) { Some(now) } else { form::factor(&typed) }.filter(|n| (0.1..=10.0).contains(n));
                    if let Some(value) = value {
                        if self.edit("layer.set_size_multiplier", json!({"layer":id.0.raw(),"multiplier":value})).is_some() {
                            typed = form::percent(value);
                            self.say_edit(trf("Size of all is now {scale}.", &[("scale", &form::percent_whole(value))]));
                        }
                    } else {
                        self.warn(tr("The size of all is from 10 to 1000 %."));
                    }
                    field.request_focus();
                }
            });
        });
        ui.ctx().data_mut(|d| d.insert_temp(field_id, (now, typed)));
    }

    /// The context bar's opacity (Q7): of the layer new content in the active core layer goes into.
    /// `tight` leaves room for a brush's controls: the layer's name is on hover and in the controls' names only.
    pub(super) fn context_opacity(&mut self, ui: &mut Ui, tight: bool) {
        if self.layer_opacity(ui, tight, Control::Bar) {
            crate::panels::bar_separator(ui);
        }
    }

    /// Whether there is such a layer.
    fn layer_opacity(&mut self, ui: &mut Ui, tight: bool, by: Control) -> bool {
        let Some(map) = self.session.view().0 else { return false };
        let Some(kind) = self.active_core() else { return false };
        let of = map
            .layer(kind)
            .and_then(|core| core.node(self.worked.within(core)).map(|node| (node.id, layer_name(core, node), node.opacity, core.is_locked(node.id))));
        // One the map does not have yet shows it as any new one has it, so that nothing on the bar moves as the first thing is made there.
        let new = || crate::app::next_layer(map).map(|id| (id, tr(kind.english_name()).to_owned(), FULL_OPACITY, true));
        let Some((id, name, now, locked)) = of.or_else(new) else { return false };
        let t = Tokens::get(ui.ctx());
        let shown = trf("Opacity of “{name}”", &[("name", &name)]);
        let tip = trf("“{name}” is where new content in {core} goes.", &[("name", &name), ("core", tr(kind.english_name()))]);
        // Cut short, so a long name leaves the bar's own controls in view; the controls' names
        // keep the whole name.
        ui.scope(|ui| {
            let label = if tight { tr("Opacity") } else { &shown };
            let label = egui::Label::new(RichText::new(label).color(t.text_dim));
            ui.set_max_width(BAR_LABEL);
            ui.add(if tight { label.extend() } else { label.truncate() }).on_hover_text(tip);
        });
        let slider_w = if tight { TIGHT_RAIL } else { 80.0 };
        let typed_w = egui::WidgetText::from("100 %").into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x
            + 2.0 * ui.spacing().button_padding.x
            + ui.spacing().item_spacing.x * 2.0;
        crate::panels::wrap_if_needed(ui, slider_w + typed_w);
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = slider_w.min((ui.available_size_before_wrap().x - typed_w).max(24.0));
            self.opacity_control(ui, Opacity { id, name: &name, now, locked }, by, shown);
        });
        true
    }
}

#[cfg(test)]
mod ordering_tests {
    use super::*;

    #[test]
    fn unchanged_views_reuse_ordering_and_view_or_history_changes_rebuild_it() {
        let mut cache = OrderCache::default();
        let builds = std::cell::Cell::new(0);
        let build = || {
            builds.set(builds.get() + 1);
            Orders::new()
        };
        cache.get(ViewId(1), 2, build);
        let first = builds.get();
        cache.get(ViewId(1), 2, build);
        assert_eq!(builds.get(), first);
        cache.get(ViewId(2), 2, build);
        assert!(builds.get() > first);
        let changed_view = builds.get();
        cache.get(ViewId(2), 1, build);
        assert!(builds.get() > changed_view);
    }
}
