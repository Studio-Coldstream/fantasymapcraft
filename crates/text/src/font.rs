//! Faces from bytes and the ordered set a style falls back through.
//!
//! A [`Face`] is parsed once from bytes the caller supplies (the crate reads no files: fonts come
//! from a pack, craft-fonts or the user, through the hosts). Its metrics are in font units, which
//! are integers in the font, so every target reads the same numbers. A [`FontSet`] is the style's
//! chain: the first face that has a character's glyphs is used for it.

use std::sync::Arc;

use skrifa::{Font, ScalerFont};

use crate::error::TextError;

/// The largest font file read, in bytes (a CJK face is about 16 MiB).
pub const MAX_FONT_BYTES: usize = 64 << 20;
/// The most faces in one set.
pub const MAX_FACES: usize = 16;

/// One face, parsed and checked: its font model, a scaler that draws its outlines unhinted in
/// font units, and its line metrics.
pub struct Face {
    font: Font,
    scaler: ScalerFont,
    units_per_em: u16,
    ascender: f64,
    descender: f64,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face").field("units_per_em", &self.units_per_em).field("ascender", &self.ascender).field("descender", &self.descender).finish()
    }
}

impl Face {
    /// The face at `index` in `bytes` (0 for a single font; a collection's member otherwise).
    /// Refused when the bytes are over [`MAX_FONT_BYTES`], hold no readable font there, or the
    /// font's units per em are outside OpenType's 16..=16384.
    pub fn new(bytes: Vec<u8>, index: u32) -> Result<Self, TextError> {
        if bytes.len() > MAX_FONT_BYTES {
            return Err(TextError::FontTooLarge { bytes: bytes.len(), max: MAX_FONT_BYTES });
        }
        Self::parse(Font::new(bytes, index), index)
    }

    /// As [`Face::new`], for bytes that live as long as the program (compiled-in faces).
    pub fn from_static(bytes: &'static [u8], index: u32) -> Result<Self, TextError> {
        if bytes.len() > MAX_FONT_BYTES {
            return Err(TextError::FontTooLarge { bytes: bytes.len(), max: MAX_FONT_BYTES });
        }
        Self::parse(Font::new(bytes, index), index)
    }

    fn parse(font: Option<Font>, index: u32) -> Result<Self, TextError> {
        let font = font.ok_or(TextError::NotAFont { index })?;
        let metrics = font.metrics();
        let units = metrics.raw_units_per_em;
        if !(16..=16384).contains(&units) {
            return Err(TextError::BadUnitsPerEm { units });
        }
        if metrics.num_glyphs == 0 {
            return Err(TextError::NotAFont { index });
        }
        let fixed = |v: skrifa::raw::types::F48Dot16| v.to_bits() as f64 / 65536.0;
        let em = f64::from(units);
        // A font with no line metrics gets the usual 0.8 / 0.2 split of its em.
        let (ascender, descender) = match metrics.h_line() {
            Some(line) => (fixed(line.ascender), -fixed(line.descender)),
            None => (0.8 * em, 0.2 * em),
        };
        // Metrics a font states absurdly are held to a few ems, so a footprint stays sane.
        let (ascender, descender) = (clamp_em(ascender, em), clamp_em(descender, em));
        let scaler = ScalerFont::force_unhinted(font.clone(), None);
        Ok(Self { font, scaler, units_per_em: units, ascender, descender })
    }

    /// Design units per em.
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Height of a line above the baseline, in font units (never negative).
    pub fn ascender(&self) -> f64 {
        self.ascender
    }

    /// Depth of a line below the baseline, in font units (never negative).
    pub fn descender(&self) -> f64 {
        self.descender
    }

    /// Whether the face maps `c` to a glyph.
    pub fn has_char(&self, c: char) -> bool {
        self.font.charmap().map_unicode(c).is_some_and(|g| g.to_u32() != 0)
    }

    pub(crate) fn font(&self) -> &Font {
        &self.font
    }

    pub(crate) fn scaler(&self) -> &ScalerFont {
        &self.scaler
    }
}

/// `v` held to `0..=4` ems (a finite font-unit measure).
fn clamp_em(v: f64, em: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 4.0 * em) } else { 0.0 }
}

/// A style's faces in fallback order: the first is the style's own, the rest cover what it lacks.
#[derive(Clone, Debug)]
pub struct FontSet {
    primary: Arc<Face>,
    fallbacks: Vec<Arc<Face>>,
}

impl FontSet {
    /// The set of `faces`, in order. Refused when it is empty or longer than [`MAX_FACES`].
    pub fn new(faces: Vec<Arc<Face>>) -> Result<Self, TextError> {
        let got = faces.len();
        let mut faces = faces.into_iter();
        match faces.next() {
            Some(primary) if got <= MAX_FACES => Ok(Self { primary, fallbacks: faces.collect() }),
            _ => Err(TextError::FaceCount { got, max: MAX_FACES }),
        }
    }

    /// The faces, in fallback order.
    pub fn faces(&self) -> impl Iterator<Item = &Face> + '_ {
        std::iter::once(&*self.primary).chain(self.fallbacks.iter().map(|f| &**f))
    }

    /// The face at `index` in fallback order.
    pub fn face(&self, index: usize) -> Option<&Face> {
        self.faces().nth(index)
    }

    /// The style's own face, which sets line metrics.
    pub fn primary(&self) -> &Face {
        &self.primary
    }

    /// How many faces the set has.
    pub fn len(&self) -> usize {
        1 + self.fallbacks.len()
    }

    /// Never: a set has at least one face.
    pub fn is_empty(&self) -> bool {
        false
    }
}
