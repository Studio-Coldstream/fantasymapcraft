//! `text`: the specimen sheet of `fantasymapcraft-text` (R5 TE1): names along gentle and tight
//! curves, a right-to-left curve that flips, a mixed-direction line, multi-line text, a halo over
//! busy art and the footprint box, drawn by `render` the way the app draws.
//!
//! **Layout.** Three cells to a row, [`CELL_W`] × [`CELL_H`] map units each, each with its caption
//! (set by `text` too) top left. Curves are drawn as thin dashed guides with a dot where they
//! start. What a layout reports is written under its caption and returned for the command to
//! print; clusters a [`LayoutWarning::TooTight`] names are drawn red. The faces are craft-fonts'
//! stand-ins (Source Serif 4, Noto Sans Hebrew, Arabic and Devanagari, OFL-1.1), compiled in by
//! craft-fonts' `embed` features; no font file is in this repository. The PNG is drawn at
//! [`PX_PER_MU`] pixels per map unit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Explain, Limits, Mu, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, disc};
use fantasymapcraft_lines::{DashPattern, LinesBudget, RouteStyle, route};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_text::{Align, Anchor, Face, FontSet, Layout, LayoutWarning, TextBudget, TextStyle, layout};

use crate::Error;
use crate::out::Out;

/// A cell's width and height, in map units.
pub const CELL_W: i64 = 240;
pub const CELL_H: i64 = 150;
/// The PNG's pixels per map unit.
pub const PX_PER_MU: i64 = 5;

const PAPER: Colour = Colour([0xf3, 0xe9, 0xd2, 255]);
const INK: Colour = Colour([0x2e, 0x24, 0x1a, 255]);
const CAPTION: Colour = Colour([0x55, 0x4a, 0x3c, 255]);
const NOTE: Colour = Colour([0x8a, 0x2b, 0x1f, 255]);
const TIGHT: Colour = Colour([0xc0, 0x39, 0x2b, 255]);
const GUIDE: Colour = Colour([0x9a, 0x8c, 0x78, 255]);
const HATCH: Colour = Colour([0x6b, 0x7f, 0x5a, 255]);
const FOOTPRINT: Colour = Colour([0x2f, 0x6d, 0xb5, 255]);
const SEA: Colour = Colour([0x9c, 0xc3, 0xd5, 255]);

/// The cells' captions, in order.
pub const CELLS: [&str; 6] =
    ["Gentle curves", "A curve too tight (reported)", "Drawn right to left (flipped)", "Mixed direction", "Several lines", "Halo, footprint, missing glyphs"];

/// The sheet: its display list over its area, each cell's caption and bounds, and every warning a
/// label reported (the cell's caption, the label, the warning in English).
#[derive(Debug)]
pub struct TextSheet {
    pub list: DisplayList,
    pub area: GridRect,
    pub cells: Vec<(String, GridRect)>,
    pub reports: Vec<(String, String, String)>,
}

fn draw(e: impl std::fmt::Display) -> Error {
    Error::Draw(e.to_string())
}

fn q(mu: f64) -> i64 {
    (mu * QUANTA_PER_MU as f64).round() as i64
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }
}

fn stroke(region: MultiPolygon, width: i64, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Stroke { width: Quanta(width) }, paint: Paint::Solid(colour) }
}

fn rect(r: GridRect) -> Result<MultiPolygon, Error> {
    let (a, b) = (r.min(), r.max());
    let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &Limits::default()).map_err(draw)?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// The stand-in faces: Latin first, then Hebrew, Arabic and Devanagari.
pub fn fonts() -> Result<FontSet, Error> {
    let face = |family: &str, style: &str| -> Result<Arc<Face>, Error> {
        let font = craft_fonts::LATIN_FONTS
            .iter()
            .chain(craft_fonts::FONTS)
            .find(|f| f.family == family && f.style == style)
            .ok_or_else(|| Error::Draw(format!("craft-fonts has no {family} {style}")))?;
        let bytes = craft_fonts::embedded(font).ok_or_else(|| Error::Draw(format!("{family} {style} is not compiled in")))?;
        Ok(Arc::new(Face::from_static(bytes, 0).map_err(draw)?))
    };
    FontSet::new(vec![
        face("Source Serif 4", "Regular")?,
        face("Noto Sans Hebrew", "Regular")?,
        face("Noto Sans Arabic", "Regular")?,
        face("Noto Sans Devanagari", "Regular")?,
    ])
    .map_err(draw)
}

/// A cell under construction: its origin, items and reports.
struct Cell<'a> {
    o: (f64, f64),
    caption: &'a str,
    fonts: &'a FontSet,
    items: &'a mut Vec<Item>,
    reports: &'a mut Vec<(String, String, String)>,
    notes: usize,
}

impl Cell<'_> {
    fn at(&self, x: f64, y: f64) -> GridPoint {
        GridPoint::new(q(self.o.0 + x), q(self.o.1 + y))
    }

    fn curve(&self, points: &[(f64, f64)]) -> Vec<GridPoint> {
        points.iter().map(|&(x, y)| self.at(x, y)).collect()
    }

    /// An arc round `(cx, cy)` of `radius` from turn `from` to `to` (y down), finely flattened.
    fn arc(&self, cx: f64, cy: f64, radius: f64, from: f64, to: f64) -> Vec<GridPoint> {
        (0..=240)
            .map(|i| {
                let (sin, cos) = canon_sin_cos(from + (to - from) * i as f64 / 240.0);
                self.at(cx + radius * cos, cy + radius * sin)
            })
            .collect()
    }

    /// The curve as a dashed guide with a dot where it starts.
    fn guide(&mut self, points: &[GridPoint]) -> Result<(), Error> {
        let style = RouteStyle { casing: Mu(0.0), fill: Mu(0.0), dash: Some(DashPattern { width: Mu(0.35), on: Mu(2.0), off: Mu(1.5) }) };
        for d in route(points, &style, &Limits::default(), &LinesBudget { max_steps: 4096, ..LinesBudget::default() }).map_err(draw)?.dashes {
            self.items.push(fill(d.region, GUIDE));
        }
        if let Some(&p) = points.first() {
            let dot = disc(p, Mu(1.6), Mu(0.05), 256, &Limits::default()).map_err(draw)?;
            self.items.push(fill(MultiPolygon::new([Polygon::new(dot, [])]), GUIDE));
        }
        Ok(())
    }

    /// Lays out `text` and draws it (tight clusters red), its halo first if it has one; what it
    /// reports is noted under the caption.
    fn label(&mut self, text: &str, style: TextStyle, anchor: Anchor<'_>, colour: Colour) -> Result<Layout, Error> {
        let l = layout(text, &style, self.fonts, &anchor, &Limits::default(), &TextBudget::default()).map_err(|e| Error::Draw(format!("{text:?}: {e}")))?;
        if let Some(halo) = &l.halo {
            self.items.push(fill(halo.clone(), PAPER));
        }
        let tight: Vec<std::ops::Range<usize>> = l
            .warnings
            .iter()
            .filter_map(|w| match w {
                LayoutWarning::TooTight { clusters, .. } => Some(clusters.clone()),
                _ => None,
            })
            .collect();
        for g in &l.glyphs {
            let c = if tight.iter().any(|r| r.contains(&g.cluster)) { TIGHT } else { colour };
            if !g.outline.is_empty() {
                self.items.push(fill(g.outline.clone(), c));
            }
        }
        for w in &l.warnings {
            let english = w.message().english();
            self.reports.push((self.caption.to_owned(), text.to_owned(), english));
            let note = match w {
                LayoutWarning::TooTight { clusters, .. } => format!("reported: too tight under letters {} to {}", clusters.start + 1, clusters.end),
                LayoutWarning::Flipped => format!("reported: “{}” flipped to read upright", text.replace('\n', " ")),
                LayoutWarning::MissingGlyphs { chars, .. } => {
                    format!("reported: no glyph for {}", chars.iter().map(|(_, c)| format!("U+{:04X}", u32::from(*c))).collect::<Vec<_>>().join(" "))
                }
                LayoutWarning::UnreadableGlyphs { .. } => "reported: unreadable outlines".to_owned(),
                LayoutWarning::Overflow { .. } => "reported: longer than its curve".to_owned(),
                _ => "reported".to_owned(),
            };
            self.note(&note)?;
        }
        Ok(l)
    }

    fn note(&mut self, text: &str) -> Result<(), Error> {
        let y = 16.0 + 6.0 * self.notes as f64;
        self.notes += 1;
        let style = TextStyle { size: Mu(4.2), align: Align::Start, ..TextStyle::default() };
        let l = layout(text, &style, self.fonts, &Anchor::Point(self.at(6.0, y)), &Limits::default(), &TextBudget::default()).map_err(draw)?;
        self.items.push(fill(l.ink, NOTE));
        Ok(())
    }
}

fn serif(size: f64) -> TextStyle {
    TextStyle { size: Mu(size), align: Align::Centre, ..TextStyle::default() }
}

/// The sheet (see the [module](self) docs).
pub fn build() -> Result<TextSheet, Error> {
    let fonts = fonts()?;
    let limits = Limits::default();
    let (cols, rows) = (3, 2);
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q((cols * CELL_W) as f64), q((rows * CELL_H) as f64)));
    let mut items = vec![fill(rect(area)?, PAPER)];
    let mut cells = Vec::new();
    let mut reports = Vec::new();
    for (i, caption) in CELLS.iter().enumerate() {
        let i = i as i64;
        let o = (((i % cols) * CELL_W) as f64, ((i / cols) * CELL_H) as f64);
        let bounds = GridRect::new(GridPoint::new(q(o.0), q(o.1)), GridPoint::new(q(o.0 + CELL_W as f64), q(o.1 + CELL_H as f64)));
        let frame = rect(GridRect::new(
            GridPoint::new(bounds.min().x + q(1.0), bounds.min().y + q(1.0)),
            GridPoint::new(bounds.max().x - q(1.0), bounds.max().y - q(1.0)),
        ))?;
        items.push(stroke(frame, 200, GUIDE));
        let mut cell = Cell { o, caption, fonts: &fonts, items: &mut items, reports: &mut reports, notes: 0 };
        let title = TextStyle { size: Mu(6.0), align: Align::Start, ..TextStyle::default() };
        let l = layout(caption, &title, &fonts, &Anchor::Point(cell.at(6.0, 8.0)), &limits, &TextBudget::default()).map_err(draw)?;
        cell.items.push(fill(l.ink, CAPTION));
        match i {
            0 => {
                let arch = cell.arc(80.0, 150.0, 90.0, 0.6, 0.9);
                cell.guide(&arch)?;
                cell.label("The Sundering Sea", serif(11.0), Anchor::Curve { points: &arch, offset: 0.25, flip: false }, INK)?;
                let river = cell.curve(&[(130.0, 120.0), (150.0, 108.0), (172.0, 112.0), (192.0, 126.0), (214.0, 124.0), (232.0, 110.0)]);
                let river = smooth(&river);
                cell.guide(&river)?;
                cell.label("Afon Glas", serif(8.0), Anchor::Curve { points: &river, offset: 0.3, flip: false }, INK)?;
                let bowl = cell.arc(185.0, -40.0, 120.0, 0.32, 0.18);
                cell.guide(&bowl)?;
                cell.label("नदी गंगा", serif(9.0), Anchor::Curve { points: &bowl, offset: 0.3, flip: false }, INK)?;
                let dune = cell.arc(60.0, 270.0, 140.0, 0.70, 0.80);
                cell.guide(&dune)?;
                cell.label("البحر الأحمر", serif(9.0), Anchor::Curve { points: &dune, offset: 0.3, flip: false }, INK)?;
            }
            1 => {
                let gentle = cell.arc(120.0, 190.0, 130.0, 0.64, 0.86);
                cell.guide(&gentle)?;
                cell.label("Wealdmoor Hills", serif(11.0), Anchor::Curve { points: &gentle, offset: 0.2, flip: false }, INK)?;
                // Two straight legs and a turn of 10 map units' radius between them.
                let mut hairpin = vec![cell.at(100.0, 142.0)];
                hairpin.extend(cell.arc(110.0, 108.0, 10.0, 0.5, 1.0));
                hairpin.push(cell.at(120.0, 142.0));
                cell.guide(&hairpin)?;
                cell.label("Hairpin Bend", serif(10.0), Anchor::Curve { points: &hairpin, offset: 0.2, flip: false }, INK)?;
            }
            2 => {
                // Both drawn from the right: the dot marks where each curve starts.
                let back = cell.arc(120.0, -30.0, 120.0, 0.1, 0.4);
                cell.guide(&back)?;
                cell.label("נהר הירדן", serif(12.0), Anchor::Curve { points: &back, offset: 0.25, flip: false }, INK)?;
                let lower = cell.curve(&[(215.0, 128.0), (160.0, 112.0), (100.0, 120.0), (40.0, 104.0)]);
                let lower = smooth(&lower);
                cell.guide(&lower)?;
                cell.label("Riverford", serif(11.0), Anchor::Curve { points: &lower, offset: 0.25, flip: false }, INK)?;
            }
            3 => {
                cell.label("Port שַׁעַר הַדָּגִים East", serif(12.0), Anchor::Point(cell.at(120.0, 42.0)), INK)?;
                cell.label("קריית ים 1204", serif(12.0), Anchor::Point(cell.at(120.0, 72.0)), INK)?;
                let arc = cell.arc(120.0, 330.0, 220.0, 0.66, 0.84);
                cell.guide(&arc)?;
                cell.label("Ash 12 עיר", serif(10.0), Anchor::Curve { points: &arc, offset: 0.2, flip: false }, INK)?;
            }
            4 => {
                cell.label("The Kingdom\nof Arandor\nest. 1204", serif(11.0), Anchor::Point(cell.at(62.0, 62.0)), INK)?;
                let s = TextStyle { align: Align::Start, leading: 1.1, ..serif(8.0) };
                cell.label("Saltmarsh\nFerry\nקריית ים", s, Anchor::Point(cell.at(160.0, 58.0)), INK)?;
                let arc = cell.arc(150.0, 330.0, 200.0, 0.70, 0.80);
                cell.guide(&arc)?;
                cell.label("The Old Road\nto the Coast", serif(8.0), Anchor::Curve { points: &arc, offset: 0.3, flip: false }, INK)?;
            }
            _ => {
                // Busy art under a haloed label: sea with hatching.
                let sea = rect(GridRect::new(cell.at(10.0, 40.0), cell.at(230.0, 140.0)))?;
                cell.items.push(fill(sea, SEA));
                for k in 0..44 {
                    let x = 10.0 + 5.0 * k as f64;
                    let line = [cell.at(x, 40.0), cell.at(x + 30.0_f64.min(230.0 - x), 40.0 + 30.0_f64.min(230.0 - x))];
                    let style = RouteStyle { casing: Mu(0.0), fill: Mu(0.6), dash: None };
                    if let Ok(r) = route(&line, &style, &limits, &LinesBudget::default()) {
                        cell.items.push(fill(r.fill, HATCH));
                    }
                }
                let s = TextStyle { halo: 0.12, tracking: 0.08, ..serif(14.0) };
                let l = cell.label("Gulf of Mirrors", s, Anchor::Point(cell.at(120.0, 72.0)), INK)?;
                cell.items.push(stroke(l.footprint.clone(), 150, FOOTPRINT));
                let missing = cell.label("Tamazgha ⵜⴰⵎ", TextStyle { halo: 0.12, ..serif(10.0) }, Anchor::Point(cell.at(120.0, 112.0)), INK)?;
                cell.items.push(stroke(missing.footprint.clone(), 150, FOOTPRINT));
            }
        }
        cells.push(((*caption).to_owned(), bounds));
    }
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    Ok(TextSheet { list, area, cells, reports })
}

/// `points` with each corner cut twice (Chaikin), so the guide reads as a curve.
fn smooth(points: &[GridPoint]) -> Vec<GridPoint> {
    let mut p: Vec<GridPoint> = points.to_vec();
    for _ in 0..4 {
        let mut next: Vec<GridPoint> = p.first().copied().into_iter().collect();
        for w in p.windows(2) {
            if let [a, b] = *w {
                next.push(GridPoint::new((3 * a.x + b.x) / 4, (3 * a.y + b.y) / 4));
                next.push(GridPoint::new((a.x + 3 * b.x) / 4, (a.y + 3 * b.y) / 4));
            }
        }
        next.extend(p.last().copied());
        p = next;
    }
    p
}

/// The sheet's files, `<out>/text/sheet.svg` and `sheet.png`, through `out`'s checks.
pub fn write(sheet: &TextSheet, out: &Out) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let dir = out.dir(&out.path().join("text"))?;
    let cancel = CancelToken::new();
    let svg = fantasymapcraft_render::svg::to_bytes(&sheet.list, sheet.area, &cancel, &NoProgress)?;
    let px = |quanta: i64| u32::try_from(quanta * PX_PER_MU / QUANTA_PER_MU).unwrap_or(u32::MAX);
    let size = sheet.area.max();
    let target = Target::raster(sheet.area, px(size.x - sheet.area.min().x), px(size.y - sheet.area.min().y))?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&sheet.list, target, &mut png, &cancel, &NoProgress)?;
    let mut written = Vec::new();
    for (name, bytes) in [("sheet.svg", svg), ("sheet.png", png.0)] {
        let path = out.file(&dir.join(name))?;
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        written.push(path);
    }
    Ok(written)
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
