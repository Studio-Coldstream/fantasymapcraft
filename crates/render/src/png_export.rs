//! PNG export (architecture §5.7): the raster of a target, drawn band by band and streamed to a
//! [`Sink`] as each band is done. Pixels are held for one band at a time: at the widest
//! (16384 × 512) that is 32 MiB in vello_cpu's pixmap plus the 32 MiB copy handed back, with the
//! rasteriser's own per-band buffers and the encoder's compression window on top. An export within an allowance
//! ([`write_png_within`]) draws thinner parts, several at once on the host's threads; the file is the same.
//!
//! The pixel ceiling is [`Target::raster`]'s: a target past it cannot be made, so nothing is
//! allocated or written for one. Cancel is checked per band and within it; progress is reported
//! per band. On an error the sink holds a partial file: the caller writes to a temporary file and
//! renames it only on success, which is the engine's and `platform`'s job (render takes sinks).
//!
//! The file is 8-bit RGBA with straight alpha (PNG has no premultiplied form) and an `sRGB`
//! chunk. **The same pixels give the same bytes**, whatever features other crates turn on in
//! `png` or `flate2`: the filter is pinned to `Adaptive` (png's own integer heuristic) and the
//! compression to `FdeflateUltraFast`, which is `fdeflate`'s one implementation. png's levelled
//! compression would go through `flate2`, whose back end (miniz_oxide, zlib-rs or the system
//! zlib) is picked by Cargo features anywhere in the build and changes the compressed bytes.
//!
//! **Every write is checked**: the encoder's own `finish` writes the final `IEND` chunk (its
//! `Drop` would write it and drop the error), and a refusal the sink reported fails the export.
//! The encoder never sees the refusal itself (see `SinkWriter`), so no write can make it panic.

use std::cell::RefCell;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fantasymapcraft_base::io::Sink;
use fantasymapcraft_base::parallel::{Bounded, Parallel, map};
use fantasymapcraft_derive::{CancelToken, DisplayList, Pixels, Progress, RenderError, Target};

use crate::ExportError;
use crate::raster::Raster;

/// Writes the raster of `dl` for `target` (a raster target) to `sink` as a PNG file.
pub fn write_png(dl: &DisplayList, target: Target, sink: &mut dyn Sink, cancel: &CancelToken, progress: &dyn Progress) -> Result<(), ExportError> {
    let raster = Raster::prepare(dl, target, cancel, progress)?;
    let refused = RefCell::new(None);
    let result = encode(&raster, SinkWriter { sink, refused: &refused }, cancel, progress);
    match (result, refused.into_inner()) {
        // A sink refusal fails the export whatever the encoder made of it, in the sink's words.
        (Ok(()) | Err(ExportError::Encode { .. }), Some(detail)) => Err(ExportError::Write { detail }),
        (result, _) => result,
    }
}

/// What the encoder holds besides the rows handed to it, allocated once at its size: `png`'s
/// stream writer's three rows (the previous, the current and the filtered one, `width × 4 + 1`
/// bytes each: `png` 0.18.1 `encoder.rs` lines 1415–1417), its chunk buffer (4 KiB,
/// `DEFAULT_BUFFER_LENGTH`, line 520, allocated at line 1187), the `fdeflate` compressor (no heap
/// of its own: `compress.rs` lines 9–14), and [`ENCODER_SMALL`] for the encoder's own structures.
pub const ENCODER_SMALL: u64 = 64 << 10;

pub(crate) fn encoder_bytes(width: u32) -> u64 {
    let row = u64::from(width).saturating_mul(4).saturating_add(1);
    row.saturating_mul(3).saturating_add(4096).saturating_add(ENCODER_SMALL)
}

/// The tallest part drawn on a worker of its own, in rows: thin ones share the work out evenly and hold little.
const PART_ROWS: u32 = 128;
/// The most parts drawn at once. Which of them are, and so what is held, does not hang on how many threads there are.
const AT_ONCE: usize = 8;
/// How many parts a wave has for each drawn at once: a worker done with a light one takes the next.
const WAVE: usize = 4;

/// What the lists of the plan hold for each part, every growable one at three times its elements: its rectangle and need
/// (24 bytes) as planned and once more in one list, its wave (24), and its result and the message that brings it (48 each).
const PER_PART: u64 = 3 * (24 + 24 + 24 + 48 + 48);
/// What the threads of a wave hold beside what they draw: their handles, names and the channel's first blocks.
const THREADS: u64 = 32 << 10;

/// The bookkeeping of a raster `height` rows tall, were every part the thinnest there is.
fn bookkeeping(height: u32) -> u64 {
    u64::from(height.div_ceil(4)).saturating_mul(PER_PART).saturating_add(THREADS)
}

/// Parts drawn together, `at_once` of them at a time, and encoded in order when all are drawn.
struct Wave<'a> {
    parts: &'a [crate::raster::PixelRect],
    at_once: usize,
}

/// `parts`, each needing `needs` bytes while it is drawn, cut in waves within `room`, and the most one holds: of the parts
/// being drawn what the neediest needs, and the pixels of every part. One at a time where no more fit.
fn waves<'a>(parts: &'a [crate::raster::PixelRect], needs: &[u64], room: u64) -> (Vec<Wave<'a>>, u64) {
    let (mut out, mut most, mut start) = (Vec::new(), 0, 0);
    while start < parts.len() {
        let left = parts.len() - start;
        let holds = |n: usize, at_once: usize| {
            let need = needs.iter().skip(start).take(n).copied().max().unwrap_or(0);
            if n == 1 {
                return need;
            }
            let pixels = parts.iter().skip(start).take(n).map(|p| u64::from(p.width) * u64::from(p.height) * 4).fold(0, u64::saturating_add);
            need.saturating_mul(at_once as u64).saturating_add(pixels)
        };
        let fits = [AT_ONCE, 4, 2].into_iter().find_map(|k| {
            let k = k.min(left);
            (k..=left.min(k * WAVE)).rev().find(|&n| holds(n, k) <= room).map(|n| (n, k))
        });
        let (n, at_once) = fits.unwrap_or((1, 1));
        most = most.max(holds(n, at_once));
        out.push(Wave { parts: parts.get(start..start + n).unwrap_or_default(), at_once });
        start += n;
    }
    (out, most)
}

/// [`write_png`] within `allowance` bytes for drawing and encoding (beside the display list and
/// the prepared scene, which the caller admitted before): the parts are planned before anything is
/// drawn ([`Raster::plan`]), thinner where one would not fit, and refused with
/// [`ExportError::OverBudget`] when four rows do not. They are drawn on `workers`, as many at once as fit ([`AT_ONCE`] at
/// most), which changes no byte. Returns what drawing held at most, the encoder and the plan's own lists with it: the same on
/// any computer.
pub fn write_png_within(
    dl: &DisplayList,
    target: Target,
    sink: &mut dyn Sink,
    workers: &dyn Parallel,
    cancel: &CancelToken,
    progress: &dyn Progress,
    allowance: u64,
) -> Result<u64, ExportError> {
    let raster = Raster::prepare(dl, target, cancel, progress)?;
    let extra = encoder_bytes(raster.width()).saturating_add(bookkeeping(raster.height()));
    let plan = raster.plan_parts(PART_ROWS, (allowance, extra), workers, cancel, progress)?;
    let parts: Vec<_> = plan.bands.into_iter().flatten().collect();
    let needs: Vec<_> = plan.needs.into_iter().flatten().collect();
    let (waves, most) = waves(&parts, &needs, allowance.saturating_sub(extra));
    let refused = RefCell::new(None);
    let result = encode_waves(&raster, (&waves, parts.len()), SinkWriter { sink, refused: &refused }, workers, cancel, progress);
    match (result, refused.into_inner()) {
        (Ok(()) | Err(ExportError::Encode { .. }), Some(detail)) => Err(ExportError::Write { detail }),
        (result, _) => result.map(|()| most.saturating_add(extra)),
    }
}

/// Draws the `waves`, of `count` parts in all, and encodes each as it is done.
fn encode_waves(
    raster: &Raster,
    (waves, count): (&[Wave<'_>], usize),
    out: SinkWriter<'_>,
    workers: &dyn Parallel,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(), ExportError> {
    let refused = out.refused;
    let mut encoder = new_encoder(out, raster.width(), raster.height());
    encoder.set_filter(::png::Filter::Adaptive);
    let mut writer = encoder.write_header().map_err(encode_error)?;
    let mut stream = writer.stream_writer().map_err(encode_error)?;
    // Told by one worker at a time, the count read as it tells, so that what is told only rises; one that finds another
    // telling goes on, and waits for nobody.
    let (drawn, telling) = (AtomicUsize::new(0), AtomicBool::new(false));
    let tell = || {
        if telling.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            progress.report(raster.share_done(drawn.load(Ordering::Relaxed), count), raster.progress_total());
            telling.store(false, Ordering::Release);
        }
    };
    for wave in waves {
        let workers = Bounded { inner: workers, workers: wave.at_once };
        let pixels = map(&workers, wave.parts, |rect| -> Result<Vec<u8>, RenderError> {
            let mut rgba = raster.draw(*rect, cancel)?.into_rgba();
            unpremultiply(&mut rgba);
            drawn.fetch_add(1, Ordering::Relaxed);
            tell();
            Ok(rgba)
        });
        tell();
        for rgba in pixels {
            io::Write::write_all(&mut stream, &rgba?).map_err(|e| ExportError::Encode { detail: e.to_string() })?;
            if refused.borrow().is_some() {
                return Ok(());
            }
        }
        if cancel.is_cancelled() {
            return Err(RenderError::Cancelled.into());
        }
    }
    stream.finish().map_err(encode_error)?;
    writer.finish().map_err(encode_error)?;
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled.into());
    }
    Ok(())
}

/// The PNG of `raster`, drawn in `bands` as it planned them, a fully transparent pixel stored with
/// the colour `clear`; `rows` is given the pixels as they are stored, whole rows at a time.
pub(crate) fn write_raster_png(
    raster: &Raster,
    bands: &[Vec<crate::raster::PixelRect>],
    sink: &mut dyn Sink,
    clear: [u8; 3],
    rows: &mut dyn FnMut(&[u8]),
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(), ExportError> {
    let refused = RefCell::new(None);
    let result = encode_parts(raster, bands, SinkWriter { sink, refused: &refused }, clear, rows, cancel, progress);
    match (result, refused.into_inner()) {
        (Ok(()) | Err(ExportError::Encode { .. }), Some(detail)) => Err(ExportError::Write { detail }),
        (result, _) => result,
    }
}

fn encode_parts(
    raster: &Raster,
    bands: &[Vec<crate::raster::PixelRect>],
    out: SinkWriter<'_>,
    clear: [u8; 3],
    rows: &mut dyn FnMut(&[u8]),
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(), ExportError> {
    let refused = out.refused;
    let mut encoder = new_encoder(out, raster.width(), raster.height());
    encoder.set_filter(::png::Filter::Adaptive);
    let mut writer = encoder.write_header().map_err(encode_error)?;
    let mut stream = writer.stream_writer().map_err(encode_error)?;
    for (i, parts) in (0u32..).zip(bands) {
        if parts.len() == 1 {
            let mut rgba = raster.draw_band(i, cancel, progress)?.into_rgba();
            unpremultiply_over(&mut rgba, clear);
            rows(&rgba);
            io::Write::write_all(&mut stream, &rgba).map_err(|e| ExportError::Encode { detail: e.to_string() })?;
        } else {
            for rect in parts {
                let mut rgba = raster.draw(*rect, cancel)?.into_rgba();
                unpremultiply_over(&mut rgba, clear);
                rows(&rgba);
                io::Write::write_all(&mut stream, &rgba).map_err(|e| ExportError::Encode { detail: e.to_string() })?;
                if refused.borrow().is_some() {
                    return Ok(());
                }
            }
            progress.report(raster.band_done(i), raster.progress_total());
        }
        if refused.borrow().is_some() {
            return Ok(());
        }
    }
    stream.finish().map_err(encode_error)?;
    writer.finish().map_err(encode_error)?;
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled.into());
    }
    Ok(())
}

/// Writes `pixels` (a preview: at most [`crate::MAX_PREVIEW_SIDE`] each way, held at once) to
/// `sink` as a PNG file, encoded as [`write_png`] encodes a band.
pub fn write_pixels_png(pixels: Pixels, sink: &mut dyn Sink) -> Result<(), ExportError> {
    let refused = RefCell::new(None);
    let (width, height) = (pixels.width(), pixels.height());
    let result = (|| {
        let mut encoder = new_encoder(SinkWriter { sink, refused: &refused }, width, height);
        encoder.set_filter(::png::Filter::Adaptive);
        let mut writer = encoder.write_header().map_err(encode_error)?;
        let mut rgba = pixels.into_rgba();
        unpremultiply(&mut rgba);
        writer.write_image_data(&rgba).map_err(encode_error)?;
        writer.finish().map_err(encode_error)
    })();
    match (result, refused.into_inner()) {
        (Ok(()) | Err(ExportError::Encode { .. }), Some(detail)) => Err(ExportError::Write { detail }),
        (result, _) => result,
    }
}

/// Writes a picture of one colour to `sink` as a PNG: `bits` hold a bit a pixel, the first the highest,
/// each row whole bytes; one that is set is opaque, the others clear.
pub(crate) fn write_cut_png(width: u32, height: u32, colour: [u8; 3], bits: &[u8], sink: &mut dyn Sink) -> Result<(), ExportError> {
    let refused = RefCell::new(None);
    let result = (|| {
        let mut encoder = new_encoder(SinkWriter { sink, refused: &refused }, width, height);
        encoder.set_color(::png::ColorType::Indexed);
        encoder.set_depth(::png::BitDepth::One);
        encoder.set_palette([colour, colour].concat());
        encoder.set_trns(vec![0, 255]);
        let mut writer = encoder.write_header().map_err(encode_error)?;
        writer.write_image_data(bits).map_err(encode_error)?;
        writer.finish().map_err(encode_error)
    })();
    match (result, refused.into_inner()) {
        (Ok(()) | Err(ExportError::Encode { .. }), Some(detail)) => Err(ExportError::Write { detail }),
        (result, _) => result,
    }
}

/// The encoder every PNG here starts from (see the [module](self) docs for why these settings).
fn new_encoder(out: SinkWriter<'_>, width: u32, height: u32) -> ::png::Encoder<'static, SinkWriter<'_>> {
    let mut encoder = ::png::Encoder::new(out, width, height);
    encoder.set_color(::png::ColorType::Rgba);
    encoder.set_depth(::png::BitDepth::Eight);
    encoder.set_deflate_compression(::png::DeflateCompression::FdeflateUltraFast);
    encoder.set_source_srgb(::png::SrgbRenderingIntent::Perceptual);
    encoder
}

fn encode(raster: &Raster, out: SinkWriter<'_>, cancel: &CancelToken, progress: &dyn Progress) -> Result<(), ExportError> {
    let refused = out.refused;
    let mut encoder = new_encoder(out, raster.width(), raster.height());
    encoder.set_filter(::png::Filter::Adaptive);
    let mut writer = encoder.write_header().map_err(encode_error)?;
    let mut stream = writer.stream_writer().map_err(encode_error)?;
    for i in 0..raster.bands() {
        let mut rgba = raster.draw_band(i, cancel, progress)?.into_rgba();
        unpremultiply(&mut rgba);
        io::Write::write_all(&mut stream, &rgba).map_err(|e| ExportError::Encode { detail: e.to_string() })?;
        if refused.borrow().is_some() {
            // The sink is gone: no use drawing the rest (write_png reports the refusal).
            return Ok(());
        }
    }
    stream.finish().map_err(encode_error)?;
    writer.finish().map_err(encode_error)?;
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled.into());
    }
    Ok(())
}

fn encode_error(e: ::png::EncodingError) -> ExportError {
    ExportError::Encode { detail: e.to_string() }
}

/// Premultiplied RGBA8 to straight, rounded to nearest; a fully transparent pixel is all zero.
pub(crate) fn unpremultiply(rgba: &mut [u8]) {
    unpremultiply_over(rgba, [0; 3]);
}

/// [`unpremultiply`] with a fully transparent pixel's colour `clear`: it does not show, but a viewer
/// that blends neighbouring pixels takes it in.
fn unpremultiply_over(rgba: &mut [u8], clear: [u8; 3]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b, alpha] = px;
        let a = u32::from(*alpha);
        if a == 0 {
            *px = [clear[0], clear[1], clear[2], 0];
        } else if a < 255 {
            for c in [r, g, b] {
                // c ≤ a for premultiplied input; min guards input that is not.
                *c = u8::try_from(((u32::from(*c) * 255 + a / 2) / a).min(255)).unwrap_or(u8::MAX);
            }
        }
    }
}

/// A [`Sink`] as `io::Write` that **never fails**: on the sink's first refusal it records the
/// refusal and discards every later byte, still answering `Ok`. png's compressor (fdeflate
/// 0.3.7) unwraps some of its writes, so an error returned to it could panic; the recorded
/// refusal fails the export instead, once the encoder is done.
struct SinkWriter<'a> {
    sink: &'a mut dyn Sink,
    refused: &'a RefCell<Option<String>>,
}

impl io::Write for SinkWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut refused = self.refused.borrow_mut();
        if refused.is_none()
            && let Err(e) = self.sink.write_all(buf)
        {
            *refused = Some(e.detail().to_owned());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
