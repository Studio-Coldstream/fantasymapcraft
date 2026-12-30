//! `export.png`, `export.svg`, `export.pdf`, `export.glb` and `export.vtt` ([`vtt`]): jobs that write the committed map, or an area of it, to a file the
//! caller names (architecture §5.7); `export.again` repeats its caller's last successful export of the session.
//!
//! **Options (N-S-13).** `area` crops the export to a rectangle of the map. A PNG's size is its
//! `width`, or a [`Preset`]: a screen, or a sheet of paper at a `dpi`, which the image fits with
//! its orientation following the area's. An SVG has no pixels: a preset sets the size it declares,
//! in pixels for a screen and in millimetres or inches for paper, its `viewBox` still one user unit
//! per map unit ([`Preset::sheet`]). A 3D model's picture has a `width` ([`MODEL_PICTURE_SIDE`] along
//! its longer side when left out), and the sheet the size an SVG declares. `text: false` leaves out the Names layer and
//! `decorations: false` the Finish layer ([`left_out`]): only from the export's display list
//! ([`without_layers`]), never from the map. `export.again` runs the last export that succeeded in
//! this session with its parameters, through the current caller's authority, which resolves the
//! destination again; it is session state, not the document's, so it serves the editor and the MCP
//! server, whose sessions last, and not the command line, which runs each command in a session of
//! its own.
//!
//! **Pixels a cell (R7 B7).** On a Battle map `px_per_cell` ([`MIN_PX_PER_CELL`] to [`MAX_PX_PER_CELL`]) sizes
//! the export by its grid, so a virtual tabletop's grid lines up with the map's: the area (the whole map, or
//! the crop) is widened outward to whole cells of the map's grid ([`whole_cells`]; the cell is
//! `Map::cell_side`, its lines on multiples of it from the map's origin), a PNG is that many cells times
//! `px_per_cell` pixels each way, and an SVG or PDF declares that many CSS pixels. Every cell corner lands
//! on a pixel boundary. Widening never cuts off what the map holds (cropping to whole cells would, and
//! refusing would refuse every map whose size is not whole cells); the result gives the cells, and when the area was widened says so, with
//! the area asked for. The margin past the map's edge shows only what reaches past it.
//! A rolled sheet is not drawn rolled at pixels a cell, as its cells would not stay square; none can meet one today,
//! as only a Battle map takes pixels a cell and a Battle map has no paper (`MapKind::has_paper`).
//!
//! A job runs on the committed map, pinned while it runs (never on pending edits), under its
//! caller's file authority, which resolves the destination before anything is drawn. The file is
//! written to a temporary sibling, synced and renamed over the destination
//! ([`ReplaceTarget::write_durable_over_with`](fantasymapcraft_base::io::ReplaceTarget::write_durable_over_with)),
//! so a failed, cancelled or interrupted export leaves the old file or none, never a partial one. A
//! raster past the pixel ceiling ([`MAX_RASTER_SIDE`] each way) is refused before anything is
//! drawn, and the job is admitted by the session's memory budget first ([`job_bytes`]), a PNG's
//! bands within what is left ([`fantasymapcraft_render::memory`]); the result says what was
//! admitted (`memory.admitted`). Progress is one rising measure of the whole job, 0 to 1000: building the display list is its first
//! tenth, drawing and writing the rest, reported per band (at most 512 rows) or thinner part; a flat PNG's parts are drawn
//! on several threads ([`DRAWING`]). Cancel is checked within each. What the map holds that is not drawn yet is in the result's notices.

use std::sync::{Arc, PoisonError, RwLock};

use fantasymapcraft_base::io::{Access, IoRefusal, PathRequest, Sink};
use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_derive::{Built, DeriveError, DisplayList, Item, MAX_RASTER_SIDE, Notice, Progress, Target, Work};
use fantasymapcraft_doc::{CoreKind, MapKind};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::glb::{self, write_glb_within};
use fantasymapcraft_render::rolled::{Document, Out, Rolled, Surface, Zone, fits, flat_size, write_rolled_document_within, write_rolled_png_within};
use fantasymapcraft_render::svg::{Size, Unit};
use fantasymapcraft_render::{ExportError, write_pdf_sized, write_png_within, write_svg_sized};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub mod vtt;

use super::{MapRect, english, rect_json};
use crate::error::ToolError;
use crate::tool::{Area, Effects, ModeSet, NoParams, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, ReadWriteSet, Tx};

/// The longest output path, in bytes.
pub const MAX_PATH: usize = 4096;

const EFFECTS: Effects = Effects::WRITES_FILES.union(Effects::LONG_JOB);

/// The command that repeats the last export.
pub const AGAIN: &str = "export.again";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: AGAIN,
        title: "Export again",
        summary: "Repeats the last export that succeeded in this session (the editor's or an agent's; each command-line command runs in a session of its own), with the same parameters, to the same file.",
        beginner: "Save the map again the way you last saved it.",
        area: Area::Export,
        modes: ModeSet::ALL,
        effects: EFFECTS,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: through_last,
    },
    ToolSpec {
        id: "export.glb",
        title: "Export 3D model",
        summary: "Writes the map on its sheet of paper, rolled as the paper is, as a 3D model (glTF 2.0 in one .glb file) that 3D programs and game engines open; a cropped area lies flat, text and decorations optional.",
        beginner: "Save the map as a sheet of paper for a 3D program.",
        area: Area::Export,
        modes: ModeSet::ALL,
        effects: EFFECTS,
        params: Params::of::<ExportGlb>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: export_glb,
    },
    ToolSpec {
        id: "export.png",
        title: "Export PNG",
        summary: "Writes the map, or a cropped area of it, as a PNG image of a width in pixels or a screen or print preset, text and decorations optional.",
        beginner: "Save the map as a picture.",
        area: Area::Export,
        modes: ModeSet::ALL,
        effects: EFFECTS,
        params: Params::of::<ExportPng>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: export_png,
    },
    ToolSpec {
        id: "export.pdf",
        title: "Export PDF",
        summary: "Writes the map, or a cropped area of it, as a vector PDF document, sized by a screen or print preset if given, text and decorations optional; the document has the map's title unless the text is left out.",
        beginner: "Save the map as a drawing that scales.",
        area: Area::Export,
        modes: ModeSet::ALL,
        effects: EFFECTS,
        params: Params::of::<ExportPdf>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: export_pdf,
    },
    ToolSpec {
        id: "export.svg",
        title: "Export SVG",
        summary: "Writes the map, or a cropped area of it, as an SVG document, one user unit per map unit, sized by a screen or print preset if given, text and decorations optional.",
        beginner: "Save the map as a drawing that scales.",
        area: Area::Export,
        modes: ModeSet::ALL,
        effects: EFFECTS,
        params: Params::of::<ExportSvg>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: export_svg,
    },
    ToolSpec {
        id: "export.vtt",
        title: "Export for a virtual tabletop",
        summary: "Writes a Battle map, or a cropped area of it, as a Universal VTT file (.uvtt), which most virtual tabletops read: the picture at a number of pixels a cell, with the walls that block sight and the doors and windows in them. Notes and the grid are left out of the picture unless asked for, and secret doors are written as wall unless asked for. What the format cannot say, and wall ends that let light round, are in the notices.",
        beginner: "Save a battle map for playing on a virtual tabletop.",
        area: Area::Export,
        modes: ModeSet::BATTLE,
        effects: EFFECTS,
        params: Params::of::<vtt::ExportVtt>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: vtt::export,
    },
    ToolSpec {
        id: "export.vtt_preview",
        title: "What a virtual tabletop would see",
        summary: "Gives what export.vtt would write of a Battle map besides its picture, in map units: the stretches of wall that block sight, the openings as portals, and the wall ends that meet no wall, each with the wall it stops just short of, if any; with the same warnings.",
        beginner: "See which walls block sight on a virtual tabletop.",
        area: Area::Export,
        modes: ModeSet::BATTLE,
        effects: Effects::READ_ONLY,
        params: Params::of::<vtt::VttPreview>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: vtt::preview,
    },
];

pub(super) fn check_out(out: &str) -> Result<(), ToolError> {
    if out.trim().is_empty() || out.len() > MAX_PATH || out.contains('\0') {
        return Err(crate::invalid!("out", "must be a file path of at most 4096 bytes"));
    }
    Ok(())
}

fn shown() -> bool {
    true
}

/// A size an image is fitted to: a screen, or a sheet of paper at a resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
pub enum Preset {
    /// A 1920 by 1080 pixel screen.
    #[serde(rename = "screen_hd")]
    ScreenHd,
    /// A 3840 by 2160 pixel screen.
    #[serde(rename = "screen_4k")]
    Screen4k,
    /// A4 paper, 210 by 297 mm, at `dpi`.
    #[serde(rename = "print_a4")]
    PrintA4,
    /// A3 paper, 297 by 420 mm, at `dpi`.
    #[serde(rename = "print_a3")]
    PrintA3,
    /// US Letter paper, 8.5 by 11 inches, at `dpi`.
    #[serde(rename = "print_letter")]
    PrintLetter,
}

/// The resolution of a print preset when `dpi` is left out.
pub const DEFAULT_DPI: u32 = 300;
/// The finest `dpi` a print preset takes.
pub const MAX_DPI: u32 = 2400;

/// The fewest pixels a cell `px_per_cell` may ask for.
pub const MIN_PX_PER_CELL: u32 = 8;
/// The most pixels a cell `px_per_cell` may ask for.
pub const MAX_PX_PER_CELL: u32 = 1024;

impl Preset {
    /// Its name, as the parameter gives it.
    pub fn name(self) -> &'static str {
        match self {
            Preset::ScreenHd => "screen_hd",
            Preset::Screen4k => "screen_4k",
            Preset::PrintA4 => "print_a4",
            Preset::PrintA3 => "print_a3",
            Preset::PrintLetter => "print_letter",
        }
    }

    /// Whether it is a sheet of paper, sized by a `dpi`.
    pub fn is_print(self) -> bool {
        !matches!(self, Preset::ScreenHd | Preset::Screen4k)
    }

    /// Its long and short sides in pixels (at `dpi` for paper, to the nearest pixel).
    pub fn pixels(self, dpi: u32) -> (u64, u64) {
        // Paper in tenths of a millimetre; 254 of them to the inch.
        let paper = |long: u64, short: u64| ((long * u64::from(dpi) + 127) / 254, (short * u64::from(dpi) + 127) / 254);
        match self {
            Preset::ScreenHd => (1920, 1080),
            Preset::Screen4k => (3840, 2160),
            Preset::PrintA4 => paper(2970, 2100),
            Preset::PrintA3 => paper(4200, 2970),
            Preset::PrintLetter => paper(2794, 2159),
        }
    }

    /// Its long and short sides in hundredths of the unit an SVG declares them in: pixels for a
    /// screen, millimetres for A sizes, inches for Letter.
    pub fn sheet(self) -> (u64, u64, Unit) {
        match self {
            Preset::ScreenHd => (192_000, 108_000, Unit::Px),
            Preset::Screen4k => (384_000, 216_000, Unit::Px),
            Preset::PrintA4 => (29_700, 21_000, Unit::Mm),
            Preset::PrintA3 => (42_000, 29_700, Unit::Mm),
            Preset::PrintLetter => (1_100, 850, Unit::In),
        }
    }
}

/// The largest size with `area`'s proportions that fits a box of `long` by `short`, turned to the
/// area's orientation: one side fills the box, the other is rounded to the nearest unit, at least 1.
fn fit(area: GridRect, long: u64, short: u64) -> Result<(i128, i128), ToolError> {
    let (w, h) = sides(area)?;
    let (bw, bh) = if w >= h { (long, short) } else { (short, long) };
    let (bw, bh) = (i128::from(bw), i128::from(bh));
    Ok(if bw * h <= bh * w { (bw, ((bw * h + w / 2) / w).max(1)) } else { (((bh * w + h / 2) / h).max(1), bh) })
}

/// `export.png`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPng {
    /// The file to write.
    pub out: String,
    /// The image's width in pixels, 1 to 16384; the height follows the area's proportions. Give
    /// this, `preset` or `px_per_cell`.
    #[serde(default)]
    pub width: Option<u32>,
    /// The size to fit the image to, its orientation following the area's; instead of `width`.
    #[serde(default)]
    pub preset: Option<Preset>,
    /// Pixels a cell of a Battle map's grid, 8 to 1024 (70, 100 and 140 suit common virtual tabletops):
    /// the area widened outward to whole cells, each this many pixels; instead of `width` and `preset`.
    #[serde(default)]
    pub px_per_cell: Option<u32>,
    /// Dots per inch for a print preset, 1 to 2400; 300 when left out.
    #[serde(default)]
    pub dpi: Option<u32>,
    /// The crop: the area to export, in map units; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// Whether to draw the Names layer; true when left out.
    #[serde(default = "shown")]
    pub text: bool,
    /// Whether to draw the Finish layer; true when left out.
    #[serde(default = "shown")]
    pub decorations: bool,
}

impl ParamType for ExportPng {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)?;
        check_px_per_cell(self.px_per_cell)?;
        match (self.width, self.preset, self.px_per_cell) {
            (Some(w), None, None) if !(1..=MAX_RASTER_SIDE).contains(&w) => {
                return Err(crate::invalid!("width", "is outside the image sizes that can be made"));
            }
            (Some(_), Some(_), _) => return Err(crate::invalid!("preset", "replaces `width`: give one of them")),
            (Some(_), None, Some(_)) | (None, Some(_), Some(_)) => {
                return Err(crate::invalid!("px_per_cell", "sizes the image by the grid: give it alone, without `width` or `preset`"));
            }
            (None, None, None) => return Err(crate::invalid!("width", "`preset` or `px_per_cell` must be given")),
            _ => {}
        }
        if let Some(dpi) = self.dpi {
            if !self.preset.is_some_and(Preset::is_print) {
                return Err(crate::invalid!("dpi", "applies only to a print preset"));
            }
            if !(1..=MAX_DPI).contains(&dpi) {
                return Err(crate::invalid!("dpi", "must be 1 to 2400"));
            }
        }
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

impl ExportPng {
    /// The image's width over `area`: `width`, or the widest that fits the preset's long and
    /// short sides, turned to the area's orientation. The width is rounded down, so the height
    /// [`raster_height`] rounds from it stays within the preset too; an area too narrow for that
    /// even one pixel wide, or a preset past the pixel ceiling, is refused, by the preset's name.
    fn width_over(&self, area: GridRect) -> Result<u32, ToolError> {
        let Some(preset) = self.preset else { return self.width.ok_or(crate::invalid!("width", "`preset` or `px_per_cell` must be given")) };
        let dpi = self.dpi.unwrap_or(DEFAULT_DPI);
        let (long, short) = preset.pixels(dpi);
        let (w, h) = sides(area)?;
        let (box_w, box_h) = if w >= h { (long, short) } else { (short, long) };
        let width = i128::from(box_w).min(i128::from(box_h) * w / h).max(1);
        let ceiling = || {
            ToolError::BadParams {
                detail: Message::new("`preset` {preset} at {dpi} dpi makes an image larger than {max} pixels a side, the largest that can be made; choose a lower `dpi` or a smaller preset")
                    .with("preset", fantasymapcraft_base::Arg::Literal(preset.name().to_owned()))
                    .with("dpi", dpi)
                    .with("max", MAX_RASTER_SIDE),
            }
        };
        let width = u32::try_from(width).ok().filter(|&n| n <= MAX_RASTER_SIDE).ok_or_else(ceiling)?;
        let height = raster_height(area, width).map_err(|_| ceiling())?;
        if u64::from(height) > box_h {
            return Err(ToolError::BadParams {
                detail: Message::new("the area is too narrow to fit `preset` {preset} at {dpi} dpi even one pixel wide; export a wider area or give a `width`")
                    .with("preset", fantasymapcraft_base::Arg::Literal(preset.name().to_owned()))
                    .with("dpi", dpi),
            });
        }
        Ok(width)
    }
}

/// `export.svg`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportSvg {
    /// The file to write.
    pub out: String,
    /// The size the document declares, fitted to a screen in pixels or to paper in millimetres or
    /// inches, its orientation following the area's; the area's size in map units when left out.
    #[serde(default)]
    pub preset: Option<Preset>,
    /// Pixels a cell of a Battle map's grid, 8 to 1024: the area widened outward to whole cells, and the
    /// document declares this many CSS pixels a cell; instead of `preset`.
    #[serde(default)]
    pub px_per_cell: Option<u32>,
    /// The resolution, 1 to 2400 dots per inch of the declared size (300 when left out), of the
    /// picture a rolled sheet is drawn as (D242); not used otherwise, which the result says.
    #[serde(default)]
    pub dpi: Option<u32>,
    /// The crop: the area to export, in map units; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// Whether to draw the Names layer; true when left out.
    #[serde(default = "shown")]
    pub text: bool,
    /// Whether to draw the Finish layer; true when left out.
    #[serde(default = "shown")]
    pub decorations: bool,
}

impl ParamType for ExportSvg {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)?;
        check_picture_dpi(self.dpi)?;
        check_document_cells(self.px_per_cell, self.preset)?;
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

/// `export.pdf`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdf {
    /// The file to write.
    pub out: String,
    /// The size the document declares, fitted to a screen in pixels or to paper in millimetres or
    /// inches, its orientation following the area's; the area's size in map units when left out.
    #[serde(default)]
    pub preset: Option<Preset>,
    /// Pixels a cell of a Battle map's grid, 8 to 1024: the area widened outward to whole cells, and the
    /// document declares this many CSS pixels a cell; instead of `preset`.
    #[serde(default)]
    pub px_per_cell: Option<u32>,
    /// The resolution, 1 to 2400 dots per inch of the page (300 when left out), of the picture a
    /// rolled sheet is drawn as (D242); not used otherwise, which the result says.
    #[serde(default)]
    pub dpi: Option<u32>,
    /// The crop: the area to export, in map units; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// Whether to draw the Names layer; true when left out.
    #[serde(default = "shown")]
    pub text: bool,
    /// Whether to draw the Finish layer; true when left out.
    #[serde(default = "shown")]
    pub decorations: bool,
}

impl ParamType for ExportPdf {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)?;
        check_picture_dpi(self.dpi)?;
        check_document_cells(self.px_per_cell, self.preset)?;
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

/// The longer side, in pixels, of a 3D model's picture whose `width` is left out: what graphics
/// cards in use all take.
pub const MODEL_PICTURE_SIDE: u32 = 4096;

/// `export.glb`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGlb {
    /// The file to write.
    pub out: String,
    /// The width in pixels, 1 to 16384, of the map's picture on the sheet; the height follows the
    /// area's proportions. 4096 pixels along the longer side when left out; many programs take no
    /// more than 8192 a side.
    #[serde(default)]
    pub width: Option<u32>,
    /// The crop: the area to export, in map units, as a flat sheet; the whole map when left out.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// Whether to draw the Names layer; true when left out.
    #[serde(default = "shown")]
    pub text: bool,
    /// Whether to draw the Finish layer; true when left out.
    #[serde(default = "shown")]
    pub decorations: bool,
}

impl ParamType for ExportGlb {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)?;
        if self.width.is_some_and(|w| !(1..=MAX_RASTER_SIDE).contains(&w)) {
            return Err(crate::invalid!("width", "is outside the image sizes that can be made"));
        }
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

impl ExportGlb {
    fn width_over(&self, area: GridRect) -> Result<u32, ToolError> {
        if let Some(width) = self.width {
            return Ok(width);
        }
        let (w, _) = fit(area, MODEL_PICTURE_SIDE.into(), MODEL_PICTURE_SIDE.into())?;
        u32::try_from(w).map_err(|_| ToolError::internal("A model's picture fits its side."))
    }
}

/// A rolled sheet's picture's `dpi` in an SVG or a PDF (D242): 1 to [`MAX_DPI`].
fn check_px_per_cell(px: Option<u32>) -> Result<(), ToolError> {
    match px {
        Some(px) if !(MIN_PX_PER_CELL..=MAX_PX_PER_CELL).contains(&px) => Err(crate::invalid!("px_per_cell", "must be 8 to 1024")),
        _ => Ok(()),
    }
}

/// An SVG's or a PDF's `px_per_cell`: in range, and not with a preset, which sizes the document another way.
fn check_document_cells(px: Option<u32>, preset: Option<Preset>) -> Result<(), ToolError> {
    check_px_per_cell(px)?;
    if px.is_some() && preset.is_some() {
        return Err(crate::invalid!("px_per_cell", "sizes the document by the grid: give it or `preset`, not both"));
    }
    Ok(())
}

/// `area` widened outward to whole cells of `side` quanta, the grid's lines on multiples of `side` from the
/// map's origin.
pub fn whole_cells(area: GridRect, side: i64) -> GridRect {
    let side = side.max(1);
    let down = |v: i64| v.div_euclid(side) * side;
    let up = |v: i64| -(-v).div_euclid(side) * side;
    let (lo, hi) = (area.min(), area.max());
    GridRect::new(GridPoint::new(down(lo.x), down(lo.y)), GridPoint::new(up(hi.x), up(hi.y)))
}

/// An export sized by a Battle map's grid: `px` pixels a cell of `side` quanta, `across` by `down` cells.
#[derive(Clone, Copy, Debug)]
struct Grid {
    px: u32,
    side: i64,
    across: i64,
    down: i64,
}

impl Grid {
    /// The grid of a whole-cell `area` of cells `side` quanta, at `px` pixels a cell.
    fn of(area: GridRect, side: i64, px: u32) -> Grid {
        let side = side.max(1);
        Grid { px, side, across: (area.max().x - area.min().x) / side, down: (area.max().y - area.min().y) / side }
    }

    /// The image's width and height in pixels: whole cells, each `px` square; refused past the pixel
    /// ceiling either way.
    fn pixels(&self) -> Result<(u32, u32), ToolError> {
        let (across, down) = (i128::from(self.across) * i128::from(self.px), i128::from(self.down) * i128::from(self.px));
        let side = |n: i128| u32::try_from(n).ok().filter(|&n| (1..=MAX_RASTER_SIDE).contains(&n));
        match (side(across), side(down)) {
            (Some(width), Some(height)) => Ok((width, height)),
            _ => Err(ToolError::BadParams {
                detail: Message::new(
                    "`px_per_cell` {px} makes the image {across} by {down} pixels, past {max} a side, the largest that can be made; give fewer pixels a cell or a smaller `area`",
                )
                .with("px", self.px)
                .with("across", fantasymapcraft_base::Arg::Literal(across.to_string()))
                .with("down", fantasymapcraft_base::Arg::Literal(down.to_string()))
                .with("max", MAX_RASTER_SIDE),
            }),
        }
    }

    /// The size an SVG or a PDF declares: its pixels, as CSS pixels.
    fn size(&self) -> Result<Size, ToolError> {
        let (width, height) = self.pixels()?;
        Ok(Size { width: f64::from(width), height: f64::from(height), unit: Unit::Px })
    }
}

fn check_picture_dpi(dpi: Option<u32>) -> Result<(), ToolError> {
    match dpi {
        Some(dpi) if !(1..=MAX_DPI).contains(&dpi) => Err(crate::invalid!("dpi", "must be 1 to 2400")),
        _ => Ok(()),
    }
}

/// The width in pixels of a rolled sheet's picture in a document of `area` declaring `size` (the
/// area's map units as CSS pixels when `None`, 96 to the inch) at `dpi` (D242): its declared width
/// in inches times `dpi`, or the widest a rolled view can be drawn ([`fits`]) when that is larger.
fn picture_width(area: GridRect, size: Option<Size>, dpi: u32) -> Result<u32, ToolError> {
    let (w, _) = sides(area)?;
    let inches = match size {
        None => w as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64 / 96.0,
        Some(s) => {
            s.width
                / match s.unit {
                    Unit::Px => 96.0,
                    Unit::Mm => 25.4,
                    Unit::In => 1.0,
                }
        }
    };
    if !inches.is_finite() {
        return Err(crate::invalid!("preset", "gives a size that is not a number"));
    }
    let want = (inches * f64::from(dpi)).round().clamp(1.0, f64::from(MAX_RASTER_SIDE)) as u32;
    widest(area, want, &|width, height| fits(width, height))
}

/// The widest picture of `area` at most `want` pixels wide whose size `takes` (a narrower one is
/// never taller, so what takes a width takes every narrower one).
fn widest(area: GridRect, want: u32, takes: &dyn Fn(u32, u32) -> bool) -> Result<u32, ToolError> {
    let takes = |width: u32| raster_height(area, width).is_ok_and(|height| takes(width, height));
    if !takes(1) {
        return Err(crate::invalid!("area", "is too narrow to be drawn rolled"));
    }
    // The widest that takes, at most `want`: a narrower picture is never taller.
    let (mut lo, mut hi) = (1, want);
    while lo < hi {
        let mid = hi - (hi - lo) / 2;
        if takes(mid) { lo = mid } else { hi = mid - 1 }
    }
    Ok(lo)
}

/// The size an SVG of `area` declares for `preset`.
fn svg_size(preset: Preset, area: GridRect) -> Result<Size, ToolError> {
    let (long, short, unit) = preset.sheet();
    let (w, h) = fit(area, long, short)?;
    // At most 384000 hundredths, exact in f64.
    let units = |n: i128| u32::try_from(n).map(|n| f64::from(n) / 100.0).map_err(|_| ToolError::internal("A preset's size fits a u32."));
    Ok(Size { width: units(w)?, height: units(h)?, unit })
}

/// The core layers of a `kind` map an export leaves out: Names (a Battle map's Notes) without `text`, Finish without
/// `decorations`.
pub fn left_out(kind: MapKind, text: bool, decorations: bool) -> Vec<CoreKind> {
    use CoreKind::{BattleNotes, CityFinish, CityNames, WorldFinish, WorldNames};
    let off = |k: &CoreKind| (!text && matches!(k, WorldNames | CityNames | BattleNotes)) || (!decorations && matches!(k, WorldFinish | CityFinish));
    kind.core_kinds().iter().copied().filter(off).collect()
}

/// `list` without the groups of the core layers in `out`, the rest kept in order (their geometry
/// shared, not copied); `None` when it has none of them.
pub fn without_layers(list: &DisplayList, out: &[CoreKind]) -> Result<Option<DisplayList>, DeriveError> {
    let dropped = |i: &Item| matches!(i, Item::Group { layer, .. } if out.contains(layer));
    if !list.items().iter().any(dropped) {
        return Ok(None);
    }
    let items = list.items().iter().filter(|i| !dropped(i)).cloned().collect();
    DisplayList::new(items, list.defs().clone(), list.view_id(), list.lod()).map(Some)
}

/// The core layer a notice is about, if one.
fn notice_layer(n: &Notice) -> Option<CoreKind> {
    match n {
        Notice::MissingRole { layer, .. }
        | Notice::FlatRegions { layer }
        | Notice::NotDrawn { layer, .. }
        | Notice::NoRoom { layer, .. }
        | Notice::Simplified { layer, .. }
        | Notice::Refused { layer, .. }
        | Notice::MissingFont { layer, .. }
        | Notice::NoFonts { layer, .. }
        | Notice::BlankLabels { layer, .. }
        | Notice::LabelsPlainer { layer, .. }
        | Notice::LabelWarnings { layer, .. }
        | Notice::LowContrast { layer, .. }
        | Notice::Undrawable { layer, .. } => Some(*layer),
        _ => None,
    }
}

/// Why an export did not finish: the destination, or the drawing and encoding.
enum Failure {
    File(IoRefusal),
    Export(ExportError),
}

impl From<IoRefusal> for Failure {
    fn from(e: IoRefusal) -> Self {
        Failure::File(e)
    }
}

impl Failure {
    fn into_error(self) -> ToolError {
        match self {
            Failure::File(e) => ToolError::file(&e),
            Failure::Export(ExportError::Render(fantasymapcraft_render::RenderError::Cancelled)) => ToolError::Cancelled,
            Failure::Export(ExportError::OverBudget { needed, allowance }) => ToolError::OverBudget { needed, budget: allowance },
            Failure::Export(e) => ToolError::from_explain(&e),
        }
    }
}

/// The width and height of `area`, in quanta; refused when empty.
fn sides(area: GridRect) -> Result<(i128, i128), ToolError> {
    let (w, h) = (i128::from(area.max().x) - i128::from(area.min().x), i128::from(area.max().y) - i128::from(area.min().y));
    if w <= 0 || h <= 0 {
        return Err(crate::invalid!("area", "is empty"));
    }
    Ok((w, h))
}

/// The height of a raster `width` pixels wide with `area`'s proportions, rounded to the nearest
/// pixel and at least one; refused past the pixel ceiling.
fn raster_height(area: GridRect, width: u32) -> Result<u32, ToolError> {
    let (w, h) = sides(area)?;
    let height = i128::from(width).checked_mul(h).and_then(|n| n.checked_add(w / 2)).map(|n| (n / w).max(1));
    match height.and_then(|n| u32::try_from(n).ok()) {
        Some(n) if n <= MAX_RASTER_SIDE => Ok(n),
        _ => Err(crate::invalid!("width", "makes the image taller than 16384 pixels, the largest that can be made; export a smaller width or a wider area")),
    }
}

/// The checked destination, the image's width (a raster's) and the display list of the area to
/// export (the whole map when none), without the core layers left out.
struct Job {
    dest: fantasymapcraft_base::io::ReplaceTarget,
    /// What was there before anything was drawn: all that is written over.
    found: fantasymapcraft_base::io::Found,
    area: GridRect,
    /// The area asked for, before it was widened to whole cells.
    asked: GridRect,
    /// What the list holds, when that is more than `area`: the flat sheet a rolled view is drawn with.
    flat: Option<GridRect>,
    grid: Option<Grid>,
    width: Option<u32>,
    left_out: Vec<CoreKind>,
    built: Built,
    /// The file written is its owner's alone now ([`fantasymapcraft_base::io::Access`]).
    owner_only: std::sync::atomic::AtomicBool,
}

impl Job {
    /// Writes the export's file as `write` gives it, over what was there when it was asked for and nothing else.
    fn put(&self, write: impl FnOnce(&mut dyn Sink) -> Result<(), Failure>) -> Result<(), Failure> {
        let access = self.dest.write_durable_over_with(self.found, write)?;
        self.owner_only.store(access == Access::OwnerOnly, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

/// What an export asks for besides its file.
struct Ask<'a> {
    area: Option<MapRect>,
    text: bool,
    decorations: bool,
    /// A raster's width over the area.
    width: Option<&'a dyn Fn(GridRect) -> Result<u32, ToolError>>,
    /// Pixels a cell of a Battle map's grid: the area widened to whole cells, a raster as wide as they are.
    px_per_cell: Option<u32>,
    /// Core layers left out besides those `text` and `decorations` say.
    leave: &'a [CoreKind],
    /// The map to draw in the transaction's place: it as a tabletop's players see it.
    drawn: Option<&'a fantasymapcraft_doc::Map>,
    /// How the whole map on a rolled sheet that reaches past it (D330) is shown.
    beyond: Beyond,
}

/// What an export of a whole map covers where its rolled sheet reaches past its page (D330).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beyond {
    /// The page alone: it is not drawn rolled.
    Page,
    /// The page, the rolls and their shadows, as a picture shows them, where a picture so large can be drawn rolled.
    Seen,
    /// The whole sheet, flat, for a model to roll.
    Sheet,
}

/// Resolves the image's size and the destination through the caller's authority (before any
/// drawing), then builds the display list of `area` on the pinned map, without the layers the
/// toggles leave out.
fn prepare(tx: &Tx<'_>, authority: &Authority, out: &str, ask: &Ask<'_>) -> Result<(Job, Option<Target>), ToolError> {
    let map = tx.map()?;
    let look = tx.look()?;
    let asked = match ask.area {
        Some(r) => r.to_grid(&map.meta().limits)?,
        None => map.meta().extent,
    };
    let (area, grid) = match ask.px_per_cell {
        None => (asked, None),
        Some(_) if map.kind() != MapKind::Battle => return Err(crate::invalid!("px_per_cell", "is for Battle maps, which have a grid")),
        Some(px) => {
            let area = whole_cells(asked, map.cell_side());
            let grid = Grid::of(area, map.cell_side(), px);
            grid.pixels()?;
            (area, Some(grid))
        }
    };
    let sheet = if ask.area.is_none() && grid.is_none() { fantasymapcraft_derive::rolled::beyond(map) } else { None };
    // Drawn flat when it is too large to be drawn rolled, higher than a picture can be included, and then of its page.
    let drawn_rolled = |area: GridRect, flat: GridRect| {
        let Some(width) = ask.width else { return true };
        let size = width(area).and_then(|width| Ok([width, raster_height(area, width)?]));
        size.is_ok_and(|[width, height]| fits(width, height) && flat_size(Some(flat), area, [width, height]).is_some())
    };
    let (area, flat) = match (sheet, ask.beyond) {
        (Some(b), Beyond::Seen) => {
            let (s, v) = (b.sheet, b.seen);
            let flat = GridRect::new(
                fantasymapcraft_geom::GridPoint::new(s.min().x.min(v.min().x), s.min().y.min(v.min().y)),
                fantasymapcraft_geom::GridPoint::new(s.max().x.max(v.max().x), s.max().y.max(v.max().y)),
            );
            if drawn_rolled(v, flat) { (v, Some(flat)) } else { (area, None) }
        }
        (Some(b), Beyond::Sheet) => (b.sheet, None),
        _ => (area, None),
    };
    let (width, target) = match (ask.width, grid) {
        (None, _) => (None, None),
        (Some(_), Some(grid)) => {
            let (width, height) = grid.pixels()?;
            (Some(width), Some(Target::raster(area, width, height).map_err(|e| ToolError::from_explain(&e))?))
        }
        (Some(width), None) => {
            let width = width(area)?;
            (Some(width), Some(Target::raster(area, width, raster_height(area, width)?).map_err(|e| ToolError::from_explain(&e))?))
        }
    };
    let files = authority.files(tx.tool())?;
    let dest = files.replace_target(&PathRequest::new(out).map_err(|e| ToolError::file(&e))?).map_err(|e| ToolError::file(&e))?;
    let found = crate::destination::no_map(&dest).map_err(|why| match why {
        crate::destination::Unclaimed::File(e) => ToolError::file(&e),
        _ => ToolError::Failed(
            Message::new("{out} is a map file, which an export does not replace: give another name.")
                .with("out", fantasymapcraft_base::Arg::Text(out.to_owned())),
        ),
    })?;
    let mut left_out = left_out(map.kind(), ask.text, ask.decorations);
    left_out.extend(ask.leave);
    let mut built = {
        let phase = Phase { job: tx.progress(), from: 0, to: BUILD_SHARE };
        let mut work = Work::new(super::list_budget(), tx.cancel(), &phase);
        super::display_list(tx, ask.drawn.unwrap_or(map), look, flat.unwrap_or(area), &mut work).map_err(|e| match e {
            DeriveError::Cancelled => ToolError::Cancelled,
            e => ToolError::from_explain(&e),
        })?
    };
    if !left_out.is_empty() {
        if let Some(list) = without_layers(&built.list, &left_out).map_err(|e| ToolError::from_explain(&e))? {
            built.list = list;
        }
        built.notices.retain(|n| !notice_layer(n).is_some_and(|l| left_out.contains(&l)));
    }
    Ok((Job { dest, found, area, asked, flat, grid, width, left_out, built, owner_only: Default::default() }, target))
}

fn finish(job: &Job, out: &str, extra: Value) -> Outcome {
    let mut notices: Vec<_> = job.built.notices.iter().map(Explain::message).collect();
    if job.owner_only.load(std::sync::atomic::Ordering::Relaxed) {
        notices.extend(Access::OwnerOnly.told());
    }
    let mut cells = None;
    if let Some(g) = job.grid {
        let widened = job.area != job.asked;
        if widened {
            notices.push(
                Message::new("The area was widened to whole cells of the grid, {across} by {down}, so the grid lines up; the margin past the map's edge shows only what reaches past it.")
                    .with("across", g.across)
                    .with("down", g.down),
            );
        }
        let side = fantasymapcraft_geom::GridPoint::new(g.side, 0).to_mu().0.0;
        cells = Some(json!({ "px_per_cell": g.px, "across": g.across, "down": g.down, "side_mu": side, "widened": widened, "asked": rect_json(job.asked) }));
    }
    let left_out: Vec<_> = job.left_out.iter().map(|k| k.id()).collect();
    let mut value = json!({ "out": out, "area": rect_json(job.area), "left_out": left_out, "notices": notices.iter().map(english).collect::<Vec<_>>() });
    if let Some(cells) = cells {
        value["cells"] = cells;
    }
    if let (Value::Object(v), Value::Object(e)) = (&mut value, extra) {
        v.extend(e);
    }
    Outcome { value, image: None, notices, status: Status::Ready }
}

fn export_png(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ExportPng>(params)?;
    let ask = Ask {
        area: p.area,
        text: p.text,
        decorations: p.decorations,
        width: Some(&|area| p.width_over(area)),
        px_per_cell: p.px_per_cell,
        leave: &[],
        drawn: None,
        beyond: Beyond::Seen,
    };
    let (job, target) = prepare(tx, authority, &p.out, &ask)?;
    let (target, width) = target.zip(job.width).ok_or(ToolError::internal("A raster export has a raster target."))?;
    let memory = tx.job_memory().ok_or(ToolError::internal("An export runs as a job."))?;
    // A rolled sheet is drawn rolled when the whole map is exported (D239 RP2d) at a size the
    // rolled view takes; a part of the map, a larger picture or a roll that cannot be made is drawn
    // flat, and the notice that the roll is not drawn stays.
    let rolled = match (p.area, job.grid) {
        // A sheet that reaches past its map is drawn rolled in what shows the rolls, or not at all ([`prepare`]).
        (None, None) if fits(width, raster_height(job.area, width)?) && (job.flat.is_some() || fantasymapcraft_derive::rolled::beyond(tx.map()?).is_none()) => {
            rolled_paper(tx)?
        }
        _ => None,
    };
    let phase = Phase { job: tx.progress(), from: if rolled.is_some() { ROLLING } else { BUILD_SHARE }, to: PER_MILLE };
    let mut drawing = 0;
    job.put(|sink| {
        drawing = match &rolled {
            None => {
                write_png_within(&job.built.list, target, sink, &Threads::up_to(DRAWING), tx.cancel(), &phase, memory.allowance).map_err(Failure::Export)?
            }
            // The mesh is in what the job was admitted for (`making_bytes`).
            Some(paper) => {
                let m = &paper.mesh;
                let surface = Surface { positions: &m.positions, flat: &m.flat, normals: &m.normals, triangles: &m.triangles, rim: &m.rim };
                let zones: Vec<Zone> = paper.starts.iter().map(|&(origin, outward)| Zone { origin, outward }).collect();
                let rolled = Rolled { surface: &surface, zones: &zones, back: paper.back, flat: job.flat };
                write_rolled_png_within(&job.built.list, target, (rolled, &Threads::up_to(SHADING)), sink, tx.cancel(), &phase, memory.allowance)
                    .map_err(Failure::Export)?
            }
        };
        Ok(())
    })
    .map_err(Failure::into_error)?;
    tx.progress().report(PER_MILLE, PER_MILLE);
    let height = match job.grid {
        Some(grid) => grid.pixels()?.1,
        None => raster_height(job.area, width)?,
    };
    let admitted = memory.admitted.saturating_add(drawing);
    let mut extra = json!({ "format": "png", "width": width, "height": height, "memory": { "admitted": admitted }, "rolled": rolled.is_some() });
    let mut job = job;
    if rolled.is_some() {
        job.built.notices.retain(|n| !matches!(n, Notice::PaperNotDrawn { what } if what.param() == "paper.roll"));
    }
    if let Some(preset) = p.preset {
        extra["preset"] = json!(preset.name());
        if preset.is_print() {
            extra["dpi"] = json!(p.dpi.unwrap_or(DEFAULT_DPI));
        }
    }
    Ok(finish(&job, &p.out, extra))
}

/// The most threads a picture is drawn on: no more parts of it are drawn at once (`write_png_within`).
const DRAWING: usize = 8;

/// The most threads a rolled sheet's picture is shaded on.
const SHADING: usize = 8;

/// Where a rolled sheet is made, in progress: from the list's share to a tenth of the rest.
const ROLLING: u64 = BUILD_SHARE + (PER_MILLE - BUILD_SHARE) / 10;

/// The map's rolled sheet (D239 RP2d), `None` when its paper lies flat or the roll cannot be made.
fn rolled_paper(tx: &mut Tx<'_>) -> Result<Option<fantasymapcraft_derive::RolledPaper>, ToolError> {
    let map = tx.map()?;
    let roll_phase = Phase { job: tx.progress(), from: BUILD_SHARE, to: ROLLING };
    let mut work = Work::new(super::list_budget(), tx.cancel(), &roll_phase);
    match fantasymapcraft_derive::rolled_paper(map, &fantasymapcraft_derive::InOrder, &mut work) {
        Ok(rolled) => Ok(rolled),
        Err(DeriveError::Cancelled) => Err(ToolError::Cancelled),
        Err(_) => Ok(None),
    }
}

/// How many times a rolled document is drawn again narrower when its flat picture's parts do not
/// fit beside it (they are known only once its scene is prepared).
const NARROWER_TRIES: usize = 3;

/// An SVG or a PDF of the whole map whose sheet is rolled, drawn as one picture of it (D242), at
/// `dpi` over the size it declares, or narrower when a rolled view cannot be drawn that large or
/// that large does not fit the job's memory (said); `None`, with nothing written, when the paper
/// lies flat, the roll cannot be made, or a part of the map is asked for. Its result's extra
/// fields and what it says.
fn rolled_document(tx: &mut Tx<'_>, job: &Job, whole: bool, document: Document<'_>, dpi: Option<u32>) -> Result<Option<(Value, Option<Message>)>, ToolError> {
    let size = match document {
        Document::Svg(size) | Document::Pdf(size, _) => size,
    };
    if !whole {
        return Ok(None);
    }
    let Some(paper) = rolled_paper(tx)? else { return Ok(None) };
    let dpi = dpi.unwrap_or(DEFAULT_DPI);
    let asked = picture_width(job.area, size, dpi)?;
    let memory = tx.job_memory().ok_or(ToolError::internal("An export runs as a job."))?;
    let fits_memory = |width, height| {
        flat_size(job.flat, job.area, [width, height])
            .is_some_and(|under| fantasymapcraft_render::rolled::document_bytes([width, height], under, document) <= memory.allowance)
    };
    let mut width = widest(job.area, asked, &fits_memory)?;
    let phase = Phase { job: tx.progress(), from: ROLLING, to: PER_MILLE };
    let mut tries = 0;
    let (drawing, height) = loop {
        let height = raster_height(job.area, width)?;
        let target = Target::raster(job.area, width, height).map_err(|e| ToolError::from_explain(&e))?;
        let mut drawing = 0;
        let written = job.put(|sink| {
            let m = &paper.mesh;
            let surface = Surface { positions: &m.positions, flat: &m.flat, normals: &m.normals, triangles: &m.triangles, rim: &m.rim };
            let zones: Vec<Zone> = paper.starts.iter().map(|&(origin, outward)| Zone { origin, outward }).collect();
            let rolled = Rolled { surface: &surface, zones: &zones, back: paper.back, flat: job.flat };
            // The mesh is in what the job was admitted for (`making_bytes`).
            drawing = write_rolled_document_within(
                &job.built.list,
                Out { target, document },
                (rolled, &Threads::up_to(SHADING)),
                sink,
                tx.cancel(),
                &phase,
                memory.allowance,
            )
            .map_err(Failure::Export)?;
            Ok(())
        });
        match written {
            Ok(()) => break (drawing, height),
            // Refused before anything was drawn: narrower, in proportion to what was short.
            Err(Failure::Export(ExportError::OverBudget { needed, allowance })) if tries < NARROWER_TRIES && width > 1 => {
                tries += 1;
                let scaled = u64::from(width).saturating_mul(allowance) / needed.max(1) * 9 / 10;
                width = u32::try_from(scaled).unwrap_or(u32::MAX).clamp(1, width - 1);
            }
            Err(e) => return Err(e.into_error()),
        }
    };
    tx.progress().report(PER_MILLE, PER_MILLE);
    let smaller = (width < asked).then(|| {
        Message::new("The rolled sheet's picture is {width} pixels wide, fewer than {dpi} dpi asks for ({asked}): that is the most the export can draw rolled in the memory it has. A lower `dpi` asks for less.")
            .with("width", width)
            .with("dpi", dpi)
            .with("asked", asked)
    });
    let extra = json!({ "memory": { "admitted": memory.admitted.saturating_add(drawing) }, "rolled": true, "dpi": dpi, "picture": { "width": width, "height": height } });
    Ok(Some((extra, smaller)))
}

/// A finished SVG or PDF job's result: drawn rolled (`rolled`, its extra fields) or flat, its
/// `extra` fields beside; a roll drawn is no longer said to be missing, and a `dpi` given for a
/// document with no picture is said to be unused.
fn document_outcome(mut job: Job, out: &str, mut extra: Value, rolled: Option<(Value, Option<Message>)>, dpi: Option<u32>) -> Outcome {
    let drawn = rolled.is_some();
    let (rolled, smaller) = rolled.map_or((None, None), |(r, m)| (Some(r), m));
    match (rolled, &mut extra) {
        (Some(Value::Object(r)), Value::Object(e)) => e.extend(r),
        (_, Value::Object(e)) => {
            e.insert("rolled".to_owned(), json!(false));
        }
        _ => {}
    }
    if drawn {
        job.built.notices.retain(|n| !matches!(n, Notice::PaperNotDrawn { what } if what.param() == "paper.roll"));
    }
    let mut outcome = finish(&job, out, extra);
    let unused =
        (!drawn && dpi.is_some()).then(|| Message::new("`dpi` was not used: only a rolled sheet, exported whole, is drawn as a picture in this document."));
    for said in [unused, smaller].into_iter().flatten() {
        if let Some(notices) = outcome.value["notices"].as_array_mut() {
            notices.push(json!(english(&said)));
        }
        outcome.notices.push(said);
    }
    outcome
}

fn export_svg(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ExportSvg>(params)?;
    let ask =
        Ask { area: p.area, text: p.text, decorations: p.decorations, width: None, px_per_cell: p.px_per_cell, leave: &[], drawn: None, beyond: Beyond::Seen };
    let (job, _) = prepare(tx, authority, &p.out, &ask)?;
    let size = match job.grid {
        Some(grid) => Some(grid.size()?),
        None => p.preset.map(|preset| svg_size(preset, job.area)).transpose()?,
    };
    let rolled = rolled_document(tx, &job, p.area.is_none() && job.grid.is_none(), Document::Svg(size), p.dpi)?;
    if rolled.is_none() {
        let phase = Phase { job: tx.progress(), from: BUILD_SHARE, to: PER_MILLE };
        job.put(|sink| write_svg_sized(&job.built.list, job.area, size, sink, tx.cancel(), &phase).map_err(Failure::Export)).map_err(Failure::into_error)?;
        tx.progress().report(PER_MILLE, PER_MILLE);
    }
    let admitted = tx.job_memory().map_or(0, |m| m.admitted);
    let mut extra = json!({ "format": "svg", "memory": { "admitted": admitted } });
    if let Some(size) = size {
        if let Some(preset) = p.preset {
            extra["preset"] = json!(preset.name());
        }
        extra["size"] = json!({ "width": size.width, "height": size.height, "unit": size.unit.name() });
    }
    Ok(document_outcome(job, &p.out, extra, rolled, p.dpi))
}

fn export_pdf(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ExportPdf>(params)?;
    let ask =
        Ask { area: p.area, text: p.text, decorations: p.decorations, width: None, px_per_cell: p.px_per_cell, leave: &[], drawn: None, beyond: Beyond::Seen };
    let (job, _) = prepare(tx, authority, &p.out, &ask)?;
    let size = match job.grid {
        Some(grid) => Some(grid.size()?),
        None => p.preset.map(|preset| svg_size(preset, job.area)).transpose()?,
    };
    // A map exported without its names keeps its own to itself too.
    let title = tx.map()?.meta().title.clone();
    let title = (p.text && title != super::map::UNTITLED).then_some(title.as_str());
    let rolled = rolled_document(tx, &job, p.area.is_none() && job.grid.is_none(), Document::Pdf(size, title), p.dpi)?;
    let memory = tx.job_memory().ok_or(ToolError::internal("An export runs as a job."))?;
    let mut admitted = memory.admitted;
    if rolled.is_none() {
        let phase = Phase { job: tx.progress(), from: BUILD_SHARE, to: PER_MILLE };
        let drawing = fantasymapcraft_render::pdf::required_bytes(&job.built.list, tx.cancel()).map_err(|e| Failure::Export(e.into()).into_error())?;
        if drawing > memory.allowance {
            return Err(ToolError::OverBudget { needed: drawing, budget: memory.allowance });
        }
        job.put(|sink| write_pdf_sized(&job.built.list, job.area, size, title, sink, tx.cancel(), &phase).map_err(Failure::Export))
            .map_err(Failure::into_error)?;
        tx.progress().report(PER_MILLE, PER_MILLE);
        admitted = admitted.saturating_add(drawing);
    }
    let mut extra = json!({ "format": "pdf", "memory": { "admitted": admitted } });
    if let Some(size) = size {
        if let Some(preset) = p.preset {
            extra["preset"] = json!(preset.name());
        }
        extra["size"] = json!({ "width": size.width, "height": size.height, "unit": size.unit.name() });
    }
    Ok(document_outcome(job, &p.out, extra, rolled, p.dpi))
}

fn export_glb(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ExportGlb>(params)?;
    let ask = Ask {
        area: p.area,
        text: p.text,
        decorations: p.decorations,
        width: Some(&|area| p.width_over(area)),
        px_per_cell: None,
        leave: &[],
        drawn: None,
        beyond: Beyond::Sheet,
    };
    let (mut job, target) = prepare(tx, authority, &p.out, &ask)?;
    let (target, width) = target.zip(job.width).ok_or(ToolError::internal("A raster export has a raster target."))?;
    let memory = tx.job_memory().ok_or(ToolError::internal("An export runs as a job."))?;
    // Rolled as its pictures are (D239 RP2d): when the whole map is exported; a part of it, or a
    // roll that cannot be made, lies flat, and the notice that the roll is not drawn stays.
    let rolled = if p.area.is_none() { rolled_paper(tx)?.filter(|r| !r.mesh.triangles.is_empty()) } else { None };
    let back = fantasymapcraft_derive::paper_back(tx.map()?);
    // The flat part's cells merged: a 3D program needs the fine ones only on the roll (#809).
    let faces = rolled.as_ref().map(|r| r.mesh.merged());
    let phase = Phase { job: tx.progress(), from: if rolled.is_some() { ROLLING } else { BUILD_SHARE }, to: PER_MILLE };
    let mut drawing = 0;
    job.put(|sink| {
        // The mesh is in what the job was admitted for (`making_bytes`, twice the mesh: its
        // faces merged are no more than it has).
        let surface = rolled.as_ref().map(|r| &r.mesh).zip(faces.as_deref()).map(|(m, faces)| Surface {
            positions: &m.positions,
            flat: &m.flat,
            normals: &m.normals,
            triangles: faces,
            rim: &m.rim,
        });
        let sheet = glb::Sheet { rolled: surface.as_ref(), back };
        drawing = write_glb_within(&job.built.list, target, sheet, sink, tx.cancel(), &phase, memory.allowance).map_err(Failure::Export)?;
        Ok(())
    })
    .map_err(Failure::into_error)?;
    tx.progress().report(PER_MILLE, PER_MILLE);
    if rolled.is_some() {
        job.built.notices.retain(|n| !matches!(n, Notice::PaperNotDrawn { what } if what.param() == "paper.roll"));
    }
    let (w, h) = sides(job.area)?;
    let metres = |quanta: i128| quanta as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64 * glb::METRES_PER_MU;
    let extra = json!({
        "format": "glb",
        "rolled": rolled.is_some(),
        "picture": { "width": width, "height": raster_height(job.area, width)? },
        "size": { "width": metres(w), "height": metres(h), "unit": "m" },
        "memory": { "admitted": memory.admitted.saturating_add(drawing) },
    });
    Ok(finish(&job, &p.out, extra))
}

/// Why `export.again` has nothing to repeat.
pub(crate) fn nothing_yet() -> ToolError {
    ToolError::Failed(Message::new("Nothing has been exported in this session yet, so there is no export to repeat: export the map first."))
}

/// Never called with an export to repeat: the registry runs the session's last export in its
/// place ([`Last`]).
fn through_last(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Err(nothing_yet())
}

fn automation(authority: &Authority) -> bool {
    authority.caller() == crate::Caller::Mcp
}

/// A last export: the authority it ran under, its command and parameters.
type Exported = (Authority, &'static str, Value);

/// The last export that succeeded in a session, the user's and automation's apart, which
/// `export.again` repeats: the user's button repeats the user's, whatever automation exported since. An automation client's is
/// its own only, with its files: another's destination would mean another place under this one's
/// folders. Session state, never the document's. A job prepared to run off the session shares
/// the slot and records itself when it succeeds; a cloned session gets a slot of its own. The lock
/// is held only to copy or replace the value, so it never waits long (a `RwLock`: `std::sync::Mutex`
/// is banned here and `platform::sync::Mutex` does not exist yet).
#[derive(Debug, Default)]
pub(crate) struct Last(Arc<RwLock<Vec<Exported>>>);

impl Clone for Last {
    fn clone(&self) -> Self {
        Last(Arc::new(RwLock::new(self.0.read().unwrap_or_else(PoisonError::into_inner).clone())))
    }
}

impl Last {
    pub(crate) fn get(&self, authority: &Authority) -> Option<(&'static str, Value)> {
        let all = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let (_, tool, params) = all.iter().find(|(by, ..)| automation(by) == automation(authority) && (!automation(by) || by.same_files(authority)))?;
        Some((tool, params.clone()))
    }

    /// The same slot, for a job of the session that `tool` is: `None` for a command that is not an export.
    pub(crate) fn share_for(&self, tool: &str) -> Option<Last> {
        SPECS.iter().any(|s| s.id == tool && s.id != AGAIN && s.effects.contains(Effects::WRITES_FILES)).then(|| Last(Arc::clone(&self.0)))
    }

    pub(crate) fn record(&self, authority: &Authority, tool: &'static str, params: Value) {
        let mut all = self.0.write().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(by, ..)| automation(by) != automation(authority));
        all.push((authority.clone(), tool, params));
    }
}

/// The progress of the whole job: the first tenth for the display list, the rest for drawing and
/// writing.
const PER_MILLE: u64 = 1000;
const BUILD_SHARE: u64 = 100;

/// One phase of a job, reported as its share `[from, to)` of the job's 0 to 1000, so the job's
/// progress only rises across phases.
struct Phase<'a> {
    job: &'a dyn Progress,
    from: u64,
    to: u64,
}

impl Progress for Phase<'_> {
    fn report(&self, done: u64, total: u64) {
        let span = self.to.saturating_sub(self.from);
        let part = if total == 0 { span } else { u64::try_from(u128::from(done.min(total)) * u128::from(span) / u128::from(total)).unwrap_or(span) };
        self.job.report(self.from.saturating_add(part), PER_MILLE);
    }
}

/// Bytes per stored vertex at least: a grid point is two `i64`s. The measured map divided by this
/// bounds stored outline vertices, not expanded symbol geometry or pattern uses.
const STORED_VERTEX: u64 = 16;
/// Bytes per vertex the display list and what it is prepared into may hold at once, as requested
/// live heap, every growable buffer counted at three times its most elements (its doubled capacity
/// and, while it moves, the old block: `fantasymapcraft_render::memory`): the display list's own
/// copy of the geometry (grid points, 16 bytes: 48), the prepared scene's (`f64` pairs, 16 bytes:
/// 48), the preparation's scratch for the shape at hand, clipped and snapped (two copies: 96), and
/// the headers of rings and shapes (a `Vec` of 24 bytes and a shape of at most 64, at most one per
/// three vertices since a ring has three at least: 30, three times: 90), rounded up to 288.
const LIST_PER_VERTEX: u64 = 288;
/// The fixed part of the list and the scene, and of an SVG writer's buffers.
const LIST_FIXED: u64 = 1 << 20;
/// How many items and vertices a display list of at most `bytes` may have, and what is prepared of it.
pub(crate) fn list_steps(bytes: u64) -> u64 {
    bytes.saturating_sub(LIST_FIXED) / LIST_PER_VERTEX
}

/// Bytes per vertex an SVG adds to the display list: its writer streams, holding the text of one
/// item at a time (at most 32 bytes a vertex, three times).
const SVG_PER_VERTEX: u64 = 96;

/// The memory an export is admitted for before anything of it is allocated (§3.3): the display
/// list and, for a PNG, the prepared scene, bounded from the measured map (`map_bytes`, which bounds
/// its vertices); an SVG's writer too. A PNG's drawing is planned within what the budget leaves
/// beside this, from the prepared scene, before it is drawn ([`fantasymapcraft_render::memory`]).
/// PDF admits this display-list estimate, then checks render’s expanded writer estimate against
/// the remaining allowance (inline symbols and patterns cannot be inferred from map bytes).
/// A 3D model's picture is a PNG, drawn and held within what the budget leaves beside this.
/// A map with paper adds its sheet's bound, from what the paper asks for (`derive::rolled::sheet_bytes`,
/// #780): the sheet and its marks are in the list, and not in the map's bytes. It has room beside
/// them, once they are made, for an SVG's text of the longest mark.
/// So does a travel grid's bound (`derive::travel_grid_points`): the map stores its size, not its cells.
/// A PNG, SVG, PDF or 3D model of a whole map whose paper is rolled adds the rolled sheet's bound
/// (`making_bytes`, D239 RP2d, D242): what making it holds (a sheet of its own, its rolls and
/// mesh), the mesh while it is drawn included; its picture is drawn within what the budget leaves
/// beside this. Its size is not known here, so a PNG too large to be drawn rolled, drawn flat, is
/// admitted for the roll too.
/// All four are checked against counted allocations by `tests/memory`. 0 for other commands.
/// With a layer left out, the list is copied without it ([`without_layers`]) while the original is
/// alive: its items again, at most one an item per vertex (a path has three at least, and each is
/// in one object group at most).
pub(crate) fn job_bytes(tool: &str, params: &Value, map: Option<&fantasymapcraft_doc::Map>, map_bytes: u64) -> u64 {
    use fantasymapcraft_derive::rolled::{making_bytes, sheet_bytes};
    // A travel grid's lines and numbers are in the list, and not in the map's bytes.
    let grid = map.and_then(|m| Some(fantasymapcraft_derive::travel_grid_points(m.settings().travel_grid.as_ref()?, m.meta().extent)));
    let vertices = map_bytes.div_ceil(STORED_VERTEX).saturating_add(grid.unwrap_or(0));
    let mut list = vertices.saturating_mul(LIST_PER_VERTEX).saturating_add(LIST_FIXED);
    if let Some((paper, page)) = map.and_then(|m| Some((m.paper()?, fantasymapcraft_derive::rolled::sheet_page(m)))) {
        list = list.saturating_add(sheet_bytes(paper, page));
        let drawn_rolled = ["export.glb", "export.png", "export.svg", "export.pdf"].contains(&tool);
        if drawn_rolled && params.get("area").is_none_or(Value::is_null) && paper.surface.is_some() {
            list = list.saturating_add(making_bytes(paper, page));
        }
    }
    if ["text", "decorations"].iter().any(|k| params.get(k) == Some(&Value::Bool(false))) || tool == "export.vtt" {
        list = list.saturating_add(vertices.saturating_mul(u64::try_from(size_of::<Item>()).unwrap_or(u64::MAX)));
    }
    match tool {
        "export.glb" | "export.png" | "export.vtt" | super::render::PREVIEW => list,
        // PDF expands symbols and per-use patterns: its writer estimate is checked against
        // the remaining allowance after building the list, never inferred from stored vertices.
        "export.pdf" => list,
        "export.svg" => list.saturating_add(vertices.saturating_mul(SVG_PER_VERTEX)),
        _ => 0,
    }
}
