//! The sample room pictures of R7 B0: rooms drawn on a new Battle map in Stone and Timber, every edit through the
//! registered commands (`battle.room`, `battle.opening`, `symbol.place`, `symbol.table_set`), drawn by `render` the
//! way the app draws, into `sample-room.png` and `sample-room-l.png` in the folder given (which must exist).
//!
//! The hall is flagstone with stone walls; the corridor east of it is planks with timber walls. A door joins them, a
//! secret door is in the hall's south wall, a window in its north wall and an arch at the corridor's far end. Props
//! stand about, and a table set is in the hall. The second picture is an L-shaped stone room beside a timber one with
//! slanted walls, with a door in each state, a double door, a portcullis, a window in a slanted wall and an arch. The
//! B8 pair, `sample-join-before.png` and `sample-join.png`, is two rooms with a door between them, then joined
//! (`battle.merge`, the smaller room named first, so the larger's floor is kept) and with two corners cut (`battle.cut`);
//! `sample-pick.png` is the pair with its door opened and its window made a locked door (`battle.set_opening`). The map's own ground, grid and
//! pack (Stone and Timber as the hosts load it) are what is drawn; `sample-doors.png` is every kind of opening in each
//! state, in a stone wall and a timber one; `sample-ground.png` is every kind of ground round and inside a hall (B1);
//! `sample-notes.png` is the L-shaped room, the timber one and two more numbered, with a few notes (B6);
//! `sample-cave.png` is a guard room with an arch into a cave, a tunnel and a pool (B10).
//!
//! `cargo run -p fantasymapcraft-cli --example battle_room_sheet -- <out folder>`.

use fantasymapcraft_base::io::{IoRefusal, Name, Sink, write_durable};
use fantasymapcraft_derive::{Budget, CancelToken, InOrder, Lod, NoProgress, Partition, Target, View, Work, build_display_list};
use fantasymapcraft_doc::{MapKind, Payload, WallPlan};
use fantasymapcraft_engine::{Authority, Caller, Session};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_platform::fs::NativeDir;
use serde_json::{Value, json};

type Error = Box<dyn std::error::Error>;

/// Pixels a cell.
const PX_PER_CELL: i64 = 72;
/// The picture's extent, in cells from the map's middle.
const LO: [i64; 2] = [-8, -6];
const HI: [i64; 2] = [12, 6];

/// The map's wall plan.
fn plan(s: &Session) -> Result<WallPlan, Error> {
    let map = s.map().ok_or("no map")?;
    map.objects().iter().find_map(|o| if let Payload::WallPlan(p) = o.payload() { Some(p.clone()) } else { None }).ok_or_else(|| "no wall plan".into())
}

type Call<'r> = dyn Fn(&mut Session, &str, Value) -> Result<Value, Error> + 'r;
/// A scene: the edits that make one picture's map.
type Scene = fn(&mut Session, &Call<'_>, i64) -> Result<(), Error>;

/// Cells as map units, on a map whose cell is `side` quanta.
fn mu(side: i64, cells: f64) -> f64 {
    cells * side as f64 / 1024.0
}

/// An opening of `kind` (stored `state`) `cells` wide in the wall that runs along the line from `a` to `b` (cells), its
/// middle at `mid`.
fn put(
    s: &mut Session,
    call: &Call<'_>,
    side: i64,
    (a, b): ((f64, f64), (f64, f64)),
    mid: (f64, f64),
    cells: f64,
    (kind, state): (&str, &str),
) -> Result<(), Error> {
    let p = plan(s)?;
    // Sub-cells a cell.
    let q = side as f64 / p.sub_quanta() as f64;
    let sub = |c: (f64, f64)| (c.0 * q, c.1 * q);
    let (a, b, mid) = (sub(a), sub(b), sub(mid));
    let on = |w: &&fantasymapcraft_doc::PlanWall| {
        let (wa, wb) = ((w.a.x as f64, w.a.y as f64), (w.b.x as f64, w.b.y as f64));
        let cross = |p: (f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        let within = |p: (f64, f64), lo: (f64, f64), hi: (f64, f64)| {
            p.0 >= lo.0.min(hi.0) - 0.5 && p.0 <= lo.0.max(hi.0) + 0.5 && p.1 >= lo.1.min(hi.1) - 0.5 && p.1 <= lo.1.max(hi.1) + 0.5
        };
        cross(wa).abs() < 0.5 && cross(wb).abs() < 0.5 && within(mid, wa, wb)
    };
    let wall = p.walls.iter().find(on).ok_or_else(|| format!("no wall at {mid:?}"))?;
    let (dx, dy) = ((mid.0 - wall.a.x as f64) / q, (mid.1 - wall.a.y as f64) / q);
    let along = (dx * dx + dy * dy).sqrt();
    call(s, "battle.opening", json!({"wall": wall.id, "at": mu(side, along - cells / 2.0), "width": mu(side, cells), "kind": kind, "state": state}))?;
    Ok(())
}

/// A room of `floor` and `material` with its corners at `cells`.
fn room(s: &mut Session, call: &Call<'_>, side: i64, cells: &[(f64, f64)], floor: &str, material: &str) -> Result<(), Error> {
    let corners: Vec<Value> = cells.iter().map(|&(x, y)| json!([mu(side, x), mu(side, y)])).collect();
    call(s, "battle.room", json!({"corners": corners, "floor": floor, "material": material}))?;
    Ok(())
}

/// A guard room, and the cave its arch leads into (see the module docs).
fn cave(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    let at = |cells: &[(f64, f64)]| cells.iter().map(|&(x, y)| json!([mu(side, x), mu(side, y)])).collect::<Vec<Value>>();
    let den = [(-2.0, -4.5), (3.0, -5.0), (6.0, -3.0), (5.5, 1.0), (2.0, 2.5), (-1.0, 2.0), (-3.0, -1.0)];
    call(s, "battle.cave", json!({"outline": at(&den), "rough": 0.7, "seed": 7}))?;
    call(s, "battle.cave", json!({"tunnel": at(&[(4.0, 0.0), (7.5, 2.0), (8.0, 5.0)]), "width": 2, "seed": 8}))?;
    call(s, "battle.cave", json!({"tunnel": at(&[(-4.5, 0.0), (-1.0, 0.0)]), "width": 2.5, "seed": 9}))?;
    room(s, call, side, &[(-7.0, -3.0), (-3.0, -3.0), (-3.0, 3.0), (-7.0, 3.0)], "flagstone", "stone")?;
    put(s, call, side, ((-3.0, -3.0), (-3.0, 3.0)), (-3.0, 0.0), 1.5, ("arch", "closed"))?;
    call(s, "surface.draw", json!({"kind": "water", "curve": "smooth", "outline": at(&[(2.0, -3.5), (4.5, -2.5), (4.0, -0.5), (2.0, -1.0)])}))?;
    Ok(())
}

/// The hall and the corridor (see the module docs).
fn hall(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    // The hall, eight cells by eight, and the corridor east of it, two cells wide.
    room(s, call, side, &[(-6.0, -4.0), (2.0, -4.0), (2.0, 4.0), (-6.0, 4.0)], "flagstone", "stone")?;
    room(s, call, side, &[(2.0, -1.0), (10.0, -1.0), (10.0, 1.0), (2.0, 1.0)], "planks", "timber")?;
    put(s, call, side, ((2.0, -4.0), (2.0, 4.0)), (2.0, 0.0), 1.0, ("door", "closed"))?;
    put(s, call, side, ((-6.0, 4.0), (2.0, 4.0)), (-4.0, 4.0), 1.0, ("secret_door", "closed"))?;
    put(s, call, side, ((-6.0, -4.0), (2.0, -4.0)), (-2.0, -4.0), 1.0, ("window", "closed"))?;
    put(s, call, side, ((10.0, -1.0), (10.0, 1.0)), (10.0, 0.0), 1.5, ("arch", "closed"))?;
    // Props: a table set in the hall, its hearth and shelves, and stores along the corridor.
    call(s, "symbol.table_set", json!({"x": mu(side, -2.5), "y": mu(side, 0.5), "chairs": 6, "seed": 5}))?;
    for (slot, x, y, rotation) in [
        ("prop.fire", -5.0, -3.0, 0.0),
        ("prop.bookshelf", -5.5, 1.5, 90.0),
        ("prop.chest", 1.0, 3.0, 0.0),
        ("prop.brazier", 1.2, -3.2, 0.0),
        ("prop.barrel", 5.5, -0.5, 0.0),
        ("prop.crate", 6.5, 0.5, 10.0),
        ("prop.sacks", 7.5, -0.5, 0.0),
    ] {
        call(s, "symbol.place", json!({"slot": slot, "x": mu(side, x), "y": mu(side, y), "rotation": rotation, "seed": 3}))?;
    }
    Ok(())
}

/// An L-shaped stone room and a timber one east of it with two slanted walls, one at 45 degrees and one not, and a door
/// in each state (closed, open, locked), a double door, a portcullis, a window in a slanted wall and an arch.
fn ell(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    room(s, call, side, &[(-7.0, -5.0), (1.0, -5.0), (1.0, 0.0), (-2.0, 0.0), (-2.0, 5.0), (-7.0, 5.0)], "flagstone", "stone")?;
    room(s, call, side, &[(1.0, -5.0), (8.0, -5.0), (11.0, -2.0), (11.0, 3.0), (8.0, 5.0), (1.0, 5.0)], "planks", "timber")?;
    put(s, call, side, ((1.0, -5.0), (1.0, 0.0)), (1.0, -2.5), 1.0, ("door", "open"))?;
    put(s, call, side, ((-7.0, 5.0), (-2.0, 5.0)), (-4.5, 5.0), 1.0, ("door", "locked"))?;
    put(s, call, side, ((-2.0, 0.0), (-2.0, 5.0)), (-2.0, 2.5), 1.0, ("door", "closed"))?;
    put(s, call, side, ((1.0, 5.0), (8.0, 5.0)), (4.5, 5.0), 2.0, ("double_door", "closed"))?;
    put(s, call, side, ((-7.0, -5.0), (-7.0, 5.0)), (-7.0, -2.5), 1.5, ("portcullis", "closed"))?;
    put(s, call, side, ((8.0, -5.0), (11.0, -2.0)), (9.5, -3.5), 1.0, ("window", "closed"))?;
    put(s, call, side, ((11.0, -2.0), (11.0, 3.0)), (11.0, 0.5), 1.5, ("arch", "closed"))?;
    for (slot, x, y, rotation) in
        [("prop.fire", -6.0, -4.0, 0.0), ("prop.chest", -6.0, 4.0, 0.0), ("prop.barrel", 9.5, 2.5, 0.0), ("prop.crate", 2.0, -4.0, 0.0)]
    {
        call(s, "symbol.place", json!({"slot": slot, "x": mu(side, x), "y": mu(side, y), "rotation": rotation, "seed": 3}))?;
    }
    Ok(())
}

/// Two rooms of B8 before they are joined: a stone room with a flagstone floor and a timber one with planks east of it,
/// a door in the wall they share and a window in the stone room's north wall.
fn apart(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    room(s, call, side, &[(-7.0, -5.0), (1.0, -5.0), (1.0, 5.0), (-7.0, 5.0)], "flagstone", "stone")?;
    room(s, call, side, &[(1.0, -3.0), (10.0, -3.0), (10.0, 4.0), (1.0, 4.0)], "planks", "timber")?;
    put(s, call, side, ((1.0, -3.0), (1.0, 4.0)), (1.0, 0.5), 1.0, ("door", "closed"))?;
    put(s, call, side, ((-7.0, -5.0), (1.0, -5.0)), (-3.0, -5.0), 1.0, ("window", "closed"))?;
    Ok(())
}

/// The same two rooms joined (`battle.merge`, the timber room named first): the wall between them goes with its door,
/// and the joined room keeps the lower id and the larger room's flagstone floor. Then two corners cut (`battle.cut`): the north-east corner on a slant, the south-west
/// as a notch, each with new stone walls along the cut.
fn joined(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    apart(s, call, side)?;
    call(s, "battle.merge", json!({"room": 2, "with": 1}))?;
    for outline in [[(7.0, -4.0), (11.0, -4.0), (11.0, 0.0)].as_slice(), &[(-8.0, 3.0), (-5.0, 3.0), (-5.0, 6.0), (-8.0, 6.0)]] {
        let corners: Vec<Value> = outline.iter().map(|&(x, y)| json!([mu(side, x), mu(side, y)])).collect();
        call(s, "battle.cut", json!({"room": 1, "outline": corners}))?;
    }
    Ok(())
}

/// The two rooms with one door opened and the window made a locked door, each picked by its id
/// (`battle.set_opening`), as the editor's Properties changes the opening selected.
fn picked(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    apart(s, call, side)?;
    call(s, "battle.set_opening", json!({"opening": 1, "state": "open"}))?;
    call(s, "battle.set_opening", json!({"opening": 2, "kind": "door", "state": "locked"}))?;
    Ok(())
}

/// Every kind of opening shut, open and locked: along a stone room's north and south walls, and a timber one's.
fn doors(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    for (top, floor, material) in [(-5.0, "flagstone", "stone"), (1.0, "planks", "timber")] {
        let bottom = top + 4.0;
        room(s, call, side, &[(-7.0, top), (11.0, top), (11.0, bottom), (-7.0, bottom)], floor, material)?;
        let north = ((-7.0, top), (11.0, top));
        let south = ((-7.0, bottom), (11.0, bottom));
        for (k, state) in ["closed", "open", "locked"].into_iter().enumerate() {
            let k = k as f64;
            put(s, call, side, north, (-6.0 + 2.0 * k, top), 1.0, ("door", state))?;
            put(s, call, side, north, (0.5 + 3.5 * k, top), 2.0, ("double_door", state))?;
            put(s, call, side, south, (-6.0 + 2.0 * k, bottom), 1.0, ("secret_door", state))?;
            put(s, call, side, south, (0.0 + 2.0 * k, bottom), 1.5, ("portcullis", state))?;
        }
        put(s, call, side, south, (6.5, bottom), 1.0, ("window", "closed"))?;
        put(s, call, side, south, (9.0, bottom), 1.5, ("arch", "closed"))?;
    }
    Ok(())
}

/// An area of ground of `kind` with its corners at `cells` (`surface.draw`, R7 B1), its edge straight or smooth.
fn ground(s: &mut Session, call: &Call<'_>, side: i64, (kind, curve): (&str, &str), cells: &[(f64, f64)]) -> Result<(), Error> {
    let outline: Vec<Value> = cells.iter().map(|&(x, y)| json!([mu(side, x), mu(side, y)])).collect();
    call(s, "surface.draw", json!({"kind": kind, "outline": outline, "curve": curve}))?;
    Ok(())
}

/// Every kind of ground: a yard of grass drawn right across a hall, which stands on it, a path of dirt to its door, a
/// pond and a paved court; and inside the hall a pool, a pit and a stage of planks on its floor. A second room's own
/// floor is grass.
fn yard(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    room(s, call, side, &[(-6.0, -4.0), (3.0, -4.0), (3.0, 3.0), (-6.0, 3.0)], "flagstone", "stone")?;
    room(s, call, side, &[(3.0, -4.0), (7.0, -4.0), (7.0, 0.0), (3.0, 0.0)], "grass", "timber")?;
    put(s, call, side, ((-6.0, 3.0), (3.0, 3.0)), (-1.5, 3.0), 2.0, ("double_door", "open"))?;
    put(s, call, side, ((3.0, -4.0), (3.0, 0.0)), (3.0, -2.0), 1.0, ("door", "open"))?;
    ground(s, call, side, ("grass", "smooth"), &[(-7.5, -2.0), (-4.0, -5.5), (5.0, -5.5), (11.5, -3.0), (11.0, 5.5), (2.0, 5.7), (-7.0, 5.0)])?;
    ground(s, call, side, ("dirt", "smooth"), &[(-2.5, 2.5), (-0.5, 2.5), (0.0, 4.5), (4.0, 4.0), (4.0, 5.2), (-0.5, 5.8), (-2.2, 4.6)])?;
    ground(s, call, side, ("water", "smooth"), &[(7.5, 1.5), (9.5, 0.6), (11.2, 2.0), (10.4, 4.6), (8.4, 4.9), (7.2, 3.4)])?;
    ground(s, call, side, ("flagstone", "straight"), &[(7.5, -4.0), (10.5, -4.0), (10.5, -1.0), (7.5, -1.0)])?;
    ground(s, call, side, ("water", "straight"), &[(-5.0, -3.0), (-1.0, -3.0), (-1.0, 0.0), (-3.0, 0.0), (-3.0, 1.0), (-5.0, 1.0)])?;
    ground(s, call, side, ("pit", "straight"), &[(0.0, -3.0), (2.0, -3.0), (2.0, -1.0), (0.0, -1.0)])?;
    ground(s, call, side, ("planks", "straight"), &[(0.5, 0.5), (3.0, 0.5), (3.0, 3.0), (0.5, 3.0)])?;
    Ok(())
}

/// The hall and corridor and a store south of the corridor, with a table in the store's middle: the rooms numbered, the
/// corridor left without, and notes for the one who runs the game, one pointing at the secret door.
fn noted(s: &mut Session, call: &Call<'_>, side: i64) -> Result<(), Error> {
    hall(s, call, side)?;
    room(s, call, side, &[(4.0, 1.0), (10.0, 1.0), (10.0, 5.0), (4.0, 5.0)], "dirt", "stone")?;
    put(s, call, side, ((4.0, 1.0), (10.0, 1.0)), (5.5, 1.0), 1.0, ("door", "closed"))?;
    call(s, "symbol.table_set", json!({"x": mu(side, 7.0), "y": mu(side, 3.0), "chairs": 4, "seed": 2}))?;
    call(s, "battle.number_rooms", json!({}))?;
    for (text, x, y) in [("Secret door, DC 15", -4.0, 4.7), ("2 guards, asleep", -2.5, -2.4), ("Floor gives way", 8.0, 4.4)] {
        call(s, "label.add", json!({"text": text, "style": "rooms.note", "anchor": {"point": [mu(side, x), mu(side, y)]}}))?;
    }
    Ok(())
}

fn main() -> Result<(), Error> {
    let Some(out) = std::env::args().nth(1) else { return Err("give the folder to write to".into()) };
    let registry = fantasymapcraft_tools::registry()?;
    let scenes: [(&str, Scene); 9] = [
        ("sample-cave.png", cave),
        ("sample-notes.png", noted),
        ("sample-ground.png", yard),
        ("sample-doors.png", doors),
        ("sample-room.png", hall),
        ("sample-room-l.png", ell),
        ("sample-join-before.png", apart),
        ("sample-join.png", joined),
        ("sample-pick.png", picked),
    ];
    for (name, scene) in scenes {
        let mut s =
            Session::new().with_look(fantasymapcraft_tools::packs::new_map_look(MapKind::Battle)?).with_packs(fantasymapcraft_tools::packs::host_packs()?);
        let call = |s: &mut Session, name: &str, params: Value| -> Result<Value, Error> {
            let done = registry.invoke(s, name, params.clone(), &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress);
            let value = done.map_err(|e| format!("{name} {params}: {e:?}"))?.value;
            println!("{name}: {value}");
            Ok(value)
        };
        call(&mut s, "map.new", json!({"kind": "battle", "cells": [30, 20]}))?;
        let side = s.map().ok_or("no map")?.cell_side();
        scene(&mut s, &call, side)?;
        picture(&s, side, &out, name)?;
    }
    Ok(())
}

/// The part of the map of `s` round its rooms, as the app draws it, into `out/name`.
fn picture(s: &Session, side: i64, out: &str, name: &str) -> Result<(), Error> {
    let map = s.map().ok_or("no map")?;
    let cancel = CancelToken::new();
    let view = View { id: s.view().1, map, packs: s.packs(), fonts: fantasymapcraft_tools::host_fonts(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(view, s.look().ok_or("no look")?, Lod::FULL, map.meta().extent, &Partition::none(), &mut work)?;
    for n in &built.notices {
        println!("notice: {}", fantasymapcraft_base::Explain::message(n).english());
    }
    let (lo, hi) = (GridPoint::new(LO[0] * side, LO[1] * side), GridPoint::new(HI[0] * side, HI[1] * side));
    let px = |q: i64| u32::try_from(q * PX_PER_CELL / side).unwrap_or(u32::MAX);
    let target = Target::raster(GridRect::new(lo, hi), px(hi.x - lo.x), px(hi.y - lo.y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&built.list, target, &mut png, &cancel, &NoProgress)?;
    let dir = NativeDir::open(out).map_err(|e| format!("{out}: {}", e.detail()))?;
    write_durable(&dir, &Name::new(name).map_err(|e| e.detail().to_owned())?, &png.0).map_err(|e| format!("{out}: {}", e.detail()))?;
    println!("{out}/{name}: {} by {} cells, a cell {PX_PER_CELL} px", HI[0] - LO[0], HI[1] - LO[1]);
    Ok(())
}

/// A PNG gathered in memory.
struct Bytes(Vec<u8>);

impl Sink for Bytes {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}
