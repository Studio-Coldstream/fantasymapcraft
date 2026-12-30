//! The review sheet of the table set (R7 B5, D125): `symbol.table_set` run on a new Battle map with Stone and
//! Timber's pack and the set's candidate drawings (a bare table for four, one for six, an upright chair), drawn
//! by `render` the way the app draws, over a plain floor and under the map's own grid, into `table-sets.png` in
//! the folder given (which must exist).
//!
//! Row one: tables for four at three seeds; row two: tables for six at the same seeds; row three: the set left
//! to choose its own size, turned a little, at three more seeds. The candidates come from `packtool gen` (their
//! folder is the first argument), so the sheet shows drawings the owner has not approved yet.
//!
//! `cargo run -p fantasymapcraft-cli --example table_set_sheet -- <candidates folder> <out folder>`, the folder
//! `target/pipeline/<out>/stone-and-timber/candidates` that `packtool gen stone-and-timber --slot
//! prop.set-table-four,prop.set-table-six,prop.set-chair --out target/pipeline/<out>` wrote.

use std::path::Path;
use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::io::{DirCap, EntryKind, IoRefusal, Name, Sink, write_durable};
use fantasymapcraft_derive::{
    Budget, CancelToken, DisplayList, Fonts, InOrder, Item, Lod, NoProgress, Paint, Partition, PathStyle, Target, View, Work, build_display_list,
};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::{Authority, Caller, Session};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Pack, PackLimits};
use fantasymapcraft_platform::fs::NativeDir;
use serde_json::json;

type Error = Box<dyn std::error::Error>;

/// Where the sets stand, in cells from the map's middle: three columns, three rows.
const COLUMNS: [i64; 3] = [-6, 0, 6];
const ROWS: [i64; 3] = [-5, 0, 5];
/// Pixels a cell.
const PX_PER_CELL: i64 = 72;
/// The floor under the sets (the map has none painted).
const FLOOR: Colour = Colour([0xb9, 0xb2, 0xa5, 255]);

/// Every file below the folder `dir`, named by its path below it after `prefix`.
fn files(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), Error> {
    let folder = NativeDir::open(dir).map_err(|e| format!("{}: {}", dir.display(), e.detail()))?;
    for entry in folder.list().map_err(|e| e.detail().to_owned())? {
        let name = format!("{prefix}{}", entry.name.as_str());
        match entry.kind {
            EntryKind::Dir => files(&dir.join(entry.name.as_str()), &format!("{name}/"), out)?,
            EntryKind::File => {
                let mut bytes = Vec::new();
                folder.open_read(&entry.name).and_then(|mut f| f.read_to_end(&mut bytes)).map_err(|e| format!("{name}: {}", e.detail()))?;
                out.push((name, bytes));
            }
            EntryKind::Other => {}
        }
    }
    Ok(())
}

/// Stone and Timber's pack with the candidates of the set's three slots beside its own symbols.
fn pack(candidates: &Path) -> Result<Pack, Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/battle-stone-and-timber");
    let mut all = Vec::new();
    files(&root, "", &mut all)?;
    all.retain(|(name, _)| name != "ledger.toml");
    for slot in ["prop.set-chair", "prop.set-table-four", "prop.set-table-six"] {
        let mut found = Vec::new();
        files(&candidates.join(slot), "", &mut found)?;
        for (_, bytes) in found {
            let text = std::str::from_utf8(&bytes)?;
            let id = text.lines().find_map(|l| l.strip_prefix("id = \"")).and_then(|l| l.strip_suffix('"')).ok_or("a candidate with no id")?;
            all.push((format!("symbols/{id}.toml"), bytes));
        }
    }
    let files: Vec<(&str, &[u8])> = all.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    Ok(Pack::load(&files, &PackLimits::default())?)
}

fn rect(a: GridPoint, b: GridPoint) -> Result<MultiPolygon, Error> {
    let ring = Ring::new([a, GridPoint::new(a.x, b.y), b, GridPoint::new(b.x, a.y)], &Limits::default())?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn main() -> Result<(), Error> {
    let mut args = std::env::args().skip(1);
    let (Some(candidates), Some(out)) = (args.next(), args.next()) else { return Err("give the candidates folder and the folder to write to".into()) };
    let registry = fantasymapcraft_tools::registry()?;
    let mut s = Session::new().with_look(fantasymapcraft_tools::packs::host_look(MapKind::Battle)?).with_packs([pack(Path::new(&candidates))?]);
    let call = |s: &mut Session, name: &str, params: serde_json::Value| {
        registry.invoke(s, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress)
    };
    call(&mut s, "map.new", json!({"kind": "battle", "half_extent_mu": 1024})).map_err(|e| format!("{e:?}"))?;
    let side = s.map().ok_or("no map")?.cell_side();
    let mu = |cells: i64| (cells * side) as f64 / 1024.0;
    for (r, row) in ROWS.iter().enumerate() {
        for (c, column) in COLUMNS.iter().enumerate() {
            let seed = [3, 5, 8][c] + 10 * u64::from(r == 2);
            let mut params = json!({"x": mu(*column), "y": mu(*row), "seed": seed});
            match r {
                0 => params["chairs"] = json!(4),
                1 => params["chairs"] = json!(6),
                _ => params["rotation"] = json!([-8.0, 4.0, 15.0][c]),
            }
            let placed = call(&mut s, "symbol.table_set", params).map_err(|e| format!("{e:?}"))?;
            println!("row {} column {}: seed {seed}: {}", r + 1, c + 1, placed.value);
        }
    }
    let map = s.map().ok_or("no map")?;
    let cancel = CancelToken::new();
    let view = View { id: s.view().1, map, packs: s.packs(), fonts: Fonts::none(), workers: &InOrder };
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(view, s.look().ok_or("no look")?, Lod::FULL, map.meta().extent, &Partition::none(), &mut work)?;
    // A floor first, then what the map draws, its grid last.
    let half = [(COLUMNS[2] + 4) * side, (ROWS[2] + 3) * side];
    let (lo, hi) = (GridPoint::new(-half[0], -half[1]), GridPoint::new(half[0], half[1]));
    let mut items = vec![fill(rect(lo, hi)?, FLOOR)];
    items.extend(built.list.items().iter().cloned());
    let list = DisplayList::new(items, built.list.defs().clone(), built.list.view_id(), Lod::FULL)?;
    let px = |q: i64| u32::try_from(q * PX_PER_CELL / side).unwrap_or(u32::MAX);
    let target = Target::raster(GridRect::new(lo, hi), px(hi.x - lo.x), px(hi.y - lo.y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&list, target, &mut png, &cancel, &NoProgress)?;
    let dir = NativeDir::open(&out).map_err(|e| format!("{out}: {}", e.detail()))?;
    write_durable(&dir, &Name::new("table-sets.png").map_err(|e| e.detail().to_owned())?, &png.0).map_err(|e| format!("{out}: {}", e.detail()))?;
    println!("{out}/table-sets.png: {} by {} cells, a cell {PX_PER_CELL} px", 2 * half[0] / side, 2 * half[1] / side);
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
