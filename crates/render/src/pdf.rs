//! PDF vectors (ISO 32000-1, §8.4 paths, §8.7.3 tiling, §11 transparency).
//! Adapted from storytold/vectorcraft 6b3a6b8, crates/pdf/src/export/{writer,paint,nodes}.rs.
//! Copyright (c) 2026 ArtCraft Team and the VectorCraft contributors.
//! Licensed under MIT OR Apache-2.0; see the retained notices below.
//! Changed for FantasyMapCraft: grid outlines, display-list paints and capability sinks.
//! Upstream copyright and MIT OR Apache-2.0 notices: third_party/vectorcraft-pdf/.
//! No raster items exist in the display-list contract; none are synthesized here.

use crate::{ExportError, scene::Meter, svg};
use craft_pdf::write::{self, backend as k};
use fantasymapcraft_base::{Arg, Message, QUANTA_PER_MU, io::Sink};
use fantasymapcraft_derive::{Backend, CancelToken, DisplayList, Item, Output, Paint, PathStyle, Progress, RenderError, SymbolDef, Target, TargetKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use k::{
    geom::{Path, PathBuilder, Size, Transform},
    num::NormalizedF32,
    paint::{Fill, FillRule, LineJoin, Stroke},
    surface::Surface,
};

pub const MEDIA_TYPE: &str = "application/pdf";
/// Refusal ceiling for a page side in physical points (200 inches), never map coordinates.
const MAX_POINT: f64 = 14_400.0;

fn failed() -> RenderError {
    RenderError::Failed(Message::new("The PDF geometry or page size exceeds the supported limits."))
}
fn backend_error(_: write::WriteError) -> RenderError {
    RenderError::Failed(Message::new("The PDF writer could not finish the document."))
}
impl From<write::WriteError> for ExportError {
    fn from(e: write::WriteError) -> Self {
        backend_error(e).into()
    }
}
fn coordinate(n: f64) -> Result<f32, RenderError> {
    if !n.is_finite() || n.abs() > f64::from(f32::MAX) {
        return Err(failed());
    }
    Ok(n as f32)
}
/// Coordinates are rebased in integer quanta, then scaled in f64 before narrowing.
#[derive(Clone, Copy)]
struct Space {
    origin: GridPoint,
    scale: f64,
}
impl Space {
    fn local(self) -> Self {
        Self { origin: GridPoint::new(0, 0), ..self }
    }
    fn length(self, n: i64) -> Result<f32, RenderError> {
        coordinate(n as f64 * self.scale)
    }
    fn translated(self, value: f64, origin: i64) -> Result<f32, RenderError> {
        // Instance translations can have fractional quanta. Split those off so an integer
        // origin is subtracted exactly too, including near the ends of the i64 grid.
        let relative = if value.abs() < i128::MAX as f64 / 2.0 {
            (value.trunc() as i128 - i128::from(origin)) as f64 + value.fract()
        } else {
            // Here the origin is below f64's precision relative to value.
            value - origin as f64
        };
        coordinate(relative * self.scale)
    }
    fn point(self, p: GridPoint) -> Result<(f32, f32), RenderError> {
        Ok((
            coordinate((i128::from(p.x) - i128::from(self.origin.x)) as f64 * self.scale)?,
            coordinate((i128::from(p.y) - i128::from(self.origin.y)) as f64 * self.scale)?,
        ))
    }
}
fn norm(n: f32) -> Result<NormalizedF32, RenderError> {
    NormalizedF32::new(n).ok_or_else(failed)
}
fn ring(b: &mut PathBuilder, points: &[GridPoint], closed: bool, meter: &mut Meter<'_>, space: Space) -> Result<(), RenderError> {
    for (i, p) in points.iter().enumerate() {
        meter.unit()?;
        let (x, y) = space.point(*p)?;
        if i == 0 {
            b.move_to(x, y);
        } else {
            b.line_to(x, y);
        }
    }
    if closed {
        b.close();
    }
    Ok(())
}
fn path(g: &MultiPolygon, meter: &mut Meter<'_>, space: Space) -> Result<Option<Path>, RenderError> {
    let mut b = PathBuilder::new();
    for r in g.rings() {
        ring(&mut b, r.points(), true, meter, space)?;
    }
    Ok(b.finish())
}
/// Each ring's one line ([`fantasymapcraft_derive::hairline`]), not its outline.
fn hairlines(g: &MultiPolygon, meter: &mut Meter<'_>, space: Space) -> Result<Option<Path>, RenderError> {
    let mut b = PathBuilder::new();
    for r in g.rings() {
        ring(&mut b, &fantasymapcraft_derive::hairline(r.bounds()), false, meter, space)?;
    }
    Ok(b.finish())
}
fn solid(c: [u8; 4]) -> Result<(k::paint::Paint, NormalizedF32), RenderError> {
    Ok((k::color::rgb::Color::new(c[0], c[1], c[2]).into(), norm(f32::from(c[3]) / 255.0)?))
}
fn paint(s: &mut Surface<'_>, dl: &DisplayList, p: Paint, meter: &mut Meter<'_>, space: Space) -> Result<(k::paint::Paint, NormalizedF32), RenderError> {
    match p {
        Paint::Solid(c) => solid(c.0),
        Paint::Pattern(r) => {
            meter.unit()?;
            let p = dl.defs().pattern(r).ok_or(RenderError::BadOutput)?;
            let (w, h) = (space.length(p.tile().x)?, space.length(p.tile().y)?);
            let mut sb = s.stream_builder();
            let mut cs = sb.surface();
            if let Some(c) = p.ground() {
                meter.advance_quietly(4);
                let mut b = PathBuilder::new();
                b.push_rect(k::geom::Rect::from_xywh(0.0, 0.0, w, h).ok_or_else(failed)?);
                if let Some(g) = b.finish() {
                    draw(&mut cs, &g, PathStyle::Fill, solid(c.0)?, space)?;
                }
            }
            for (g, c) in p.marks() {
                if let Some(g) = path(g, meter, space.local())? {
                    draw(&mut cs, &g, PathStyle::Fill, solid(c.0)?, space)?;
                }
            }
            cs.finish();
            Ok((
                k::paint::Pattern {
                    stream: sb.finish(),
                    transform: Transform::from_translate(
                        -space.length(space.origin.x.rem_euclid(p.tile().x))?,
                        -space.length(space.origin.y.rem_euclid(p.tile().y))?,
                    ),
                    width: w,
                    height: h,
                }
                .into(),
                NormalizedF32::ONE,
            ))
        }
    }
}
/// A [`PathStyle::Hairline`]'s width in points: one CSS pixel.
const HAIRLINE_PT: f32 = 0.75;

fn draw(s: &mut Surface<'_>, g: &Path, style: PathStyle, (paint, opacity): (k::paint::Paint, NormalizedF32), space: Space) -> Result<(), RenderError> {
    s.set_fill(None);
    s.set_stroke(None);
    match style {
        PathStyle::Fill => s.set_fill(Some(Fill { paint, opacity, rule: FillRule::NonZero })),
        PathStyle::Stroke { width } => {
            s.set_stroke(Some(Stroke { paint, opacity, width: space.length(width.0)?, line_join: LineJoin::Bevel, ..Default::default() }))
        }
        // One CSS pixel (3/4 of a point) at any scale, as the SVG draws it.
        PathStyle::Hairline => s.set_stroke(Some(Stroke { paint, opacity, width: HAIRLINE_PT, line_join: LineJoin::Bevel, ..Default::default() })),
    }
    s.draw_path(g);
    Ok(())
}
fn items(s: &mut Surface<'_>, dl: &DisplayList, list: &[Item], meter: &mut Meter<'_>, space: Space) -> Result<(), RenderError> {
    for i in list {
        meter.unit()?;
        match i {
            Item::Path { geom, style, paint: p } => {
                let g = if *style == PathStyle::Hairline { hairlines(geom, meter, space)? } else { path(geom, meter, space)? };
                if let Some(g) = g {
                    let p = paint(s, dl, *p, meter, space)?;
                    draw(s, &g, *style, p, space)?;
                }
            }
            Item::Glyphs { run } => {
                if let Some(g) = path(run.ink(), meter, space)? {
                    draw(s, &g, PathStyle::Fill, solid(run.colour().0)?, space)?;
                }
            }
            Item::Group { opacity, clip, items: children, .. } => {
                // Prevalidate fallible geometry before pushing a backend state.
                let clip = match clip {
                    Some(r) => match path(dl.defs().clip(*r).ok_or(RenderError::BadOutput)?, meter, space)? {
                        Some(g) => Some(g),
                        // An empty clipping region hides all its children, just as in SVG.
                        None => continue,
                    },
                    None => None,
                };
                if let Some(g) = &clip {
                    if i.clips_as_one() {
                        // A mask: a viewer lays a clip on each thing drawn, and its edge would be drawn with each.
                        let mut sb = s.stream_builder();
                        let mut cs = sb.surface();
                        draw(&mut cs, g, PathStyle::Fill, solid([0, 0, 0, 0xff])?, space)?;
                        cs.finish();
                        let mask = k::mask::Mask::new(sb.finish(), k::mask::MaskType::Alpha);
                        s.push_mask(mask);
                    } else {
                        s.push_clip_path(g, &FillRule::NonZero);
                    }
                }
                s.push_opacity(norm(opacity.get() as f32)?);
                let result = items(s, dl, children, meter, space);
                s.pop();
                if clip.is_some() {
                    s.pop();
                }
                result?;
            }
            // One in no paint only says where the symbol is.
            Item::Instance { paints, symbol, .. } if paints.is_empty() && matches!(dl.defs().symbol(*symbol), Some(SymbolDef::Art(_))) => {}
            Item::Instance { symbol, xform, paints } => {
                let def = dl.defs().symbol(*symbol).ok_or(RenderError::BadOutput)?;
                let [a, b, c, d, e, f] = xform.get();
                let xf = Transform::from_row(
                    coordinate(a)?,
                    coordinate(b)?,
                    coordinate(c)?,
                    coordinate(d)?,
                    space.translated(e, space.origin.x)?,
                    space.translated(f, space.origin.y)?,
                );
                let space = space.local();
                s.push_transform(&xf);
                let result = (|| {
                    match def {
                        SymbolDef::Art(art) => {
                            for part in art.parts() {
                                let Some(p) = paints.paint(part.role) else { continue };
                                let (g, style) = match &part.geometry {
                                    fantasymapcraft_derive::pack::Geometry::Fill(g) => (path(g, meter, space)?, PathStyle::Fill),
                                    fantasymapcraft_derive::pack::Geometry::Line(l) => {
                                        let mut b = PathBuilder::new();
                                        ring(&mut b, l.points(), l.closed(), meter, space)?;
                                        (b.finish(), PathStyle::Stroke { width: paints.line_width() })
                                    }
                                };
                                if let Some(g) = g {
                                    let p = paint(s, dl, p, meter, space)?;
                                    draw(s, &g, style, p, space)?;
                                }
                            }
                        }
                        SymbolDef::Placeholder(p) => {
                            for piece in p.pieces() {
                                let mut b = PathBuilder::new();
                                for r in &piece.rings {
                                    ring(&mut b, r, true, meter, space)?;
                                }
                                if let Some(g) = b.finish() {
                                    draw(s, &g, PathStyle::Fill, solid(piece.colour.0)?, space)?;
                                }
                            }
                        }
                    }
                    Ok(())
                })();
                s.pop();
                result?;
            }
        }
    }
    Ok(())
}

fn check_work(n: u64) -> Result<(), RenderError> {
    if n > crate::scene::MAX_SCENE_POINTS {
        return Err(RenderError::Failed(
            Message::new("The PDF exceeds {max} points and states after expanding symbols and per-use pattern streams.")
                .with("max", Arg::Int(crate::scene::MAX_SCENE_POINTS as i64)),
        ));
    }
    Ok(())
}

/// What a list costs the PDF writer, counted before any backend object is made.
#[derive(Clone, Copy, Default)]
struct Cost {
    /// Work, for the ceiling and the progress total: expanded symbol geometry, plus every pattern
    /// stream at each painted use (each transformed instance too), plus one an item for its state.
    /// No fewer than the points written.
    units: u64,
    /// The paths drawn at most (each item's, each symbol part's and pattern mark's at each use,
    /// each clip): each writes its state, transform and colour beside its points.
    draws: u64,
    /// The pattern uses: each builds a stream of its own.
    patterns: u64,
    /// The groups at less than full opacity, and those clipped as one with their masks, two for each: each is written as a stream of its own.
    groups: u64,
}

impl Cost {
    fn pattern(&mut self, dl: &DisplayList, p: Paint) -> Result<(), RenderError> {
        if let Paint::Pattern(r) = p {
            let p = dl.defs().pattern(r).ok_or(RenderError::BadOutput)?;
            let ground = u64::from(p.ground().is_some());
            self.units = self.units.saturating_add(p.points()).saturating_add(4 * ground).saturating_add(1);
            self.draws = self.draws.saturating_add(count(p.marks().len())).saturating_add(ground);
            self.patterns = self.patterns.saturating_add(1);
        }
        Ok(())
    }

    /// The most bytes the writer holds at once ([`required_bytes`]).
    fn bytes(self) -> u64 {
        [(self.units, POINT_BYTES), (self.draws, DRAW_BYTES), (self.patterns, PATTERN_BYTES), (self.groups, GROUP_BYTES)]
            .into_iter()
            .fold(FIXED_BYTES, |total, (n, each)| total.saturating_add(n.saturating_mul(each)))
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn cost(dl: &DisplayList, meter: &mut Meter<'_>) -> Result<Cost, RenderError> {
    let mut cost = Cost { units: crate::scene::units(dl, meter)?, ..Cost::default() };
    let mut stack = vec![dl.items().iter()];
    while let Some(level) = stack.last_mut() {
        let Some(item) = level.next() else {
            stack.pop();
            continue;
        };
        meter.step()?;
        cost.units = cost.units.saturating_add(1);
        match item {
            Item::Path { paint, .. } => {
                cost.draws = cost.draws.saturating_add(1);
                cost.pattern(dl, *paint)?;
            }
            Item::Glyphs { .. } => cost.draws = cost.draws.saturating_add(1),
            Item::Group { opacity, clip, items, .. } => {
                cost.draws = cost.draws.saturating_add(u64::from(clip.is_some()));
                cost.groups = cost.groups.saturating_add(u64::from(opacity.get() < 1.0) + 2 * u64::from(item.clips_as_one()));
                stack.push(items.iter());
            }
            Item::Instance { symbol, paints, .. } => match dl.defs().symbol(*symbol) {
                Some(SymbolDef::Art(art)) => {
                    cost.draws = cost.draws.saturating_add(count(art.parts().len()));
                    for part in art.parts() {
                        if let Some(p) = paints.paint(part.role) {
                            cost.pattern(dl, p)?;
                        }
                    }
                }
                Some(SymbolDef::Placeholder(p)) => cost.draws = cost.draws.saturating_add(count(p.pieces().len())),
                None => {}
            },
        }
        check_work(cost.units)?;
    }
    Ok(cost)
}

// The writer's requested heap (not RSS) at its peak, by what is written. The page's text is the
// most of it: a point is at most 30 bytes of it (two numbers of at most 13 characters and an
// operator), a growing buffer holds three times its text while it moves, and the path being
// drawn takes 27 more, so 117 bytes a point. The rest is measured (`engine/memory`, every case
// alone on Linux) and set to at least 1.7 times the largest measured on its own.
/// Per point or state: at most 60 measured, on single rings of 100 000 to 260 000 points.
const POINT_BYTES: u64 = 128;
/// Per path drawn, beside its points: 170 to 250 measured, on small filled and stroked paths,
/// each in its own colour and opacity, and on turned symbols.
const DRAW_BYTES: u64 = 640;
/// Per pattern use, beside its points and the paths in it: about 1500 measured, each use a
/// stream of its own, filled and stroked alike, from 2000 to 60 000 of them.
const PATTERN_BYTES: u64 = 2560;
/// Per group at less than full opacity, beside what is in it: about 2400 measured.
const GROUP_BYTES: u64 = 4096;
/// The document, its page and the compressor's scratch.
const FIXED_BYTES: u64 = 1 << 20;

/// The most heap the PDF writer may hold for `dl`, counted before allocating any backend object:
/// from the points, the paths, the pattern uses and the opacity groups it writes, symbols expanded.
/// An upper bound, about twice what is measured or more: the cases of engine's memory tests hold
/// it to the writer's counted peak (long outlines, symbols, placeholders, clips, labels with
/// halos, filled and stroked patterns, opacity groups).
pub fn required_bytes(dl: &DisplayList, cancel: &CancelToken) -> Result<u64, RenderError> {
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled);
    }
    Ok(cost(dl, &mut Meter::new(cancel, &fantasymapcraft_derive::NoProgress))?.bytes())
}

/// The PDF implementation of the common display-list backend contract.
#[derive(Default)]
pub struct PdfBackend;
impl Backend for PdfBackend {
    fn render(&self, dl: &DisplayList, target: Target, cancel: &CancelToken, progress: &dyn Progress) -> Result<Output, RenderError> {
        if target.kind() != TargetKind::Pdf {
            return Err(RenderError::Unsupported { what: "non-PDF targets in the PDF renderer" });
        }
        Ok(Output::Document { media_type: MEDIA_TYPE, bytes: to_bytes(dl, target.area(), None, None, cancel, progress)? })
    }
}
/// The page's width and height in points for `area` at `size`, as an SVG of them declares it (CSS
/// px = 3/4 pt; the area's map units as CSS px when `None`); refused past [`MAX_POINT`].
pub(crate) fn page(area: GridRect, size: Option<svg::Size>) -> Result<(f64, f64), RenderError> {
    let (w, h) = svg::sides(area);
    let (pw, ph) = size.map_or((w * 0.75, h * 0.75), |s| {
        let f = match s.unit {
            svg::Unit::Px => 0.75,
            svg::Unit::Mm => 72.0 / 25.4,
            svg::Unit::In => 72.0,
        };
        (s.width * f, s.height * f)
    });
    if [pw, ph].iter().any(|v| !v.is_finite() || *v <= 0.0 || *v > MAX_POINT) {
        return Err(failed());
    }
    Ok((pw, ph))
}

/// A writer with the document's metadata, its `title` among it when given, without the characters XML, which a PDF's
/// metadata is written in, cannot hold.
pub(crate) fn new_writer(title: Option<&str>) -> write::Writer {
    let name = || "FantasyMapCraft".to_owned();
    let title = title.map(|t| t.chars().filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}')).collect::<String>());
    write::Writer::new(Default::default(), write::Metadata { creator: name(), producer: name(), title: title.filter(|t| !t.is_empty()), ..Default::default() })
}

/// A PDF page, optionally sized by the same physical units as SVG (CSS px = 3/4 pt), in a document of `title`.
pub fn to_bytes(
    dl: &DisplayList,
    area: GridRect,
    size: Option<svg::Size>,
    title: Option<&str>,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<Vec<u8>, RenderError> {
    Target::vector(area, TargetKind::Pdf)?;
    let (w, h) = svg::sides(area);
    let (pw, ph) = page(area, size)?;
    let mut meter = Meter::new(cancel, progress);
    let total = cost(dl, &mut meter)?.units;
    meter.set_total(total);
    write::guard(|| -> Result<Vec<u8>, ExportError> {
        let mut writer = new_writer(title);
        let mut page = writer.document_mut().start_page_with(k::page::PageSettings::new(Size::from_wh(pw as f32, ph as f32).ok_or_else(failed)?));
        let mut s = page.surface();
        let scale = (pw / w).min(ph / h);
        s.push_transform(&Transform::from_translate(((pw - w * scale) / 2.0) as f32, ((ph - h * scale) / 2.0) as f32));
        let space = Space { origin: area.min(), scale: scale / QUANTA_PER_MU as f64 };
        let result = items(&mut s, dl, dl.items(), &mut meter, space);
        s.pop();
        s.finish();
        page.finish();
        result?;
        let bytes = writer.finish().map_err(backend_error)?;
        progress.report(total, total);
        meter.check()?;
        Ok(bytes)
    })
    .map_err(|e| match e {
        ExportError::Render(e) => e,
        _ => RenderError::Failed(Message::new("The PDF writer could not finish the document.")),
    })
}
/// Writes only after drawing succeeds; the host supplies the atomic replacement capability.
pub fn write_pdf_sized(
    dl: &DisplayList,
    area: GridRect,
    size: Option<svg::Size>,
    title: Option<&str>,
    sink: &mut dyn Sink,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(), ExportError> {
    let bytes = to_bytes(dl, area, size, title, cancel, progress)?;
    sink.write_all(&bytes).map_err(|e| ExportError::Write { detail: e.detail().to_owned() })
}
