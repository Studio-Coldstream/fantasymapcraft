//! What the object nodes ([`super::nodes`]) keep of every object on the map: where it stands, what it is called, which of
//! those called alike it is, and whether a frame that ends the map cuts it away, which is then seen nowhere: neither counted nor
//! listed. Read whole once a map; after that an edit reads only the objects it changed, and counts again only
//! the names they had or have, so a pan or a zoom reads no object and an edit elsewhere numbers nothing.
//!
//! A name on the map (a label) stands where its letters are drawn, which may be far off the point it is placed by; without letters,
//! at that point. A change of the look or of how large names are drawn works out all of them anew, and reads nothing else. That takes
//! as long as drawing them, so it is done a few a frame ([`Census::go_on`]); each stands where it stood before until then.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_i18n::Lang;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::{CancelToken, NoProgress, ViewId, Work};
use fantasymapcraft_doc::{CoreKind, LayerId, Map, Object, Payload};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_tools::interact::select::{Extents, Inputs, Letters, allowance, anchor, cut_away, letters_of};
use fantasymapcraft_tools::object::is_tombstone;

use super::select::label;

/// The bands the page's height is cut into for the order.
const ROWS: f64 = 32.0;

/// An object's place in the way through the map: its band of the page, its x and its id.
pub(super) type Order = (i64, i64, ObjectId);

/// What makes objects alike: their layer, the fill they are symbols of, and the name they are announced by.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Called {
    core: CoreKind,
    fill: Option<ObjectId>,
    pub name: Box<str>,
}

/// An object on the map; a tombstone is none.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub at: GridPoint,
    pub core: CoreKind,
    /// The user layer it is in.
    pub node: LayerId,
    /// The fill it is a symbol of.
    pub fill: Option<ObjectId>,
    pub called: Arc<Called>,
    /// Whether the map's frame cuts it away whole.
    pub cut: bool,
    /// Whether it is a name, which [`Census::letters`] knows more of.
    pub name: bool,
}

/// How many names' letters are worked out in one frame: each takes some tenths of a millisecond, as when it is drawn.
const AT_ONCE: usize = 8;

/// Where a name is asked for: its core and user layer, and its id.
type Named = (CoreKind, LayerId, ObjectId);

/// Runs `ask` with what objects are drawn with, on an allowance of its own; nothing is found without that.
fn asked<T: Default>(inputs: Option<&Inputs<'_>>, ask: impl FnOnce(&Inputs<'_>, &mut Work<'_>) -> T) -> T {
    let cancel = CancelToken::new();
    inputs.map(|inputs| ask(inputs, &mut Work::new(allowance(), &cancel, &NoProgress))).unwrap_or_default()
}

/// Whether what is drawn of an object of both `old` and `map` is the same while the object is: the look, the sizes of the map and of
/// every layer and group, which an effective scale is made of, and what is shown. An edit of no layer shares them all.
fn drawn_alike(old: &Map, map: &Map) -> bool {
    old.look() == map.look()
        && old.settings() == map.settings()
        && old.meta().grid == map.meta().grid
        && (std::ptr::eq(old.layers(), map.layers())
            || std::iter::zip(old.layers(), map.layers()).all(|(a, b)| {
                let of = |n: &fantasymapcraft_doc::LayerNode| (n.id, n.parent, n.visible && n.opacity > 0, n.size_multiplier);
                a.visible == b.visible && a.nodes.iter().map(of).eq(b.nodes.iter().map(of))
            }))
}

#[derive(Default)]
pub(super) struct Census {
    /// The map this is of, as it was then (its objects are shared with the map's later versions), and the language of its names.
    of: Option<(ViewId, Lang, Map)>,
    seen: BTreeMap<ObjectId, Seen>,
    /// The names among them, each with its letters where they could be drawn.
    names: BTreeMap<ObjectId, Option<Letters>>,
    /// Those whose letters are to be worked out, and the layer each is in.
    waiting: BTreeMap<ObjectId, (CoreKind, LayerId)>,
    /// The objects of each name, in order.
    alike: BTreeMap<Arc<Called>, Vec<Order>>,
    /// How many symbols each fill has.
    symbols: BTreeMap<ObjectId, usize>,
    /// The bytes `alike` holds: its entries, their names and the room their lists have taken.
    named: usize,
    /// The digest of what the objects were last drawn with ([`Inputs::digest`]).
    drawn_with: Option<[u8; 32]>,
}

/// The most bytes a B-tree of `len` entries of `T` takes: its nodes are at least five elevenths full, and their links are a tenth more.
fn tree<T>(len: usize) -> usize {
    len * size_of::<T>() * 5 / 2
}

/// The bytes a name and the objects called so take.
fn held(called: &Called, same: &Vec<Order>) -> usize {
    // Beside a shared value stand two counts.
    let shared = size_of::<Called>() + 2 * size_of::<usize>();
    tree::<(Arc<Called>, Vec<Order>)>(1) + shared + called.name.len() + same.capacity() * size_of::<Order>()
}

/// The fill symbol `object` belongs to, if it is one of a fill's.
fn fill_of(object: &Object) -> Option<ObjectId> {
    match object.payload() {
        Payload::Instance { area, .. } => area.as_ref().map(|(fill, _)| *fill),
        _ => None,
    }
}

/// What `object` is announced by where others are called the same: a symbol its name alone, the rest what they are too.
fn called(map: &Map, object: &Object, core: CoreKind) -> String {
    let name = match object.payload() {
        Payload::Instance { .. } => crate::i18n::object_name(object),
        _ => String::new(),
    };
    if name.is_empty() { label(map, object.id(), Some(core)) } else { name }
}

/// What the order goes by, of object `id` of `map` at `p`.
fn order(map: &Map, p: GridPoint, id: ObjectId) -> Order {
    let e = map.meta().extent;
    let band = ((e.max().y - e.min().y) as f64 / ROWS).max(1.0);
    (((p.y - e.min().y) as f64 / band).floor() as i64, p.x, id)
}

/// Every object of `map` with the layer it is in, in the map's order.
fn places(map: &Map) -> impl DoubleEndedIterator<Item = (ObjectId, (CoreKind, LayerId))> + '_ {
    map.layers().iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().map(|id| (*id, (c.kind, n.id)))))
}

/// Where the objects are now that are not in the same layer in `old` and `map`: `None` for one in no layer any more.
fn moved(old: &Map, map: &Map) -> BTreeMap<ObjectId, Option<(CoreKind, LayerId)>> {
    if std::ptr::eq(old.layers(), map.layers()) {
        return BTreeMap::new();
    }
    // What both begin and end with has not moved: an edit of a few leaves a few between.
    let count = |m: &Map| m.layers().iter().flat_map(|c| &c.nodes).map(|n| n.objects().len()).sum::<usize>();
    let (was, is) = (count(old), count(map));
    let head = places(old).zip(places(map)).take_while(|(a, b)| a == b).count();
    let tail = places(old).rev().zip(places(map).rev()).take(was.min(is) - head).take_while(|(a, b)| a == b).count();
    let before: BTreeMap<ObjectId, _> = places(old).skip(head).take(was - head - tail).collect();
    let mut out: BTreeMap<ObjectId, _> = before.keys().map(|id| (*id, None)).collect();
    for (id, place) in places(map).skip(head).take(is - head - tail) {
        if before.get(&id) == Some(&place) {
            out.remove(&id);
        } else {
            out.insert(id, Some(place));
        }
    }
    out
}

impl Census {
    /// Brings it up to `map` (of `view`), and says how many objects were read for it. `inputs` say what they are drawn with.
    pub fn follow(&mut self, map: &Map, view: ViewId, inputs: Option<&Inputs<'_>>) -> usize {
        let lang = crate::i18n::lang();
        if self.of.as_ref().is_some_and(|(v, l, _)| (*v, *l) == (view, lang)) {
            return 0;
        }
        // Another language calls everything otherwise, and another page orders it otherwise.
        let end = fantasymapcraft_derive::map_end;
        let known = self.of.take().filter(|(_, l, old)| *l == lang && old.meta().extent == map.meta().extent && end(old) == end(map));
        let with = inputs.and_then(Inputs::digest);
        let alike = known.as_ref().is_some_and(|(_, _, old)| self.drawn_with == with && drawn_alike(old, map));
        // Without a frame that ends the map, how large anything but a name is drawn is no matter.
        let known = known.filter(|_| alike || end(map).is_none());
        let (places, changed) = match &known {
            Some((_, _, old)) => (moved(old, map), old.objects().changed_ids(map.objects())),
            None => {
                *self = Census::default();
                (places(map).map(|(id, place)| (id, Some(place))).collect(), BTreeSet::new())
            }
        };
        // One not known, in the layer it was in, was a tombstone: an undo, or its fill let go of hand edits, made it a symbol again.
        let back: BTreeSet<ObjectId> = changed.iter().filter(|id| !places.contains_key(id) && !self.seen.contains_key(id)).copied().collect();
        let back: BTreeMap<ObjectId, (CoreKind, LayerId)> =
            if back.is_empty() { BTreeMap::new() } else { self::places(map).filter(|(id, _)| back.contains(id)).collect() };
        let again = self.names.keys().filter(|_| !alike).copied();
        let mut ids: BTreeSet<ObjectId> = places.keys().copied().chain(changed).chain(again).collect();
        let place_of = |seen: &BTreeMap<ObjectId, Seen>, id: ObjectId| match places.get(&id) {
            Some(place) => *place,
            None => seen.get(&id).map(|s| (s.core, s.node)).or_else(|| back.get(&id).copied()),
        };
        for &id in &ids {
            let place = place_of(&self.seen, id).filter(|_| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Label(_))));
            if let Some(place) = place {
                // Until its letters are worked out again it stands where they were.
                self.names.entry(id).or_default();
                self.waiting.insert(id, place);
            } else {
                self.names.remove(&id);
                self.waiting.remove(&id);
            }
        }
        let mut outside = BTreeSet::new();
        if end(map).is_some() {
            let rest = ids.iter().filter(|id| !self.names.contains_key(id)).copied().collect();
            outside = asked(inputs, |inputs, work| cut_away(inputs, &rest, &mut Extents::new(), work));
        }
        ids.extend(self.work_out(inputs));
        self.read(map, &ids, place_of, &outside);
        self.of = Some((view, lang, map.clone()));
        self.drawn_with = with;
        ids.len()
    }

    /// Works out where the letters of the next few names waiting are, and takes them. The map is the one it
    /// was last brought up to ([`Census::follow`]).
    pub fn go_on(&mut self, map: &Map, inputs: Option<&Inputs<'_>>) {
        let ids = self.work_out(inputs);
        self.read(map, &ids, |seen, id| seen.get(&id).map(|s| (s.core, s.node)), &BTreeSet::new());
    }

    /// Whether the letters of some names are still to be worked out.
    pub fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The letters of the first [`AT_ONCE`] names waiting; which those were.
    fn work_out(&mut self, inputs: Option<&Inputs<'_>>) -> BTreeSet<ObjectId> {
        let some: Vec<Named> = self.waiting.iter().take(AT_ONCE).map(|(id, (core, node))| (*core, *node, *id)).collect();
        if some.is_empty() {
            return BTreeSet::new();
        }
        let ids: BTreeSet<ObjectId> = some.iter().map(|(.., id)| *id).collect();
        let found = asked(inputs, |inputs, work| letters_of(inputs, some, work));
        for id in &ids {
            self.waiting.remove(id);
            self.names.insert(*id, found.get(id).copied());
        }
        ids
    }

    /// Reads the objects `ids` of `map` anew, each in the layer `place_of` says, those `outside` cut away; a name as its letters are.
    fn read(
        &mut self,
        map: &Map,
        ids: &BTreeSet<ObjectId>,
        place_of: impl Fn(&BTreeMap<ObjectId, Seen>, ObjectId) -> Option<(CoreKind, LayerId)>,
        outside: &BTreeSet<ObjectId>,
    ) {
        let mut extents = Extents::new();
        // The names to count again: who left each, and who joined it.
        let mut turned: BTreeMap<Arc<Called>, (BTreeSet<Order>, Vec<Order>)> = BTreeMap::new();
        for &id in ids {
            let letters = self.names.get(&id).copied().flatten();
            let now = place_of(&self.seen, id).and_then(|(core, node)| {
                let object = map.object(id).filter(|o| !is_tombstone(o))?;
                let (at, fill) = (letters.map(|l| l.middle).or_else(|| anchor(map, object, &mut extents))?, fill_of(object));
                let called = Arc::new(Called { core, fill, name: called(map, object, core).into() });
                // One copy of a name that many have.
                let kept = self.alike.get_key_value(&called).map(|(k, _)| k).or_else(|| turned.get_key_value(&called).map(|(k, _)| k)).cloned();
                Some(Seen {
                    at,
                    core,
                    node,
                    fill,
                    called: kept.unwrap_or(called),
                    cut: letters.is_some_and(|l| l.cut) || outside.contains(&id),
                    name: self.names.contains_key(&id),
                })
            });
            let before = match &now {
                Some(now) => self.seen.insert(id, now.clone()),
                None => self.seen.remove(&id),
            };
            if let (Some(a), Some(b)) = (&before, &now)
                && (a.at, &a.called, a.cut) == (b.at, &b.called, b.cut)
            {
                continue;
            }
            if let Some(s) = before.filter(|s| !s.cut) {
                if let Some(n) = s.fill.and_then(|fill| self.symbols.get_mut(&fill)) {
                    *n = n.saturating_sub(1);
                }
                turned.entry(s.called).or_default().0.insert(order(map, s.at, id));
            }
            if let Some(s) = now.filter(|s| !s.cut) {
                if let Some(fill) = s.fill {
                    *self.symbols.entry(fill).or_default() += 1;
                }
                turned.entry(s.called).or_default().1.push(order(map, s.at, id));
            }
        }
        for (called, (left, joined)) in turned {
            let mut same = self.alike.remove(&called).inspect(|same| self.named -= held(&called, same)).unwrap_or_default();
            if !left.is_empty() {
                same.retain(|o| !left.contains(o));
            }
            same.extend(joined);
            // Those that stayed are in order already.
            same.sort();
            // Most of them gone, their room goes too.
            if same.capacity() > 4 * same.len().max(4) {
                same.shrink_to(2 * same.len());
            }
            if !same.is_empty() {
                self.named += held(&called, &same);
                self.alike.insert(called, same);
            }
        }
        self.symbols.retain(|_, n| *n > 0);
    }

    /// Object `id`; `None` for a tombstone, and for one not on the map.
    pub fn get(&self, id: ObjectId) -> Option<&Seen> {
        self.seen.get(&id)
    }

    /// Where the letters of name `id` are; `None` for anything else, and a name without.
    pub fn letters(&self, id: ObjectId) -> Option<&Letters> {
        self.names.get(&id)?.as_ref()
    }

    /// The objects of layer `core` that the map's frame leaves something of, with what they are ordered by.
    pub fn of_layer(&self, core: CoreKind) -> impl Iterator<Item = (Order, &Seen)> + '_ {
        let map = self.of.as_ref().map(|(_, _, map)| map);
        self.seen.iter().filter(move |(_, s)| s.core == core && !s.cut).filter_map(move |(id, s)| Some((order(map?, s.at, *id), s)))
    }

    /// Which of the objects called as `id` it is, from 1, and how many there are; `None` for one alone in its name, or cut away.
    pub fn number(&self, id: ObjectId) -> Option<(usize, usize)> {
        let ((_, _, map), seen) = (self.of.as_ref()?, self.seen.get(&id).filter(|s| !s.cut)?);
        let same = self.alike.get(&seen.called).filter(|s| s.len() > 1)?;
        Some((same.binary_search(&order(map, seen.at, id)).ok()? + 1, same.len()))
    }

    /// How many symbols fill `id` has, but for those the map's frame cuts away.
    pub fn symbols(&self, id: ObjectId) -> usize {
        self.symbols.get(&id).copied().unwrap_or(0)
    }

    /// What it holds, for the caches; the map it is of is the session's.
    pub fn bytes(&self) -> u64 {
        (tree::<(ObjectId, Seen)>(self.seen.len())
            + tree::<(ObjectId, Option<Letters>)>(self.names.len())
            + tree::<Named>(self.waiting.len())
            + self.named
            + tree::<(ObjectId, usize)>(self.symbols.len())) as u64
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_engine::{Authority, Call, Caller, Registry, Session};
    use serde_json::{Value, json};

    use super::*;

    /// Whether `tool` took `params`.
    fn tried(session: &mut Session, registry: &Registry, tool: &str, params: Value) -> bool {
        let (authority, cancel) = (Authority::without_files(Caller::Ui), fantasymapcraft_derive::CancelToken::new());
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
        let done = registry.admit(session, tool, params, &call).is_ok();
        let _ = session.commit_ready();
        done
    }

    fn run(session: &mut Session, registry: &Registry, tool: &str, params: Value) {
        assert!(tried(session, registry, tool, params.clone()), "{tool} {params}");
    }

    /// A World map that is all land.
    fn world(registry: &Registry) -> Session {
        let packs = fantasymapcraft_tools::packs::host_packs().unwrap();
        let look = fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap();
        let mut session = Session::new().with_packs(packs).with_look(look).with_fonts(fantasymapcraft_tools::host_fonts());
        run(&mut session, registry, "map.new", json!({ "kind": "world" }));
        run(&mut session, registry, "land.fill_polygon", json!({ "rings": [[[-1000, -1000], [1000, -1000], [1000, 1000], [-1000, 1000]]] }));
        session
    }

    /// Brings `census` up to `session`'s map as the canvas does; how many objects were read.
    fn follow(census: &mut Census, session: &Session, view: u64) -> usize {
        let (map, inputs) = (session.map().unwrap(), Inputs::of_session(session).unwrap());
        let read = census.follow(map, ViewId(view), Some(&inputs));
        while census.waits() {
            census.go_on(map, Some(&inputs));
        }
        read
    }

    /// Follows `session`'s map, and holds the census against one made afresh; how many objects were read.
    fn check(census: &mut Census, session: &Session, view: u64, what: &str) -> usize {
        let read = follow(census, session, view);
        let mut fresh = Census::default();
        follow(&mut fresh, session, view);
        let differ = |id: &&ObjectId| census.seen.get(id) != fresh.seen.get(id);
        let odd: BTreeSet<ObjectId> = census.seen.keys().chain(fresh.seen.keys()).filter(differ).copied().collect();
        assert!(odd.is_empty(), "after {what}: {odd:?} are not as read afresh");
        assert!(census.names == fresh.names, "after {what}: letters elsewhere than drawn afresh");
        assert!(census.alike == fresh.alike && census.symbols == fresh.symbols, "after {what}: other numbers than read afresh");
        assert!(least(census) <= census.bytes(), "after {what}: {} bytes counted of at least {}", census.bytes(), least(census));
        assert!(census.bytes() <= 8 * fresh.bytes(), "after {what}: {} bytes kept where {} do", census.bytes(), fresh.bytes());
        read
    }

    /// The least it holds: its entries, and the room its lists and names have taken.
    fn least(census: &Census) -> u64 {
        let lists: usize = census.alike.iter().map(|(k, v)| k.name.len() + v.capacity() * size_of::<Order>()).sum();
        (lists + census.seen.len() * size_of::<(ObjectId, Seen)>()) as u64
    }

    /// The live symbols of fills, in id order.
    fn of_fills(map: &Map) -> Vec<ObjectId> {
        map.objects().iter().filter(|o| fill_of(o).is_some() && !is_tombstone(o)).map(|o| o.id()).collect()
    }

    /// Followed from edit to edit it knows what one made afresh does, and reads few objects for an edit of one: none of the
    /// many symbols for a name placed among them.
    #[test]
    fn an_edit_reads_only_what_it_changed_and_everything_is_numbered_as_if_read_afresh() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = world(&registry);
        let more: Vec<Value> = (1..300).map(|i| json!({ "x": (i % 20) * 50 - 500, "y": (i / 20) * 50 - 400 })).collect();
        run(&mut session, &registry, "symbol.place", json!({ "slot": "tree.broadleaf", "x": -500, "y": -400, "more": more }));
        let mut census = Census::default();
        assert!(follow(&mut census, &session, 0) >= 300);
        let nth = |session: &Session, n: usize| {
            let layer = session.map().unwrap().layer(CoreKind::WorldTerrain).unwrap();
            layer.nodes[0].objects()[n].raw()
        };
        let ids = [nth(&session, 7), nth(&session, 150), nth(&session, 299)];
        let area = json!([[[-300, 500], [300, 500], [300, 900], [-300, 900]]]);
        let edits = [
            ("label.add", json!({ "text": "Mirewood", "style": "names.water", "anchor": { "point": [0, 0] } })),
            ("symbol.place", json!({ "slot": "tree.broadleaf", "x": 10, "y": 10 })),
            ("object.rename", json!({ "id": ids[0], "name": "The old oak" })),
            ("object.move", json!({ "ids": [ids[1]], "move_by": [300, 200] })),
            ("object.delete", json!({ "ids": [ids[2]] })),
            ("label.add", json!({ "text": "Mirewood", "style": "names.water", "anchor": { "point": [90, 0] } })),
            // Before there is a fill, whose symbols it would space anew.
            ("map.set_scale", json!({ "map_scale": 1.5 })),
            ("scatter.fill", json!({ "polygon": area, "mix": [{ "slot": "tree.broadleaf" }], "spacing": 4, "seed": 3 })),
            ("layer.group", json!({ "ids": [ids[0], ids[1]], "name": "Old trees" })),
        ];
        for (i, (tool, params)) in edits.into_iter().enumerate() {
            run(&mut session, &registry, tool, params);
            let read = check(&mut census, &session, i as u64 + 1, tool);
            assert!(read < 100, "{tool} reads {read}");
            if tool == "label.add" {
                assert_eq!(read, 1, "a name is all that a name changes");
            }
            if tool == "map.set_scale" {
                assert_eq!(read, census.names.len(), "how large names are drawn is where their letters are, and nothing else's place");
            }
        }
        assert!(census.symbols.values().any(|n| *n > 0), "a fill was made");
        // One of a fill's symbols deleted leaves a tombstone in its layer, which an undo turns into the symbol again.
        let tree = of_fills(session.map().unwrap())[0];
        run(&mut session, &registry, "object.delete", json!({ "ids": [tree.raw()] }));
        check(&mut census, &session, 50, "a fill's symbol deleted");
        assert!(census.get(tree).is_none());
        for i in 0..9 {
            run(&mut session, &registry, "history.undo", Value::Null);
            check(&mut census, &session, 100 + i, "an undo");
            assert!(i > 0 || census.number(tree).is_some(), "the symbol is back, with its number");
        }
        assert_eq!(follow(&mut census, &session, 108), 0, "the same view is not read again");
    }
    /// Any mix of edits, undos and redos leaves it as one made afresh. `FMC_CENSUS_SEED` runs one seed, which a failure names.
    #[test]
    fn a_long_mix_of_edits_undos_and_redos_leaves_it_as_read_afresh() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let seeds = match std::env::var("FMC_CENSUS_SEED").ok().and_then(|s| s.parse().ok()) {
            Some(seed) => vec![seed],
            None => (1..=6).collect::<Vec<u64>>(),
        };
        let all = seeds.len() > 1;
        let mut done: BTreeMap<&str, usize> = BTreeMap::new();
        for seed in seeds {
            println!("FMC_CENSUS_SEED={seed}");
            mix(&registry, seed, &mut done);
        }
        for what in KINDS.into_iter().chain([CUT]) {
            assert!(!all || done.contains_key(what), "{what} was never done: {done:?}");
        }
    }

    /// Not done by an edit alone: something cut away beside something that is not.
    const CUT: &str = "cut away";
    const KINDS: [&str; 27] = [
        "a fill",
        "a fill changed",
        "a fill hidden",
        "a fill locked",
        "a fill derived again",
        "a fill let go of its hand edits",
        "a fill deleted",
        "a fill's symbol deleted",
        "a fill's symbol moved",
        "a fill's symbol restyled",
        "a symbol",
        "a name",
        "a road",
        "deleted",
        "moved",
        "named",
        "copied",
        "locked",
        "grouped",
        "a layer added",
        "a layer moved",
        "a layer removed",
        "a layer hidden",
        "a look",
        "a frame",
        "undone",
        "redone",
    ];

    fn mix(registry: &Registry, seed: u64, done: &mut BTreeMap<&'static str, usize>) {
        let mut state = seed;
        // SplitMix64.
        let mut below = |n: usize| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) % n.max(1) as u64) as usize
        };
        let mut session = world(registry);
        let mut census = Census::default();
        let slots = ["tree.broadleaf", "terrain.mountain", "terrain.hill"];
        for step in 0..160 {
            let map = session.map().unwrap();
            let live: Vec<ObjectId> = map.objects().iter().filter(|o| fill_of(o).is_none() && !is_tombstone(o)).map(|o| o.id()).collect();
            let fills: Vec<ObjectId> = map.objects().iter().filter(|o| matches!(o.payload(), Payload::FillArea(_))).map(|o| o.id()).collect();
            let trees = of_fills(map);
            let nodes: Vec<LayerId> = map.layers().iter().flat_map(|c| &c.nodes).map(|n| n.id).collect();
            let mut any = |of: &[ObjectId]| of.get(below(of.len())).map_or(0, |id| id.raw());
            let (one, two, fill, tree) = (any(&live), any(&live), any(&fills), any(&trees));
            let node = nodes[below(nodes.len())].0.raw();
            let (x, y) = (below(1900) as i64 - 950, below(1900) as i64 - 950);
            let (slot, on) = (slots[below(slots.len())], below(3) > 0);
            // The first steps make what the others change.
            let kind = if step < 4 { ["a fill", "a symbol", "a name", "a fill"][step] } else { KINDS[below(KINDS.len())] };
            // Fills enough to work on.
            let kind = if kind == "a fill deleted" && fills.len() < 4 { "a fill" } else { kind };
            let (tool, params) = match kind {
                "a fill" => {
                    let area = json!([[[x, y], [x + 400, y], [x + 400, y + 300], [x, y + 300]]]);
                    ("scatter.fill", json!({ "polygon": area, "mix": [{ "slot": slot }], "spacing": 2, "keep_on_land": false, "seed": step }))
                }
                "a fill changed" => ("scatter.update", json!({ "fill": fill, "spacing": 1 + below(3), "mix": [{ "slot": slot }] })),
                "a fill hidden" => ("scatter.update", json!({ "fill": fill, "visible": on })),
                "a fill locked" => ("object.set_locked", json!({ "ids": [fill], "locked": !on })),
                "a fill derived again" => ("scatter.rederive", json!({ "fill": fill })),
                "a fill let go of its hand edits" => ("scatter.release", json!({ "fill": fill })),
                "a fill deleted" => ("object.delete", json!({ "ids": [fill] })),
                "a fill's symbol deleted" => ("object.delete", json!({ "ids": [tree] })),
                "a fill's symbol moved" => ("object.move", json!({ "ids": [tree], "move_by": [20, 10] })),
                "a fill's symbol restyled" => ("object.restyle", json!({ "ids": [tree], "role": "ink", "colour": "#6d7c49" })),
                "a symbol" => {
                    let more: Vec<Value> = (0..below(30)).map(|k| json!({ "x": x + k as i64 * 5, "y": y })).collect();
                    ("symbol.place", json!({ "slot": slot, "x": x, "y": y, "more": more }))
                }
                "a name" => ("label.add", json!({ "text": (["Mirewood", "Oldford"][below(2)]), "style": "names.water", "anchor": { "point": [x, y] } })),
                "a road" => ("route.draw", json!({ "class": "road", "steps": [[x, y], [x + 90, y + 50]] })),
                "deleted" => ("object.delete", json!({ "ids": if one == two { vec![one] } else { vec![one, two] } })),
                "moved" => ("object.move", json!({ "ids": [one], "move_by": [x / 4, y / 4] })),
                "named" => ("object.rename", json!({ "id": one, "name": (["Broadleaf", "Mountain", "The old oak"][below(3)]) })),
                "copied" => ("object.duplicate", json!({ "ids": [one], "offset": [30, 30] })),
                "locked" => ("object.set_locked", json!({ "ids": [one], "locked": !on })),
                "grouped" => ("layer.group", json!({ "ids": if one == two { vec![one] } else { vec![one, two] }, "name": "Some" })),
                "a layer added" => ("layer.add", json!({ "core": (["world.terrain", "world.places"][below(2)]), "name": "More", "group": !on })),
                "a layer moved" => ("layer.move", json!({ "layer": node, "to": below(3) })),
                "a layer removed" => ("layer.remove", json!({ "layer": node })),
                "a layer hidden" => ("layer.set_visible", json!({ "layer": node, "on": on })),
                "a look" => {
                    let (pack, look) = [("world-pencil", "graphite"), ("world-parchment", "parchment")][below(2)];
                    ("look.apply", json!({ "pack": pack, "look": look }))
                }
                // As far in as it goes, so that it cuts much away; now and then the map goes on.
                "a frame" => ("finish.frame", json!({ "inset": 100 + below(400), "outside": if below(4) > 0 { "paper" } else { "map" } })),
                "redone" => ("history.redo", Value::Null),
                _ => ("history.undo", Value::Null),
            };
            // Taken back a few at a time, so that a redo has steps to do again.
            if kind == "redone" {
                tried(&mut session, registry, "history.undo", Value::Null);
            }
            let times = if matches!(kind, "undone" | "redone") { 1 + below(4) } else { 1 };
            for _ in 0..times {
                if tried(&mut session, registry, tool, params.clone()) {
                    *done.entry(kind).or_default() += 1;
                }
                // Not at every step, as the window follows only what it draws.
                if below(4) > 0 {
                    check(&mut census, &session, session.view().1.0, &format!("{kind}, step {step} of FMC_CENSUS_SEED={seed}"));
                    if census.seen.values().any(|s| s.cut) && census.seen.values().any(|s| !s.cut) {
                        *done.entry(CUT).or_default() += 1;
                    }
                }
            }
        }
        check(&mut census, &session, u64::MAX, &format!("the end of FMC_CENSUS_SEED={seed}"));
    }

    /// Memory taken for a great many objects called alike is given back once they are gone, and a long name counts for its length.
    #[test]
    fn what_is_held_is_counted_and_given_back() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = world(&registry);
        let more: Vec<Value> = (1..1000).map(|i| json!({ "x": (i % 40) * 20 - 500, "y": (i / 40) * 20 - 400 })).collect();
        run(&mut session, &registry, "symbol.place", json!({ "slot": "tree.broadleaf", "x": -500, "y": -400, "more": more }));
        let mut census = Census::default();
        follow(&mut census, &session, 0);
        let many = census.bytes();
        let ids: Vec<u64> = session.map().unwrap().layer(CoreKind::WorldTerrain).unwrap().nodes[0].objects().iter().map(|id| id.raw()).collect();
        for (i, some) in ids[2..].chunks(500).enumerate() {
            run(&mut session, &registry, "object.delete", json!({ "ids": some }));
            follow(&mut census, &session, 1 + i as u64);
        }
        assert!(least(&census) <= census.bytes(), "{} bytes counted of at least {}", census.bytes(), least(&census));
        assert!(census.bytes() * 20 < many, "{} bytes are kept of {many}", census.bytes());
        let before = census.bytes();
        run(&mut session, &registry, "object.rename", json!({ "id": ids[0], "name": "o".repeat(250) }));
        follow(&mut census, &session, 9);
        assert!(census.bytes() >= before + 250);
    }
}
