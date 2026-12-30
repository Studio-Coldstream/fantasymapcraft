//! The map's reference picture (R5 RI, UX §23): an image laid on the map to trace, kept in the
//! map file. It is a help for drawing, not part of the map: no derivation reads it, so no export
//! shows it.
//!
//! The picture's encoded file ([`PictureFile`]) is shared between versions, so fading or
//! moving it copies nothing. `doc` does not decode it: whoever sets it has, and gives its size.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, blake3};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_str, int, len64, point, range, stored_struct, text};
use crate::layer::MAX_NAME;

/// The largest picture file, in bytes.
pub const MAX_PICTURE_BYTES: u64 = 16 << 20;
/// The longest side of a picture, in pixels: what every graphics adapter takes as one texture.
pub const MAX_PICTURE_SIDE: u32 = 8192;
/// The most pixels of a picture.
pub const MAX_PICTURE_PIXELS: u64 = 24_000_000;
/// The widest and narrowest a picture is laid, in map units.
pub const PICTURE_WIDTH_MU: std::ops::RangeInclusive<f64> = 1.0..=(1u64 << 22) as f64;

/// A picture's encoded file, PNG or JPEG. Import strips private metadata; old maps retain
/// their original bytes until explicitly cleaned by a command.
pub struct PictureFile {
    bytes: Box<[u8]>,
    hash: [u8; 32],
}

impl PictureFile {
    /// Refused when empty or past [`MAX_PICTURE_BYTES`].
    pub fn new(bytes: Vec<u8>) -> Result<PictureFile, DocError> {
        int("reference picture bytes", len64(bytes.len()), 1, MAX_PICTURE_BYTES)?;
        Ok(PictureFile { hash: blake3::hash(&bytes), bytes: bytes.into() })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// BLAKE3 of the bytes.
    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }
}

impl std::fmt::Debug for PictureFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PictureFile").field("bytes", &self.bytes.len()).finish_non_exhaustive()
    }
}

impl PartialEq for PictureFile {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

/// A picture's file as base64 text: format 0 keeps everything of a map in one document.
mod base64_file {
    use super::{Arc, MAX_PICTURE_BYTES, PictureFile};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::de::Error;
    use serde::{Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(file: &Arc<PictureFile>, s: S) -> Result<S::Ok, S::Error> {
        STANDARD.encode(file.bytes()).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<PictureFile>, D::Error> {
        let text = crate::check::bounded_text(d, "reference picture", MAX_PICTURE_BYTES.div_ceil(3) * 4)?;
        let bytes = STANDARD.decode(text).map_err(|_| D::Error::custom("the reference picture is not base64"))?;
        PictureFile::new(bytes).map(Arc::new).map_err(D::Error::custom)
    }
}

stored_struct! {
    /// Where and how the reference picture lies on the map.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct ReferencePlace via RawReferencePlace = "RawReferencePlace", checked |p| p.validate();
    {
        /// Its middle, inside the map's limits.
        #[serde(with = "point")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
        pub centre: GridPoint,
        /// Its width in map units, in [`PICTURE_WIDTH_MU`]; its height follows its own shape.
        #[schemars(range(min = *PICTURE_WIDTH_MU.start(), max = *PICTURE_WIDTH_MU.end()))]
        pub width_mu: f64,
        /// Clockwise about its middle, in [`crate::object::ROTATION_STEPS`] per turn.
        pub rotation: u16,
        /// 0 to 100 percent.
        #[schemars(range(min = 0, max = crate::layer::FULL_OPACITY))]
        pub opacity: u8,
        pub visible: bool,
        /// Kept where it is: only fading, showing and hiding it are allowed.
        pub locked: bool,
    }
}

impl ReferencePlace {
    pub fn validate(&self) -> Result<(), DocError> {
        range("reference width", self.width_mu, *PICTURE_WIDTH_MU.start(), *PICTURE_WIDTH_MU.end())?;
        int("reference opacity", self.opacity.into(), 0, crate::layer::FULL_OPACITY.into())
    }
}

bounded_str!(picture_name, "reference name", MAX_NAME);

stored_struct! {
    /// The map's one reference picture.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct ReferencePicture via RawReferencePicture = "RawReferencePicture", checked |p| p.validate();
    {
        /// What it is called: its file's name, without the folder.
        #[serde(deserialize_with = "picture_name")]
        #[schemars(length(min = 1, max = MAX_NAME))]
        pub name: String,
        /// Its width and height in pixels.
        #[schemars(inner(range(min = 1, max = MAX_PICTURE_SIDE)))]
        pub size_px: [u32; 2],
        #[serde(with = "base64_file")]
        #[schemars(with = "String", length(min = 1, max = MAX_PICTURE_BYTES.div_ceil(3) * 4), extend("contentEncoding" = "base64"))]
        pub file: Arc<PictureFile>,
        pub place: ReferencePlace,
    }
}

impl ReferencePicture {
    pub fn validate(&self) -> Result<(), DocError> {
        text("reference name", &self.name, MAX_NAME)?;
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return Err(DocError::BadText { field: "reference name" });
        }
        let [w, h] = self.size_px;
        for side in self.size_px {
            int("reference picture side", side.into(), 1, MAX_PICTURE_SIDE.into())?;
        }
        int("reference picture pixels", u64::from(w).saturating_mul(h.into()), 1, MAX_PICTURE_PIXELS)?;
        self.place.validate()
    }

    /// Its width and height in map units.
    pub fn size_mu(&self) -> [f64; 2] {
        let [w, h] = self.size_px.map(f64::from);
        [self.place.width_mu, self.place.width_mu * h / w]
    }

    pub(crate) fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.place.centre.check(limits).map_err(Into::into)
    }

    /// Whether only the place differs from `other`'s.
    pub fn same_picture(&self, other: &ReferencePicture) -> bool {
        self.name == other.name && self.size_px == other.size_px && self.file == other.file
    }
}
