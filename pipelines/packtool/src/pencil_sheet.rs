//! `pencil`: the Pencil theme's first anchor sheet (R4 pencil, D141; plan 09 §8): the note's
//! fourteen cells, each drawn once and painted by both looks side by side, **Graphite** on the
//! left and **Ink** on the right, at 4× and at map size, drawn by `render` the way the app draws.
//!
//! 1. line and tone specimens;
//! 2. lone mountains, seeds 1–6;
//! 3. a range of left, middle and right pieces with foothills at both ends;
//! 4. hills, single and in a staggered group;
//! 5. single trees, three broadleaves and three conifers;
//! 6. a forest mass with outliers and its mass shade;
//! 7. a small island;
//! 8. a river into a lake with reeds;
//! 9. a road, a trail and a border crossing open land, broken at a village;
//! 10. grass, marsh and dry-plain textures in a density gradient;
//! 11. settlements;
//! 12. castles, caves and ruins;
//! 13. compass roses;
//! 14. the vignette: a map's corner composing 2–13 with labels, a ruled border and a cartouche,
//!     at twice and at map size.
//!
//! **The looks** ([`looks`]): each paints a mark by its palette's paint for its role, the theme's
//! own palette for Graphite and `[looks.ink]` for Ink. A role painted with a pattern (Ink's
//! `shade`, stipple) is drawn as dots on one paper-anchored lattice, so overlapping bands do not
//! get denser (the note's §3). Construction (restated strokes, the guides under labels and through
//! a compass) is `forest_shade`, which Graphite paints a pale grey and Ink paints in its paper, so
//! Ink leaves it out (D142) while both draw the same marks.
//!
//! **Grain, on this sheet only.** Symbols carry no grain yet (the note's gap 1): renderers are to
//! mask a grain paint by the map's own tooth field (D22), a follow-up. Here the sheet writer gives
//! the Graphite look its grain itself: seeded tooth noise on a lattice anchored to the sheet (so
//! the grain lines up across neighbouring strokes, as a paper's does) lets the paper show through
//! a graphite mark wherever the tooth is lower than that mark's pressure fills: light marks (2H,
//! hatching, smudge) show the most, HB lines less, pressed accents none, and a mark hidden behind
//! a symbol's body is not counted. The paper shows through as specks of the paper's colour laid
//! over the drawing.
//!
//! The PNG is drawn at [`PX_PER_MU`] pixels per map unit of the sheet, and each cell again at
//! [`CROP_PX_PER_MU`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint as DPaint, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Geometry, Paint, Palette, PartKind, Role, Symbol};
use fantasymapcraft_text::{Align, Anchor, Face, FontSet, TextBudget, TextStyle, layout};

use crate::Error;
use crate::generators::pencil::scene::{self, MU4, Mark, Spread, Texture};
use crate::generators::pencil::{Touch, shifted, smudge};
use crate::generators::{self, Theme};
use crate::hand::{Hand, V, combine, union_all};
use crate::out::Out;
use crate::palette::{Palettes, encode, from_oklab};
use crate::policy::Repo;
use crate::rng::Stream;

/// The PNG's pixels per map unit.
pub const PX_PER_MU: i64 = 12;
/// Each cell's own PNG's pixels per map unit.
pub const CROP_PX_PER_MU: i64 = 24;

/// One map unit of the sheet in quanta; a sheet map unit of a 4× drawing is a quarter map unit.
const Q: f64 = QUANTA_PER_MU as f64;
/// A look's panel's width, the margin round the sheet and the gap between the panels, in map units.
const PANEL: i64 = 112;
const MARGIN: i64 = 4;
const GAP: i64 = 6;
/// The caption row above a cell's panels and the space between its views and cells.
const HEAD: i64 = 9;
const SPACE: i64 = 4;

/// The cells' captions, in order (see the [module](self) docs).
pub const CELLS: [&str; 14] = [
    "Line and tone: a pressure ramp from 2H to a pressed 6B; a restated line, a pressed end; hatching, cross-hatching, smudge, smudge under hatching",
    "Lone mountains, seeds 1-6",
    "A range: left, two middle and right pieces joined, foothills at both ends",
    "Hills: single (seeds 1-3) and a staggered group",
    "Single trees: broadleaf and conifer, three seeds each, with their cast shadows",
    "A forest mass: rows in each other's gaps, outliers, the mass shade to the lower right",
    "A small island: coast heavier to the lower right, three broken water lines, the shore shadow",
    "A river from its source, widening into a lake with reeds; the lake's upper-left shore darkened",
    "A road, a trail and a border crossing open land, broken at a village",
    "Grass, marsh and dry-plain textures, dense to sparse",
    "Settlements: hamlet, village, town, walled city",
    "Landmarks: castle on its mound, cave, ruined tower (two seeds each)",
    "Compass roses, seeds 1-3",
    "Vignette: a map's corner composing 2-13, labels, ruled border and cartouche (twice and at map size)",
];

/// A look: its palette, whether it shows the paper's grain, and the colour of a patterned role's
/// dots.
#[derive(Clone, Debug)]
pub struct Look {
    pub name: &'static str,
    pub palette: Palette,
    pub grain: bool,
    pub dots: Colour,
}

/// The theme's two looks (D141, D142): Graphite, its own palette, with grain; Ink, `[looks.ink]`,
/// without, its patterned roles' dots in their authored colour.
pub fn looks(p: &Palettes) -> Result<[Look; 2], Error> {
    let ink = p.looks.first().cloned().ok_or_else(|| Error::Draw("the theme gives no [looks.ink] palette".into()))?;
    let authored = p.theme.looks.values().next().and_then(|a| a.roles.values().find(|r| r.pattern.is_some())).map(|r| r.oklab);
    let dots = authored.map(|lab| {
        let [r, g, b] = from_oklab(lab).map(|c| encode(c).round().clamp(0.0, 255.0) as u8);
        Colour([r, g, b, 255])
    });
    let dots = dots.unwrap_or(Colour([28, 28, 30, 255]));
    Ok([Look { name: "Graphite", palette: p.colour.clone(), grain: true, dots }, Look { name: "Ink", palette: ink, grain: false, dots }])
}

/// The sheet: its display list over its area, and each cell's caption and bounds.
#[derive(Debug)]
pub struct PencilSheet {
    pub list: DisplayList,
    pub area: GridRect,
    pub cells: Vec<(String, GridRect)>,
    /// The face the map's labels are set in ([`HAND_FACE`]).
    pub label_face: &'static str,
}

fn draw_err(e: impl std::fmt::Display) -> Error {
    Error::Draw(e.to_string())
}

fn q(mu: f64) -> i64 {
    (mu * Q).round() as i64
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: DPaint::Solid(colour) }
}

fn rect(a: GridPoint, b: GridPoint) -> Result<MultiPolygon, Error> {
    let ring = Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], &Limits::default()).map_err(draw_err)?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// `r` scaled by `num / den` about the origin, then moved to `at`, on the grid.
fn placed(r: &MultiPolygon, at: GridPoint, num: i64, den: i64) -> Result<MultiPolygon, Error> {
    let s = |v: i64| (v * num * 2 + den).div_euclid(2 * den);
    let loops: Vec<Vec<GridPoint>> = r.rings().map(|ring| ring.points().iter().map(|p| GridPoint::new(at.x + s(p.x), at.y + s(p.y))).collect()).collect();
    MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).map_err(draw_err)
}

/// A symbol's parts as marks, its anchor moved to `at` (4× space).
fn symbol_marks(s: &Symbol, at: V) -> Result<Vec<Mark>, Error> {
    let d = [at[0] - s.anchor().x as f64, at[1] - s.anchor().y as f64];
    let mut out = Vec::with_capacity(s.parts().len());
    for part in s.parts() {
        if let Geometry::Fill(region) = &part.geometry {
            out.push(Mark::new(part.role, part.kind, shifted(region, d).map_err(draw_err)?));
        }
    }
    Ok(out)
}

/// The union of a set of marks' fills: the ground a drawing covers.
fn bodies(marks: &[Mark]) -> Result<MultiPolygon, Error> {
    union_all(marks.iter().filter(|m| m.kind == PartKind::Fill && m.role != Role::Sea).map(|m| m.region.clone())).map_err(draw_err)
}

/// The pencil's tooth (see the [module](self) docs): a lattice `STEP` apart over the sheet.
const STEP: i64 = 160;
/// A speck's half-side.
const SPECK: i64 = 46;
/// The stipple's lattice and a dot's half-width.
const DOT_STEP: i64 = 300;
const DOT: i64 = 60;

fn hash(i: i64, j: i64, salt: u64) -> u64 {
    let mut z = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ salt;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn unit(i: i64, j: i64, salt: u64) -> f64 {
    (hash(i, j, salt) >> 11) as f64 / (1u64 << 53) as f64
}

/// The tooth's height at lattice point `(i, j)`, 0 to 1: a smooth field four steps wide (the
/// paper's furrows, which clump the specks into small breaks) and a fine one (its fibres).
fn tooth(i: i64, j: i64) -> f64 {
    let (ci, cj) = (i.div_euclid(4), j.div_euclid(4));
    let (fi, fj) = ((i.rem_euclid(4)) as f64 / 4.0, (j.rem_euclid(4)) as f64 / 4.0);
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, w) = (ease(fi), ease(fj));
    let c = |a: i64, b: i64| unit(a, b, 11);
    let smooth = c(ci, cj) * (1.0 - u) * (1.0 - w) + c(ci + 1, cj) * u * (1.0 - w) + c(ci, cj + 1) * (1.0 - u) * w + c(ci + 1, cj + 1) * u * w;
    0.65 * smooth + 0.35 * unit(i, j, 23)
}

/// How much of the tooth a mark leaves bare: the paper shows through wherever the tooth is below
/// this (none for fills, which are the paper's tone, or for pressed accents).
fn bare(m: &Mark) -> f64 {
    match (m.role, m.kind) {
        (_, PartKind::Accent) => 0.0,
        (Role::Sea, PartKind::Fill) => 0.3,
        (_, PartKind::Fill) => 0.0,
        (Role::Shade, _) => 0.56,
        (Role::ForestShade, _) => 0.6,
        (Role::WaterInk, _) => 0.55,
        (Role::Ink, PartKind::Shade) => 0.52,
        _ => 0.46,
    }
}

/// A region's polygons with their bounds, to test points quickly.
struct Hits<'a>(Vec<(GridRect, &'a Polygon)>);

impl<'a> Hits<'a> {
    fn of(r: &'a MultiPolygon) -> Hits<'a> {
        Hits(r.polygons().iter().map(|p| (p.outer().bounds(), p)).collect())
    }

    fn covers(&self, p: GridPoint) -> bool {
        self.0.iter().any(|(b, poly)| b.min().x <= p.x && p.x <= b.max().x && b.min().y <= p.y && p.y <= b.max().y && winds(poly, p))
    }
}

/// Whether `poly`'s rings wind round `p` (non-zero; exact integers, as [`crate::hand::covers`]).
fn winds(poly: &Polygon, p: GridPoint) -> bool {
    let mut winding = 0i64;
    for ring in poly.rings() {
        for (a, b) in ring.edges() {
            let cross = (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y))
                - (i128::from(p.x) - i128::from(a.x)) * (i128::from(b.y) - i128::from(a.y));
            if a.y <= p.y && b.y > p.y && cross > 0 {
                winding += 1;
            } else if a.y > p.y && b.y <= p.y && cross < 0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// The lattice points (by index) of `step` inside `r`'s bounds.
fn lattice(r: &MultiPolygon, step: i64) -> impl Iterator<Item = (i64, i64)> {
    let (lo, hi) = r.bounds().map_or(((1, 1), (0, 0)), |b| {
        ((b.min().x.div_euclid(step), b.min().y.div_euclid(step)), (b.max().x.div_euclid(step) + 1, b.max().y.div_euclid(step) + 1))
    });
    (lo.1..=hi.1).flat_map(move |j| (lo.0..=hi.0).map(move |i| (i, j)))
}

/// A small octagon of half-width `h` round `c` (a stipple dot).
fn dot(c: GridPoint, h: i64) -> Result<Polygon, Error> {
    let t = h * 5 / 12;
    let pts = [(h, t), (t, h), (-t, h), (-h, t), (-h, -t), (-t, -h), (t, -h), (h, -t)].map(|(x, y)| GridPoint::new(c.x + x, c.y + y));
    Ok(Polygon::new(Ring::new(pts, &Limits::default()).map_err(draw_err)?, []))
}

/// A small square of half-side `h` round `c`.
fn square(c: GridPoint, h: i64) -> Result<Polygon, Error> {
    let ring = Ring::new(
        [GridPoint::new(c.x - h, c.y - h), GridPoint::new(c.x + h, c.y - h), GridPoint::new(c.x + h, c.y + h), GridPoint::new(c.x - h, c.y + h)],
        &Limits::default(),
    )
    .map_err(draw_err)?;
    Ok(Polygon::new(ring, []))
}

/// Where the paper shows through Graphite's `marks` (sheet coordinates, back to front).
pub fn grain(marks: &[Mark]) -> Result<MultiPolygon, Error> {
    let mut left: BTreeMap<(i64, i64), f64> = BTreeMap::new();
    for m in marks {
        let hits = Hits::of(&m.region);
        let point = |(i, j): (i64, i64)| GridPoint::new(i * STEP, j * STEP);
        if m.kind == PartKind::Fill && m.role != Role::Sea {
            let inside: Vec<(i64, i64)> = left.keys().copied().filter(|&k| hits.covers(point(k))).collect();
            for k in inside {
                left.remove(&k);
            }
            continue;
        }
        let g = bare(m);
        for k in lattice(&m.region, STEP) {
            if hits.covers(point(k)) {
                let e = left.entry(k).or_insert(g);
                *e = e.min(g);
            }
        }
    }
    // A speck is a small square round its jittered point, so near a pressed accent it could reach
    // into it: those are cut by the accents they touch.
    let accents: Vec<(GridRect, &Polygon)> =
        marks.iter().filter(|m| m.kind == PartKind::Accent).flat_map(|m| m.region.polygons().iter().map(|p| (p.outer().bounds(), p))).collect();
    let mut specks = Vec::new();
    for (&(i, j), &g) in &left {
        if tooth(i, j) < g {
            let jitter = |s: u64| ((unit(i, j, s) - 0.5) * 0.9 * STEP as f64) as i64;
            let speck = square(GridPoint::new(i * STEP + jitter(31), j * STEP + jitter(37)), SPECK)?;
            let b = speck.outer().bounds();
            let near: Vec<MultiPolygon> = accents
                .iter()
                .filter(|(a, _)| a.min().x <= b.max().x && b.min().x <= a.max().x && a.min().y <= b.max().y && b.min().y <= a.max().y)
                .map(|(_, p)| MultiPolygon::new([(*p).clone()]))
                .collect();
            if near.is_empty() {
                specks.push(speck);
            } else {
                let cut = combine(&MultiPolygon::new([speck]), &union_all(near).map_err(draw_err)?, BoolOp::Difference).map_err(draw_err)?;
                specks.extend(cut.polygons().iter().cloned());
            }
        }
    }
    Ok(MultiPolygon::new(specks))
}

/// A patterned role's dots inside `r`: one dot per lattice point it covers, each a little off its
/// point, so overlapping regions share their dots.
pub fn stipple(r: &MultiPolygon) -> Result<MultiPolygon, Error> {
    let hits = Hits::of(r);
    let mut dots = Vec::new();
    for (i, j) in lattice(r, DOT_STEP) {
        let jitter = |s: u64| ((unit(i, j, s) - 0.5) * 0.6 * DOT_STEP as f64) as i64;
        let c = GridPoint::new(i * DOT_STEP + jitter(41), j * DOT_STEP + jitter(43));
        if hits.covers(c) {
            dots.push(dot(c, DOT)?);
        }
    }
    Ok(MultiPolygon::new(dots))
}

/// `marks` painted by `look` into `items`.
pub fn paint(look: &Look, marks: &[Mark], items: &mut Vec<Item>) -> Result<(), Error> {
    let mut drawn = Vec::with_capacity(marks.len());
    for m in marks {
        if m.region.is_empty() {
            continue;
        }
        match look.palette.paint(m.role) {
            Some(Paint::Colour(c)) => items.push(fill(m.region.clone(), *c)),
            Some(Paint::Pattern(_)) => {
                let dots = stipple(&m.region)?;
                if !dots.is_empty() {
                    items.push(fill(dots, look.dots));
                }
            }
            None => continue,
        }
        drawn.push(m.clone());
    }
    if look.grain {
        let paper = match look.palette.paint(Role::Paper) {
            Some(Paint::Colour(c)) => *c,
            _ => Colour([255, 255, 255, 255]),
        };
        let specks = grain(&drawn)?;
        if !specks.is_empty() {
            items.push(fill(specks, paper));
        }
    }
    Ok(())
}

/// A drawing in 4× space: its marks (back to front), its extent, and the scales it is shown at.
struct Drawing {
    marks: Vec<Mark>,
    size: [f64; 2],
    views: Vec<(i64, i64)>,
}

/// The theme's hand and touch (each slot gives them alike; read from `terrain.hill`'s).
fn hand_and_touch(theme: &Theme) -> Result<(Hand, Touch), Error> {
    let params = theme.slot("terrain.hill")?.params()?;
    let read = |key: &str| params.get(key).cloned().ok_or_else(|| Error::Draw(format!("terrain.hill gives no `{key}`")));
    let hand: Hand = read("hand")?.try_into().map_err(draw_err)?;
    let touch: Touch = read("touch")?.try_into().map_err(draw_err)?;
    Ok((hand, touch))
}

/// One of craft-fonts' stand-in faces, as a font set.
fn face(family: &str, style: &str) -> Result<FontSet, Error> {
    let font = craft_fonts::LATIN_FONTS
        .iter()
        .chain(craft_fonts::FONTS)
        .find(|f| f.family == family && f.style == style)
        .ok_or_else(|| Error::Draw(format!("craft-fonts has no {family} {style}")))?;
    let bytes = craft_fonts::embedded(font).ok_or_else(|| Error::Draw(format!("{family} {style} is not compiled in")))?;
    FontSet::new(vec![Arc::new(Face::from_static(bytes, 0).map_err(draw_err)?)]).map_err(draw_err)
}

/// The hand-lettered face: Lex Gwyndor (D257), the Latin-only cut of LXGW WenKai Lite (OFL-1.1, a
/// handwritten design derived from Klee One) that the Pencil looks name first, compiled in from
/// the committed file ([`crate::font::Face::committed`]).
fn hand_face() -> Result<FontSet, Error> {
    static BYTES: &[u8] = include_bytes!("../../../crates/platform/fonts/lex-gwyndor/LexGwyndor-Regular.ttf");
    FontSet::new(vec![Arc::new(Face::from_static(BYTES, 0).map_err(draw_err)?)]).map_err(draw_err)
}

/// The face the labels are set in, for the command to report.
pub const HAND_FACE: &str = crate::font::faces::KEPT_FACES[crate::font::LEX_GWYNDOR.at].0;

/// The sheet's fonts: the map's labels hand-lettered ([`hand_face`]) in letter-spaced capitals;
/// the captions in Source Sans 3 Regular. And which label face it is.
fn fonts() -> Result<(FontSet, FontSet, &'static str), Error> {
    Ok((hand_face()?, face("Source Sans 3", "Regular")?, HAND_FACE))
}

/// Generated symbols of `slot`, for `seeds`.
fn symbols(theme: &Theme, slot: &str, seeds: impl IntoIterator<Item = u64>) -> Result<Vec<Symbol>, Error> {
    let seeds: Vec<Seed> = seeds.into_iter().map(Seed).collect();
    Ok(generators::generate(theme, Some(slot), &seeds)?.into_iter().map(|c| c.symbol).collect())
}

/// Symbols laid out `(symbol, where its anchor goes)`, back (higher on the page) first.
fn laid(mut placed: Vec<(Symbol, V)>) -> Result<Vec<Mark>, Error> {
    placed.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
    let mut out = Vec::new();
    for (s, at) in &placed {
        out.extend(symbol_marks(s, *at)?);
    }
    Ok(out)
}

/// A label in capitals at `at` (4× space), `size` map units (of the 4× space), letter-spaced, on
/// a paper halo, with its construction guides (shown by Graphite only).
fn label(fonts: &FontSet, text: &str, at: V, size: f64, hand: &Hand, rng: &mut Stream) -> Result<Vec<Mark>, Error> {
    let style = TextStyle { size: Mu(size), tracking: 0.18, align: Align::Centre, halo: 0.18, ..TextStyle::default() };
    let p = GridPoint::new(at[0].round() as i64, at[1].round() as i64);
    let l = layout(text, &style, fonts, &Anchor::Point(p), &Limits::default(), &TextBudget::default()).map_err(|e| Error::Draw(format!("{text:?}: {e}")))?;
    let mut out = Vec::new();
    if let Some(h) = l.halo {
        out.push(Mark::new(Role::Ground, PartKind::Fill, h));
    }
    if let Some(b) = l.ink.bounds() {
        let over = 0.6 * size * Q;
        for y in [b.min().y as f64 - 0.08 * size * Q, b.max().y as f64 + 0.04 * size * Q] {
            let line = crate::hand::pen::pen_line(
                &Hand { weight: hand.weight * 0.35, wobble: 0.0, ..hand.clone() },
                rng,
                &scene::grid_points(&[[b.min().x as f64 - over, y], [b.max().x as f64 + over, y]]).map_err(draw_err)?,
            )
            .map_err(draw_err)?;
            out.push(Mark::new(Role::ForestShade, PartKind::Ink, line));
        }
    }
    out.push(Mark::new(Role::Ink, PartKind::Ink, l.ink));
    Ok(out)
}

/// Every cell's drawing (see the [module](self) docs).
fn drawings(theme: &Theme, fonts: &FontSet) -> Result<Vec<Drawing>, Error> {
    let (hand, touch) = hand_and_touch(theme)?;
    let k = Q; // a sheet map unit at 4×, in quanta
    let both = vec![(1, 1), (1, 4)];
    let mut out = Vec::with_capacity(CELLS.len());
    let mut rng = Stream::new("pencil.sheet", Seed(1));
    let err = draw_err;

    // 1. Specimens.
    out.push(Drawing { marks: scene::specimens(&hand, &mut rng, &touch, 104.0 * k).map_err(err)?, size: [104.0 * k, 70.0 * k], views: both.clone() });

    // 2. Lone mountains.
    let peaks = symbols(theme, "terrain.mountain", 1..=6)?;
    let marks = laid(peaks.into_iter().enumerate().map(|(i, s)| (s, [8.5 * k + 17.5 * k * i as f64, 14.5 * k])).collect())?;
    out.push(Drawing { marks, size: [106.0 * k, 15.0 * k], views: both.clone() });

    // 3. A range with foothills.
    let left = symbols(theme, "terrain.range.left", [1])?;
    let middle = symbols(theme, "terrain.range.middle", [1, 2])?;
    let right = symbols(theme, "terrain.range.right", [1])?;
    let hills = symbols(theme, "terrain.hill", [11, 12, 13])?;
    let placed: Vec<(Symbol, V)> = vec![
        (left[0].clone(), [27.0 * k, 15.0 * k]),
        (middle[0].clone(), [47.0 * k, 14.6 * k]),
        (middle[1].clone(), [67.0 * k, 14.7 * k]),
        (right[0].clone(), [87.0 * k, 15.0 * k]),
        (hills[0].clone(), [9.0 * k, 16.4 * k]),
        (hills[1].clone(), [101.0 * k, 16.4 * k]),
        (hills[2].clone(), [62.0 * k, 17.0 * k]),
    ];
    out.push(Drawing { marks: laid(placed)?, size: [110.0 * k, 17.5 * k], views: both.clone() });

    // 4. Hills.
    let hills = symbols(theme, "terrain.hill", 1..=8)?;
    let spots = [[10.0, 6.0], [30.0, 6.0], [50.0, 6.0], [68.0, 4.4], [84.0, 4.2], [100.0, 4.6], [76.0, 6.4], [92.0, 6.8]];
    let marks = laid(hills.into_iter().zip(spots).map(|(s, p)| (s, [p[0] * k, p[1] * k])).collect())?;
    out.push(Drawing { marks, size: [110.0 * k, 7.5 * k], views: both.clone() });

    // 5. Single trees.
    let mut trees: Vec<(Symbol, V)> = Vec::new();
    for (i, s) in symbols(theme, "tree.broadleaf", 1..=3)?.into_iter().enumerate() {
        trees.push((s, [8.0 * k + 13.0 * k * i as f64, 12.5 * k]));
    }
    for (i, s) in symbols(theme, "tree.conifer", 1..=3)?.into_iter().enumerate() {
        trees.push((s, [50.0 * k + 13.0 * k * i as f64, 12.5 * k]));
    }
    out.push(Drawing { marks: laid(trees)?, size: [86.0 * k, 13.0 * k], views: both.clone() });

    // 6. A forest mass.
    out.push(Drawing {
        marks: forest(theme, &hand, &touch, &mut rng, [55.0 * k, 22.0 * k], [46.0 * k, 12.0 * k], 1)?,
        size: [110.0 * k, 38.0 * k],
        views: both.clone(),
    });

    // 7. A small island, with a hill, a hamlet and a few trees on it.
    let frame = rect(GridPoint::new(0, 0), GridPoint::new(q(110.0), q(64.0)))?;
    let outline = scene::blob(&mut rng, [55.0 * k, 32.0 * k], 15.0 * k, 0.6, 64);
    let outline = scene::ragged(&mut rng, &outline, 0.22).map_err(err)?;
    let mut marks = scene::island(&hand, &mut rng, &touch, &outline, &frame, 3).map_err(err)?;
    let mut on_land: Vec<(Symbol, V)> = Vec::new();
    on_land.push((symbols(theme, "terrain.hill", [21])?.remove(0), [50.0 * k, 28.0 * k]));
    on_land.push((symbols(theme, "place.hamlet", [2])?.remove(0), [62.0 * k, 38.0 * k]));
    for (i, s) in symbols(theme, "tree.broadleaf", 21..=24)?.into_iter().enumerate() {
        on_land.push((s, [42.0 * k + 3.6 * k * i as f64, 37.0 * k + (i % 2) as f64 * 1.5 * k]));
    }
    marks.extend(laid(on_land)?);
    out.push(Drawing { marks, size: [110.0 * k, 64.0 * k], views: both.clone() });

    // 8. A river into a lake.
    let lake = scene::blob(&mut rng, [82.0 * k, 28.0 * k], 12.0 * k, 0.3, 40);
    let lake = scene::ragged(&mut rng, &lake, 0.18).map_err(err)?;
    let mouth = lake.iter().copied().fold(lake[0], |a, p| if p[0] < a[0] { p } else { a });
    let marks = scene::river_and_lake(&hand, &mut rng, &touch, [[6.0 * k, 6.0 * k], mouth], &lake, 1.3 * MU4, &[]).map_err(err)?;
    out.push(Drawing { marks, size: [110.0 * k, 46.0 * k], views: both.clone() });

    // 9. Routes broken at a village.
    let village = symbols(theme, "place.village", [3])?.remove(0);
    let v_marks = symbol_marks(&village, [55.0 * k, 24.0 * k])?;
    let avoid = bodies(&v_marks)?;
    let road = chaikin(&[[2.0 * k, 33.0 * k], [30.0 * k, 27.0 * k], [55.0 * k, 22.0 * k], [80.0 * k, 17.0 * k], [108.0 * k, 12.0 * k]]);
    let trail = chaikin(&[[2.0 * k, 8.0 * k], [40.0 * k, 12.0 * k], [70.0 * k, 6.0 * k], [108.0 * k, 9.0 * k]]);
    let border = chaikin(&[[80.0 * k, 0.5 * k], [86.0 * k, 14.0 * k], [82.0 * k, 26.0 * k], [90.0 * k, 39.5 * k]]);
    let mut marks = scene::routes(&hand, &mut rng, &touch, &road, &trail, &border, &avoid).map_err(err)?;
    marks.extend(v_marks);
    out.push(Drawing { marks, size: [110.0 * k, 40.0 * k], views: both.clone() });

    // 10. Textures.
    let mut marks = Vec::new();
    for (i, kind) in [Texture::Grass, Texture::Marsh, Texture::Dry].into_iter().enumerate() {
        let y = 12.0 * k * i as f64;
        let at = Spread { min: [0.0, y], max: [110.0 * k, y + 12.0 * k], step: 3.0 * k, dense: 0.95, sparse: 0.1 };
        marks.extend(scene::texture(&hand, &mut rng, kind, at, &MultiPolygon::empty()).map_err(err)?);
    }
    out.push(Drawing { marks, size: [110.0 * k, 36.0 * k], views: both.clone() });

    // 11. Settlements.
    let mut placed: Vec<(Symbol, V)> = Vec::new();
    for (slot, x) in [("place.hamlet", 8.0), ("place.village", 26.0), ("place.town", 52.0), ("place.city", 87.0)] {
        placed.push((symbols(theme, slot, [1])?.remove(0), [x * k, 14.0 * k]));
    }
    out.push(Drawing { marks: laid(placed)?, size: [100.0 * k, 14.5 * k], views: both.clone() });

    // 12. Landmarks.
    let mut placed: Vec<(Symbol, V)> = Vec::new();
    for (i, slot) in ["landmark.castle", "landmark.cave", "landmark.ruin"].into_iter().enumerate() {
        for (j, s) in symbols(theme, slot, 1..=2)?.into_iter().enumerate() {
            placed.push((s, [9.0 * k + 17.5 * k * (2 * i + j) as f64, 13.5 * k]));
        }
    }
    out.push(Drawing { marks: laid(placed)?, size: [108.0 * k, 14.0 * k], views: both.clone() });

    // 13. Compass roses.
    let placed = symbols(theme, "compass.rose", 1..=3)?.into_iter().enumerate().map(|(i, s)| (s, [9.0 * k + 18.0 * k * i as f64, 9.5 * k])).collect();
    out.push(Drawing { marks: laid(placed)?, size: [56.0 * k, 17.0 * k], views: both.clone() });

    // 14. The vignette.
    out.push(Drawing { marks: vignette(theme, fonts, &hand, &touch, &mut rng)?, size: [200.0 * k, 240.0 * k], views: vec![(1, 2), (1, 4)] });
    Ok(out)
}

/// `points` with each corner cut four times (Chaikin), ends kept.
fn chaikin(points: &[V]) -> Vec<V> {
    let mut p = points.to_vec();
    for _ in 0..4 {
        let mut next = vec![p[0]];
        for w in p.windows(2) {
            next.push(crate::hand::lerp(w[0], w[1], 0.25));
            next.push(crate::hand::lerp(w[0], w[1], 0.75));
        }
        next.extend(p.last().copied());
        p = next;
    }
    p
}

/// A forest mass round `centre`, `radii` across and down: rows from the back, each tree in the
/// gaps of the row behind, thinning to outliers at the edge; a mass shade to the lower right,
/// under the trees. Seeds from `first`.
fn forest(theme: &Theme, hand: &Hand, touch: &Touch, rng: &mut Stream, centre: V, radii: V, first: u64) -> Result<Vec<Mark>, Error> {
    let k = Q;
    let mut spots: Vec<V> = Vec::new();
    let rows = ((2.0 * radii[1]) / (2.6 * k)).floor() as i64;
    for r in 0..=rows {
        let y = centre[1] - radii[1] + 2.6 * k * r as f64;
        let shift = if r % 2 == 0 { 0.0 } else { 2.1 * k };
        let mut x = centre[0] - radii[0] + shift;
        while x <= centre[0] + radii[0] {
            let (dx, dy) = ((x - centre[0]) / radii[0], (y - centre[1]) / radii[1]);
            let d = (dx * dx + dy * dy).sqrt() * rng.range(0.85, 1.15);
            // Dense inside, thinning past 0.75 of the way out, outliers to 1.25.
            let keep = if d < 0.75 {
                0.97
            } else if d < 1.25 {
                0.9 - 1.6 * (d - 0.75)
            } else {
                0.0
            };
            if rng.unit() < keep {
                spots.push([x + rng.range(-0.6, 0.6) * k, y + rng.range(-0.5, 0.5) * k]);
            }
            x += 4.2 * k;
        }
    }
    let n = spots.len() as u64;
    let broad = symbols(theme, "tree.broadleaf", first..first + n)?;
    let conifer = symbols(theme, "tree.conifer", first..first + n)?;
    let mut placed: Vec<(Symbol, V)> = Vec::new();
    for (i, &p) in spots.iter().enumerate() {
        let s = if rng.unit() < 0.2 { conifer[i].clone() } else { broad[i].clone() };
        placed.push((s, p));
    }
    let trees = laid(placed)?;
    // The mass: the trees' bodies; its shade on the ground beyond its lower-right edge.
    let mass = bodies(&trees)?;
    let beyond = combine(&shifted(&mass, [2.4 * k, 1.4 * k]).map_err(draw_err)?, &mass, BoolOp::Difference).map_err(draw_err)?;
    let mut marks: Vec<Mark> = smudge(hand, rng, touch, &beyond).map_err(draw_err)?.into_iter().map(|b| Mark::new(Role::Shade, PartKind::Shade, b)).collect();
    marks.extend(trees);
    Ok(marks)
}

/// The vignette (cell 14): a map's top-left corner in 4× space, 200 × 240 map units of the sheet,
/// laid out after the owner's drawing: forests filling their ground, a range with its foothills,
/// a river from the range through a lake to the sea, settlements joined by roads, open land
/// grassed, a coast with its water lines; labels, a ruled border and a cartouche.
fn vignette(theme: &Theme, fonts: &FontSet, hand: &Hand, touch: &Touch, rng: &mut Stream) -> Result<Vec<Mark>, Error> {
    let k = Q;
    let err = draw_err;
    let (w, h) = (200.0 * k, 240.0 * k);
    let inner = 6.0 * k;
    let at = |x: f64, y: f64| -> V { [x * k, y * k] };
    let mut marks: Vec<Mark> = Vec::new();

    // The sea in the lower left, its coast running down to the bottom edge; the river from the
    // range's foot into the lake and on from the lake to the sea. The lake's shore and the coast
    // are open where the river meets them, so its water runs on unbroken.
    let coast = chaikin(&[at(6.0, 150.0), at(22.0, 168.0), at(30.0, 190.0), at(52.0, 205.0), at(62.0, 225.0), at(74.0, 240.0)]);
    let lake = scene::blob(rng, at(128.0, 178.0), 11.0 * k, 0.3, 36);
    let lake = scene::ragged(rng, &lake, 0.18).map_err(err)?;
    let inlet = lake.iter().copied().fold(lake[0], |a, p| if p[1] < a[1] { p } else { a });
    let outlet = lake.iter().copied().fold(lake[0], |a, p| if p[0] < a[0] { p } else { a });
    let water = crate::hand::region(&[scene::grid_points(&lake).map_err(err)?]).map_err(err)?;
    let mouth = coast
        .iter()
        .copied()
        .fold(coast[0], |a, p| if (p[0] - 58.0 * k).abs() + (p[1] - 214.0 * k).abs() < (a[0] - 58.0 * k).abs() + (a[1] - 214.0 * k).abs() { p } else { a });
    let mut sea_ring = coast.clone();
    sea_ring.push([inner, h]);
    let sea = crate::hand::region(&[scene::grid_points(&sea_ring).map_err(err)?]).map_err(err)?;
    let (river, river_water) = scene::stream(hand, rng, [outlet, mouth], [1.2 * MU4, 2.2 * MU4], [Some(&water), Some(&sea)]).map_err(err)?;
    let gaps = scene::grown(&river_water, 0.75 * hand.weight).map_err(err)?;
    marks.push(Mark::new(Role::Sea, PartKind::Fill, sea));
    for (j, d) in [3.0, 8.0, 14.0].iter().enumerate() {
        let line = scene::offset(&coast, false, 1.0, |_| d * k, 3 + 3 * j);
        let jf = j as f64;
        let wl = scene::dashes(hand, rng, &line, [MU4 * (1.6 + jf), MU4 * (3.2 + 1.6 * jf)], [MU4 * (0.6 + 0.6 * jf), MU4 * (1.2 + jf)], 0.55).map_err(err)?;
        marks.push(Mark::new(Role::WaterInk, PartKind::Ink, wl));
    }
    let coast_line = crate::hand::pen::pen_line(&scene::heavier(hand, 1.2), rng, &scene::grid_points(&coast).map_err(err)?).map_err(err)?;
    marks.push(Mark::new(Role::Ink, PartKind::Ink, combine(&coast_line, &gaps, BoolOp::Difference).map_err(err)?));
    marks.extend(river);
    marks.extend(scene::river_and_lake(hand, rng, touch, [at(118.0, 92.0), inlet], &lake, 1.1 * MU4, &[river_water]).map_err(err)?);

    // Symbols, back to front.
    let one = |slot: &str, seed: u64| -> Result<Symbol, Error> { Ok(symbols(theme, slot, [seed])?.remove(0)) };
    let mut placed: Vec<(Symbol, V)> = vec![
        (one("compass.rose", 4)?, at(26.0, 34.0)),
        (one("terrain.mountain", 3)?, at(22.0, 72.0)),
        (one("terrain.mountain", 6)?, at(42.0, 70.0)),
        (one("terrain.mountain", 2)?, at(176.0, 74.0)),
        (one("terrain.range.middle", 5)?, at(96.0, 70.0)),
        (one("terrain.range.middle", 6)?, at(126.0, 69.0)),
        (one("terrain.range.left", 3)?, at(70.0, 80.0)),
        (one("terrain.range.middle", 3)?, at(96.0, 80.0)),
        (one("terrain.range.middle", 4)?, at(122.0, 80.0)),
        (one("terrain.range.right", 3)?, at(148.0, 80.0)),
        (one("landmark.castle", 3)?, at(74.0, 180.0)),
        (one("landmark.cave", 3)?, at(188.0, 100.0)),
        (one("landmark.ruin", 3)?, at(18.0, 100.0)),
        (one("place.town", 2)?, at(108.0, 124.0)),
        (one("place.village", 2)?, at(166.0, 204.0)),
        (one("place.hamlet", 3)?, at(150.0, 228.0)),
        (one("place.hamlet", 4)?, at(86.0, 152.0)),
    ];
    for (i, (x, y)) in [(30.0, 84.0), (58.0, 91.0), (84.0, 95.0), (106.0, 97.0), (140.0, 95.0), (164.0, 91.0), (190.0, 84.0)].into_iter().enumerate() {
        placed.push((one("terrain.hill", 31 + i as u64)?, at(x, y)));
    }
    let drawn = laid(placed)?;
    let mut woods = forest(theme, hand, touch, rng, at(32.0, 128.0), [26.0 * k, 19.0 * k], 41)?;
    woods.extend(forest(theme, hand, touch, rng, at(172.0, 134.0), [24.0 * k, 19.0 * k], 141)?);
    woods.extend(forest(theme, hand, touch, rng, at(150.0, 106.0), [12.0 * k, 5.0 * k], 241)?);
    woods.extend(forest(theme, hand, touch, rng, at(134.0, 224.0), [12.0 * k, 6.0 * k], 301)?);
    // The woods after the range and hills: they stand in front of the mountains' feet.
    marks.extend(drawn);
    marks.extend(woods);
    let occupied = bodies(&marks)?;

    // Roads, a trail and a border, broken at what they pass.
    let road = chaikin(&[at(74.0, 182.0), at(84.0, 160.0), at(96.0, 140.0), at(108.0, 126.0)]);
    let road2 = chaikin(&[at(74.0, 182.0), at(98.0, 200.0), at(132.0, 204.0), at(166.0, 206.0), at(200.0, 216.0)]);
    let trail = chaikin(&[at(170.0, 198.0), at(186.0, 172.0), at(192.0, 140.0), at(188.0, 104.0)]);
    let border = chaikin(&[at(62.0, 6.0), at(66.0, 28.0), at(56.0, 46.0)]);
    marks.extend(scene::routes(hand, rng, touch, &road, &trail, &border, &occupied).map_err(err)?);
    marks.push(scene::road(hand, rng, &road2, &occupied).map_err(err)?);
    // Open land: grass, marsh by the lake, dry plain in the south.
    for (kind, min, max) in [
        (Texture::Grass, [56.0, 104.0], [104.0, 142.0]),
        (Texture::Grass, [118.0, 140.0], [150.0, 168.0]),
        (Texture::Grass, [36.0, 150.0], [70.0, 198.0]),
        (Texture::Grass, [60.0, 40.0], [110.0, 60.0]),
        (Texture::Marsh, [140.0, 166.0], [162.0, 190.0]),
        (Texture::Dry, [150.0, 218.0], [196.0, 238.0]),
    ] {
        let at = Spread { min: [min[0] * k, min[1] * k], max: [max[0] * k, max[1] * k], step: 3.0 * k, dense: 0.7, sparse: 0.3 };
        marks.extend(scene::texture(hand, rng, kind, at, &occupied).map_err(err)?);
    }

    // The cartouche.
    let (c0, c1) = ([118.0 * k, 12.0 * k], [192.0 * k, 32.0 * k]);
    let card = rect(GridPoint::new(c0[0] as i64, c0[1] as i64), GridPoint::new(c1[0] as i64, c1[1] as i64))?;
    let drop = combine(&shifted(&card, [1.4 * k, 1.2 * k]).map_err(err)?, &card, BoolOp::Difference).map_err(err)?;
    marks.extend(smudge(hand, rng, touch, &drop).map_err(err)?.into_iter().map(|b| Mark::new(Role::Shade, PartKind::Shade, b)));
    marks.push(Mark::new(Role::Ground, PartKind::Fill, card));
    let frame = |pad: f64, times: f64, rng: &mut Stream| -> Result<MultiPolygon, Error> {
        let p = [[c0[0] + pad, c0[1] + pad], [c1[0] - pad, c0[1] + pad], [c1[0] - pad, c1[1] - pad], [c0[0] + pad, c1[1] - pad], [c0[0] + pad, c0[1] + pad]];
        crate::hand::pen::pen_line(&Hand { taper: 0.05, ..scene::heavier(hand, times) }, rng, &scene::grid_points(&p).map_err(err)?).map_err(err)
    };
    let card_lines = union_all([frame(0.0, 1.1, rng)?, frame(1.4 * k, 0.6, rng)?]).map_err(err)?;
    marks.push(Mark::new(Role::Ink, PartKind::Ink, card_lines));

    // Labels.
    for (text, x, y, size) in [
        ("NORTHMARCH", 155.0, 23.5, 7.0),
        ("THE GREYSPINE", 110.0, 50.0, 4.6),
        ("ELDER WOOD", 32.0, 128.0, 3.6),
        ("ASHWOOD", 172.0, 134.0, 3.6),
        ("HOLLOWAY", 108.0, 134.0, 3.0),
        ("CASTLE MORROW", 74.0, 194.0, 3.0),
        ("BRANWICK", 166.0, 214.0, 3.0),
        ("TARN", 128.0, 180.0, 2.8),
        ("THE PALE SEA", 30.0, 224.0, 4.0),
    ] {
        marks.extend(label(fonts, text, at(x, y), size, hand, rng)?);
    }

    // Everything inside the border; then the ruled border: a thin inner rule and a heavier outer
    // one, drawn as along a ruler, crossing and overshooting at the corner.
    let inside = rect(GridPoint::new(q(inner / k), q(inner / k)), GridPoint::new(q(w / k), q(h / k)))?;
    let mut cut = Vec::with_capacity(marks.len() + 4);
    for m in marks {
        let region = combine(&m.region, &inside, BoolOp::Intersection).map_err(err)?;
        cut.push(Mark { region, ..m });
    }
    let rule = |a: V, b: V, times: f64, rng: &mut Stream| -> Result<MultiPolygon, Error> {
        let ruler = Hand { taper: 0.02, wobble: hand.wobble * 0.3, variation: 0.25, ..scene::heavier(hand, times) };
        crate::hand::pen::pen_line(&ruler, rng, &scene::grid_points(&[a, b]).map_err(err)?).map_err(err)
    };
    let rules = union_all([
        rule([0.5 * k, 2.5 * k], [w, 2.5 * k], 1.8, rng)?,
        rule([2.5 * k, 0.5 * k], [2.5 * k, h], 1.8, rng)?,
        rule([3.0 * k, 5.0 * k], [w, 5.0 * k], 0.6, rng)?,
        rule([5.0 * k, 3.0 * k], [5.0 * k, h], 0.6, rng)?,
    ])
    .map_err(err)?;
    cut.push(Mark::new(Role::Ink, PartKind::Ink, rules));
    Ok(cut)
}

/// The sheet (see the [module](self) docs).
pub fn build(repo: &Repo) -> Result<PencilSheet, Error> {
    let theme = generators::theme(repo, "pencil")?;
    let palettes = crate::palette::load(repo, "pencil")?;
    let looks = looks(&palettes)?;
    let (labels, fonts, label_face) = fonts()?;
    let drawings = drawings(&theme, &labels)?;
    let width = q((2 * MARGIN + 2 * PANEL + GAP) as f64);
    let paper = |look: &Look| match look.palette.paint(Role::Paper) {
        Some(Paint::Colour(c)) => *c,
        _ => Colour([255, 255, 255, 255]),
    };
    let caption = Colour([0x5a, 0x5c, 0x60, 255]);
    let mut items = vec![];
    let mut cells = Vec::new();
    let mut y = q(MARGIN as f64);
    let mut body: Vec<Item> = Vec::new();
    for (n, (d, title)) in drawings.iter().zip(CELLS).enumerate() {
        let top = y;
        let heights: Vec<i64> = d.views.iter().map(|&(num, den)| (d.size[1] as i64 * num).div_euclid(den)).collect();
        let total = q(HEAD as f64) + heights.iter().sum::<i64>() + q(SPACE as f64) * heights.len() as i64;
        for (li, look) in looks.iter().enumerate() {
            let x0 = q((MARGIN + li as i64 * (PANEL + GAP)) as f64);
            body.push(fill(rect(GridPoint::new(x0, top), GridPoint::new(x0 + q(PANEL as f64), top + total))?, paper(look)));
            let mut vy = top + q(HEAD as f64);
            for (&(num, den), &vh) in d.views.iter().zip(&heights) {
                let at = GridPoint::new(x0 + q(2.0), vy);
                let mut marks = Vec::with_capacity(d.marks.len());
                for m in &d.marks {
                    marks.push(Mark { region: placed(&m.region, at, num, den)?, ..m.clone() });
                }
                paint(look, &marks, &mut body)?;
                vy += vh + q(SPACE as f64);
            }
            let tag = TextStyle { size: Mu(2.2), align: Align::Start, ..TextStyle::default() };
            let l = layout(
                &format!("{} {}", n + 1, look.name),
                &tag,
                &fonts,
                &Anchor::Point(GridPoint::new(x0 + q(2.0), top + q(6.6))),
                &Limits::default(),
                &TextBudget::default(),
            )
            .map_err(draw_err)?;
            body.push(fill(l.ink, caption));
        }
        let head = TextStyle { size: Mu(2.0), align: Align::Start, ..TextStyle::default() };
        let l = layout(
            &format!("{}. {title}", n + 1),
            &head,
            &fonts,
            &Anchor::Point(GridPoint::new(q(MARGIN as f64), top + q(2.4))),
            &Limits::default(),
            &TextBudget::default(),
        )
        .map_err(draw_err)?;
        body.push(fill(l.ink, caption));
        let bounds = GridRect::new(GridPoint::new(0, top), GridPoint::new(width, top + total));
        cells.push((format!("{}. {title}", n + 1), bounds));
        y = top + total + q(SPACE as f64);
    }
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(width, y + q(MARGIN as f64)));
    items.push(fill(rect(area.min(), area.max())?, Colour([0xe4, 0xe2, 0xdc, 255])));
    items.extend(body);
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    Ok(PencilSheet { list, area, cells, label_face })
}

/// The sheet's files: `<out>/pencil-sheet/anchor.svg` and `anchor.png`, and each cell's PNG
/// `cell-NN.png` at [`CROP_PX_PER_MU`], through `out`'s checks.
pub fn write(sheet: &PencilSheet, out: &Out) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let dir = out.dir(&out.path().join("pencil-sheet"))?;
    let cancel = CancelToken::new();
    let png = |area: GridRect, per_mu: i64| -> Result<Vec<u8>, Error> {
        let px = |quanta: i64| u32::try_from(quanta * per_mu / QUANTA_PER_MU).unwrap_or(u32::MAX);
        let target = Target::raster(area, px(area.max().x - area.min().x), px(area.max().y - area.min().y))?;
        let mut bytes = Bytes(Vec::new());
        fantasymapcraft_render::write_png(&sheet.list, target, &mut bytes, &cancel, &NoProgress)?;
        Ok(bytes.0)
    };
    let mut files = vec![
        ("anchor.svg".to_owned(), fantasymapcraft_render::svg::to_bytes(&sheet.list, sheet.area, &cancel, &NoProgress)?),
        ("anchor.png".to_owned(), png(sheet.area, PX_PER_MU)?),
    ];
    for (i, (_, bounds)) in sheet.cells.iter().enumerate() {
        files.push((format!("cell-{:02}.png", i + 1), png(*bounds, CROP_PX_PER_MU)?));
    }
    let mut written = Vec::new();
    for (name, bytes) in files {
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
