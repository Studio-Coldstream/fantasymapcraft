//! `battle.number_rooms` (R7 B6, N-B-09): numbers a Battle map's rooms in reading order.
//!
//! A number is an ordinary label of the Notes layer in the look's style for room numbers (`LabelClass::RoomNumber`),
//! which `derive` draws on a disc, so it is moved, rewritten, restyled and deleted as any label is. A room's number is
//! the first such label standing in it (bottom to top), whatever it says: a number written by hand (`3a`) counts.
//!
//! **Which rooms.** Every room without a number; but a passage ([`is_passage`]) only when asked (`passages`), and then
//! said. Numbers given are the lowest no number label of the map has, so the others stay as they are. With `renumber`,
//! the rooms' plain numbers are written again in reading order, where they stand; one that is locked or not a plain
//! number stays, as do numbers outside every room, and their numbers are not given twice; a room's second plain number
//! (left when two rooms were joined) goes.
//!
//! **Reading order** ([`reading_order`]): rows top to bottom, each left to right. A row is the topmost room left and
//! every room whose middle is above that one's foot.
//!
//! **Where a number stands** ([`place`]): as near the room's middle as it can be in a whole disc off the walls, what the
//! symbols there draw (not their shadows) and the text; with air round it, or where there is none with just the room it
//! takes; else in the middle.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{Align, CoreKind, Label, LabelAnchor, LabelOverrides, Map, ObjectContent, Payload, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{ItemId, LabelClass, Look, Mode, Pack, Theme};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{failed, lit, target_layer};
use crate::rooms::{Seen, Segment};

/// The highest number a room may be given.
const MAX_NUMBER: u32 = 99_999;
/// A passage is at most this many cells wide, and at least this many times as long as wide.
const PASSAGE_CELLS: f64 = 2.1;
const PASSAGE_LONG: f64 = 3.0;
/// The radii round a number kept clear, in cells: with air round its disc, and the disc alone.
const CLEAR: [f64; 2] = [0.45, 0.36];
/// The pieces of a cell what is drawn is taken in whole ones of.
const PIECES: f64 = 8.0;
/// How far apart the places tried are, in cells, and the most of them across and down a room.
const STEP: f64 = 0.25;
const PLACES: f64 = 32.0;
/// A drawing of more pieces of cells than this, as large as a room, is ground to stand on.
const MOST_PIECES: i64 = 1 << 16;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "battle.number_rooms",
    title: "Number rooms",
    summary: "Puts a number in every room of a Battle map that has none, in reading order, as labels on its Notes layer, in one undo step. Each stands near the room's middle, clear of the props there. Numbers already there stay, unless `renumber` writes them again in order. Long narrow passages get none unless `passages` asks for them.",
    beginner: "Number the rooms of a battle map.",
    area: Area::Battle,
    modes: ModeSet::BATTLE,
    effects: Effects::EDITS,
    params: Params::of::<NumberRooms>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run: number_rooms,
}];

/// `battle.number_rooms`' parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NumberRooms {
    /// The lowest number to give; 1 when left out.
    #[serde(default)]
    pub start: Option<u32>,
    /// Write the rooms' numbers again in reading order, each where it stands. A number that is locked or has more than
    /// digits in it stays.
    #[serde(default)]
    pub renumber: bool,
    /// Number long narrow passages too.
    #[serde(default)]
    pub passages: bool,
    /// The user layer of Notes new numbers go into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for NumberRooms {
    fn check(&self) -> Result<(), ToolError> {
        match self.start {
            Some(n) if !(1..=MAX_NUMBER).contains(&n) => Err(fantasymapcraft_engine::invalid!("start", "must be a number from 1 to 99999")),
            _ => Ok(()),
        }
    }
}

/// What is drawn anywhere may be in a number's way.
fn deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let rooms = map.and_then(crate::rooms::seen).map_or(0, |s| s.rooms.len());
    let mut set = ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::BattleNotes)]), u32::try_from(rooms).unwrap_or(u32::MAX));
    set.reads.extend(&Keys::whole_map());
    set
}

/// The themes a Battle map's styles are looked up in under `look` with `packs`, as drawing does: the look's own, then
/// every loaded Battle theme.
fn themes<'a>(look: &'a Look, packs: &'a [std::sync::Arc<Pack>]) -> Vec<&'a Theme> {
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
    own.into_iter().chain(packs.iter().flat_map(|p| p.themes().filter(|t| t.modes.contains(&Mode::Battle)))).collect()
}

/// Whether text in the style `id` is a room's number: the first of `themes` that has the style, its aliases followed,
/// sets room numbers in it (what `derive` draws a disc by).
fn is_number(themes: &[&Theme], id: &ItemId) -> bool {
    let found = themes.iter().find_map(|t| Theme::resolve_id(&[*t], id).filter(|at| t.texts.contains_key(*at)).map(|at| (t, at)));
    found.is_some_and(|(t, at)| t.label_classes.get(&LabelClass::RoomNumber).and_then(|n| Theme::resolve_id(&[*t], n)) == Some(at))
}

/// A room as it is numbered: its walls, bounds and the point in its middle.
struct Room<'a> {
    id: u64,
    walls: &'a [Segment],
    lo: [f64; 2],
    hi: [f64; 2],
    mark: [f64; 2],
}

fn rooms(seen: &Seen) -> Vec<Room<'_>> {
    let bounds = |walls: &[Segment]| {
        walls
            .iter()
            .flat_map(|(a, b)| [a, b])
            .fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
    };
    seen.rooms
        .iter()
        .filter_map(|(id, walls)| {
            let (lo, hi) = bounds(walls);
            Some(Room { id: *id, walls, lo, hi, mark: seen.room_mark(*id)? })
        })
        .collect()
}

/// `rooms` in reading order (see the [module](self) docs).
fn reading_order(mut rooms: Vec<Room<'_>>) -> Vec<Room<'_>> {
    rooms.sort_by(|a, b| a.lo[1].total_cmp(&b.lo[1]).then(a.lo[0].total_cmp(&b.lo[0])).then(a.id.cmp(&b.id)));
    let mut out = Vec::with_capacity(rooms.len());
    while let Some(foot) = rooms.first().map(|r| r.hi[1]) {
        let (mut row, rest): (Vec<_>, Vec<_>) = rooms.into_iter().partition(|r| (r.lo[1] + r.hi[1]) / 2.0 <= foot);
        row.sort_by(|a, b| a.lo[0].total_cmp(&b.lo[0]).then(a.lo[1].total_cmp(&b.lo[1])).then(a.id.cmp(&b.id)));
        out.extend(row);
        rooms = rest;
    }
    out
}

/// Whether a room is a passage: as wide and long as a strip of its area and outline would be, no wider than
/// [`PASSAGE_CELLS`] and [`PASSAGE_LONG`] times as long, however it bends.
fn is_passage(seen: &Seen, room: &Room<'_>, cell: f64) -> bool {
    // Twice the room's area, each wall taken with the room on its left.
    let twice = seen.walls.iter().fold(0.0, |sum, w| {
        let cross = w.a[0] * w.b[1] - w.b[0] * w.a[1];
        sum + if w.left == Some(room.id) { cross } else { 0.0 } - if w.right == Some(room.id) { cross } else { 0.0 }
    });
    let outline: f64 = room.walls.iter().map(|(a, b)| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt()).sum();
    // Width and length add to half the outline and multiply to the area.
    let (quarter, area) = (outline / 4.0, twice.abs() / 2.0);
    let apart = (quarter * quarter - area).max(0.0).sqrt();
    let (wide, long) = (quarter - apart, quarter + apart);
    wide <= PASSAGE_CELLS * cell && long >= PASSAGE_LONG * wide
}

/// What is drawn on the map: the box of each drawing, in whole pieces of cells (its first and last column, its first and last
/// row), from left to right. Every one is kept, and a room asks for its own ([`Drawn::by`]), so that no room's furniture is
/// left out for what stands in the others.
struct Drawn {
    piece: f64,
    boxes: Vec<[[i64; 2]; 2]>,
    /// The last column any box reaches, of those up to and with each.
    reach: Vec<i64>,
}

impl Drawn {
    fn new(boxes: &[GridRect], cell: f64) -> Drawn {
        let piece = cell / PIECES;
        let at = |v: i64| (v as f64 / QUANTA_PER_MU as f64 / piece).floor() as i64;
        let mut boxes: Vec<[[i64; 2]; 2]> = boxes
            .iter()
            .map(|b| [[at(b.min().x), at(b.max().x)], [at(b.min().y), at(b.max().y)]])
            .filter(|[x, y]| (x[1] - x[0] + 1).saturating_mul(y[1] - y[0] + 1) <= MOST_PIECES)
            .collect();
        boxes.sort_unstable();
        // What a symbol draws in many parts often has several of the same pieces.
        boxes.dedup();
        let reach = boxes.iter().scan(i64::MIN, |far, [x, _]| {
            *far = x[1].max(*far);
            Some(*far)
        });
        Drawn { piece, reach: reach.collect(), boxes }
    }

    /// The boxes a disc of `radius` round a place of `room` may meet, each as where it begins and ends across and down.
    fn by(&self, room: &Room<'_>, radius: f64) -> impl Iterator<Item = [[f64; 2]; 2]> {
        let (piece, lo, hi) = (self.piece, room.lo.map(|v| v - radius), room.hi.map(|v| v + radius));
        let ends = move |[a, b]: [i64; 2]| [a as f64 * piece, (b + 1) as f64 * piece];
        let from = self.reach.partition_point(|&far| ends([0, far])[1] < lo[0]);
        self.boxes[from..]
            .iter()
            .map(move |b| b.map(ends))
            .take_while(move |[x, _]| x[0] <= hi[0])
            .filter(move |b| (0..2).all(|i| b[i][1] >= lo[i] && b[i][0] <= hi[i]))
    }
}

/// Where `room`'s number stands (see the [module](self) docs).
fn place(seen: &Seen, room: &Room<'_>, drawn: &Drawn, cell: f64) -> [f64; 2] {
    let along = |i: usize| -> Vec<f64> {
        let (lo, step) = (room.lo[i], (cell * STEP).max((room.hi[i] - room.lo[i]) / PLACES));
        (1..PLACES as u32).map(|n| lo + f64::from(n) * step).take_while(|v| *v < room.hi[i]).collect()
    };
    let (xs, ys) = (along(0), along(1));
    // How far each place is from what is drawn, squared, as far as a number needs to know.
    let most = CLEAR[0] * cell;
    let mut gaps = vec![f64::INFINITY; xs.len() * ys.len()];
    for [x, y] in drawn.by(room, most) {
        let off = |v: f64, [a, b]: [f64; 2]| square((a - v).max(v - b).max(0.0));
        let near = |of: &[f64], [a, b]: [f64; 2]| of.partition_point(|v| *v < a - most)..of.partition_point(|v| *v <= b + most);
        for i in near(&xs, x) {
            for j in near(&ys, y) {
                let gap = &mut gaps[i * ys.len() + j];
                *gap = gap.min(off(xs[i], x) + off(ys[j], y));
            }
        }
    }
    let far = |p: &[f64; 2]| square(p[0] - room.mark[0]) + square(p[1] - room.mark[1]);
    let all = xs.iter().flat_map(|&x| ys.iter().map(move |&y| [x, y]));
    let mut places: Vec<([f64; 2], f64)> = all.zip(gaps).collect();
    places.sort_by(|(a, _), (b, _)| far(a).total_cmp(&far(b)).then(a[1].total_cmp(&b[1])).then(a[0].total_cmp(&b[0])));
    let clear =
        |p: [f64; 2], gap: f64, radius: f64| gap >= square(radius) && room.walls.iter().all(|&s| apart(s, p) >= radius) && seen.room_at(p) == Some(room.id);
    CLEAR.iter().find_map(|r| places.iter().find(|&&(p, gap)| clear(p, gap, r * cell))).map_or(room.mark, |&(p, _)| p)
}

/// How far `p` is from the segment `a`–`b`.
fn apart((a, b): Segment, p: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    (square(p[0] - a[0] - t * d[0]) + square(p[1] - a[1] - t * d[1])).sqrt()
}

fn square(v: f64) -> f64 {
    v * v
}

/// A number label of the map.
struct Number {
    label: ObjectId,
    /// The room it stands in.
    room: Option<u64>,
    /// What it says, when that is only digits.
    plain: Option<u32>,
    locked: bool,
}

/// The map's number labels, bottom to top.
fn numbers(map: &Map, seen: &Seen, themes: &[&Theme], cancel: &CancelToken) -> Result<Vec<Number>, ToolError> {
    let mut styles: BTreeMap<&RefId, bool> = BTreeMap::new();
    let mu = |v: i64| v as f64 / QUANTA_PER_MU as f64;
    let mut out = Vec::new();
    let Some(core) = map.layer(CoreKind::BattleNotes) else { return Ok(out) };
    for node in &core.nodes {
        let layer_locked = core.is_locked(node.id);
        for object in node.objects().iter().filter_map(|&id| map.object(id)) {
            stop(cancel)?;
            let Payload::Label(l) = object.payload() else { continue };
            let LabelAnchor::Point(p) = l.anchor else { continue };
            if !*styles.entry(&l.style).or_insert_with(|| ItemId::new(l.style.as_str()).is_ok_and(|id| is_number(themes, &id))) {
                continue;
            }
            let text = l.text.trim();
            out.push(Number {
                label: object.id(),
                room: seen.room_at([mu(p.x), mu(p.y)]),
                plain: text.parse().ok().filter(|_| text.bytes().all(|b| b.is_ascii_digit())),
                locked: layer_locked || object.locked(),
            });
        }
    }
    Ok(out)
}

/// The labels of the map that number its rooms.
pub(crate) fn number_labels(tx: &Tx<'_>, map: &Map) -> Result<BTreeSet<ObjectId>, ToolError> {
    let packs = fantasymapcraft_derive::map_text_packs(map, tx.packs(), tx.look().ok());
    // Without a look nothing says which style is a number's, and none is told apart.
    let Ok(look) = tx.look() else { return Ok(BTreeSet::new()) };
    let numbers = numbers(map, &crate::rooms::seen(map).unwrap_or_default(), &themes(look, &packs), tx.cancel())?;
    Ok(numbers.into_iter().map(|n| n.label).collect())
}

/// Stops the command when its caller cancelled it.
fn stop(cancel: &CancelToken) -> Result<(), ToolError> {
    if cancel.is_cancelled() { Err(ToolError::Cancelled) } else { Ok(()) }
}

fn number_rooms(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<NumberRooms>(p)?;
    let packs = fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), tx.look().ok());
    let themes = themes(tx.look()?, &packs);
    let given = themes.iter().filter_map(|t| t.label_classes.get(&LabelClass::RoomNumber)).find(|id| is_number(&themes, id));
    let Some(style) = given else {
        return Err(ToolError::Failed(Message::new("The map's look has no text style for room numbers.")));
    };
    let style = RefId::new(style.as_str()).map_err(|e| failed(&e))?;
    let map = tx.map()?;
    let seen = crate::rooms::seen(map).unwrap_or_default();
    if seen.rooms.is_empty() {
        return Err(ToolError::Failed(Message::new("The map has no rooms to number: draw one first.")));
    }
    let layer = target_layer(map, CoreKind::BattleNotes, p.layer)?;
    // The plan keeps sixteenths of its cell.
    let cell = seen.sub * 16.0;
    let numbers = numbers(map, &seen, &themes, tx.cancel())?;
    let mut of_room: BTreeMap<u64, Vec<&Number>> = BTreeMap::new();
    for n in &numbers {
        if let Some(room) = n.room {
            of_room.entry(room).or_default().push(n);
        }
    }
    // A number written again, or taken away as its room's second, gives up what it says.
    let written = |n: &Number| p.renumber && n.room.is_some() && n.plain.is_some() && !n.locked;
    let mut used: BTreeSet<u32> = numbers.iter().filter(|n| !written(n)).filter_map(|n| n.plain).collect();
    let mut next = p.start.unwrap_or(1);
    let mut free = || -> Result<u32, ToolError> {
        while used.contains(&next) {
            next = next.saturating_add(1);
        }
        if next > MAX_NUMBER {
            return Err(fantasymapcraft_engine::invalid!("start", "leaves too few numbers for the rooms"));
        }
        used.insert(next);
        Ok(next)
    };
    let (mut changed, mut gone, mut left, mut new) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for room in reading_order(rooms(&seen)) {
        stop(tx.cancel())?;
        match of_room.get(&room.id).map(Vec::as_slice) {
            // Its number is the first that stays as it is, else the first.
            Some(all @ [first, ..]) if p.renumber => {
                let keeps = all.iter().find(|n| !written(n));
                if keeps.is_none() {
                    let n = free()?;
                    if first.plain != Some(n) {
                        changed.push((room.id, first.label, n));
                    }
                }
                gone.extend(all.iter().filter(|n| written(n) && (keeps.is_some() || n.label != first.label)).map(|n| n.label));
            }
            Some([_, ..]) => {}
            _ if !p.passages && is_passage(&seen, &room, cell) => left.push(room.id),
            _ => new.push((free()?, room)),
        }
    }
    if new.is_empty() && changed.is_empty() && gone.is_empty() {
        return Err(ToolError::Failed(Message::new(match (p.renumber, left.is_empty()) {
            (_, false) => "Every room has its number, but for long narrow passages: `passages` numbers those too.",
            (false, true) => "Every room has its number already: `renumber` numbers them again in order.",
            (true, true) => "The rooms are numbered in order already.",
        })));
    }
    // A map too full to be drawn here is numbered all the same, in its rooms' middles, and that is said.
    let (boxes, unseen) = match if new.is_empty() { Ok(Vec::new()) } else { crate::label_arrange::boxes(tx) } {
        Ok(boxes) => (boxes, false),
        Err(ToolError::Cancelled) => return Err(ToolError::Cancelled),
        Err(_) => (Vec::new(), true),
    };
    let drawn = Drawn::new(&boxes, cell);
    let mut placed: Vec<(u64, u32, [f64; 2])> = Vec::with_capacity(new.len());
    for (n, room) in &new {
        stop(tx.cancel())?;
        placed.push((room.id, *n, place(&seen, room, &drawn, cell)));
    }

    let content = |tx: &Tx<'_>, id: ObjectId| -> Result<ObjectContent, ToolError> {
        Ok(tx.map()?.object(id).ok_or_else(|| crate::symbol::not_found(id.raw()))?.content().clone())
    };
    for &(_, id, n) in &changed {
        let mut content = content(tx, id)?;
        if let Payload::Label(label) = &mut content.payload {
            label.text = n.to_string();
        }
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    for &id in &gone {
        tx.apply(Patch::ObjectRemove { id })?;
    }
    let mut given = Vec::with_capacity(placed.len());
    for (room, n, at) in placed {
        let at = crate::line::grid(tx.map()?, at)?;
        let label = Label {
            text: n.to_string(),
            style: style.clone(),
            anchor: LabelAnchor::Point(GridPoint::new(at.x, at.y)),
            align: Align::Centre,
            overrides: LabelOverrides::default(),
            leader: None,
        };
        label.validate().map_err(|e| failed(&e))?;
        let id = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core: CoreKind::BattleNotes, layer: Some(layer), id, content: ObjectContent::new("Label", Payload::Label(label)) })?;
        given.push((room, id, n));
    }
    // What drawing one says (no fonts, say) is so of all of them.
    let notices = match given.first().or(changed.first()) {
        Some(&(_, id, _)) => crate::label::report(tx, id)?.notices,
        None => Vec::new(),
    };
    let list = |of: &[(u64, ObjectId, u32)]| -> Vec<Value> { of.iter().map(|(room, id, n)| json!({ "room": room, "label": id.raw(), "number": n })).collect() };
    let mut out = Outcome::value(json!({
        "numbered": list(&given),
        "renumbered": list(&changed),
        "removed": gone.iter().map(|id| id.raw()).collect::<Vec<_>>(),
        "passages": left,
    }));
    out.notices = notices;
    if unseen {
        out.notices.push(Message::new("What stands in the rooms could not be looked at, so each number is in the middle of its room and may be on something."));
    }
    match left.len() {
        0 => {}
        1 => out.notices.push(Message::new("A long narrow passage was left without a number: `passages` numbers it too.")),
        n => out.notices.push(Message::new("{n} long narrow passages were left without a number: `passages` numbers them too.").with("n", lit(n.to_string()))),
    }
    Ok(out)
}
