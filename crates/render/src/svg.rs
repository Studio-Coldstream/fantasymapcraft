//! The SVG writer (architecture §5.2, 3): the same display list the rasteriser draws, as an SVG
//! 1.1 document.
//!
//! **Units.** One user unit of the document is one **map unit** (1024 quanta), `y` down: the
//! `viewBox` is the target's area, and everything drawn is in one `<g transform="scale(…)">` that
//! takes quanta to it. Inside, coordinates and widths are the map's own whole quanta, exact, and a
//! path gives each point as the step from the one before (`l`), which a large coast needs to stay
//! a document of a size people can send (R5 plan §5). Beyond [`EXACT`] each point is given where
//! it is (`L`): a viewer that adds the steps up in single precision is exact up to there, and its
//! rounding would add up past it. `width` and `height` give the document's size in map units, so a
//! viewer shows one map unit per CSS pixel at 100 %, unless the caller gives the document a [`Size`] (pixels, millimetres or inches; [`write_svg_sized`]),
//! which changes only those two attributes: the `viewBox` and the coordinates stay the map's.
//!
//! **Structure.** Clip regions are defined once in `<defs>` as `<clipPath id="clipN">` (N its
//! index in the list's defs) and referred to by `clip-path`: that is how the builder clips core
//! layers to the paper. One that is laid on a group as one ([`Item::clips_as_one`]) is a `<mask id="maskN">` instead,
//! white in its shape: viewers clip each thing in a group by itself, isolated or not, and would draw its edge once for each. Groups become `<g>` (with `opacity` when below 1), fills `<path>` with the
//! non-zero rule, strokes `<path fill="none">` with bevel joins (as the rasteriser expands them).
//! No filters. A label's glyph run (R5-TE2) is a filled `<path>` of its outlines, never `<text>`,
//! and no font is embedded, so the document draws as the raster does with no font installed.
//!
//! **Symbols.** Each distinct pair of a symbol (an entry of the list's defs, which hold each
//! symbol once) and its paints is defined once, as `<symbol id="symN" overflow="visible">` (N
//! counting the pairs in the order the list first uses them; paints are compared only on the
//! roles the symbol uses, and the line width only when it strokes a painted line), its parts in
//! the symbol's box in quanta, each in its role's paint and left out
//! when the role has none (an instance in no paint at all is left out whole), lines as open or closed strokes `line_width` wide with bevel joins and
//! butt ends; a placeholder in its own colours. Each instance is
//! `<use xlink:href="#symN" transform="matrix(…)"/>`, so a map of many trees holds each tree
//! once. Patterns are `<pattern id="patN" patternUnits="userSpaceOnUse">` (N their index in the
//! list's defs), tiled from the origin of the space that uses them, as the rasteriser tiles
//! them, always in full: a raster may draw a pattern too fine for it in its average colour
//! ([`crate::scene`]), a document never does, since a viewer shows its marks at any zoom. A
//! document with no instances is written as before R4-R1a, byte for byte.
//!
//! **Determinism.** The output is a function of the list and the area only: same input, same
//! bytes, on every target.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_base::io::Sink;
use fantasymapcraft_derive::pack::{Geometry, Role};
use fantasymapcraft_derive::{CancelToken, DisplayList, Item, Paint, PathStyle, Progress, RenderError, RolePaints, SymbolDef, SymbolRef};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::ExportError;
use crate::num::shortest;
use crate::scene::Meter;

/// The media type of what [`write_svg`] writes.
pub const MEDIA_TYPE: &str = "image/svg+xml";

/// Bytes gathered before they are handed on: the buffer is handed on once it holds this many,
/// checked after every vertex, so it never holds much more however long a ring is.
const CHUNK: usize = 1 << 16;
/// The largest coordinate up to which single precision holds every quantum (2²⁴, 16,384 map units).
const EXACT: u64 = 1 << 24;

/// Writes `dl` over `area` to `sink` as SVG, in chunks of about [`CHUNK`] bytes. Progress is in
/// vertices written (every clip definition and path vertex once); the cancel token is checked,
/// and progress reported, every few thousand vertices or items. On an error the sink holds a
/// partial document: the caller writes to a temporary file and renames it only on success (§5.7),
/// which is the engine's and `platform`'s job.
pub fn write_svg(dl: &DisplayList, area: GridRect, sink: &mut dyn Sink, cancel: &CancelToken, progress: &dyn Progress) -> Result<(), ExportError> {
    write_svg_sized(dl, area, None, sink, cancel, progress)
}

/// A unit of the size an SVG document declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// CSS pixels.
    Px,
    /// Millimetres.
    Mm,
    /// Inches.
    In,
}

impl Unit {
    /// Its CSS name.
    pub fn name(self) -> &'static str {
        match self {
            Unit::Px => "px",
            Unit::Mm => "mm",
            Unit::In => "in",
        }
    }
}

/// The `width` and `height` an SVG document declares, in a [`Unit`]: its size on a screen or on
/// paper. The `viewBox` stays the area, so the drawing is scaled to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// The width, in `unit`.
    pub width: f64,
    /// The height, in `unit`.
    pub height: f64,
    /// The unit of both.
    pub unit: Unit,
}

/// [`write_svg`] with the document's `width` and `height` given as `size`; the area's size in map
/// units when `None`.
pub fn write_svg_sized(
    dl: &DisplayList,
    area: GridRect,
    size: Option<Size>,
    sink: &mut dyn Sink,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(), ExportError> {
    write(dl, area, size, cancel, progress, &mut |s: &str| sink.write_all(s.as_bytes()).map_err(|e| ExportError::Write { detail: e.detail().to_owned() }))
}

/// The SVG document of `dl` over `area`, in memory (for [`fantasymapcraft_derive::Backend`]).
pub fn to_bytes(dl: &DisplayList, area: GridRect, cancel: &CancelToken, progress: &dyn Progress) -> Result<Vec<u8>, RenderError> {
    let mut bytes = Vec::new();
    match write(dl, area, None, cancel, progress, &mut |s: &str| {
        bytes.extend_from_slice(s.as_bytes());
        Ok(())
    }) {
        Ok(()) => Ok(bytes),
        Err(ExportError::Render(e)) => Err(e),
        // Writing to memory does not fail otherwise.
        Err(_) => Err(RenderError::BadOutput),
    }
}

/// The area's sides in map units (the spans of a `GridRect` fit in i128; as map units, f64).
pub(crate) fn sides(area: GridRect) -> (f64, f64) {
    let (min, max) = (area.min(), area.max());
    let span = |a: i64, b: i64| (i128::from(b) - i128::from(a)) as f64 / QUANTA_PER_MU as f64;
    (span(min.x, max.x), span(min.y, max.y))
}

/// Opens the document in `buf`: the XML declaration and the `<svg>` element, its `viewBox` the
/// area in map units and its `width` and `height` `size` (the area's in map units when `None`),
/// declaring the `xlink` namespace when `xlink`.
pub(crate) fn root(buf: &mut String, area: GridRect, size: Option<Size>, xlink: bool) {
    let min = area.min();
    let (width, height) = sides(area);
    // Writing to a String does not fail.
    let num = |buf: &mut String, v: f64| {
        let _ = shortest(buf, v);
    };
    buf.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"");
    if xlink {
        buf.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    }
    buf.push_str(" version=\"1.1\" viewBox=\"");
    num(buf, min.x as f64 / QUANTA_PER_MU as f64);
    buf.push(' ');
    num(buf, min.y as f64 / QUANTA_PER_MU as f64);
    buf.push(' ');
    num(buf, width);
    buf.push(' ');
    num(buf, height);
    let (shown_w, shown_h, unit) = size.map_or((width, height, ""), |s| (s.width, s.height, s.unit.name()));
    buf.push_str("\" width=\"");
    num(buf, shown_w);
    buf.push_str(unit);
    buf.push_str("\" height=\"");
    num(buf, shown_h);
    buf.push_str(unit);
    buf.push_str("\">\n");
}

/// What tells two `<symbol>` definitions apart: the symbol's entry in the defs and, for a pack's
/// art, exactly what its `<symbol>` is written from: the paint (or none) of each role its parts
/// use, and the line width when a painted line part is stroked with it. A role the symbol does
/// not use, or the width of a symbol without painted lines, cannot change what is written, so
/// paint sets that differ only there share one `<symbol>`. A placeholder draws in its own colours.
type SymbolKey = (usize, Option<(Vec<(Role, Option<(u8, u32)>)>, Option<i64>)>);

/// Whether a pack's symbol is used in no paint at all.
fn unpainted(dl: &DisplayList, symbol: SymbolRef, paints: &RolePaints) -> bool {
    paints.is_empty() && matches!(dl.defs().symbol(symbol), Some(SymbolDef::Art(_)))
}

fn symbol_key(index: usize, def: &SymbolDef, paints: &RolePaints) -> SymbolKey {
    let paint = |p: Paint| match p {
        Paint::Solid(c) => (0, u32::from_be_bytes(c.0)),
        Paint::Pattern(r) => (1, u32::try_from(r.index()).unwrap_or(u32::MAX)),
    };
    match def {
        SymbolDef::Art(art) => {
            let mut roles: Vec<Role> = art.parts().iter().map(|part| part.role).collect();
            roles.sort_unstable();
            roles.dedup();
            let used = roles.into_iter().map(|role| (role, paints.paint(role).map(paint))).collect();
            let stroked = art.parts().iter().any(|part| matches!(part.geometry, Geometry::Line(_)) && paints.paint(part.role).is_some());
            (index, Some((used, stroked.then_some(paints.line_width().0))))
        }
        SymbolDef::Placeholder(_) => (index, None),
    }
}

/// The `<symbol>` definitions a document needs: each distinct symbol and paints, in the order
/// the list first uses them, and the id of each key.
#[derive(Default)]
struct Symbols<'a> {
    defs: Vec<(&'a SymbolDef, &'a RolePaints)>,
    ids: BTreeMap<SymbolKey, usize>,
    /// The clip regions laid on a group as one, by allocation (for the lookup only).
    masks: BTreeSet<usize>,
}

/// The vertices the document holds: every clip, pattern and symbol definition's once, and every
/// path's; and the symbol definitions it needs. Steps the meter per clip, item and ring.
fn units<'a>(dl: &'a DisplayList, meter: &mut Meter<'_>) -> Result<(u64, Symbols<'a>), RenderError> {
    let mut total: u64 = 0;
    let mut symbols = Symbols::default();
    let add = |total: &mut u64, region: &MultiPolygon, meter: &mut Meter<'_>| -> Result<(), RenderError> {
        for ring in region.rings() {
            meter.step()?;
            *total = total.saturating_add(u64::try_from(ring.points().len()).unwrap_or(u64::MAX));
        }
        Ok(())
    };
    for clip in dl.defs().clips() {
        meter.step()?;
        add(&mut total, clip, meter)?;
    }
    for pattern in dl.defs().patterns() {
        meter.step()?;
        total = total.saturating_add(pattern.points());
    }
    let mut stack: Vec<std::slice::Iter<'_, Item>> = vec![dl.items().iter()];
    while let Some(level) = stack.last_mut() {
        let Some(item) = level.next() else {
            stack.pop();
            continue;
        };
        meter.step()?;
        match item {
            Item::Path { geom, .. } => add(&mut total, geom, meter)?,
            Item::Group { items, clip, .. } => {
                if item.clips_as_one() {
                    symbols.masks.extend(clip.and_then(|c| dl.defs().clip(c)).map(|r| Arc::as_ptr(r) as usize));
                }
                stack.push(items.iter());
            }
            Item::Glyphs { run } => add(&mut total, run.ink(), meter)?,
            // One in no paint only says where the symbol is.
            Item::Instance { symbol, paints, .. } if unpainted(dl, *symbol, paints) => {}
            Item::Instance { symbol, paints, .. } => {
                // `DisplayList::new` checked the reference.
                let def = dl.defs().symbol(*symbol).ok_or(RenderError::BadOutput)?;
                let key = symbol_key(symbol.index(), def, paints);
                if !symbols.ids.contains_key(&key) {
                    total = total.saturating_add(def.points());
                    symbols.ids.insert(key, symbols.defs.len());
                    symbols.defs.push((def, paints));
                }
            }
        }
    }
    Ok((total, symbols))
}

struct Writer<'a> {
    buf: String,
    flush: &'a mut dyn FnMut(&str) -> Result<(), ExportError>,
    meter: Meter<'a>,
}

impl Writer<'_> {
    /// One vertex written: counted on the meter, and the buffer handed on when full.
    fn vertex(&mut self) -> Result<(), ExportError> {
        self.meter.unit()?;
        self.spill()
    }

    /// One item written.
    fn item(&mut self) -> Result<(), ExportError> {
        self.meter.step()?;
        self.spill()
    }

    fn spill(&mut self) -> Result<(), ExportError> {
        if self.buf.len() >= CHUNK { self.flush() } else { Ok(()) }
    }

    fn flush(&mut self) -> Result<(), ExportError> {
        if !self.buf.is_empty() {
            (self.flush)(&self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }

    fn num(&mut self, v: f64) {
        // Writing to a String does not fail.
        let _ = shortest(&mut self.buf, v);
    }

    /// A coordinate or a length in quanta, as the document's content has them.
    fn int(&mut self, q: i64) {
        let _ = write!(self.buf, "{q}");
    }

    /// The path data of `region`: [`Writer::line_data`] of each ring.
    fn path_data(&mut self, region: &MultiPolygon) -> Result<(), ExportError> {
        for ring in region.rings() {
            self.line_data(ring.points(), true)?;
        }
        Ok(())
    }

    /// The path data of a line through `points`: `M x y l dx dy dx dy …`, with `L x y` for a step
    /// to or from a point beyond [`EXACT`], and `Z` when `closed`. A minus sign stands for the
    /// space before it.
    fn line_data(&mut self, points: &[GridPoint], closed: bool) -> Result<(), ExportError> {
        let near = |p: GridPoint| p.x.unsigned_abs() <= EXACT && p.y.unsigned_abs() <= EXACT;
        let (mut last, mut mode) = (GridPoint::new(0, 0), ' ');
        for (i, p) in points.iter().enumerate() {
            let (command, x, y) = match i {
                0 => ('M', p.x, p.y),
                _ if near(last) && near(*p) => ('l', p.x - last.x, p.y - last.y),
                _ => ('L', p.x, p.y),
            };
            if command != mode {
                self.buf.push(command);
            } else if x >= 0 {
                self.buf.push(' ');
            }
            self.int(x);
            if y >= 0 {
                self.buf.push(' ');
            }
            self.int(y);
            (last, mode) = (*p, command);
            self.vertex()?;
        }
        if closed {
            self.buf.push('Z');
        }
        Ok(())
    }

    /// `name` painted with `paint`: a colour as [`Writer::colour`] writes it, a pattern by its id.
    fn paint(&mut self, name: &str, paint: Paint) {
        match paint {
            Paint::Solid(colour) => self.colour(name, colour.0),
            Paint::Pattern(r) => {
                let _ = write!(self.buf, " {name}=\"url(#pat{})\"", r.index());
            }
        }
    }

    /// A `<symbol>` of `def` in `paints`, its id `symN`.
    fn symbol(&mut self, n: usize, def: &SymbolDef, paints: &RolePaints) -> Result<(), ExportError> {
        self.item()?;
        let _ = writeln!(self.buf, "<symbol id=\"sym{n}\" overflow=\"visible\">");
        match def {
            SymbolDef::Art(art) => {
                for part in art.parts() {
                    let Some(paint) = paints.paint(part.role) else { continue };
                    self.buf.push_str("<path d=\"");
                    match &part.geometry {
                        Geometry::Fill(region) => {
                            self.path_data(region)?;
                            self.buf.push('"');
                            self.paint("fill", paint);
                        }
                        Geometry::Line(line) => {
                            self.line_data(line.points(), line.closed())?;
                            self.buf.push_str("\" fill=\"none\"");
                            self.paint("stroke", paint);
                            self.buf.push_str(" stroke-width=\"");
                            self.int(paints.line_width().0);
                            self.buf.push_str("\" stroke-linejoin=\"bevel\"");
                        }
                    }
                    self.buf.push_str("/>\n");
                }
            }
            SymbolDef::Placeholder(placeholder) => {
                for piece in placeholder.pieces() {
                    self.buf.push_str("<path d=\"");
                    for ring in &piece.rings {
                        self.line_data(ring, true)?;
                    }
                    self.buf.push('"');
                    self.colour("fill", piece.colour.0);
                    self.buf.push_str("/>\n");
                }
            }
        }
        self.buf.push_str("</symbol>\n");
        Ok(())
    }

    /// `name="#rrggbb"` and, when not opaque, `name-opacity="a"`.
    fn colour(&mut self, name: &str, rgba: [u8; 4]) {
        let [r, g, b, a] = rgba;
        let _ = write!(self.buf, " {name}=\"#{r:02x}{g:02x}{b:02x}\"");
        if a != 255 {
            let _ = write!(self.buf, " {name}-opacity=\"");
            self.num(f64::from(a) / 255.0);
            self.buf.push('"');
        }
    }
}

fn write(
    dl: &DisplayList,
    area: GridRect,
    size: Option<Size>,
    cancel: &CancelToken,
    progress: &dyn Progress,
    flush: &mut dyn FnMut(&str) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    if cancel.is_cancelled() {
        return Err(ExportError::Render(RenderError::Cancelled));
    }
    let mut meter = Meter::new(cancel, progress);
    let (total, symbols) = units(dl, &mut meter)?;
    meter.set_total(total);
    let mut w = Writer { buf: String::new(), flush, meter };
    root(&mut w.buf, area, size, !symbols.defs.is_empty());
    w.buf.push_str("<g transform=\"scale(");
    w.num(1.0 / QUANTA_PER_MU as f64);
    w.buf.push_str(")\">\n");

    // Clip ids by allocation, for the lookup only (never iterated, so output does not depend on
    // addresses).
    let mut clip_ids: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, clip) in dl.defs().clips().iter().enumerate() {
        w.item()?;
        clip_ids.entry(Arc::as_ptr(clip) as usize).or_insert(i);
    }
    if !dl.defs().clips().is_empty() || !dl.defs().patterns().is_empty() || !symbols.defs.is_empty() {
        w.buf.push_str("<defs>\n");
        for (i, clip) in dl.defs().clips().iter().enumerate() {
            let mask = symbols.masks.contains(&(Arc::as_ptr(clip) as usize));
            if mask {
                let _ = write!(w.buf, "<mask id=\"mask{i}\"><path fill=\"#fff\" d=\"");
            } else {
                let _ = write!(w.buf, "<clipPath id=\"clip{i}\" clipPathUnits=\"userSpaceOnUse\"><path d=\"");
            }
            w.path_data(clip)?;
            w.buf.push_str(if mask { "\"/></mask>\n" } else { "\"/></clipPath>\n" });
        }
        for (i, pattern) in dl.defs().patterns().iter().enumerate() {
            w.item()?;
            let (tw, th) = (pattern.tile().x, pattern.tile().y);
            let _ = write!(w.buf, "<pattern id=\"pat{i}\" patternUnits=\"userSpaceOnUse\" width=\"");
            w.int(tw);
            w.buf.push_str("\" height=\"");
            w.int(th);
            w.buf.push_str("\">\n");
            if let Some(ground) = pattern.ground() {
                w.buf.push_str("<rect width=\"");
                w.int(tw);
                w.buf.push_str("\" height=\"");
                w.int(th);
                w.buf.push('"');
                w.colour("fill", ground.0);
                w.buf.push_str("/>\n");
            }
            for (mark, colour) in pattern.marks() {
                w.buf.push_str("<path d=\"");
                w.path_data(mark)?;
                w.buf.push('"');
                w.colour("fill", colour.0);
                w.buf.push_str("/>\n");
            }
            w.buf.push_str("</pattern>\n");
        }
        for (n, (def, paints)) in symbols.defs.iter().enumerate() {
            w.symbol(n, def, paints)?;
        }
        w.buf.push_str("</defs>\n");
    }

    // Each level being walked, and whether closing it writes `</g>` (not for the list itself).
    let mut stack: Vec<(std::slice::Iter<'_, Item>, bool)> = vec![(dl.items().iter(), false)];
    while let Some((level, _)) = stack.last_mut() {
        let Some(item) = level.next() else {
            if let Some((_, true)) = stack.pop() {
                w.buf.push_str("</g>\n");
            }
            continue;
        };
        w.item()?;
        match item {
            Item::Path { geom, style, paint } => {
                w.buf.push_str("<path d=\"");
                if *style == PathStyle::Hairline {
                    // Each ring's one line, not its outline.
                    for ring in geom.rings() {
                        w.line_data(&fantasymapcraft_derive::hairline(ring.bounds()), false)?;
                    }
                } else {
                    w.path_data(geom)?;
                }
                w.buf.push('"');
                match style {
                    PathStyle::Fill => w.paint("fill", *paint),
                    PathStyle::Stroke { width } => {
                        w.buf.push_str(" fill=\"none\"");
                        w.paint("stroke", *paint);
                        w.buf.push_str(" stroke-width=\"");
                        w.int(width.0);
                        w.buf.push_str("\" stroke-linejoin=\"bevel\"");
                    }
                    // One CSS pixel at any scale.
                    PathStyle::Hairline => {
                        w.buf.push_str(" fill=\"none\"");
                        w.paint("stroke", *paint);
                        w.buf.push_str(" stroke-width=\"1\" vector-effect=\"non-scaling-stroke\"");
                    }
                }
                w.buf.push_str("/>\n");
            }
            Item::Instance { symbol, paints, .. } if unpainted(dl, *symbol, paints) => {}
            Item::Instance { symbol, xform, paints } => {
                let def = dl.defs().symbol(*symbol).ok_or(RenderError::BadOutput)?;
                let n = symbols.ids.get(&symbol_key(symbol.index(), def, paints)).copied().ok_or(RenderError::BadOutput)?;
                let [a, b, c, d, e, f] = xform.get();
                let _ = write!(w.buf, "<use xlink:href=\"#sym{n}\" transform=\"matrix(");
                for (i, v) in [a, b, c, d, e, f].into_iter().enumerate() {
                    if i > 0 {
                        w.buf.push(' ');
                    }
                    w.num(v);
                }
                w.buf.push_str(")\"/>\n");
            }
            Item::Glyphs { run } => {
                // Outlines, not `<text>`: the document needs no font and draws as the raster does.
                w.buf.push_str("<path d=\"");
                w.path_data(run.ink())?;
                w.buf.push('"');
                w.colour("fill", run.colour().0);
                w.buf.push_str("/>\n");
            }
            Item::Group { opacity, clip, items, .. } => {
                w.buf.push_str("<g");
                if let Some(c) = clip {
                    // `DisplayList::new` checked the reference. The id is the index of the first
                    // definition sharing its allocation, so it depends only on the defs' order.
                    let at = dl.defs().clip(*c).map(|r| Arc::as_ptr(r) as usize).ok_or(RenderError::BadOutput)?;
                    let i = clip_ids.get(&at).copied().ok_or(RenderError::BadOutput)?;
                    let _ = if symbols.masks.contains(&at) { write!(w.buf, " mask=\"url(#mask{i})\"") } else { write!(w.buf, " clip-path=\"url(#clip{i})\"") };
                }
                if opacity.get() < 1.0 {
                    w.buf.push_str(" opacity=\"");
                    w.num(opacity.get());
                    w.buf.push('"');
                }
                w.buf.push_str(">\n");
                stack.push((items.iter(), true));
            }
        }
    }
    w.buf.push_str("</g>\n</svg>\n");
    w.flush()?;
    progress.report(total, total);
    // Last, so a cancel raised from that report is honoured too.
    if cancel.is_cancelled() {
        return Err(ExportError::Render(RenderError::Cancelled));
    }
    Ok(())
}
