//! `sheet`: a theme's candidates laid out for review, as a display list `render` draws to SVG and
//! PNG (R4 plan §3.1).
//!
//! **Layout.** One numbered cell per candidate, row by row, [`COLUMNS`] to a row, every cell the
//! size of the largest. A cell holds the symbol at 4× its map size, then at map size (its box
//! [`pack::SymbolInfo::default_size`](fantasymapcraft_pack::SymbolInfo) wide), on the sheet's
//! ground, with the cell's number above them in segment digits. Over each drawing: the box (grey
//! outline), the footprint (blue outline) and the anchor (a red diamond). The PNG is drawn at
//! [`PX_PER_MU`] pixels per map unit, or fewer when a side would be over 16,384 pixels (the SVG,
//! which is what a receipt names, is the same either way).
//!
//! **On the map** (R4 plan §4.1, P2: art judged as it sits on a map). Below the cells, one band
//! per slot (in the order the cells first show it): a stretch of land, painted as the look's
//! `ground` and edged in ink, on the paper. On it, the slot's candidates at map size and without
//! overlays: first each once, side by side with their anchors on one line and their cell numbers
//! under them (wrapping to more lines when they don't fit), then all of them in a staggered
//! cluster of two rows, the back row drawn first and spaced at three quarters of the widest
//! footprint, so a reviewer sees how siblings read, join and overlap as they would on a map.
//!
//! **Beside** (R4 W2: places judged beside the terrain they stand among). When the theme names
//! symbols to stand its candidates beside ([`Theme::beside`], a theme file's `[symbols] beside`),
//! one more band follows the slots' bands: every candidate once, in cell order, each after one of
//! those symbols in turn, side by side on one stretch of land with their anchors on one line, the
//! candidates' numbers under them. Those symbols are drawn as `gen` draws them, so they are the
//! approved ones while their generators keep their versions. A theme that names none (every
//! theme but Parchment) gets no such band, and its sheet is as before.
//!
//! **The vignette** (R4 B2). A Battle theme that gives a `[symbols.vignette]` (with its room
//! presets) gets one more band at the bottom: a room drawn with the presets, its openings in its
//! walls and props on its floor, each a slot of the theme at a seed, at 4× map size
//! ([`crate::vignette`]). Every other theme's sheet is as before.
//!
//! **Paint.** A theme file's sheet paints each role in its colour palette ([`build_painted`], the
//! colours the look's palette stores); the built-in themes' sheets paint from a fixed table
//! ([`paint`]). A role the palette or table lacks draws mid grey, so it still shows. A Battle
//! look has no paper or land: its cells stand on the `floor`, and its bands, cut into the
//! `surround`, are flagstones (`floor`) and timber (`planks`) by turns, under the look's quiet
//! `grid`, a line every cell (props are placed by cells, 05-themes §4.3), and its cluster spaces
//! the props apart, since props stand side by side rather than overlapping as terrain does. A City
//! look has no paper either: its cells stand on the open `ground` and its bands are paved
//! `street` edged in ink (a kerb), its cluster spaced apart as the props' are.
//!
//! **Not yet**: open line parts (a sheet refuses a candidate with one, rather than leaving it
//! out; no generator draws one yet). `accept` keeps a reviewed sheet in
//! `pipelines/approvals/sheets/`, named by its hash.
//!
//! Points are scaled to the sheet's grid with integer arithmetic, rounding half up, so a sheet's
//! bytes depend only on its candidates.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Geometry, Mode, PackLimits, Palette, Role, Symbol, read_symbol};

use crate::Error;
use crate::generators::{self, Theme};
use crate::out::Out;

/// Cells to a row.
pub const COLUMNS: i64 = 4;
/// The most candidates one sheet shows.
pub const MAX_CELLS: usize = 64;
/// The PNG's pixels per map unit (fewer on a sheet whose side would pass [`MAX_PX`]).
pub const PX_PER_MU: i64 = 32;
/// The longest side of a sheet's PNG, in pixels: the renderer's largest image.
const MAX_PX: i64 = 16384;

/// A cell's margin, in quanta.
const PAD: i64 = QUANTA_PER_MU;
/// The band above a cell's drawings that holds its number.
const LABEL: i64 = 2 * QUANTA_PER_MU;
/// A digit's height, width and stroke, and the gap between digits.
const DIGIT: [i64; 4] = [1024, 512, 128, 192];
/// The outlines' width.
const OUTLINE: i64 = 32;
/// Half the anchor diamond's diagonal.
const ANCHOR: i64 = 160;
/// The space between drawings on the map band.
const GAP: i64 = PAD / 2;
/// The coast's width on the map band.
const COAST: i64 = 48;
/// A Battle grid line's width.
const GRID: i64 = 32;

/// A candidate read for a sheet: where it came from (relative to the theme's folder) and its symbol.
#[derive(Clone, Debug)]
pub struct Entry {
    pub source: String,
    pub symbol: Symbol,
}

/// Where a cell's drawings went.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub number: u32,
    pub source: String,
    /// The whole cell.
    pub cell: GridRect,
    /// The symbol's box at 4× map size.
    pub large: GridRect,
    /// The symbol's box at map size.
    pub small: GridRect,
    /// The symbol's box at map size on its slot's land, beside its siblings (in its [`Strip`]).
    pub on_map: GridRect,
}

/// A slot's band below the cells: its candidates on land, beside one another and in a cluster
/// (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub slot: String,
    /// The whole band: paper around the land.
    pub band: GridRect,
    /// The land the candidates stand on.
    pub land: GridRect,
    /// The numbers of the cells whose candidates it shows, in order.
    pub numbers: Vec<u32>,
}

/// A sheet: its display list over its area, and its cells.
#[derive(Debug)]
pub struct Sheet {
    pub list: DisplayList,
    pub area: GridRect,
    pub cells: Vec<Cell>,
    /// One per slot, below the cells.
    pub strips: Vec<Strip>,
    /// The candidates beside the theme's chosen symbols (see the [module](self) docs), below the
    /// slots' bands; its `slot` is empty.
    pub beside: Option<Strip>,
    /// The band of a Battle theme's vignette (its `[symbols.vignette]`), below everything else.
    pub vignette: Option<GridRect>,
}

/// The colour the reference sheet paints `role` with.
pub fn paint(role: Role) -> Colour {
    match role {
        Role::Paper => Colour([0xef, 0xe3, 0xc6, 255]),
        Role::Ground => Colour([0xd8, 0xc4, 0x9a, 255]),
        Role::Shade => Colour([0xb0, 0x93, 0x63, 255]),
        Role::Ink => Colour([0x3b, 0x2f, 0x22, 255]),
        _ => Colour([0x80, 0x80, 0x80, 255]),
    }
}

const BOX: Colour = Colour([0x9a, 0x9a, 0x9a, 255]);
const FOOTPRINT: Colour = Colour([0x2f, 0x6f, 0xb0, 255]);
const MARK: Colour = Colour([0xc0, 0x39, 0x2b, 255]);

/// Reads every candidate under `dir` (a theme's `candidates` folder): slot folders in name
/// order, and in each the files in seed order, each read no further than `pack`'s byte limit for
/// a symbol and one byte. Refused if there are none, more than [`MAX_CELLS`], or one `pack`
/// refuses. Anything else under `dir` is left out; [`read_listed`] also names it.
pub fn read(dir: &Path) -> Result<Vec<Entry>, Error> {
    Ok(read_listed(dir)?.0)
}

/// [`read`], and what it left out under `dir`, each with why.
pub fn read_listed(dir: &Path) -> Result<(Vec<Entry>, Vec<String>), Error> {
    let listing = files(dir)?;
    if listing.files.is_empty() {
        return Err(Error::Sheet(format!("{}: no candidates; run `gen` first", dir.display())));
    }
    if listing.files.len() > MAX_CELLS {
        return Err(Error::Sheet(format!(
            "{}: {} candidates, more than a sheet's {MAX_CELLS}; run `gen` with fewer seeds",
            dir.display(),
            listing.files.len()
        )));
    }
    let limits = PackLimits::default();
    let entries = listing
        .files
        .into_iter()
        .map(|(source, path)| {
            let bytes = read_capped(&path, limits.max_symbol_bytes)?;
            let symbol = read_symbol(&bytes, &limits).map_err(|error| Error::Candidate { path: path.display().to_string(), error })?;
            Ok(Entry { source, symbol })
        })
        .collect::<Result<_, Error>>()?;
    Ok((entries, listing.skipped))
}

/// The first `max` bytes of the file at `path` and one more if there are more, so a caller
/// refusing a file past `max` never holds more than that.
pub(crate) fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let io = |e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(io)?.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(io)?;
    Ok(bytes)
}

/// The candidate files under a theme's `candidates` folder, and what is there but is not one.
pub(crate) struct Listing {
    /// Each with its source (its path below the folder, `/`-separated): slot folders in name
    /// order, and in each the files in seed order.
    pub files: Vec<(String, PathBuf)>,
    /// What else is there, each with why it is not a candidate.
    pub skipped: Vec<String>,
}

/// The [`Listing`] of `dir`: a candidate is a regular `.toml` file in a slot's folder; anything
/// else (a file beside the slot folders, another kind of file, a folder in a slot's folder) is
/// skipped and named.
pub(crate) fn files(dir: &Path) -> Result<Listing, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let listed = |dir: &Path| -> Result<Vec<PathBuf>, Error> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| io(dir, e))? {
            paths.push(entry.map_err(|e| io(dir, e))?.path());
        }
        paths.sort();
        Ok(paths)
    };
    let mut skipped = Vec::new();
    let mut slots = Vec::new();
    for p in listed(dir)? {
        if p.is_dir() {
            slots.push(p);
        } else {
            skipped.push(format!("{}: not in a slot's folder", relative(dir, &p)));
        }
    }
    let mut files = Vec::new();
    for slot in slots {
        let mut here: Vec<(String, u64, PathBuf)> = Vec::new();
        for p in listed(&slot)? {
            if !(p.is_file() && p.extension().is_some_and(|x| x == "toml")) {
                skipped.push(format!("{}: not a .toml file", relative(dir, &p)));
                continue;
            }
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let (head, seed) = stem.rsplit_once('.').map_or((stem.clone(), 0), |(h, s)| (h.to_owned(), s.parse().unwrap_or(0)));
            here.push((head, seed, p));
        }
        here.sort();
        files.extend(here.into_iter().map(|(_, _, p)| (relative(dir, &p), p)));
    }
    Ok(Listing { files, skipped })
}

/// `path` below `dir`, its components joined by `/` on every system, so `sheet.toml` reads the
/// same wherever it was written.
fn relative(dir: &Path, path: &Path) -> String {
    let rest = path.strip_prefix(dir).unwrap_or(path);
    rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The sheet of `entries` (see the [module](self) docs), painted from the fixed table. Refused
/// when there are none or more than [`MAX_CELLS`], or a symbol has an open line part.
pub fn build(entries: &[Entry]) -> Result<Sheet, Error> {
    build_painted(entries, None)
}

/// [`build`], each role painted in `palette`'s colour when it gives one (a pattern or a role it
/// lacks: the fixed table's).
pub fn build_painted(entries: &[Entry], palette: Option<&Palette>) -> Result<Sheet, Error> {
    build_with(entries, palette, &[], None)
}

/// The sheet of `theme`'s candidates `entries`, as `sheet THEME` draws it and `accept` compares
/// it: painted in the theme's palette, with the band beside its chosen symbols when it names
/// any (see the [module](self) docs).
pub fn build_for(theme: &Theme, entries: &[Entry]) -> Result<Sheet, Error> {
    let mut beside = Vec::with_capacity(theme.beside.len());
    for (slot, seed) in &theme.beside {
        for c in generators::generate(theme, Some(slot), &[fantasymapcraft_base::Seed(*seed)])? {
            beside.push(Entry { source: format!("{}/{}", c.slot, c.file_name()), symbol: c.symbol });
        }
    }
    let room = match (&theme.vignette, &theme.presets) {
        (Some(v), Some(p)) => Some((theme, v, p)),
        _ => None,
    };
    build_with(entries, theme.palette.as_ref(), &beside, room)
}

/// A theme's vignette and the presets it is drawn with (see [`crate::vignette`]).
type Room<'a> = (&'a Theme, &'a generators::prop::room::Vignette, &'a generators::prop::room::Presets);

fn build_with(entries: &[Entry], palette: Option<&Palette>, beside: &[Entry], room: Option<Room<'_>>) -> Result<Sheet, Error> {
    let paint = |role: Role| match palette.and_then(|p| p.paint(role)) {
        Some(fantasymapcraft_pack::Paint::Colour(c)) => *c,
        _ => paint(role),
    };
    if entries.is_empty() || entries.len() > MAX_CELLS {
        return Err(Error::Sheet(format!("a sheet shows 1 to {MAX_CELLS} candidates, not {}", entries.len())));
    }
    // The largest drawings set every cell's size.
    let (mut large_w, mut large_h) = (0i64, 0i64);
    for e in entries {
        let (w, h) = drawn(&e.symbol, 4);
        large_w = large_w.max(w);
        large_h = large_h.max(h);
    }
    let cell_w = PAD + large_w + PAD + large_w / 4 + PAD;
    let cell_h = LABEL + large_h + PAD;
    let count = i64::try_from(entries.len()).unwrap_or(i64::MAX);
    let rows = (count + COLUMNS - 1) / COLUMNS;
    let width = COLUMNS.min(count) * cell_w;
    let battle = palette.is_some_and(|p| p.mode == Mode::Battle);
    let city = palette.is_some_and(|p| p.mode == Mode::City);
    let mut map = map_layout(entries, width, rows * cell_h, battle || city);
    let together = (!beside.is_empty()).then(|| beside_layout(entries, beside, width, map.bottom));
    let bottom = together.as_ref().map_or(map.bottom, |t| t.strip.band.max().y);
    // A Battle theme's vignette, below everything else.
    let vignette = match room {
        Some((theme, v, presets)) if battle => Some(crate::vignette::draw(theme, v, presets, &paint, width, bottom)?),
        _ => None,
    };
    let bottom = vignette.as_ref().map_or(bottom, |v| v.band.max().y);
    let width = vignette.as_ref().map_or(width, |v| width.max(v.band.max().x));
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(width, bottom));

    // A Battle look has no paper: its sheet stands the drawings on the floor, and each slot's band
    // on flagstones or timber (by turns) cut into the surround, under the quiet grid.
    let under = if battle {
        Role::Floor
    } else if city {
        Role::Ground
    } else {
        Role::Paper
    };
    let mut items = vec![fill(rect(area.min(), area.max())?, paint(under))];
    let mut cells = Vec::with_capacity(entries.len());
    for (i, (entry, number)) in entries.iter().zip(1u32..).enumerate() {
        let i = i64::try_from(i).unwrap_or(i64::MAX);
        let origin = GridPoint::new((i % COLUMNS) * cell_w, (i / COLUMNS) * cell_h);
        let cell = GridRect::new(origin, GridPoint::new(origin.x + cell_w, origin.y + cell_h));
        let label = GridPoint::new(origin.x + PAD, origin.y + (LABEL - DIGIT[0]) / 2);
        if let Some(digits) = digits(number, label)? {
            items.push(fill(digits, paint(Role::Ink)));
        }
        let large_at = GridPoint::new(origin.x + PAD, origin.y + LABEL);
        let large = draw(&entry.symbol, 4, large_at, &paint, &mut items).map_err(|e| in_cell(e, number, &entry.source))?;
        let small_at = GridPoint::new(large_at.x + large_w + PAD, large_at.y);
        let small = draw(&entry.symbol, 1, small_at, &paint, &mut items).map_err(|e| in_cell(e, number, &entry.source))?;
        let on_map = map.on_map.get(usize::try_from(i).unwrap_or(usize::MAX)).copied().unwrap_or(small);
        cells.push(Cell { number, source: entry.source.clone(), cell, large, small, on_map });
    }
    // The band beside the chosen symbols: its land with the slots' bands, its drawings after
    // theirs (each the candidate's or a chosen symbol's).
    let mut lands: Vec<&Strip> = map.strips.iter().collect();
    lands.extend(together.as_ref().map(|t| &t.strip));
    let mut beside_drawn = Vec::new();
    if let Some(t) = &together {
        map.labels.extend(t.labels.iter().copied());
        beside_drawn.extend(t.drawn.iter().copied());
    }
    for (k, strip) in lands.into_iter().enumerate() {
        let land = rect(strip.land.min(), strip.land.max())?;
        if battle {
            items.push(fill(rect(strip.band.min(), strip.band.max())?, paint(Role::Surround)));
            items.push(fill(land.clone(), paint(if k % 2 == 0 { Role::Floor } else { Role::Planks })));
            items.extend(grid(strip.land, paint(Role::Grid))?);
        } else {
            items.push(fill(land.clone(), paint(if city { Role::Street } else { Role::Ground })));
        }
        items.push(outline(land, COAST, paint(Role::Ink)));
    }
    for &(i, at) in &map.drawn {
        if let Some(entry) = entries.get(i) {
            let (w, _) = drawn(&entry.symbol, 1);
            let number = u32::try_from(i + 1).unwrap_or(u32::MAX);
            draw_parts(&entry.symbol, w, at, &paint, &mut items).map_err(|e| in_cell(e, number, &entry.source))?;
        }
    }
    for (which, at) in beside_drawn {
        let (entry, number) = match which {
            Ok(i) => (entries.get(i), u32::try_from(i + 1).unwrap_or(u32::MAX)),
            Err(k) => (beside.get(k), 0),
        };
        if let Some(entry) = entry {
            let (w, _) = drawn(&entry.symbol, 1);
            draw_parts(&entry.symbol, w, at, &paint, &mut items).map_err(|e| in_cell(e, number, &entry.source))?;
        }
    }
    for &(number, at) in &map.labels {
        if let Some(digits) = digits(number, at)? {
            items.push(fill(digits, paint(Role::Ink)));
        }
    }
    let vignette = vignette.map(|v| {
        items.extend(v.items);
        v.band
    });
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    Ok(Sheet { list, area, cells, strips: map.strips, beside: together.map(|t| t.strip), vignette })
}

/// Where the map band's drawings go: the strips, each candidate's place in its strip's row
/// (by entry), every drawing in drawing order (entry, its box's corner at map size), the
/// numbers under the rows, and the band's bottom.
struct MapLayout {
    strips: Vec<Strip>,
    on_map: Vec<GridRect>,
    drawn: Vec<(usize, GridPoint)>,
    labels: Vec<(u32, GridPoint)>,
    bottom: i64,
}

/// A candidate's measures at map size: its box's width and height, its anchor in the box, and
/// its footprint's width.
struct Measure {
    w: i64,
    h: i64,
    anchor: GridPoint,
    foot_w: i64,
}

fn measure(symbol: &Symbol) -> Measure {
    let (w, h) = drawn(symbol, 1);
    let den = symbol.size().x;
    let a = symbol.anchor();
    let foot = symbol.footprint().outer().bounds();
    Measure { w, h, anchor: GridPoint::new(scale(a.x, w, den), scale(a.y, w, den)), foot_w: scale(foot.max().x - foot.min().x, w, den) }
}

/// The map band below the cells, `width` across from `top` down (see the [module](self) docs).
/// With `apart` (props, which stand side by side rather than overlap as terrain does), the
/// cluster's drawings are spaced by the widest and tallest so none lies over another.
fn map_layout(entries: &[Entry], width: i64, top: i64, apart: bool) -> MapLayout {
    let measures: Vec<Measure> = entries.iter().map(|e| measure(&e.symbol)).collect();
    let mut slots: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let slot = e.symbol.slot().as_str();
        match slots.iter_mut().find(|(s, _)| s == slot) {
            Some((_, members)) => members.push(i),
            None => slots.push((slot.to_owned(), vec![i])),
        }
    }
    let number = |i: usize| u32::try_from(i + 1).unwrap_or(u32::MAX);
    // A number's width in segment digits: each drawing takes at least its number's width, so
    // numbers under narrow symbols never run together.
    let label_w = |i: usize| i64::try_from(number(i).to_string().len()).unwrap_or(1) * (DIGIT[1] + DIGIT[3]) - DIGIT[3];
    let mut layout = MapLayout {
        strips: Vec::new(),
        on_map: vec![GridRect::new(GridPoint::default(), GridPoint::default()); entries.len()],
        drawn: Vec::new(),
        labels: Vec::new(),
        bottom: top,
    };
    let (left, right) = (2 * PAD, width - 2 * PAD);
    let mut y = top;
    for (slot, members) in slots {
        let m = |i: usize| measures.get(i);
        let up = |row: &[usize]| row.iter().filter_map(|&i| m(i)).map(|m| m.anchor.y).max().unwrap_or(0);
        let down = |row: &[usize]| row.iter().filter_map(|&i| m(i)).map(|m| m.h - m.anchor.y).max().unwrap_or(0);
        let band_top = y;
        let mut cursor = y + 2 * PAD;
        // Each once, side by side, anchors on one line, wrapping.
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut x = left;
        for &i in &members {
            let w = m(i).map_or(0, |m| m.w).max(label_w(i));
            if rows.last().is_some_and(|r| !r.is_empty()) && x + w > right {
                rows.push(Vec::new());
                x = left;
            }
            if let Some(row) = rows.last_mut() {
                row.push(i);
            }
            x += w + GAP;
        }
        for row in &rows {
            let baseline = cursor + up(row);
            let mut x = left;
            for &i in row {
                let Some(me) = m(i) else { continue };
                let room = me.w.max(label_w(i));
                let at = GridPoint::new(x + (room - me.w) / 2, baseline - me.anchor.y);
                if let Some(slot) = layout.on_map.get_mut(i) {
                    *slot = GridRect::new(at, GridPoint::new(at.x + me.w, at.y + me.h));
                }
                layout.drawn.push((i, at));
                layout.labels.push((number(i), GridPoint::new(x + (room - label_w(i)) / 2, baseline + down(row) + GAP / 2)));
                x += room + GAP;
            }
            cursor = baseline + down(row) + GAP / 2 + DIGIT[0] + GAP;
        }
        // All of them in a staggered cluster of two rows, back row first.
        let (up_all, down_all) = (up(&members), down(&members));
        let left_reach = members.iter().filter_map(|&i| m(i)).map(|m| m.anchor.x).max().unwrap_or(0);
        let right_reach = members.iter().filter_map(|&i| m(i)).map(|m| m.w - m.anchor.x).max().unwrap_or(0);
        let widest = members.iter().filter_map(|&i| m(i)).map(|m| m.w).max().unwrap_or(0);
        let foot = members.iter().filter_map(|&i| m(i)).map(|m| m.foot_w).max().unwrap_or(0);
        let (pitch_x, pitch_y) =
            if apart { (widest + GAP, up_all + down_all + GAP) } else { ((foot * 3 / 4).max(widest / 4).max(1), ((up_all + down_all) / 2).max(1)) };
        let fit = ((right - left - left_reach - right_reach - pitch_x / 2) / pitch_x + 1).max(1);
        let n = members.len();
        let cols = usize::try_from(fit).unwrap_or(1).min(n.max(1));
        for r in 0..2usize {
            for c in 0..cols {
                let Some(&i) = members.get((2 * c + r) % n.max(1)) else { continue };
                let Some(me) = m(i) else { continue };
                let (ci, ri) = (i64::try_from(c).unwrap_or(0), i64::try_from(r).unwrap_or(0));
                let anchor = GridPoint::new(left + left_reach + ci * pitch_x + ri * pitch_x / 2, cursor + up_all + ri * pitch_y);
                layout.drawn.push((i, GridPoint::new(anchor.x - me.anchor.x, anchor.y - me.anchor.y)));
            }
        }
        cursor += up_all + pitch_y + down_all;
        let land = GridRect::new(GridPoint::new(PAD, band_top + PAD), GridPoint::new(width - PAD, cursor + PAD));
        y = land.max().y + PAD;
        let band = GridRect::new(GridPoint::new(0, band_top), GridPoint::new(width, y));
        layout.strips.push(Strip { slot, band, land, numbers: members.iter().map(|&i| number(i)).collect() });
    }
    layout.bottom = y;
    layout
}

/// The band beside the chosen symbols: its strip, its drawings in order (`Ok` a candidate by
/// entry, `Err` a chosen symbol by its place in `beside`, with its box's corner at map size) and
/// the candidates' numbers.
struct Together {
    strip: Strip,
    drawn: Vec<(Result<usize, usize>, GridPoint)>,
    labels: Vec<(u32, GridPoint)>,
}

/// The band beside the chosen symbols, `width` across from `top` down (see the [module](self)
/// docs): `beside` is not empty.
fn beside_layout(entries: &[Entry], beside: &[Entry], width: i64, top: i64) -> Together {
    let number = |i: usize| u32::try_from(i + 1).unwrap_or(u32::MAX);
    let label_w = |i: usize| i64::try_from(number(i).to_string().len()).unwrap_or(1) * (DIGIT[1] + DIGIT[3]) - DIGIT[3];
    // Each candidate after a chosen symbol, the chosen ones in turn.
    let mut order: Vec<(Result<usize, usize>, Measure)> = Vec::with_capacity(2 * entries.len());
    for (i, e) in entries.iter().enumerate() {
        if let Some(b) = beside.get(i % beside.len().max(1)) {
            order.push((Err(i % beside.len().max(1)), measure(&b.symbol)));
        }
        order.push((Ok(i), measure(&e.symbol)));
    }
    let room = |(which, m): &(Result<usize, usize>, Measure)| match which {
        Ok(i) => m.w.max(label_w(*i)),
        Err(_) => m.w,
    };
    let (left, right) = (2 * PAD, width - 2 * PAD);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = left;
    for (k, item) in order.iter().enumerate() {
        // A chosen symbol starts a row only with its candidate after it.
        let w = room(item) + if item.0.is_err() { order.get(k + 1).map_or(0, |next| GAP + room(next)) } else { 0 };
        if rows.last().is_some_and(|r| !r.is_empty()) && x + w > right && (item.0.is_err() || rows.last().is_some_and(|r| r.len() > 1)) {
            rows.push(Vec::new());
            x = left;
        }
        if let Some(row) = rows.last_mut() {
            row.push(k);
        }
        x += room(item) + GAP;
    }
    let mut together = Together {
        strip: Strip {
            slot: String::new(),
            band: GridRect::new(GridPoint::default(), GridPoint::default()),
            land: GridRect::new(GridPoint::default(), GridPoint::default()),
            numbers: Vec::new(),
        },
        drawn: Vec::new(),
        labels: Vec::new(),
    };
    let mut cursor = top + 2 * PAD;
    for row in &rows {
        let up = row.iter().filter_map(|&k| order.get(k)).map(|(_, m)| m.anchor.y).max().unwrap_or(0);
        let down = row.iter().filter_map(|&k| order.get(k)).map(|(_, m)| m.h - m.anchor.y).max().unwrap_or(0);
        let baseline = cursor + up;
        let mut x = left;
        for &k in row {
            let Some(item) = order.get(k) else { continue };
            let (which, me) = (item.0, &item.1);
            let space = room(item);
            together.drawn.push((which, GridPoint::new(x + (space - me.w) / 2, baseline - me.anchor.y)));
            if let Ok(i) = which {
                together.labels.push((number(i), GridPoint::new(x + (space - label_w(i)) / 2, baseline + down + GAP / 2)));
                together.strip.numbers.push(number(i));
            }
            x += space + GAP;
        }
        cursor = baseline + down + GAP / 2 + DIGIT[0] + GAP;
    }
    together.strip.land = GridRect::new(GridPoint::new(PAD, top + PAD), GridPoint::new(width - PAD, cursor + PAD));
    together.strip.band = GridRect::new(GridPoint::new(0, top), GridPoint::new(width, cursor + 2 * PAD));
    together
}

fn in_cell(e: Error, number: u32, source: &str) -> Error {
    match e {
        Error::Sheet(text) => Error::Sheet(format!("cell {number} ({source}): {text}")),
        other => other,
    }
}

/// The width and height `symbol`'s box is drawn at, `times` its map size.
fn drawn(symbol: &Symbol, times: i64) -> (i64, i64) {
    let size = symbol.size();
    let w = symbol.info().default_size * times;
    (w, scale(size.y, w, size.x))
}

/// `v · num / den`, rounded half up, in exact integer arithmetic (`v`, `num` ≥ 0, `den` > 0).
fn scale(v: i64, num: i64, den: i64) -> i64 {
    let (v, num, den) = (i128::from(v), i128::from(num), i128::from(den.max(1)));
    i64::try_from((2 * v * num + den) / (2 * den)).unwrap_or(i64::MAX)
}

/// Draws `symbol` at `times` its map size with its box's corner at `at`, then its overlays;
/// returns where its box went.
fn draw(symbol: &Symbol, times: i64, at: GridPoint, paint: &dyn Fn(Role) -> Colour, items: &mut Vec<Item>) -> Result<GridRect, Error> {
    let (w, h) = drawn(symbol, times);
    let den = symbol.size().x;
    let place = |p: GridPoint| GridPoint::new(at.x + scale(p.x, w, den), at.y + scale(p.y, w, den));
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    draw_parts(symbol, w, at, paint, items)?;
    let boxed = GridRect::new(at, GridPoint::new(at.x + w, at.y + h));
    items.push(outline(rect(boxed.min(), boxed.max())?, OUTLINE, BOX));
    let footprint: Vec<Vec<GridPoint>> = symbol.footprint().rings().map(|r| r.points().iter().copied().map(place).collect()).collect();
    let footprint = MultiPolygon::from_loops(&footprint, &limits, &budget).map_err(|e| Error::Draw(e.to_string()))?;
    if !footprint.is_empty() {
        items.push(outline(footprint, OUTLINE, FOOTPRINT));
    }
    let a = place(symbol.anchor());
    let diamond = [GridPoint::new(a.x, a.y - ANCHOR), GridPoint::new(a.x - ANCHOR, a.y), GridPoint::new(a.x, a.y + ANCHOR), GridPoint::new(a.x + ANCHOR, a.y)];
    items.push(fill(MultiPolygon::from_loops(&[diamond], &limits, &budget).map_err(|e| Error::Draw(e.to_string()))?, MARK));
    Ok(boxed)
}

/// Draws `symbol`'s parts, its box `w` wide with its corner at `at`, each in its role's paint.
fn draw_parts(symbol: &Symbol, w: i64, at: GridPoint, paint: &dyn Fn(Role) -> Colour, items: &mut Vec<Item>) -> Result<(), Error> {
    let den = symbol.size().x;
    let place = |p: GridPoint| GridPoint::new(at.x + scale(p.x, w, den), at.y + scale(p.y, w, den));
    let limits = Limits::default();
    let budget = BooleanBudget::default();
    for part in symbol.parts() {
        let colour = paint(part.role);
        match &part.geometry {
            Geometry::Fill(region) => {
                let loops: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().copied().map(place).collect()).collect();
                let region = MultiPolygon::from_loops(&loops, &limits, &budget).map_err(|e| Error::Draw(e.to_string()))?;
                // A part smaller than a quantum at this size draws nothing, as on a map.
                if !region.is_empty() {
                    items.push(fill(region, colour));
                }
            }
            Geometry::Line(line) if line.closed() => {
                let width = scale(96, w, den).max(1);
                if let Ok(ring) = Ring::new(line.points().iter().copied().map(place), &limits) {
                    items.push(outline(MultiPolygon::new([Polygon::new(ring, [])]), width, colour));
                }
            }
            Geometry::Line(_) => return Err(Error::Sheet("an open line part; sheets do not draw open lines yet".into())),
        }
    }
    Ok(())
}

/// A Battle map's grid over `land`: a line every cell (one map unit at map size), [`GRID`] wide.
fn grid(land: GridRect, colour: Colour) -> Result<Vec<Item>, Error> {
    let (lo, hi) = (land.min(), land.max());
    let mut lines = Vec::new();
    let mut x = lo.x + QUANTA_PER_MU;
    while x < hi.x {
        lines.push(fill(rect(GridPoint::new(x - GRID / 2, lo.y), GridPoint::new(x + GRID / 2, hi.y))?, colour));
        x += QUANTA_PER_MU;
    }
    let mut y = lo.y + QUANTA_PER_MU;
    while y < hi.y {
        lines.push(fill(rect(GridPoint::new(lo.x, y - GRID / 2), GridPoint::new(hi.x, y + GRID / 2))?, colour));
        y += QUANTA_PER_MU;
    }
    Ok(lines)
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn outline(region: MultiPolygon, width: i64, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(colour) }
}

/// The rectangle from `a` to `b`, as a region.
fn rect(a: GridPoint, b: GridPoint) -> Result<MultiPolygon, Error> {
    let ring = Ring::new(rect_loop(a, b), &Limits::default()).map_err(|e| Error::Draw(e.to_string()))?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// The rectangle from `a` to `b` as a loop, always turning the same way.
fn rect_loop(a: GridPoint, b: GridPoint) -> [GridPoint; 4] {
    [a, GridPoint::new(a.x, b.y), b, GridPoint::new(b.x, a.y)]
}

/// The segments each digit lights: a (top), b (top right), c (bottom right), d (bottom),
/// e (bottom left), f (top left), g (middle).
const SEGMENTS: [&str; 10] = ["abcdef", "bc", "abdeg", "abcdg", "bcfg", "acdfg", "acdefg", "abc", "abcdefg", "abcdfg"];

/// `number` in segment digits with its top left at `at`, or `None` for no digits.
fn digits(number: u32, at: GridPoint) -> Result<Option<MultiPolygon>, Error> {
    let [height, width, stroke, gap] = DIGIT;
    let mut loops = Vec::new();
    for (k, ch) in (0i64..).zip(number.to_string().chars()) {
        let lit = ch.to_digit(10).and_then(|d| SEGMENTS.get(usize::try_from(d).ok()?)).copied().unwrap_or_default();
        let (x0, y0) = (at.x + k * (width + gap), at.y);
        let (x1, ym, y1) = (x0 + width, y0 + height / 2, y0 + height);
        for s in lit.chars() {
            let (a, b) = match s {
                'a' => ((x0, y0), (x1, y0 + stroke)),
                'b' => ((x1 - stroke, y0), (x1, ym + stroke / 2)),
                'c' => ((x1 - stroke, ym - stroke / 2), (x1, y1)),
                'd' => ((x0, y1 - stroke), (x1, y1)),
                'e' => ((x0, ym - stroke / 2), (x0 + stroke, y1)),
                'f' => ((x0, y0), (x0 + stroke, ym + stroke / 2)),
                _ => ((x0, ym - stroke / 2), (x1, ym + stroke / 2)),
            };
            loops.push(rect_loop(GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1)));
        }
    }
    let region = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).map_err(|e| Error::Draw(e.to_string()))?;
    Ok((!region.is_empty()).then_some(region))
}

/// The sheet's files, written into `<out>/<theme>/`: `sheet.svg`, `sheet.png` and `sheet.toml`
/// (which candidate each numbered cell shows), each through `out`'s checks. Returns their paths.
pub fn write(sheet: &Sheet, theme: &str, out: &Out) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let dir = out.dir(&out.path().join(theme))?;
    let cancel = CancelToken::new();
    let svg = svg(sheet)?;
    let (w, h) = (sheet.area.max().x - sheet.area.min().x, sheet.area.max().y - sheet.area.min().y);
    // At [`PX_PER_MU`], or less when a side would pass the renderer's largest image.
    let longest = w.max(h).max(1);
    let (num, den) = if scale(longest, PX_PER_MU, QUANTA_PER_MU) > MAX_PX { (MAX_PX, longest) } else { (PX_PER_MU, QUANTA_PER_MU) };
    let px = |q: i64| u32::try_from(scale(q, num, den).max(1)).unwrap_or(u32::MAX);
    let target = Target::raster(sheet.area, px(w), px(h))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&sheet.list, target, &mut png, &cancel, &NoProgress)?;
    let index = index(sheet, theme)?;
    let mut written = Vec::new();
    for (name, bytes) in [("sheet.svg", svg), ("sheet.png", png.0), ("sheet.toml", index.into_bytes())] {
        let path = out.file(&dir.join(name))?;
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        written.push(path);
    }
    Ok(written)
}

/// The sheet as SVG, the bytes `write` puts in `sheet.svg` (what `accept` compares a reviewed
/// sheet with).
pub fn svg(sheet: &Sheet) -> Result<Vec<u8>, Error> {
    Ok(fantasymapcraft_render::svg::to_bytes(&sheet.list, sheet.area, &CancelToken::new(), &NoProgress)?)
}

/// `sheet.toml`: the theme, then each cell's number and candidate (its path below the theme's
/// `candidates` folder, `/`-separated), then each map band's slot and the cells it shows.
pub fn index(sheet: &Sheet, theme: &str) -> Result<String, Error> {
    let mut table = toml::Table::new();
    table.insert("theme".into(), toml::Value::String(theme.to_owned()));
    let cells = sheet
        .cells
        .iter()
        .map(|c| {
            let mut t = toml::Table::new();
            t.insert("number".into(), toml::Value::Integer(i64::from(c.number)));
            t.insert("candidate".into(), toml::Value::String(c.source.clone()));
            toml::Value::Table(t)
        })
        .collect();
    table.insert("cell".into(), toml::Value::Array(cells));
    let strips = sheet
        .strips
        .iter()
        .map(|s| {
            let mut t = toml::Table::new();
            t.insert("slot".into(), toml::Value::String(s.slot.clone()));
            t.insert("cells".into(), toml::Value::Array(s.numbers.iter().map(|&n| toml::Value::Integer(i64::from(n))).collect()));
            toml::Value::Table(t)
        })
        .collect();
    table.insert("map".into(), toml::Value::Array(strips));
    if let Some(b) = &sheet.beside {
        table.insert("beside".into(), toml::Value::Array(b.numbers.iter().map(|&n| toml::Value::Integer(i64::from(n))).collect()));
    }
    let body = toml::to_string(&table).map_err(|e| Error::Encode(format!("sheet.toml: {e}")))?;
    Ok(format!(
        "# Which candidate each numbered cell of sheet.svg and sheet.png shows, and which cells each map band below them shows (packtool sheet).\n{body}"
    ))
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
