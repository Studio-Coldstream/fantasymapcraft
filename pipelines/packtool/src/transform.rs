//! Transforms: what makes a `derived` pack file from other files (R4 plan §3.3), each a pure
//! function of its inputs' bytes with an id and a version, so `build` and `check <pack>` rebuild
//! a derived file and compare its bytes (rule 6). A derived file's identity is its transform,
//! version and inputs' hashes (§3.4): when an input changes, the file needs a new approval.
//!
//! - [`PALETTE_PRINT`] (`palette.print`): a palette's print form from its colour palette. Each
//!   role is painted with its print mapping, its pattern when it has one and otherwise its grey;
//!   the print mapping is kept. The first transform, written for P3's records; L1, which owns the
//!   looks' palettes, may refine it under a new version.
//! - [`PALETTE_SRGB`] (`palette.srgb`): a theme's Colour palette in sRGB from its palette
//!   snapshot (`palette::snapshot`, a pipeline input in `pipelines/snapshots/`): each role
//!   converted from Oklab with `palette::srgb`'s `+ − × ÷` arithmetic and rounding, so a change
//!   to that conversion is a new version, and the palette's approval with it (#227).

use fantasymapcraft_pack::{Colour, ItemId, PackLimits, Paint, Palette, read_palette};

use crate::Error;
use crate::palette::SnapshotParams;
use crate::snapshot::Snapshot;

/// A transform (see the [module](self) docs): `run(output, inputs)` makes the file `output` (its
/// path in the pack) from `inputs`, each a path and its bytes, in the order the record lists.
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub id: &'static str,
    pub version: u32,
    pub run: Make,
}

/// A transform's function: the output's path and the inputs (path, bytes) to its bytes.
pub type Make = fn(&str, &[(&str, &[u8])]) -> Result<Vec<u8>, Error>;

/// `palette.print`, version 1 (see the [module](self) docs).
pub const PALETTE_PRINT: Transform = Transform { id: "palette.print", version: 1, run: palette_print };

/// `palette.srgb`, version 1 (see the [module](self) docs).
pub const PALETTE_SRGB: Transform = Transform { id: "palette.srgb", version: 1, run: palette_srgb };

/// Every transform this tool has.
pub const TRANSFORMS: [Transform; 2] = [PALETTE_PRINT, PALETTE_SRGB];

fn palette_srgb(output: &str, inputs: &[(&str, &[u8])]) -> Result<Vec<u8>, Error> {
    let bad = |why: String| Error::Usage(format!("palette.srgb, making {output}: {why}"));
    let [(path, bytes)] = inputs else {
        return Err(bad(format!("takes one palette snapshot, given {} inputs", inputs.len())));
    };
    let snapshot = Snapshot::read(bytes).map_err(|e| bad(format!("{path}: {e}")))?;
    if snapshot.generator != PALETTE_SRGB.id || snapshot.version != PALETTE_SRGB.version {
        return Err(bad(format!(
            "{path} is a snapshot for {} version {}, not {} version {}",
            snapshot.generator, snapshot.version, PALETTE_SRGB.id, PALETTE_SRGB.version
        )));
    }
    let params: SnapshotParams = toml::Value::Table(snapshot.params).try_into().map_err(|e: toml::de::Error| bad(format!("{path}: {}", e.message())))?;
    if output != format!("palettes/{}.toml", params.palette.id) {
        return Err(bad(format!("the palette `{}` is kept as palettes/{}.toml", params.palette.id, params.palette.id)));
    }
    let palette = crate::palette::srgb(params.mode, &params.palette)?;
    toml::to_string(&palette).map(String::into_bytes).map_err(|e| Error::Encode(format!("{output}: {e}")))
}

fn palette_print(output: &str, inputs: &[(&str, &[u8])]) -> Result<Vec<u8>, Error> {
    let bad = |why: String| Error::Usage(format!("palette.print, making {output}: {why}"));
    let [(path, bytes)] = inputs else {
        return Err(bad(format!("takes one palette, given {} inputs", inputs.len())));
    };
    let colour = read_palette(bytes, &PackLimits::default()).map_err(|e| bad(format!("{path}: {e}")))?;
    let id = output.strip_prefix("palettes/").and_then(|f| f.strip_suffix(".toml")).ok_or_else(|| bad("the output is not a palettes/<id>.toml file".into()))?;
    let id = ItemId::new(id).map_err(|e| bad(e.to_string()))?;
    let roles = colour
        .print
        .iter()
        .map(|(&role, print)| {
            let paint = match &print.pattern {
                Some(pattern) => Paint::Pattern(pattern.clone()),
                None => Paint::Colour(Colour([print.grey, print.grey, print.grey, 255])),
            };
            (role, paint)
        })
        .collect();
    let name = format!("{} print", colour.name);
    // Through the checked form, so the output is a palette `pack` reads.
    let raw = Palette { id, name, mode: colour.mode, roles, print: colour.print.clone() };
    let text = toml::to_string(&raw).map_err(|e| Error::Encode(format!("{output}: {e}")))?;
    read_palette(text.as_bytes(), &PackLimits::default()).map_err(|e| bad(e.to_string()))?;
    Ok(text.into_bytes())
}
