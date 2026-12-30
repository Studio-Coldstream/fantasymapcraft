//! The reference picture (R5 RI, UX §23): an image laid on the map to trace. It is kept in the
//! map's file and drawn by the editor only, so it is in no export or preview.
//!
//! `paper.place_reference` reads a PNG or JPEG the caller's file authority allows and keeps the
//! drawing data without private metadata; `paper.adjust_reference` lays it, fades it, hides it and locks it in place;
//! `paper.remove_reference` takes it away. One undo step each.

use std::sync::Arc;

use fantasymapcraft_base::io::PathRequest;
use fantasymapcraft_base::{Mu, QUANTA_PER_MU};
use fantasymapcraft_doc::layer::{FULL_OPACITY, MAX_NAME};
use fantasymapcraft_doc::reference::{MAX_PICTURE_BYTES, MAX_PICTURE_PIXELS, MAX_PICTURE_SIDE, PICTURE_WIDTH_MU};
use fantasymapcraft_doc::{Map, PictureFile, ReferencePicture, ReferencePlace};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tools::map::reference_json;
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_render::picture::{Most, decode, without_private_data};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::transform::{check_degrees, degrees_to_steps};

const PLACE: &str = "paper.place_reference";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: PLACE,
        title: "Reference picture",
        summary: "Lays a PNG or JPEG on the map to trace, in one undo step: half faded, in the middle of the map and as large as fits it; in place of the one there, it lies where that one lay. Private metadata is removed without changing the image data. The picture is kept in the map's file (at most 16 MiB, 8192 pixels a side and 24 million in all). Only the editor shows it: it is in no export or preview.",
        beginner: "Put a sketch or scan on the map and draw over it. It is never exported.",
        area: Area::Paper,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS.union(Effects::READS_FILES),
        params: Params::of::<Place>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: place,
    },
    ToolSpec {
        id: "paper.adjust_reference",
        title: "Adjust the reference picture",
        summary: "Moves, sizes, turns, fades, shows, hides or locks the map's reference picture, in one undo step. Set remove_private_data to remove private metadata from an existing picture without changing its drawing data. Opening and saving leave old pictures alone until asked. What is left out stays. While it is locked in place it is neither moved, sized nor turned, nor replaced or removed.",
        beginner: "Move, size, turn or fade the picture you trace, or lock it in place.",
        area: Area::Paper,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<Adjust>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: adjust,
    },
    ToolSpec {
        id: "paper.remove_reference",
        title: "Remove the reference picture",
        summary: "Takes the map's reference picture away, out of the map's file too, in one undo step. Not while it is locked in place.",
        beginner: "Take away the picture you traced.",
        area: Area::Paper,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<Remove>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: remove,
    },
];

/// `paper.place_reference`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The picture's file, PNG or JPEG.
    pub path: String,
}

impl ParamType for Place {
    fn check(&self) -> Result<(), ToolError> {
        PathRequest::new(&self.path).map(drop).map_err(|e| ToolError::file(&e))
    }
}

/// `paper.adjust_reference`'s parameters. Each left out stays as it is.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adjust {
    /// Where its middle is, in map units. Given together with `y`.
    #[serde(default)]
    pub x: Option<f64>,
    /// Where its middle is, in map units (down). Given together with `x`.
    #[serde(default)]
    pub y: Option<f64>,
    /// Its width in map units, 1 to 4194304; its height follows its shape.
    #[serde(default)]
    pub width: Option<f64>,
    /// Degrees clockwise from upright, -360 to 360.
    #[serde(default)]
    pub rotation: Option<f64>,
    /// 0 to 100 percent.
    #[serde(default)]
    pub opacity: Option<u8>,
    /// Show or hide the reference picture; omitted, keep its current visibility.
    #[serde(default)]
    pub visible: Option<bool>,
    /// Whether it is locked in place.
    #[serde(default)]
    pub locked: Option<bool>,
    /// Remove private metadata from a reference picture already stored in the map.
    #[serde(default)]
    pub remove_private_data: bool,
}

impl ParamType for Adjust {
    fn check(&self) -> Result<(), ToolError> {
        if self.x.is_some() != self.y.is_some() {
            return Err(fantasymapcraft_engine::invalid!("x", "and `y` must be given together"));
        }
        if self.width.is_some_and(|w| !PICTURE_WIDTH_MU.contains(&w)) {
            return Err(fantasymapcraft_engine::invalid!("width", "must be from 1 to 4194304"));
        }
        if self.opacity.is_some_and(|o| o > FULL_OPACITY) {
            return Err(fantasymapcraft_engine::invalid!("opacity", "must be a whole percent from 0 to 100"));
        }
        self.rotation.map_or(Ok(()), |d| check_degrees("rotation", d))
    }
}

/// `paper.remove_reference` takes no parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {}

impl ParamType for Remove {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Reference]), 0)
}

/// The most a reference picture may be, as the document takes it.
pub const MOST: Most = Most { side: MAX_PICTURE_SIDE, pixels: MAX_PICTURE_PIXELS };

/// A picture's name from its path: the last part, without what a name cannot hold.
fn name_of(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).find(|p| !p.trim().is_empty()).unwrap_or_default();
    let mut name = String::new();
    for c in file.chars().filter(|c| !c.is_control()) {
        if u64::try_from(name.len() + c.len_utf8()).is_ok_and(|n| n > MAX_NAME) {
            break;
        }
        name.push(c);
    }
    if name.trim().is_empty() { "picture".to_owned() } else { name }
}

fn place(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Place>(params)?;
    let request = PathRequest::new(&p.path).map_err(|e| ToolError::file(&e))?;
    let mut source = authority.files(PLACE)?.open_read(&request).map_err(|e| ToolError::file(&e))?;
    let mut bytes = Vec::new();
    let mut part = vec![0; 64 << 10];
    loop {
        let n = source.read(&mut part).map_err(|e| ToolError::file(&e))?;
        bytes.extend_from_slice(part.get(..n).unwrap_or_default());
        if n == 0 {
            break;
        }
        if u64::try_from(bytes.len()).is_ok_and(|n| n > MAX_PICTURE_BYTES) {
            return Err(ToolError::Failed(fantasymapcraft_base::Message::new("The picture's file is larger than 16 MiB. Save it smaller and try again.")));
        }
    }
    if tx.map()?.reference().is_some_and(|r| r.place.locked) {
        return Err(locked());
    }
    let bytes = without_private_data(&bytes).map_err(|e| ToolError::from_explain(&e))?;
    let pixels = decode(&bytes, MOST).map_err(|e| ToolError::from_explain(&e))?;
    let size_px = [pixels.width(), pixels.height()];
    let map = tx.map()?;
    let place = map.reference().map_or_else(|| fitted(map, size_px), |old| old.place);
    let file = PictureFile::new(bytes).map(Arc::new).map_err(|e| ToolError::from_explain(&e))?;
    let picture = ReferencePicture { name: name_of(&p.path), size_px, file, place };
    let out = reference_json(&picture);
    // The same file again writes nothing: it may be 16 MiB.
    if !map.reference().is_some_and(|old| old.same_picture(&picture)) {
        tx.apply(Patch::Reference { picture: Some(picture) })?;
    }
    Ok(Outcome::value(json!({ "reference": out })))
}

/// In the middle of the map, as large as fits it.
fn fitted(map: &Map, [w, h]: [u32; 2]) -> ReferencePlace {
    let (lo, hi) = (map.meta().extent.min(), map.meta().extent.max());
    let side = |lo: i64, hi: i64| hi.saturating_sub(lo) as f64 / QUANTA_PER_MU as f64;
    let width = side(lo.x, hi.x).min(side(lo.y, hi.y) * f64::from(w) / f64::from(h));
    ReferencePlace {
        centre: GridPoint::new(lo.x.midpoint(hi.x), lo.y.midpoint(hi.y)),
        width_mu: width.clamp(*PICTURE_WIDTH_MU.start(), *PICTURE_WIDTH_MU.end()),
        rotation: 0,
        opacity: FULL_OPACITY / 2,
        visible: true,
        locked: false,
    }
}

fn none() -> ToolError {
    ToolError::from_explain(&fantasymapcraft_doc::DocError::NoReference)
}

fn locked() -> ToolError {
    ToolError::Failed(fantasymapcraft_base::Message::new("The reference picture is locked in place: unlock it first."))
}

fn adjust(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Adjust>(params)?;
    let mut picture = tx.map()?.reference().ok_or_else(none)?.clone();
    let was = picture.place;
    let at = &mut picture.place;
    at.locked = p.locked.unwrap_or(was.locked);
    if was.locked && at.locked && (p.x.is_some() || p.width.is_some() || p.rotation.is_some()) {
        return Err(locked());
    }
    if let (Some(x), Some(y)) = (p.x, p.y) {
        let far = |_| fantasymapcraft_engine::invalid!("x", "and `y` must be inside the map's limits");
        at.centre = GridPoint::from_mu(Mu(x), Mu(y)).map_err(far)?;
    }
    at.width_mu = p.width.unwrap_or(was.width_mu);
    if let Some(degrees) = p.rotation {
        at.rotation = degrees_to_steps(degrees, 0)?;
    }
    at.opacity = p.opacity.unwrap_or(was.opacity);
    at.visible = p.visible.unwrap_or(was.visible);
    let cleaned = if p.remove_private_data {
        let bytes = without_private_data(picture.file.bytes()).map_err(|e| ToolError::from_explain(&e))?;
        let file = Arc::new(PictureFile::new(bytes).map_err(|e| ToolError::from_explain(&e))?);
        let changed = file != picture.file;
        picture.file = file;
        changed
    } else {
        false
    };
    if cleaned {
        tx.apply(Patch::Reference { picture: Some(picture.clone()) })?;
    } else if picture.place != was {
        tx.apply(Patch::ReferencePlace { place: picture.place })?;
    }
    Ok(Outcome::value(json!({ "reference": reference_json(&picture), "changed": cleaned || picture.place != was })))
}

fn remove(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    parse_params::<Remove>(params)?;
    let picture = tx.map()?.reference().ok_or_else(none)?;
    if picture.place.locked {
        return Err(locked());
    }
    let name = picture.name.clone();
    tx.apply(Patch::Reference { picture: None })?;
    Ok(Outcome::value(json!({ "removed": name })))
}
