//! Battle props (R7 B5): snapping to the grid, props sized in cells, and the table set (D125).
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{CoreKind, MapKind, Payload, SymbolChoice, Xform};
use fantasymapcraft_pack::{Pack, PackLimits};

use super::*;

/// A symbol file: `id` in `slot`, a box `size` quanta square placed `default` wide, anchored at its middle,
/// standing on the rectangle `foot` (`[x0, y0, x1, y1]`) and drawn as `parts` (rectangles in `wood`).
fn symbol(id: &str, slot: &str, size: i64, default: i64, foot: [i64; 4], parts: &[[i64; 4]]) -> String {
    let rect = |[x0, y0, x1, y1]: [i64; 4]| format!("[[{x0}, {y0}], [{x0}, {y1}], [{x1}, {y1}], [{x1}, {y0}]]");
    let mut s = format!(
        "id = \"{id}\"\nmode = \"battle\"\nslot = \"{slot}\"\nweight = 1\nview = \"top_down\"\nsize = [{size}, {size}]\nanchor = [{h}, {h}]\ndefault_size = {default}\n\n[footprint]\nouter = {}\n",
        rect(foot),
        h = size / 2
    );
    for part in parts {
        s.push_str(&format!("\n[[parts]]\nrole = \"wood\"\nkind = \"fill\"\n\n[[parts.fill]]\nouter = {}\n", rect(*part)));
    }
    s
}

/// A pack of the table set's pieces (painted by Stone and Timber's palette), drawn here as plain boxes (a cell is 4096 quanta of a box placed at a quarter
/// of its size): a table for four two cells by one, one for six three by one, and a chair half a cell wide whose
/// back is up its box, so its front faces down it; and a one-cell crate.
pub(crate) fn set_pack() -> Pack {
    pack_with_chair(&symbol("set-chair.1", "prop.set-chair", 8192, 2048, [3072, 2867, 5120, 5120], &[[3072, 3584, 5120, 5120], [3072, 2867, 5120, 3482]]))
}

/// The set's pack with `chair` (a symbol file) as its chair.
fn pack_with_chair(chair: &str) -> Pack {
    let four = symbol("set-table-four.1", "prop.set-table-four", 16384, 4096, [4096, 6144, 12288, 10240], &[[4096, 6144, 12288, 10240]]);
    let six = symbol("set-table-six.1", "prop.set-table-six", 20480, 5120, [4096, 8192, 16384, 12288], &[[4096, 8192, 16384, 12288]]);
    let crate_ = symbol("crate.1", "prop.crate", 16384, 4096, [6144, 6144, 10240, 10240], &[[6144, 6144, 10240, 10240]]);
    let manifest = "format = 1\nid = \"set-pieces\"\nversion = 1\nname = \"Set pieces\"\nlicence = \"CC0-1.0\"\nmodes = [\"battle\"]\n";
    let files: [(&str, &[u8]); 6] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/stone-and-timber.toml", include_bytes!("../../../../packs/battle-stone-and-timber/palettes/stone-and-timber.toml")),
        ("symbols/crate.1.toml", crate_.as_bytes()),
        ("symbols/set-chair.1.toml", chair.as_bytes()),
        ("symbols/set-table-four.1.toml", four.as_bytes()),
        ("symbols/set-table-six.1.toml", six.as_bytes()),
    ];
    Pack::load(&files, &PackLimits::default()).unwrap()
}

/// A new Battle map of `half` units each way from its middle, in a session that loads `packs`.
pub(crate) fn battle(packs: Vec<Pack>, half: u32) -> Session {
    let mut s = Session::new().with_look(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap()).with_packs(packs);
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"battle","half_extent_mu":half})).unwrap();
    s
}

/// `s` with its ground bared: nothing drawn under the floors.
fn bare(mut s: Session) -> Session {
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.set_ground", json!({"cover":"bare"})).unwrap();
    s
}

/// The placed symbols of Props: their slot and placement.
fn props(s: &Session) -> Vec<(String, Xform)> {
    let map = s.map().unwrap();
    let layer = map.layer(CoreKind::BattleProps).unwrap();
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, xform, .. } => Some((slot.as_str().to_owned(), *xform)),
            _ => None,
        })
        .collect()
}

/// `xform`'s turn as a unit vector, and the matrix's scale for a box placed `default` wide of `size`.
fn turn(xform: &Xform) -> (f64, f64) {
    canon_sin_cos(f64::from(xform.rotation) / f64::from(ROTATION_STEPS))
}

/// A symbol's footprint rectangle (box quanta, about the box's middle `half`) as placed by `xform` on `s`'s map: its
/// four corners in map quanta.
fn placed(s: &Session, xform: &Xform, size: i64, default: i64, foot: [i64; 4]) -> Vec<[f64; 2]> {
    let map = s.map().unwrap();
    let layer = map.layer(CoreKind::BattleProps).unwrap().insert_into;
    let k = map.effective_scale(layer, false) * default as f64 / size as f64 * f64::from(xform.scale) / f64::from(SCALE_ONE);
    let (sin, cos) = turn(xform);
    let h = (size / 2) as f64;
    let [x0, y0, x1, y1] = foot.map(|v| v as f64 - h);
    [[x0, y0], [x0, y1], [x1, y1], [x1, y0]]
        .iter()
        .map(|&[x, y]| [xform.x as f64 + k * (x * cos - y * sin), xform.y as f64 + k * (x * sin + y * cos)])
        .collect()
}

/// Whether two convex polygons overlap by more than touching (separating axes, with a quantum's slack).
fn overlap(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    for poly in [a, b] {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let n = [q[1] - p[1], p[0] - q[0]];
            let span = |pts: &[[f64; 2]]| {
                let d: Vec<f64> = pts.iter().map(|v| v[0] * n[0] + v[1] * n[1]).collect();
                (d.iter().copied().fold(f64::MAX, f64::min), d.iter().copied().fold(f64::MIN, f64::max))
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            let slack = (n[0] * n[0] + n[1] * n[1]).sqrt();
            if a1 <= b0 + slack || b1 <= a0 + slack {
                return false;
            }
        }
    }
    true
}

const TABLE_FOOT: [(&str, i64, i64, [i64; 4]); 2] =
    [("prop.set-table-four", 16384, 4096, [4096, 6144, 12288, 10240]), ("prop.set-table-six", 20480, 5120, [4096, 8192, 16384, 12288])];
const CHAIR_FOOT: [i64; 4] = [3072, 2867, 5120, 5120];

/// D125's table set at many seeds and turns: four chairs or six, in pairs across the table's long sides, each
/// facing the table, none on the other, none over the table; four more often than six; asked for, as many as asked.
#[test]
fn a_tables_chairs_sit_in_pairs_on_its_long_sides_facing_it_and_apart() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut counts = [0u32; 2];
    for seed in 1..=24u64 {
        let rotation = [0.0, 37.0, 90.0, -120.0][seed as usize % 4];
        let asked = match seed % 6 {
            0 => Some(4),
            3 => Some(6),
            _ => None,
        };
        let mut s = battle(vec![set_pack()], 1024);
        let mut params = json!({"x": 100.3, "y": -40.8, "rotation": rotation, "seed": seed});
        if let Some(n) = asked {
            params["chairs"] = json!(n);
        }
        let out = call(&r, &mut s, "symbol.table_set", params).unwrap().value;
        let pieces = props(&s);
        let (table, chairs): (Vec<_>, Vec<_>) = pieces.iter().partition(|(slot, _)| slot.starts_with("prop.set-table"));
        let ((slot, t), n) = (table[0].clone(), chairs.len());
        assert_eq!((table.len(), out["chairs"].as_array().unwrap().len()), (1, n), "seed {seed}: {out}");
        assert!(n == 4 || n == 6, "seed {seed}: {n} chairs");
        assert_eq!(slot == "prop.set-table-six", n == 6, "seed {seed}: six chairs sit at the long table");
        if let Some(asked) = asked {
            assert_eq!(n, asked, "seed {seed}");
        } else {
            counts[usize::from(n == 6)] += 1;
        }
        let (_, size, default, foot) = TABLE_FOOT.into_iter().find(|f| f.0 == slot).unwrap();
        let table_shape = placed(&s, &t, size, default, foot);
        // The table's own frame: along its long sides and across them.
        let (sin, cos) = turn(&t);
        let local = |p: [f64; 2]| {
            let (dx, dy) = (p[0] - t.x as f64, p[1] - t.y as f64);
            (dx * cos + dy * sin, -dx * sin + dy * cos)
        };
        let ends =
            table_shape.iter().map(|&p| local(p)).fold((f64::MAX, f64::MIN, f64::MAX, f64::MIN), |b, (u, v)| (b.0.min(u), b.1.max(u), b.2.min(v), b.3.max(v)));
        let shapes: Vec<Vec<[f64; 2]>> = chairs.iter().map(|(_, x)| placed(&s, x, 8192, 2048, CHAIR_FOOT)).collect();
        let mut sides = [Vec::new(), Vec::new()];
        for ((_, c), shape) in chairs.iter().zip(&shapes) {
            let (u, v) = local([c.x as f64, c.y as f64]);
            assert!(ends.0 <= u && u <= ends.1, "seed {seed}: a chair beyond the table's end");
            assert!(v < ends.2 || v > ends.3, "seed {seed}: a chair's middle on the table");
            sides[usize::from(v > 0.0)].push(u);
            // Its front (down its box as drawn) faces the table's middle.
            let (cs, cc) = turn(c);
            let front = [-cs, cc];
            let to = [t.x as f64 - c.x as f64, t.y as f64 - c.y as f64];
            let dot = (front[0] * to[0] + front[1] * to[1]) / (to[0] * to[0] + to[1] * to[1]).sqrt();
            assert!(dot > 0.5, "seed {seed}: a chair turned away from the table ({dot})");
            assert!(!overlap(shape, &table_shape), "seed {seed}: a chair over the table");
        }
        // In pairs: as many on each side, each across from one on the other.
        assert_eq!(sides[0].len(), sides[1].len(), "seed {seed}: {sides:?}");
        let pitch = (ends.1 - ends.0) / (n / 2) as f64;
        for u in &sides[0] {
            assert!(sides[1].iter().any(|w| (u - w).abs() < pitch / 2.0), "seed {seed}: a chair with no one across: {sides:?}");
        }
        for i in 0..shapes.len() {
            for j in 0..i {
                assert!(!overlap(&shapes[i], &shapes[j]), "seed {seed}: chairs {i} and {j} overlap");
            }
        }
    }
    assert!(counts[0] > counts[1] && counts[1] > 0, "four usually, six now and then: {counts:?}");
}

/// Review of #882: chairs as wide as their share of the table (a cell, at a table two cells long for four and
/// three for six) never meet, at any seed or turn: a chair with no room to turn stands square.
#[test]
fn chairs_with_no_room_to_spare_stand_apart() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let tight = || pack_with_chair(&symbol("set-chair.1", "prop.set-chair", 8192, 2048, [2048, 2048, 6144, 6144], &[[2048, 2048, 6144, 6144]]));
    for seed in 1..=24u64 {
        let mut s = battle(vec![tight()], 1024);
        let rotation = [0.0, 30.0, -75.0][seed as usize % 3];
        call(&r, &mut s, "symbol.table_set", json!({"x": 0, "y": 0, "seed": seed, "rotation": rotation})).unwrap();
        let chairs: Vec<Vec<[f64; 2]>> =
            props(&s).iter().filter(|(slot, _)| slot == "prop.set-chair").map(|(_, x)| placed(&s, x, 8192, 2048, [2048, 2048, 6144, 6144])).collect();
        assert!(chairs.len() >= 4);
        for i in 0..chairs.len() {
            for j in 0..i {
                assert!(!overlap(&chairs[i], &chairs[j]), "seed {seed}: chairs {i} and {j} overlap");
            }
        }
    }
}

/// The set is one undo step: undo takes the table and every chair, redo brings them back.
#[test]
fn a_table_set_is_one_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle(vec![set_pack()], 1024);
    let before = hash(&s);
    call(&r, &mut s, "symbol.table_set", json!({"x": 0, "y": 0, "seed": 3})).unwrap();
    let after = hash(&s);
    assert!(props(&s).len() >= 5);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!((hash(&s), props(&s).len()), (before, 0));
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
}

/// Stone and Timber ships the set's drawings (D265): on a new Battle map with only the host packs loaded, a set
/// places a table and at least four chairs.
#[test]
fn stone_and_timber_places_a_table_set_from_its_own_drawings() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let packs = fantasymapcraft_tools::packs::host_packs().unwrap().iter().map(|p| p.as_ref().clone()).collect();
    let mut s = battle(packs, 1024);
    call(&r, &mut s, "symbol.table_set", json!({"x": 0, "y": 0, "seed": 3})).unwrap();
    let placed = props(&s);
    let of = |slot: &str| placed.iter().filter(|(s, _)| s == slot).count();
    assert_eq!(of("prop.set-table-four") + of("prop.set-table-six"), 1, "{placed:?}");
    assert!(of("prop.set-chair") >= 4, "{placed:?}");
}

/// Without the set's drawings loaded (a pack of a crate only) nothing is placed, and the refusal names the slot;
/// and a set goes only on a Battle map.
#[test]
fn a_table_set_without_its_drawings_places_nothing_and_says_why() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let crate_ = symbol("crate.1", "prop.crate", 16384, 4096, [6144, 6144, 10240, 10240], &[[6144, 6144, 10240, 10240]]);
    let manifest = "format = 1\nid = \"crates-only\"\nversion = 1\nname = \"Crates only\"\nlicence = \"CC0-1.0\"\nmodes = [\"battle\"]\n";
    let files: [(&str, &[u8]); 3] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/stone-and-timber.toml", include_bytes!("../../../../packs/battle-stone-and-timber/palettes/stone-and-timber.toml")),
        ("symbols/crate.1.toml", crate_.as_bytes()),
    ];
    let mut s = battle(vec![Pack::load(&files, &PackLimits::default()).unwrap()], 1024);
    let before = hash(&s);
    let refused = call(&r, &mut s, "symbol.table_set", json!({"x": 0, "y": 0})).unwrap_err();
    assert!(format!("{:?}", refused.error).contains("prop.set-"), "{:?}", refused.error);
    assert_eq!(hash(&s), before);
    let mut world = session();
    assert!(call(&r, &mut world, "symbol.table_set", json!({"x": 0, "y": 0})).is_err());
}

/// `symbol.place` on a Battle map snaps to half cells unless told: `half` lands on the half-cell lattice, within
/// half a half cell of the point on each axis; `cell` on the middle of the cell the point is in; `off` where given.
/// Another kind of map takes no snap but `off`.
#[test]
fn a_prop_snaps_to_half_cells_cells_corners_quarters_eighths_or_not_at_all() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = battle(vec![set_pack()], 1024);
    let side = s.map().unwrap().cell_side();
    let (x, y) = (70.9, -13.3);
    let given = [(x * 1024.0_f64).round() as i64, (y * 1024.0_f64).round() as i64];
    for (snap, n) in [(None, 1), (Some("half"), 2), (Some("cell"), 3), (Some("off"), 4), (Some("quarter"), 5), (Some("eighth"), 6), (Some("corner"), 7)] {
        let mut params = json!({"slot": "prop.crate", "x": x, "y": y});
        if let Some(snap) = snap {
            params["snap"] = json!(snap);
        }
        call(&r, &mut s, "symbol.place", params).unwrap();
        let at = props(&s)[n - 1].1;
        let at = [at.x, at.y];
        for (a, g) in at.iter().zip(given) {
            match snap {
                None | Some("half") => {
                    assert_eq!(a.rem_euclid(side / 2), 0, "{snap:?}: on a half cell");
                    assert!((a - g).abs() <= side / 4, "{snap:?}: the nearest");
                }
                Some("cell") => {
                    assert_eq!((a - side / 2).rem_euclid(side), 0, "a cell's middle");
                    assert_eq!(a.div_euclid(side), g.div_euclid(side), "the cell it is in");
                }
                Some(lattice @ ("corner" | "quarter" | "eighth")) => {
                    let step = match lattice {
                        "corner" => side,
                        "quarter" => side / 4,
                        _ => side / 8,
                    };
                    assert_eq!(a.rem_euclid(step), 0, "{snap:?}: on its lattice");
                    assert!((a - g).abs() <= step / 2, "{snap:?}: the nearest");
                }
                _ => assert_eq!(*a, g),
            }
        }
    }
    let mut world = session();
    let refused = call(&r, &mut world, "symbol.place", json!({"slot": "terrain.mountain", "x": 1, "y": 1, "snap": "half"})).unwrap_err();
    assert!(format!("{:?}", refused.error).contains("snap"), "{:?}", refused.error);
}

/// The list `s`'s map draws over `area`.
fn built(s: &Session, area: fantasymapcraft_geom::GridRect) -> fantasymapcraft_derive::Built {
    built_unless(s, area, &CancelToken::new()).unwrap()
}

/// The list `s`'s map draws over `area`, unless `cancel` stops it.
fn built_unless(
    s: &Session,
    area: fantasymapcraft_geom::GridRect,
    cancel: &CancelToken,
) -> Result<fantasymapcraft_derive::Built, fantasymapcraft_derive::DeriveError> {
    use fantasymapcraft_derive::{Budget, Fonts, InOrder, Lod, Partition, View, Work, build_display_list};
    let map = s.map().unwrap();
    let view = View { id: s.view().1, map, packs: s.packs(), fonts: Fonts::none(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    build_display_list(view, s.look().unwrap(), Lod::FULL, area, &Partition::none(), &mut work)
}

/// Review of #886: a map whose cells are far too small to see (a quantum, on a map 4,096 units square, millions
/// of lines) draws one line in so many, the same lines in every part, and says so; a cancel stops it. A map whose
/// lines can all be drawn draws them all and says nothing of it.
#[test]
fn a_grid_too_fine_to_see_draws_one_line_in_so_many_alike_in_every_part_and_says_so() {
    use fantasymapcraft_doc::{Bookkeeping, CellGrid, Map, MapMeta, MapSettings};
    use fantasymapcraft_geom::{CellSize, GridPoint, GridRect};
    let normal = battle(vec![], 1000);
    assert!(!says(&built(&normal, normal.map().unwrap().meta().extent), "too small"));
    let base = battle(vec![], 2048);
    let base = base.map().unwrap();
    let mut bk = Bookkeeping::default();
    let meta = MapMeta { grid: Some(CellGrid::new(CellSize::new(0).unwrap())), ..base.meta().clone() };
    let map = Map::new(meta, &mut bk).unwrap().with_settings(MapSettings { cell_sized: true, ..base.settings().clone() }).unwrap();
    let s = Session::with_map(map, Some(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap())).unwrap();
    let page = s.map().unwrap().meta().extent;
    let cells = u64::try_from(page.max().x - page.min().x).unwrap();
    let whole = built(&s, page);
    let lines = grid_lines(&whole);
    assert!(says(&whole, "too small") && !lines.is_empty(), "{:?}", whole.notices);
    assert!((lines.len() as u64) * 100 < 2 * cells, "{} lines of {} cells a side", lines.len(), cells);
    // Evenly, one in so many: the lines down stand the same distance apart, more than a cell.
    let mut down: Vec<i64> = lines.iter().filter(|l| l.max().x - l.min().x == 1).map(|l| l.min().x).collect();
    down.sort_unstable();
    let gaps: std::collections::BTreeSet<i64> = down.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.len() == 1 && gaps.iter().all(|&g| g > 1), "{gaps:?}");
    let part = GridRect::new(GridPoint::new(-300_000, -200_000), GridPoint::new(-100_000, 50_000));
    let some = grid_lines(&built(&s, part));
    assert!(!some.is_empty() && some.iter().all(|l| lines.contains(l)), "the part's lines are the whole map's");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(built_unless(&s, page, &cancel), Err(fantasymapcraft_derive::DeriveError::Cancelled)));
}

/// The transforms of the symbols `s`'s map draws, from its display list.
fn drawn_instances(s: &Session) -> Vec<fantasymapcraft_derive::Xform> {
    use fantasymapcraft_derive::Item;
    fn walk(items: &[Item], out: &mut Vec<fantasymapcraft_derive::Xform>) {
        for item in items {
            match item {
                Item::Group { items, .. } => walk(items, out),
                Item::Instance { xform, .. } => out.push(*xform),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(built(s, s.map().unwrap().meta().extent).list.items(), &mut out);
    out
}

/// The bounds of the lines of the grid a list draws (its hairlines in the Grid layer), sorted.
fn grid_lines(built: &fantasymapcraft_derive::Built) -> Vec<fantasymapcraft_geom::GridRect> {
    use fantasymapcraft_derive::{Item, PathStyle};
    let mut out = Vec::new();
    for item in built.list.items() {
        if let Item::Group { layer: CoreKind::BattleGrid, items, .. } = item {
            for item in items {
                if let Item::Path { geom, style: PathStyle::Hairline, .. } = item {
                    out.extend(geom.rings().map(fantasymapcraft_geom::Ring::bounds));
                }
            }
        }
    }
    out.sort_by_key(|b| (b.min(), b.max()));
    out
}

/// Whether a list's notices say, in English, `what`.
fn says(built: &fantasymapcraft_derive::Built, what: &str) -> bool {
    built.notices.iter().any(|n| format!("{:?}", fantasymapcraft_base::Explain::message(n)).contains(what))
}

/// Review of #882: a Battle map made before B5 that stores a grid (a valid one: nothing stopped a file holding
/// it) draws its symbols as it did, the grid's cell aside; only a map made since, sized in cells, scales its
/// symbols by its grid's cell.
#[test]
fn a_battle_map_from_before_b5_with_a_stored_grid_draws_as_it_did() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_doc::{Bookkeeping, CellGrid, Map, MapMeta, MapSettings, ObjectContent, PlacementOverrides, RefId, Xform as Place};
    use fantasymapcraft_geom::{CellSize, GridPoint};
    let fresh = battle(vec![set_pack()], 1024);
    let base = fresh.map().unwrap();
    // The crate's drawn width on a map of this grid and these settings.
    let width = |grid: Option<u32>, cell_sized: bool, content_scale: f64| {
        let mut bk = Bookkeeping::default();
        let meta = MapMeta { grid: grid.map(|g| CellGrid::new(CellSize::new(g).unwrap())), ..base.meta().clone() };
        let map = Map::new(meta, &mut bk).unwrap();
        let map = map.with_settings(MapSettings { content_scale: Some(content_scale), cell_sized, ..base.settings().clone() }).unwrap();
        let choice = SymbolChoice::Slot { slot: RefId::new("prop.crate").unwrap(), variant_seed: Seed(1) };
        let content = ObjectContent::new(
            "Crate",
            Payload::Instance { choice, xform: Place::at(GridPoint::new(0, 0)), area: None, placement: PlacementOverrides::default() },
        );
        let (map, _) = map.with_new_object(CoreKind::BattleProps, None, content, &mut bk).unwrap();
        let s = Session::with_map(map, Some(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap())).unwrap().with_packs(vec![set_pack()]);
        let drawn = drawn_instances(&s);
        assert_eq!(drawn.len(), 1);
        let [a, b, ..] = drawn[0].get();
        (a * a + b * b).sqrt()
    };
    // Before B5 a new Battle map stored 40; its grid, the default's or a smaller one, changes nothing.
    let before = width(None, false, 40.0);
    assert_eq!(width(Some(10), false, 40.0), before, "an older map's grid of 1,024 quanta leaves its symbols as they were");
    assert_eq!(width(Some(16), false, 40.0), before);
    // A map made since is sized in cells: its grid's cell scales its symbols.
    let cells = width(Some(16), true, 64.0);
    let small = width(Some(15), true, 64.0);
    assert!((cells / small - 2.0).abs() < 1e-9, "half the cell, half the crate: {cells} {small}");
    assert!(fresh.map().unwrap().settings().cell_sized, "map.new marks a Battle map sized in cells");
    // An older map draws no grid, whose cells its props would not fit, and says so; one sized in cells draws it.
    let mut bk = Bookkeeping::default();
    let meta = MapMeta { grid: Some(CellGrid::new(CellSize::new(16).unwrap())), ..base.meta().clone() };
    let older =
        Map::new(meta, &mut bk).unwrap().with_settings(MapSettings { content_scale: Some(40.0), cell_sized: false, ..base.settings().clone() }).unwrap();
    let older = Session::with_map(older, Some(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap())).unwrap();
    let list = built(&older, base.meta().extent);
    assert!(grid_lines(&list).is_empty() && says(&list, "grid is not drawn"));
    let list = built(&fresh, base.meta().extent);
    assert!(!grid_lines(&list).is_empty() && !says(&list, "grid is not drawn"));
}

/// R7 B0: the Grid layer draws a line on every multiple of the cell from the map's origin across the map, and no
/// farther. A list of a part of the map holds the whole map's lines there, alike, and an export of a part is
/// pixel for pixel that part of the whole map's export. The map's own grid opacity is drawn (and no longer
/// reported as not drawn): more of it, darker lines; none, no lines. (The lines' pixels, crisp on the cells'
/// edges, and the layer's visibility: `crate_on_pixel_edges`.)
#[test]
fn the_grid_is_drawn_between_the_cells_alike_in_every_part_at_the_maps_opacity() {
    use fantasymapcraft_doc::{LookOverrides, MapLook};
    use fantasymapcraft_geom::{GridPoint, GridRect};
    // On bare ground, so a line's alpha is its own (a new Battle map is on stone, D263 6a).
    let s = bare(battle(vec![set_pack()], 1000));
    let map = s.map().unwrap().clone();
    let (side, page) = (map.cell_side(), map.meta().extent);
    let whole = grid_lines(&built(&s, page));
    assert!(!whole.is_empty());
    for line in &whole {
        let (lo, hi) = (line.min(), line.max());
        // On the map (the last line's quantum lies just past its edge, the line itself on it).
        let drawn = fantasymapcraft_derive::hairline(*line);
        assert!(drawn.iter().all(|p| page.contains(*p)), "within the map: {line:?}");
        // A line is a quantum across, on a multiple of the cell.
        let at = if hi.x - lo.x == 1 { [lo.x, hi.x] } else { [lo.y, hi.y] };
        assert!(at[1] - at[0] == 1 && at[0].rem_euclid(side) == 0, "{line:?}");
    }
    let cells = |n: i64| n * side;
    let part = GridRect::new(GridPoint::new(cells(-5), cells(-4)), GridPoint::new(cells(-2), cells(1)));
    let some = grid_lines(&built(&s, part));
    assert!(!some.is_empty() && some.len() < whole.len() && some.iter().all(|l| whole.contains(l)), "the part's lines are the whole map's");
    assert!(whole.iter().filter(|l| l.intersects(&part)).all(|l| some.contains(l)), "and every one that crosses the part");

    let exports = Exports::new();
    let mu = |q: i64| q as f64 / 1024.0;
    let area = json!({"x0": mu(part.min().x), "y0": mu(part.min().y), "x1": mu(part.max().x), "y1": mu(part.max().y)});
    let export = |s: &mut Session, name: &str, area: Option<&Value>| {
        let mut params = json!({"out": name, "px_per_cell": 16});
        if let Some(area) = area {
            params["area"] = area.clone();
        }
        let out = exports.run(s, "export.png", params).unwrap();
        (out, pixels_of(exports.files.read(name)))
    };
    let mut s = s;
    let (all, (pixels, width, _)) = export(&mut s, "all.png", None);
    let (one, (window, w, h)) = export(&mut s, "part.png", Some(&area));
    let quanta = |o: &Value, k: &str| (o["area"][k].as_f64().unwrap() * 1024.0).round() as i64;
    let (dx, dy) = ((quanta(&one, "x0") - quanta(&all, "x0")) / side * 16, (quanta(&one, "y0") - quanta(&all, "y0")) / side * 16);
    for y in 0..i64::from(h) {
        for x in 0..i64::from(w) {
            let (a, b) = (window[(y * i64::from(w) + x) as usize], pixels[((y + dy) * i64::from(width) + x + dx) as usize]);
            assert_eq!(a, b, "the part's ({x}, {y}) is the whole map's");
        }
    }

    // The map's grid opacity: the alpha of a line's pixel over the empty map, at each.
    let at_opacity = |o: Option<u8>| {
        let look = MapLook { overrides: LookOverrides { grid_opacity: o, ..Default::default() }, ..map.look().clone() };
        let changed = map.with_look(look, map.packs().to_vec()).unwrap();
        let mut s = Session::with_map(changed, Some(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap())).unwrap();
        assert!(!says(&built(&s, part), "draws no grid"), "a drawn grid's opacity is not reported as not drawn");
        let (_, (pixels, ..)) = export(&mut s, "o.png", Some(&area));
        pixels[0][3]
    };
    let (none, own, more) = (at_opacity(Some(0)), at_opacity(None), at_opacity(Some(60)));
    assert!(none == 0 && none < own && own < more, "{none} {own} {more}");
}

/// A new Battle map draws a prop as many cells wide as its pack says (its size in 1/1024ths of a cell), whatever
/// the map's extent: read from the display list the map draws.
#[test]
fn a_new_battle_maps_props_are_their_size_in_cells() {
    use fantasymapcraft_derive::{Budget, InOrder, Item, Lod, Partition, View, Work, build_display_list};
    fn instances(items: &[Item], out: &mut Vec<[f64; 6]>) {
        for item in items {
            match item {
                Item::Group { items, .. } => instances(items, out),
                Item::Instance { xform, .. } => out.push(xform.get()),
                _ => {}
            }
        }
    }
    let r = fantasymapcraft_tools::registry().unwrap();
    for half in [256, 1024, 4096] {
        let mut s = battle(vec![set_pack()], half);
        call(&r, &mut s, "symbol.place", json!({"slot": "prop.crate", "x": 0, "y": 0})).unwrap();
        let map = s.map().unwrap();
        let cancel = CancelToken::new();
        let view = View { id: s.view().1, map, packs: s.packs(), fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let built = build_display_list(view, s.look().unwrap(), Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap();
        let mut found = Vec::new();
        instances(built.list.items(), &mut found);
        // The crate's footprint is 4096 quanta of its box, drawn as one cell (a cell is 4096 quanta of a Battle box).
        assert_eq!(found.len(), 1, "extent {half}: the crate is drawn");
        let m = fantasymapcraft_derive::Xform::new(found[0]).unwrap();
        let ([x0, _], [x1, _]) = (m.apply(6144.0, 0.0), m.apply(10240.0, 0.0));
        let side = map.cell_side() as f64;
        assert!(((x1 - x0) - side).abs() < 1.0, "extent {half}: a one-cell crate drawn {} quanta wide, a cell is {side}", x1 - x0);
    }
}

/// Files written by exports, and a way to run them.
pub(crate) struct Exports {
    pub(crate) files: std::sync::Arc<crate::paper::Folder>,
    authority: Authority,
    cancel: CancelToken,
}

impl Exports {
    pub(crate) fn new() -> Exports {
        let files = std::sync::Arc::new(crate::paper::Folder(fantasymapcraft_testkit::memfs::MemFs::new()));
        let authority = Authority::with_files(fantasymapcraft_engine::Caller::Cli, files.clone());
        Exports { files, authority, cancel: CancelToken::new() }
    }

    pub(crate) fn run(&self, s: &mut Session, command: &str, params: Value) -> Result<Value, String> {
        self.outcome(s, command, params).map(|o| o.value)
    }

    /// What the command tells, in English.
    pub(crate) fn notices(&self, s: &mut Session, command: &str, params: Value) -> Vec<String> {
        self.outcome(s, command, params).unwrap().notices.iter().map(|n| n.english()).collect()
    }

    fn outcome(&self, s: &mut Session, command: &str, params: Value) -> Result<fantasymapcraft_engine::Outcome, String> {
        let r = fantasymapcraft_tools::registry().unwrap();
        let request = fantasymapcraft_engine::Call { invocation: None, authority: &self.authority, cancel: &self.cancel, progress: &NoProgress };
        let mut job = r.prepare_job(s, command, params, &request).map_err(|e| format!("{e:?}"))?;
        job.run(&self.authority, &self.cancel, &NoProgress).map_err(|e| format!("{e:?}"))
    }
}

/// The RGBA pixels of a PNG, with its width.
pub(crate) fn pixels_of(bytes: Vec<u8>) -> (Vec<[u8; 4]>, u32, u32) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    (pixels.as_chunks::<4>().0.to_vec(), info.width, info.height)
}

/// Exports `asked` of `s`'s map as a PNG at each of `pxs` pixels a cell, the Grid layer hidden, and checks that
/// the crate filling the cell whose corner is `cell` (quanta) has its four edges exactly between pixels, the image
/// whole cells widened outward from `asked`; then with the grid shown, that around the crate the grid changes
/// exactly the first pixel column and row of every cell, crisp lines on the cells' edges.
fn crate_on_pixel_edges(s: &mut Session, cell: [i64; 2], asked: Value, pxs: &[u32]) {
    let r = fantasymapcraft_tools::registry().unwrap();
    let exports = Exports::new();
    let side = s.map().unwrap().cell_side();
    let q = |k: &str| (asked[k].as_f64().unwrap() * 1024.0).round() as i64;
    for &px in pxs {
        call(&r, s, "layer.set_visible", json!({"core": "battle.grid", "on": true})).unwrap();
        exports.run(s, "export.png", json!({"out": "grid.png", "px_per_cell": px, "area": asked})).unwrap();
        call(&r, s, "layer.set_visible", json!({"core": "battle.grid", "on": false})).unwrap();
        let out = exports.run(s, "export.png", json!({"out": "map.png", "px_per_cell": px, "area": asked})).unwrap();
        let cells = &out["cells"];
        assert_eq!((cells["widened"].clone(), cells["side_mu"].as_f64().unwrap()), (json!(true), side as f64 / 1024.0), "{out}");
        let quanta = |k: &str| (out["area"][k].as_f64().unwrap() * 1024.0).round() as i64;
        let (x0, y0) = (quanta("x0"), quanta("y0"));
        assert!(x0 <= q("x0") && y0 <= q("y0") && quanta("x1") >= q("x1") && quanta("y1") >= q("y1"), "widened outward: {out}");
        let bytes = exports.files.read("map.png");
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        let (across, down) = (cells["across"].as_u64().unwrap() as u32, cells["down"].as_u64().unwrap() as u32);
        assert_eq!((info.width, info.height), (across * px, down * px), "whole cells of {px} px");
        let at = |x: i64, y: i64| {
            let i = ((y as usize) * info.width as usize + x as usize) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        // The crate's cell, in pixels: its corner is a whole number of cells from the image's.
        assert_eq!(((cell[0] - x0).rem_euclid(side), (cell[1] - y0).rem_euclid(side)), (0, 0), "the image starts on a cell corner");
        let px = i64::from(px);
        let (c0, r0) = ((cell[0] - x0) / side * px, (cell[1] - y0) / side * px);
        let (mid_x, mid_y) = (c0 + px / 2, r0 + px / 2);
        let (wood, floor) = (at(mid_x, mid_y), at(c0 - px / 2, mid_y));
        assert_ne!(wood, floor);
        for (inside, outside) in
            [((c0, mid_y), (c0 - 1, mid_y)), ((c0 + px - 1, mid_y), (c0 + px, mid_y)), ((mid_x, r0), (mid_x, r0 - 1)), ((mid_x, r0 + px - 1), (mid_x, r0 + px))]
        {
            assert_eq!((at(inside.0, inside.1), at(outside.0, outside.1)), (wood, floor), "{px} px a cell: the cell's edge between {inside:?} and {outside:?}");
        }
        let (gridded, ..) = pixels_of(exports.files.read("grid.png"));
        let width = i64::from(info.width);
        let mut lines = 0;
        for y in (r0 - px).max(0)..(r0 + 2 * px).min(i64::from(info.height)) {
            for x in (c0 - px).max(0)..(c0 + 2 * px).min(width) {
                let on_line = x % px == 0 || y % px == 0;
                let changed = gridded[(y * width + x) as usize] != at(x, y);
                assert_eq!(changed, on_line, "{px} px a cell: the grid at ({x}, {y})");
                lines += usize::from(on_line);
            }
        }
        assert!(lines > 0);
    }
}

/// The corner of the cell of `s`'s map that `(x, y)` (map units) is in, in quanta.
fn cell_of(s: &Session, x: f64, y: f64) -> [i64; 2] {
    let side = s.map().unwrap().cell_side();
    [((x * 1024.0).round() as i64).div_euclid(side) * side, ((y * 1024.0).round() as i64).div_euclid(side) * side]
}

/// R7 B7: an export at pixels a cell puts every corner of the grid's cells on a pixel boundary, so a virtual
/// tabletop's grid lines up: a one-cell crate snapped into a cell fills the pixels from its edges exactly, the
/// pixels just outside untouched, at several sizes. The image is whole cells, and an area that is not is
/// widened outward to them, which the result says. (The files' own sizes in every format, the pixel ceiling and
/// the other kinds' refusal: `engine/it::export`.)
#[test]
fn an_export_at_pixels_a_cell_puts_the_cells_corners_on_pixel_edges() {
    let r = fantasymapcraft_tools::registry().unwrap();
    // A map whose extent is not whole cells (1000 units each way from its middle).
    let mut s = battle(vec![set_pack()], 1000);
    call(&r, &mut s, "symbol.place", json!({"slot": "prop.crate", "x": 70.9, "y": -13.3, "snap": "cell"})).unwrap();
    let cell = cell_of(&s, 70.9, -13.3);
    crate_on_pixel_edges(&mut s, cell, json!({"x0": -100, "y0": -100, "x1": 150, "y1": 100}), &[37, 70, 100, 140]);
    let exports = Exports::new();
    // A whole map whose extent is not whole cells is widened too (to 32 cells across from 31.25).
    let out = exports.run(&mut s, "export.png", json!({"out": "all.png", "px_per_cell": 10})).unwrap();
    assert_eq!((out["cells"]["widened"].clone(), out["cells"]["across"].clone()), (json!(true), json!(32)), "{out}");
    // The whole of a map that is whole cells is not widened.
    let mut whole = battle(vec![set_pack()], 1024);
    let out = exports.run(&mut whole, "export.png", json!({"out": "whole.png", "px_per_cell": 10})).unwrap();
    assert_eq!(out["cells"]["widened"], false, "{out}");
}

/// Review of #884: on a map sized in cells whose stored grid is not the default (cells of 32 units), the export's
/// cells are the grid's, and a crop wholly below and left of the origin is widened outward (away from it) as well.
#[test]
fn an_export_at_pixels_a_cell_follows_a_stored_grid_below_the_origin() {
    use fantasymapcraft_doc::{Bookkeeping, CellGrid, Map, MapMeta, MapSettings};
    use fantasymapcraft_geom::CellSize;
    let r = fantasymapcraft_tools::registry().unwrap();
    let base = battle(vec![set_pack()], 1024);
    let base = base.map().unwrap();
    let mut bk = Bookkeeping::default();
    let meta = MapMeta { grid: Some(CellGrid::new(CellSize::new(15).unwrap())), ..base.meta().clone() };
    let map = Map::new(meta, &mut bk).unwrap().with_settings(MapSettings { cell_sized: true, ..base.settings().clone() }).unwrap();
    let mut s = Session::with_map(map, Some(fantasymapcraft_tools::packs::host_look(MapKind::Battle).unwrap())).unwrap().with_packs(vec![set_pack()]);
    assert_eq!(s.map().unwrap().cell_side(), 1 << 15);
    // The crate is a default cell wide, so on this grid it is drawn one of its cells wide.
    call(&r, &mut s, "symbol.place", json!({"slot": "prop.crate", "x": -70.9, "y": -45.3, "snap": "cell"})).unwrap();
    let cell = cell_of(&s, -70.9, -45.3);
    crate_on_pixel_edges(&mut s, cell, json!({"x0": -150, "y0": -120, "x1": -20, "y1": -10}), &[40, 64, 101]);
}

/// Review of #886: at 64 pixels a quantum, the grid's last lines are drawn on the map's right and bottom edges,
/// not a quantum (64 pixels) inside them.
#[test]
fn the_last_grid_lines_lie_on_the_maps_edges_at_any_zoom() {
    use fantasymapcraft_derive::{Backend, Output, Target};
    use fantasymapcraft_geom::{GridPoint, GridRect};
    // Sixteen cells each way from the origin: the map's edges are cell lines. On bare ground, so the ink is the
    // line's alone.
    let s = bare(battle(vec![], 1024));
    let page = s.map().unwrap().meta().extent;
    let corner = page.max();
    assert_eq!((corner.x.rem_euclid(s.map().unwrap().cell_side()), corner.y.rem_euclid(s.map().unwrap().cell_side())), (0, 0), "the edges are cell lines");
    // Eight quanta each side of the corner, at 64 pixels a quantum.
    let (reach, px) = (8, 64u32);
    let area = GridRect::new(GridPoint::new(corner.x - reach, corner.y - reach), GridPoint::new(corner.x + reach, corner.y + reach));
    let side = 2 * reach as u32 * px;
    let list = built(&s, area).list;
    let Output::Pixels(p) =
        fantasymapcraft_render::CpuBackend.render(&list, Target::raster(area, side, side).unwrap(), &CancelToken::new(), &NoProgress).unwrap()
    else {
        panic!("pixels")
    };
    let at = |x: u32, y: u32| {
        let i = ((y * p.width() + x) * 4) as usize;
        p.rgba()[i + 3]
    };
    let edge = reach as u32 * px;
    // Along a row and a column a quarter of the way in, away from the other edge's line: where the ink is.
    let inked = |down: bool| (0..side).filter(|&i| if down { at(side / 4, i) } else { at(i, side / 4) } > 0).collect::<Vec<u32>>();
    for down in [false, true] {
        let found = inked(down);
        assert!(!found.is_empty() && found.iter().all(|&i| i + 1 >= edge && i <= edge + 1), "down {down}: the line is at pixel {edge}, not {found:?}");
    }
}
