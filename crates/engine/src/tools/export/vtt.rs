//! `export.vtt` and `export.vtt_preview` (R7 B9, N-B-12): a Battle map as a Universal VTT file, the open format most
//! virtual tabletops read, and what would be in it.
//!
//! **The format**, written from its public description alone (<https://arkenforge.com/universal-vtt-files>): one JSON
//! object whose places and sizes are in squares of the grid from the picture's top left corner. `resolution` gives
//! the picture's size in squares and `pixels_per_grid`; `line_of_sight` the walls that block, each stretch a line of
//! two points; `portals` the openings, each with its middle (`position`), its two ends (`bounds`), its turn in radians
//! and whether it is `closed`; `image` the picture, a PNG in base64. We write no lights, no objects that block and no
//! baked lighting: a map holds none.
//!
//! **The picture is the PNG `export.png` makes** at the same `px_per_cell`, whole cells wide, so a wall lies on the
//! picture's wall. It is the players': Notes is left out unless `notes`, the Grid too unless `grid` (the tabletop draws
//! its own), and a secret door is drawn and written as wall unless `secret_doors` is `door` (D263 5c).
//!
//! **What the format cannot say** is said in the result: a window is written as an open way, for one sees through it; a
//! shut portcullis as a closed one; a lock not at all. A wall end that meets no wall lets light round it, and one that stops
//! just short of another lets it through a slit: both are counted, and the preview gives where each is. Trees and rocks block
//! nothing (D338), which is said of a map that has them.

use fantasymapcraft_battle::sight::{Sight, Way, sight};
use fantasymapcraft_doc::{Bookkeeping, LayerTarget, Map, OpeningKind, OpeningState, Payload, Surface, SurfaceKind, WallPlan, wall_plan};
use fantasymapcraft_geom::MultiPolygon;

use super::*;

/// Pixels a cell when left out.
pub const DEFAULT_PX_PER_CELL: u32 = 70;

/// The format's version we write.
const FORMAT: f64 = 0.3;

/// How a secret door is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretDoors {
    /// As the players see it: plain wall, in the picture too.
    #[default]
    Wall,
    /// As a door, with its mark in the picture.
    Door,
}

/// `export.vtt`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportVtt {
    /// The file to write; tabletops look for a name ending in `.uvtt` or `.dd2vtt`.
    pub out: String,
    /// Pixels a cell of the grid, 8 to 1024; 70 when left out.
    #[serde(default)]
    pub px_per_cell: Option<u32>,
    /// The crop: the area to export, in map units, widened outward to whole cells; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// How secret doors are written: `wall`, as players see them, when left out, or `door`.
    #[serde(default)]
    pub secret_doors: SecretDoors,
    /// Whether to draw the Notes layer (room numbers and notes) in the picture; false when left out.
    #[serde(default)]
    pub notes: bool,
    /// Whether to draw the grid in the picture; false when left out, as a tabletop draws its own.
    #[serde(default)]
    pub grid: bool,
}

impl ParamType for ExportVtt {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)?;
        check_px_per_cell(self.px_per_cell)?;
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

/// `export.vtt_preview`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VttPreview {
    /// The area that would be exported, in map units, widened outward to whole cells; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// How secret doors would be written: `wall` when left out, or `door`.
    #[serde(default)]
    pub secret_doors: SecretDoors,
}

impl ParamType for VttPreview {
    fn check(&self) -> Result<(), ToolError> {
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

/// The map's wall plan with its object, if it has one.
fn plan_of(map: &Map) -> Option<(fantasymapcraft_base::ObjectId, &WallPlan)> {
    let nodes = map.layer(CoreKind::BattleWalls)?.nodes.iter();
    nodes.flat_map(|n| n.objects().iter()).find_map(|&id| match map.object(id)?.payload() {
        Payload::WallPlan(p) => Some((id, p)),
        _ => None,
    })
}

/// Whether `map` has walls its drawing does not show: a file tells no more than its picture.
pub fn walls_hidden(map: &Map) -> bool {
    plan_of(map).is_some_and(|(id, _)| !crate::tx::shown(map, CoreKind::BattleWalls, id))
}

/// What blocks sight on `map` within `asked` (its extent when `None`) widened to whole cells, and that area, every
/// place in quanta: walls cut at its edge, ways and wall ends by their place. The editor draws this over the map.
pub fn seen(map: &Map, asked: Option<MapRect>, secret_doors: SecretDoors) -> Result<(GridRect, Sight), ToolError> {
    let asked = asked.map_or(Ok(map.meta().extent), |r| r.check().and_then(|()| r.to_grid(&map.meta().limits)))?;
    let area = whole_cells(asked, map.cell_side());
    Ok((area, seen_in(map, area, secret_doors)?))
}

/// What `map` shows that looks as if it blocked sight and does not (D338): what is in its Trees layer, and rock, painted or in its Terrain
/// layer.
fn no_cover(map: &Map) -> impl Iterator<Item = Message> {
    let there = |core: CoreKind, looks: fn(&Payload) -> bool| {
        let objects = map.layer(core).into_iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().iter());
        let stands = |id: &fantasymapcraft_base::ObjectId| map.object(*id).is_some_and(|o| looks(o.payload()));
        objects.filter(|id| stands(id)).any(|&id| crate::tx::shown(map, core, id))
    };
    // A fill is its symbols.
    let placed: fn(&Payload) -> bool = |p| matches!(p, Payload::Instance { placement, .. } if !placement.tombstone);
    let painted: fn(&Payload) -> bool = |p| matches!(p, Payload::Surface(s) if s.kind == SurfaceKind::Rock);
    let trees = there(CoreKind::BattleTrees, placed).then(|| Message::new("Trees are only in the picture: they do not block sight in the tabletop."));
    let rock = [CoreKind::BattleGround, CoreKind::BattleTerrain].into_iter().any(|core| there(core, painted) || there(core, placed) && core.is_later());
    let rock = rock.then(|| Message::new("Painted rock and rocks are only in the picture: they do not block sight. Draw a wall where they should."));
    trees.into_iter().chain(rock)
}

fn seen_in(map: &Map, area: GridRect, secret_doors: SecretDoors) -> Result<Sight, ToolError> {
    let none = WallPlan::empty(map.cell_side().max(1).ilog2().clamp(wall_plan::MIN_CELL_LOG2, wall_plan::MAX_CELL_LOG2));
    let plan = plan_of(map).filter(|&(id, _)| crate::tx::shown(map, CoreKind::BattleWalls, id)).map_or(&none, |(_, plan)| plan);
    let mut s = sight(plan, &caves(map), secret_doors == SecretDoors::Door).map_err(|e| ToolError::from_explain(&e))?;
    s.rock = s.rock.iter().flat_map(|line| clipped_line(area, line)).collect();
    let inside = |p: GridPoint| (area.min().x..=area.max().x).contains(&p.x) && (area.min().y..=area.max().y).contains(&p.y);
    s.walls = s.walls.into_iter().filter_map(|(id, a, b)| clipped(area, a, b).map(|(a, b)| (id, a, b))).collect();
    s.ways = s.ways.into_iter().filter_map(|w| clipped(area, w.ends.0, w.ends.1).map(|ends| Way { ends, ..w })).collect();
    s.loose.retain(|l| inside(l.at));
    Ok(s)
}

/// The caves of `map` its drawing shows, in the order it draws them.
fn caves(map: &Map) -> Vec<&MultiPolygon> {
    let core = CoreKind::BattleGround;
    let objects = map.layer(core).into_iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().iter());
    let caves = objects.filter(|&&id| crate::tx::shown(map, core, id)).filter_map(|&id| match map.object(id)?.payload() {
        Payload::Surface(Surface { kind: SurfaceKind::Cave, area, .. }) => Some(area),
        _ => None,
    });
    caves.collect()
}

/// The parts of `line` inside `area`.
fn clipped_line(area: GridRect, line: &[GridPoint]) -> Vec<Vec<GridPoint>> {
    let mut out: Vec<Vec<GridPoint>> = Vec::new();
    for (p, q) in line.array_windows().filter_map(|&[a, b]| clipped(area, a, b)) {
        match out.last_mut() {
            Some(l) if l.last() == Some(&p) => l.push(q),
            _ => out.push(vec![p, q]),
        }
    }
    out
}

/// The part of `a`–`b` inside `area`, if any of its length is.
fn clipped(area: GridRect, a: GridPoint, b: GridPoint) -> Option<(GridPoint, GridPoint)> {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (at, by, lo, hi) in [(a.x, dx, area.min().x, area.max().x), (a.y, dy, area.min().y, area.max().y)] {
        if by == 0.0 {
            if at < lo || at > hi {
                return None;
            }
            continue;
        }
        let (s, t) = ((lo - at) as f64 / by, (hi - at) as f64 / by);
        (from, to) = (from.max(s.min(t)), to.min(s.max(t)));
    }
    let at =
        |t: f64| Some(GridPoint::new(fantasymapcraft_base::canon::to_grid(a.x as f64 + t * dx)?, fantasymapcraft_base::canon::to_grid(a.y as f64 + t * dy)?));
    // An end inside stays exactly where it is.
    let (p, q) = (if from > 0.0 { at(from)? } else { a }, if to < 1.0 { at(to)? } else { b });
    (from < to && p != q).then_some((p, q))
}

/// The turn of `x, y` from the x axis towards the y axis, in radians from −π to π.
fn radians(x: f64, y: f64) -> f64 {
    // The quarter it is in, then halved down on: which side of the turn half way the direction lies.
    let (mut lo, mut hi) = if y >= 0.0 { (0.0, 0.5) } else { (-0.5, 0.0) };
    for _ in 0..50 {
        let mid = (lo + hi) / 2.0;
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(mid);
        if cos * y - sin * x > 0.0 { lo = mid } else { hi = mid }
    }
    (lo + hi) / 2.0 * std::f64::consts::TAU
}

/// Whether a way is written as closed: a window lets sight through whatever its state, an arch has nothing to shut.
pub fn closed(kind: OpeningKind, state: OpeningState) -> bool {
    !matches!(kind, OpeningKind::Window | OpeningKind::Arch) && state != OpeningState::Open
}

/// What the file does not say as the map has it, and where light goes that may not be meant.
pub fn warnings(map: &Map, s: &Sight) -> Vec<Message> {
    let mut out = Vec::new();
    let mut say = |n: usize, one: &'static str, many: &'static str| match n {
        0 => {}
        1 => out.push(Message::new(one)),
        n => out.push(Message::new(many).with("n", i64::try_from(n).unwrap_or(i64::MAX))),
    };
    if walls_hidden(map) {
        say(1, "The walls are hidden, so they are not in the file: show the Walls layer to write them.", "");
    } else if s.walls.is_empty() && s.ways.is_empty() && s.rock.is_empty() {
        say(1, "No wall here blocks sight, so the file has only the picture and its grid.", "");
    }
    let near = s.loose.iter().filter(|l| l.near.is_some()).count();
    say(
        near,
        "A wall stops just short of another: light gets through between them.",
        "{n} wall ends stop just short of another wall: light gets through between them.",
    );
    say(s.loose.len() - near, "A wall end meets no other wall: light goes round it.", "{n} wall ends meet no other wall: light goes round them.");
    let of = |kind: OpeningKind| s.ways.iter().filter(move |w| w.kind == kind);
    say(
        of(OpeningKind::Window).count(),
        "The format has no windows: one is written as an open door, to be seen through, so tokens may pass it too.",
        "The format has no windows: {n} are written as open doors, to be seen through, so tokens may pass them too.",
    );
    say(
        of(OpeningKind::Portcullis).filter(|w| w.state != OpeningState::Open).count(),
        "A shut portcullis is written as a closed door, which cannot be seen through until it is opened.",
        "{n} shut portcullises are written as closed doors, which cannot be seen through until they are opened.",
    );
    say(
        s.ways.iter().filter(|w| w.state == OpeningState::Locked && closed(w.kind, w.state)).count(),
        "The format has no locks: a locked door is written as closed.",
        "The format has no locks: {n} locked doors are written as closed.",
    );
    say(
        s.secret,
        "A secret door is written as plain wall, in the picture too, unless secret doors are asked for.",
        "{n} secret doors are written as plain wall, in the picture too, unless secret doors are asked for.",
    );
    say(
        s.overlapped,
        "An opening overlaps another on its wall: only what is clear of the other is written.",
        "{n} openings overlap another on their wall: only what is clear of the other is written.",
    );
    say(s.unblocking, "A wall that does not block sight is only in the picture.", "{n} walls that do not block sight are only in the picture.");
    out.extend(no_cover(map));
    out
}

/// A window and the like by name.
fn kind_name(k: OpeningKind) -> Value {
    serde_json::to_value(k).unwrap_or(Value::Null)
}

pub(super) fn preview(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<VttPreview>(params)?;
    let map = tx.map()?;
    let (area, s) = seen(map, p.area, p.secret_doors)?;
    let mu = |p: GridPoint| {
        let (x, y) = p.to_mu();
        json!([x.0, y.0])
    };
    let value = json!({
        "area": rect_json(area),
        "walls": s.walls.iter().map(|&(id, a, b)| json!({ "wall": id, "line": [mu(a), mu(b)] })).collect::<Vec<_>>(),
        "rock": s.rock.iter().map(|l| l.iter().map(|&p| mu(p)).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "portals": s.ways.iter().map(|w| json!({
            "opening": w.opening, "kind": kind_name(w.kind), "closed": closed(w.kind, w.state), "line": [mu(w.ends.0), mu(w.ends.1)],
        })).collect::<Vec<_>>(),
        "loose_ends": s.loose.iter().map(|l| json!({ "wall": l.wall, "at": mu(l.at), "near": l.near })).collect::<Vec<_>>(),
    });
    Ok(Outcome { value, image: None, notices: warnings(tx.map()?, &s), status: Status::Ready })
}

pub(super) fn export(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ExportVtt>(params)?;
    let px = p.px_per_cell.unwrap_or(DEFAULT_PX_PER_CELL);
    let mut leave = Vec::new();
    if !p.notes {
        leave.push(CoreKind::BattleNotes);
    }
    if !p.grid {
        leave.push(CoreKind::BattleGrid);
    }
    let players = match p.secret_doors {
        SecretDoors::Wall => without_secret_doors(tx.map()?)?,
        SecretDoors::Door => None,
    };
    let ask = Ask {
        area: p.area,
        text: true,
        decorations: true,
        width: Some(&|_| Err(ToolError::internal("A tabletop's picture is sized by its grid."))),
        px_per_cell: Some(px),
        leave: &leave,
        drawn: players.as_ref(),
        beyond: Beyond::Page,
    };
    let (job, target) = prepare(tx, authority, &p.out, &ask)?;
    let (target, grid) = target.zip(job.grid).ok_or(ToolError::internal("A tabletop's picture is sized by its grid."))?;
    let s = seen_in(tx.map()?, job.area, p.secret_doors)?;
    let memory = tx.job_memory().ok_or(ToolError::internal("An export runs as a job."))?;
    let head = head(&s, job.area, grid)?;
    let phase = Phase { job: tx.progress(), from: BUILD_SHARE, to: PER_MILLE };
    let mut drawing = 0;
    job.put(|sink| {
        sink.write_all(head.as_bytes())?;
        let mut image = fantasymapcraft_render::rolled::Base64::new(sink);
        drawing = write_png_within(&job.built.list, target, &mut image, &Threads::up_to(super::DRAWING), tx.cancel(), &phase, memory.allowance)
            .map_err(Failure::Export)?;
        image.finish()?;
        sink.write_all(b"\"}\n")?;
        Ok(())
    })
    .map_err(Failure::into_error)?;
    tx.progress().report(PER_MILLE, PER_MILLE);
    let (width, height) = grid.pixels()?;
    let extra = json!({
        "format": "uvtt", "width": width, "height": height, "walls": s.walls.len(), "rock": s.rock.len(), "portals": s.ways.len(), "loose_ends": s.loose.len(),
        "memory": { "admitted": memory.admitted.saturating_add(drawing) },
    });
    let mut out = finish(&job, &p.out, extra);
    let told = warnings(tx.map()?, &s);
    if let Some(Value::Array(list)) = out.value.get_mut("notices") {
        list.extend(told.iter().map(|m| english(m).into()));
    }
    out.notices.extend(told);
    Ok(out)
}

/// `map` with its secret doors gone from their walls, as players see it; `None` when it has none.
fn without_secret_doors(map: &Map) -> Result<Option<Map>, ToolError> {
    let secret = |o: &fantasymapcraft_doc::PlanOpening| o.kind == OpeningKind::SecretDoor;
    let Some((id, plan)) = plan_of(map).filter(|(_, p)| p.openings.iter().any(secret)) else { return Ok(None) };
    let mut plan = plan.clone();
    plan.openings.retain(|o| !secret(o));
    let mut content = map.object(id).map(|o| o.content().clone()).ok_or(ToolError::internal("The plan found is in the map."))?;
    let failed = |e: fantasymapcraft_doc::DocError| ToolError::from_explain(&e);
    // A copy to draw from, never stored: no lock on it holds.
    let (mut copy, mut bk) = (map.with_locked(LayerTarget::Core(CoreKind::BattleWalls), false).map_err(failed)?, Bookkeeping::default());
    let locked = map.layer(CoreKind::BattleWalls).into_iter().flat_map(|c| c.nodes.iter()).filter(|n| n.locked);
    for node in locked {
        copy = copy.with_locked(LayerTarget::Node(node.id), false).map_err(failed)?;
    }
    if content.locked {
        content.locked = false;
        copy = copy.with_object(id, content.clone(), &mut bk).map_err(failed)?;
    }
    content.payload = Payload::WallPlan(plan);
    Ok(Some(copy.with_object(id, content, &mut bk).map_err(failed)?))
}

/// The file up to the picture's base64.
fn head(s: &Sight, area: GridRect, grid: Grid) -> Result<String, ToolError> {
    let side = grid.side as f64;
    let at = |p: GridPoint| json!({ "x": (p.x - area.min().x) as f64 / side, "y": (p.y - area.min().y) as f64 / side });
    let portal = |w: &Way| {
        let (a, b) = w.ends;
        // Their middle to the half quantum, so it is exactly between the ends written.
        let mid = |a: i64, b: i64, lo: i64| ((a - lo) as f64 + (b - lo) as f64) / 2.0 / side;
        json!({
            "position": { "x": mid(a.x, b.x, area.min().x), "y": mid(a.y, b.y, area.min().y) },
            "bounds": [at(a), at(b)],
            "rotation": radians((b.x - a.x) as f64, (b.y - a.y) as f64),
            "closed": closed(w.kind, w.state),
            "freestanding": false,
        })
    };
    let file = json!({
        "format": FORMAT,
        "software": "FantasyMapCraft",
        "resolution": { "map_origin": { "x": 0.0, "y": 0.0 }, "map_size": { "x": grid.across as f64, "y": grid.down as f64 }, "pixels_per_grid": grid.px },
        "line_of_sight": s.walls.iter().map(|&(_, a, b)| json!([at(a), at(b)])).chain(s.rock.iter().map(|l| l.iter().map(|&p| at(p)).collect())).collect::<Vec<Value>>(),
        "objects_line_of_sight": [],
        "portals": s.ways.iter().map(portal).collect::<Vec<_>>(),
        "environment": { "baked_lighting": false, "ambient_light": "ffffffff" },
        "lights": [],
    });
    let text = serde_json::to_string(&file).map_err(|_| ToolError::internal("Finite numbers make JSON."))?;
    let open = text.strip_suffix('}').ok_or(ToolError::internal("An object ends in a brace."))?;
    Ok(format!("{open},\"image\":\""))
}
