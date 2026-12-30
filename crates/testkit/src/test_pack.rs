//! The pack `community.test-pack`: a pack made by others as far as the program can tell, to try the whole way of one with, from its file to a
//! map that is saved, opened without it and opened with it again (D357).
//!
//! All of it is made here, by this code, from a few straight lines of our own, and is under CC0-1.0. It has a little of everything a pack can have now:
//! drawings for World, City and Battle maps, of kinds that nothing else draws (`terrain.dune`, `town.kiosk`, `prop.crystal`) and of kinds that our packs
//! draw too (`terrain.hill`, `prop.barrel`); one kind that can fill an area; a look for World maps, filled by Parchment; and a sheet of paper. Version 2 has a
//! drawing more, and one drawn anew in the place of the one before, which its record says.
//!
//! `cargo run -p fantasymapcraft-testkit --example test_pack -- FOLDER` writes both files.

use std::collections::BTreeMap;

use fantasymapcraft_base::Limits;
use fantasymapcraft_format::fmpack;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::outside::{Earlier, HISTORY_PATH, History, Made, OUTSIDE_FORMAT, OutsideLook, OutsideManifest, SlotName};
use fantasymapcraft_pack::{
    Colour, Folds, Geometry, ItemId, Mode, PAPER_RECIPE, Pack, PackId, PackLimits, Paint, Palette, PaperParams, PaperPreset, PartKind, PrintPaint, Role,
    SlotId, Style, StyleKey, Symbol, SymbolInfo, SymbolPart, View,
};

pub const ID: &str = "community.test-pack";
/// What it calls itself.
pub const NAME: &str = "Test pack";
/// The drawing that version 2 has drawn anew, and the one that only it has.
pub const REDRAWN: &str = "terrain.dune.2";
pub const ADDED: &str = "terrain.dune.3";
/// Its look, and its paper.
pub const LOOK: &str = "chalk";
pub const PAPER: &str = "slate";
/// Its borders for title boxes, from version 2 on: one with an ornament on the top edge and its corners cut, and one with the other things a border may
/// have: lines, open and closed, an outline with a hole, a bottom edge of its own and the ornament on that.
pub const BORDER_ID: &str = "woven";
pub const LINED_ID: &str = "lined";
const BORDER: &str = r#"
id = "woven"
name = "Woven"
cut = 128
corner = { size = [512, 512], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 512], [128, 512], [128, 128], [512, 128], [512, 0]] }] }] }
top = { size = [1024, 192], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 64], [1024, 192], [1024, 128]] }] }, { role = "shade", fill = [{ outer = [[0, 128], [0, 192], [1024, 64], [1024, 0]] }] }] }
side = { size = [192, 1024], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 1024], [64, 1024], [64, 0]] }] }, { role = "shade", fill = [{ outer = [[128, 0], [128, 1024], [192, 1024], [192, 0]] }] }] }
middle = { size = [1024, 512], parts = [{ role = "panel", fill = [{ outer = [[0, 0], [0, 512], [1024, 512], [1024, 0]] }] }, { role = "ink", fill = [{ outer = [[0, 256], [512, 512], [1024, 256], [512, 0]] }] }] }
"#;
const LINED: &str = r#"
id = "lined"
name = "Lined"
corner = { size = [768, 768], parts = [{ role = "ink", line = { points = [[96, 768], [96, 96], [768, 96]] } }, { role = "shade", fill = [{ outer = [[192, 192], [640, 192], [192, 640]], holes = [[[256, 256], [448, 256], [256, 448]]] }] }] }
top = { size = [768, 256], parts = [{ role = "ink", line = { points = [[0, 96], [768, 96]] } }, { role = "ink", line = { points = [[256, 176], [384, 128], [512, 176], [384, 224]], closed = true } }] }
bottom = { size = [512, 192], parts = [{ role = "ink", line = { points = [[0, 96], [512, 96]] } }, { role = "shade", fill = [{ outer = [[0, 128], [256, 192], [512, 128]] }] }] }
side = { size = [192, 512], parts = [{ role = "ink", line = { points = [[96, 0], [96, 512]] } }] }
middle = { size = [640, 384], parts = [{ role = "panel", fill = [{ outer = [[0, 0], [640, 0], [640, 384], [0, 384]] }] }, { role = "ink", fill = [{ outer = [[0, 72], [640, 72], [320, 384]], holes = [[[128, 128], [512, 128], [320, 304]]] }] }] }
middle_bottom = true
"#;

/// Steps of a drawing's box a map unit, or a cell of a Battle map: four times as fine as the grid it is placed on.
const FINE: i64 = 4096;

type Made3<'a> = (Role, PartKind, &'a [(i64, i64)]);

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The region inside `points`, in hundredths of a unit.
fn region(points: &[(i64, i64)]) -> Result<Polygon, String> {
    let at = |v: i64| v * FINE / 100;
    let ring = Ring::new(points.iter().map(|&(x, y)| GridPoint::new(at(x), at(y))), &Limits::default()).map_err(text)?;
    Ok(Polygon::new(ring, []))
}

/// A drawing `id` of the kind before its number, `size` hundredths of a unit wide and high, standing on the middle of its lower edge or, on City
/// and Battle maps, lying about its middle.
fn drawing(id: &str, mode: Mode, size: (i64, i64), parts: &[Made3<'_>]) -> Result<Symbol, String> {
    let slot = id.rsplit_once('.').map_or(id, |(slot, _)| slot);
    let (w, h) = size;
    let (anchor, foot, view) = match mode {
        Mode::World => ((w / 2, h), vec![(0, h - h / 8), (w, h - h / 8), (w, h), (0, h)], View::Oblique),
        _ => ((w / 2, h / 2), vec![(0, 0), (w, 0), (w, h), (0, h)], View::TopDown),
    };
    let parts =
        parts.iter().map(|(role, kind, points)| Ok(SymbolPart { role: *role, kind: *kind, geometry: Geometry::Fill(MultiPolygon::new([region(points)?])) }));
    let info = SymbolInfo {
        id: ItemId::new(id).map_err(text)?,
        mode,
        slot: SlotId::new(slot).map_err(text)?,
        variant_group: None,
        weight: 1,
        view,
        default_size: w * FINE / 400,
    };
    let at = |(x, y): (i64, i64)| GridPoint::new(x * FINE / 100, y * FINE / 100);
    Symbol::new(info, at(size), at(anchor), region(&foot)?, parts.collect::<Result<_, String>>()?).map_err(text)
}

/// The drawings of version `version`.
fn drawings(version: u32) -> Result<Vec<Symbol>, String> {
    use PartKind::{Accent, Fill, Ink, Shade};
    let dune = |id: &str, w: i64, h: i64, top: i64| {
        let ridge = top + w / 5;
        drawing(
            id,
            Mode::World,
            (w, h),
            &[
                (Role::Ground, Fill, &[(0, h), (w, h), (ridge, h / 3), (top, 0), (top / 2, h / 2)]),
                (Role::Shade, Shade, &[(top, 0), (ridge, h / 3), (w, h), (ridge, h)]),
                (Role::Ink, Ink, &[(0, h), (top / 2, h / 2), (top, 0), (top, 6), (top / 2, h / 2 + 6)]),
            ],
        )
    };
    let hill = &[
        (Role::Ground, Fill, &[(0, 90), (40, 30), (100, 0), (160, 25), (200, 90)][..]),
        (Role::Ink, Ink, &[(0, 90), (40, 30), (100, 0), (100, 7), (44, 36), (8, 90)]),
    ];
    let kiosk = &[
        (Role::RoofTile, Fill, &[(0, 0), (80, 0), (80, 80), (0, 80)][..]),
        (Role::Landmark, Accent, &[(30, 30), (50, 30), (50, 50), (30, 50)]),
        (Role::Ink, Ink, &[(0, 0), (80, 0), (80, 6), (6, 6), (6, 80), (0, 80)]),
    ];
    let crystal = &[
        (Role::Accent, Fill, &[(40, 0), (80, 40), (40, 80), (0, 40)][..]),
        (Role::Stone, Shade, &[(40, 0), (80, 40), (40, 80)]),
        (Role::Ink, Ink, &[(40, 0), (44, 4), (44, 76), (40, 80)]),
    ];
    let barrel = &[
        (Role::Wood, Fill, &[(20, 0), (60, 0), (80, 20), (80, 60), (60, 80), (20, 80), (0, 60), (0, 20)][..]),
        (Role::Metal, Accent, &[(0, 36), (80, 36), (80, 44), (0, 44)]),
    ];
    let mut all = vec![
        dune("terrain.dune.1", 200, 80, 90)?,
        if version == 1 { dune(REDRAWN, 160, 60, 60)? } else { dune(REDRAWN, 160, 90, 110)? },
        drawing("terrain.hill.1", Mode::World, (200, 90), hill)?,
        drawing("town.kiosk.1", Mode::City, (80, 80), kiosk)?,
        drawing("prop.crystal.1", Mode::Battle, (80, 80), crystal)?,
        drawing("prop.barrel.1", Mode::Battle, (80, 80), barrel)?,
    ];
    if version > 1 {
        all.push(dune(ADDED, 120, 50, 40)?);
    }
    Ok(all)
}

fn palette(id: &str, name: &str, mode: Mode, roles: &[(Role, [u8; 3])]) -> Result<Palette, String> {
    let grey = |[r, g, b]: [u8; 3]| ((2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b) + 5000) / 10000).min(255) as u8;
    let palette = Palette {
        id: ItemId::new(id).map_err(text)?,
        name: name.into(),
        mode,
        roles: roles.iter().map(|&(role, [r, g, b])| (role, Paint::Colour(Colour([r, g, b, 255])))).collect(),
        print: roles.iter().map(|&(role, rgb)| (role, PrintPaint { grey: grey(rgb), pattern: None })).collect(),
    };
    palette.validate().map_err(text)?;
    Ok(palette)
}

/// The files of version `version`, 1 or 2; `history` is what 2 says of 1.
fn files(version: u32, history: &History) -> Result<Vec<(String, String)>, String> {
    let item = |id: &str| ItemId::new(id).map_err(text);
    let slot = |id: &str| SlotId::new(id).map_err(text);
    let name = |name: &str, words: &[&str]| SlotName { name: name.into(), words: words.iter().map(|w| (*w).to_owned()).collect() };
    let manifest = OutsideManifest {
        format: OUTSIDE_FORMAT,
        id: PackId::new(ID).map_err(text)?,
        version,
        name: NAME.into(),
        authors: vec!["FantasyMapCraft contributors".into()],
        licence: "CC0-1.0".into(),
        made: Made::Code,
        note: Some("Made to try packs with.".into()),
        modes: vec![Mode::World, Mode::City, Mode::Battle],
        area_slots: vec![slot("terrain.dune")?],
        symbol_palettes: [(Mode::World, item("world")?), (Mode::City, item("city")?), (Mode::Battle, item("battle")?)].into(),
        kept_slots: BTreeMap::new(),
        sizes: BTreeMap::new(),
        slot_names: [
            (slot("terrain.dune")?, name("Dune", &["sand", "desert"])),
            (slot("town.kiosk")?, name("Kiosk", &["stall"])),
            (slot("prop.crystal")?, name("Crystal", &["gem"])),
        ]
        .into(),
    };
    let world = [
        (Role::Ground, [0xd8, 0xc4, 0x9a]),
        (Role::Shade, [0xb9, 0x9c, 0x6a]),
        (Role::Ink, [0x1f, 0x15, 0x08]),
        (Role::Paper, [0xef, 0xe3, 0xc6]),
        (Role::Sea, [0xbf, 0xd0, 0xc6]),
    ];
    let chalk = [
        (Role::Ground, [0x4c, 0x5a, 0x52]),
        (Role::Shade, [0x35, 0x40, 0x3a]),
        (Role::Ink, [0xf2, 0xf0, 0xe6]),
        (Role::Paper, [0x2b, 0x33, 0x2f]),
        (Role::Sea, [0x22, 0x2b, 0x33]),
    ];
    let city = [(Role::RoofTile, [0xb4, 0x58, 0x3e]), (Role::Landmark, [0xd7, 0xb9, 0x8a]), (Role::Ink, [0x2e, 0x2a, 0x26])];
    let battle = [
        (Role::Wood, [0x8b, 0x5c, 0x3d]),
        (Role::Stone, [0x8c, 0x86, 0x7b]),
        (Role::Metal, [0x4d, 0x53, 0x58]),
        (Role::Accent, [0x5e, 0x1c, 0x14]),
        (Role::Ink, [0x1d, 0x1a, 0x17]),
    ];
    let palettes = [
        palette("world", "Test pack, World", Mode::World, &world)?,
        palette("chalk", "Chalk", Mode::World, &chalk)?,
        palette("city", "Test pack, City", Mode::City, &city)?,
        palette("battle", "Test pack, Battle", Mode::Battle, &battle)?,
    ];
    let of = |role: Role| palettes.get(1).and_then(|p| p.paint(role)).and_then(|p| if let Paint::Colour(c) = p { Some(*c) } else { None });
    let style = |fill: Option<Role>, ink: Option<Role>| Style { fill: fill.and_then(of), ink: ink.and_then(of), brush: None, water_line: None, coast: None };
    let key = |k: &str| StyleKey::new(k).map_err(text);
    let look = OutsideLook {
        id: item(LOOK)?,
        name: "Chalk".into(),
        mode: Mode::World,
        palette: Some(item("chalk")?),
        theme: None,
        filled_by: Some(PackId::new("world-parchment").map_err(text)?),
        styles: [
            (key("world.paper")?, style(Some(Role::Paper), None)),
            (key("world.land")?, style(Some(Role::Ground), Some(Role::Ink))),
            (key("world.water")?, style(Some(Role::Sea), Some(Role::Ink))),
            (key("world.terrain")?, style(Some(Role::Shade), Some(Role::Ink))),
            (key("world.places")?, style(Some(Role::Paper), Some(Role::Ink))),
        ]
        .into(),
    };
    let paper = PaperPreset {
        id: item(PAPER)?,
        name: "Slate".into(),
        recipe_version: PAPER_RECIPE,
        params: PaperParams {
            age: 0.2,
            edge_jaggedness: 0.4,
            edge_wear: 0.3,
            stains: 0.0,
            foxing: 0.0,
            folds: Folds { cols: 1, rows: 0 },
            burn: 0.0,
            tint: 0.1,
            grain: 0.6,
        },
        roll: None,
    };
    let mut files =
        vec![("pack.toml".to_owned(), toml(&manifest)?), (format!("looks/{LOOK}.toml"), toml(&look)?), (format!("papers/{PAPER}.toml"), toml(&paper)?)];
    for palette in &palettes {
        files.push((format!("palettes/{}.toml", palette.id), toml(palette)?));
    }
    for symbol in drawings(version)? {
        files.push((format!("symbols/{}.toml", symbol.id()), toml(&symbol)?));
    }
    if version > 1 {
        files.push((format!("borders/{BORDER_ID}.toml"), BORDER.to_owned()));
        files.push((format!("borders/{LINED_ID}.toml"), LINED.to_owned()));
    }
    if !history.earlier.is_empty() {
        files.push((HISTORY_PATH.to_owned(), toml(history)?));
    }
    Ok(files)
}

fn toml(value: &impl serde::Serialize) -> Result<String, String> {
    ::toml::to_string(value).map_err(text)
}

/// The pack file of version `version`, 1 or 2, and the pack in it.
pub fn file(version: u32) -> Result<(Vec<u8>, Pack), String> {
    let mut history = History::default();
    if version > 1 {
        let (_, one) = file(1)?;
        let mut same: Vec<ItemId> = one.symbols().map(|s| s.id().clone()).filter(|id| id.as_str() != REDRAWN).collect();
        same.sort_unstable();
        let in_place_of = vec![ItemId::new(REDRAWN).map_err(text)?];
        history.earlier.push(Earlier { version: 1, content_hash: one.content_hash(), same, in_place_of });
    }
    let files = files(version, &history)?;
    let given: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (path.as_str(), text.as_bytes())).collect();
    fmpack::write(&given, &PackLimits::default()).map_err(text)
}
