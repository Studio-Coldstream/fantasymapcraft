//! Pictures read from a file's bytes: the reference picture the editor lays on the map (R5 RI).
//!
//! PNG and JPEG, told apart by how they begin. Untrusted: the size a file declares is checked
//! against [`Most`] before anything is allocated for its pixels. Turned neither by a JPEG's
//! orientation tag nor by a colour profile: the pixels are taken as sRGB, as they are stored.

use std::io::Cursor;

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_derive::Pixels;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

mod privacy;
pub use privacy::{has_private_data, without_private_data};

/// The most a picture may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Most {
    /// Pixels along its longer side.
    pub side: u32,
    pub pixels: u64,
}

/// Why a picture could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureError {
    /// Neither a PNG nor a JPEG.
    Unknown,
    /// Larger than [`Most`].
    TooLarge { width: u32, height: u32, most: Most },
    /// Cut short, damaged, or of a kind its format's reader does not know.
    Damaged,
}

impl Explain for PictureError {
    fn message(&self) -> Message {
        match self {
            PictureError::Unknown => Message::new("This is not a PNG or JPEG picture."),
            PictureError::TooLarge { width, height, most } => Message::new(
                "The picture is {width} × {height} pixels; at most {side} a side and {pixels} million in all can be used. Save it smaller and try again.",
            )
            .with("width", i64::from(*width))
            .with("height", i64::from(*height))
            .with("side", i64::from(most.side))
            .with("pixels", i64::try_from(most.pixels / 1_000_000).unwrap_or(i64::MAX)),
            PictureError::Damaged => Message::new("The picture's file is damaged or of a kind that can't be read. Save it again as a PNG and try that."),
        }
    }
}

impl Most {
    fn check(self, width: u32, height: u32) -> Result<(), PictureError> {
        if width.max(height) <= self.side && u64::from(width).saturating_mul(height.into()) <= self.pixels {
            Ok(())
        } else {
            Err(PictureError::TooLarge { width, height, most: self })
        }
    }
}

/// The pixels of the picture whose file is `bytes`.
pub fn decode(bytes: &[u8], most: Most) -> Result<Pixels, PictureError> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes, most)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg(bytes, most)
    } else {
        Err(PictureError::Unknown)
    }
}

fn decode_png(bytes: &[u8], most: Most) -> Result<Pixels, PictureError> {
    let damaged = |_| PictureError::Damaged;
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(damaged)?;
    let (width, height) = reader.info().size();
    most.check(width, height)?;
    let mut data = vec![0; reader.output_buffer_size().ok_or(PictureError::Damaged)?];
    let frame = reader.next_frame(&mut data).map_err(damaged)?;
    let rgba = match frame.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::GrayscaleAlpha => data.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return Err(PictureError::Damaged),
    };
    Pixels::new(width, height, rgba).map_err(|_| PictureError::Damaged)
}

fn decode_jpeg(bytes: &[u8], most: Most) -> Result<Pixels, PictureError> {
    let frame = jpeg_frame(bytes).ok_or(PictureError::Damaged)?;
    most.check(frame.width, frame.height)?;
    // Its reader asserts on some frames sampled another way, which no camera or scanner writes.
    if !frame.usual {
        return Err(PictureError::Damaged);
    }
    // Strict, so a file cut short is refused, not filled with grey where it ends. One whose data
    // stops early yet is closed as it should be shows what it has, as in any viewer.
    let options = DecoderOptions::new_safe().set_strict_mode(true).jpeg_set_out_colorspace(ColorSpace::RGBA);
    let bare = without_private_data(bytes)?;
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&bare), options);
    let rgba = decoder.decode().map_err(|_| PictureError::Damaged)?;
    if decoder.dimensions().map(|(w, h)| (w as u64, h as u64)) != Some((frame.width.into(), frame.height.into())) {
        return Err(PictureError::Damaged);
    }
    Pixels::new(frame.width, frame.height, rgba).map_err(|_| PictureError::Damaged)
}

/// What a JPEG's frame header declares.
struct JpegFrame {
    width: u32,
    height: u32,
    /// Grey, or three components of which the first is sampled the most.
    usual: bool,
}

/// The frame header, found by walking the segments before it; `None` when there is none to find.
fn jpeg_frame(bytes: &[u8]) -> Option<JpegFrame> {
    let u16_at = |at: usize| bytes.get(at..at.checked_add(2)?).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let mut at = 2usize;
    loop {
        let [0xFF, marker] = *bytes.get(at..at.checked_add(2)?)? else { return None };
        match marker {
            0xFF => at += 1,
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let factors: Vec<(u8, u8)> =
                    bytes.get(at + 10..)?.as_chunks::<3>().0.iter().take(usize::from(*bytes.get(at + 9)?)).map(|c| (c[1] >> 4, c[1] & 15)).collect();
                let usual = match *factors.as_slice() {
                    [_] => true,
                    [(h, v), b, c] => h >= b.0.max(c.0) && v >= b.1.max(c.1),
                    _ => false,
                };
                return Some(JpegFrame { width: u16_at(at + 7)?.into(), height: u16_at(at + 5)?.into(), usual });
            }
            0xD8..=0xDA => return None,
            _ => at = at.checked_add(2)?.checked_add(u16_at(at + 2)?.into())?,
        }
    }
}
