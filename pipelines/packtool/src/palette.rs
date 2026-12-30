//! Our themes' palettes (R4 plan §3.7.3, E7): theme files, authored in Oklab, made into the palettes a pack ships
//! (`check palette THEME`). What a palette is held to, and the arithmetic of colours, is `pack-build`'s
//! ([`fantasymapcraft_pack_build::palette`], used here under this module's name), the same for a pack from outside.
//!
//! **The theme file.** `pipelines/themes/<id>/theme.toml` holds the theme's palette **authored in
//! Oklab** (Ottosson, "A perceptual color space for image processing", 2020): each role of the
//! mode's vocabulary as `{ oklab = [L, a, b] }` (an `alpha` only on [`TRANSLUCENT`] roles and World's
//! [`SMUDGES`], a `pattern` name instead of a flat colour where a look shades by one), with the
//! colour 05-themes §4 `described` (so a moved colour is shown beside the one asked for), and a print mapping
//! (role → grey and pattern). [`colour`] turns it into the `pack` palette stored in sRGB; a theme
//! with a `print_look` also has its Print palette, *derived* from that by the `palette.print`
//! transform ([`print`]), never written by hand. In a pack, the Colour palette is itself derived:
//! by the `palette.srgb` transform, from the theme's palette [`snapshot`] (#227). A theme with
//! more than one look of its own (Pencil's Graphite and Ink, D141) gives the others' palettes as
//! `[looks.<name>]`, each authored as `[palette]` is ([`Palettes::looks`]).
//!
//! The arithmetic is `+ − × ÷` only, roots by Newton's method ([`root`]), so the sRGB bytes a theme
//! gives are the same on every target, as a derived pack file's must be (rule 6).

use std::collections::BTreeMap;

use fantasymapcraft_pack::{Colour, ItemId, Mode, PackLimits, Paint, Palette, PrintPaint, Role, read_palette};
use serde::Deserialize;

use crate::Error;
use crate::policy::Repo;
use crate::transform::{PALETTE_PRINT, PALETTE_SRGB};

pub use fantasymapcraft_pack_build::palette::*;

/// The largest theme file, in bytes.
pub const MAX_THEME_BYTES: u64 = 64 << 10;

/// One role as the theme file authors it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authored {
    pub oklab: [f64; 3],
    #[serde(default)]
    pub alpha: Option<f64>,
    /// The colour 05-themes §4 describes for this role, when it gives one.
    #[serde(default)]
    pub described: Option<String>,
    /// Painted with this named pattern instead of a flat colour (the pencil's Ink look shades by
    /// stipple, D141), on a [`PATTERNED`] role only; `oklab` is then the colour of the pattern's
    /// marks, which a review sheet draws and the relations do not measure (patterns are names
    /// until #216 and FL1).
    #[serde(default)]
    pub pattern: Option<ItemId>,
}

/// A theme's palette as its file authors it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authoring {
    pub id: ItemId,
    pub name: String,
    pub roles: BTreeMap<Role, Authored>,
    pub print: BTreeMap<Role, PrintPaint>,
    /// The id of the Print palette derived from this one, if the theme has a Print look.
    #[serde(default)]
    pub print_look: Option<ItemId>,
}

/// `pipelines/themes/<id>/theme.toml`: the palette (see the [module](self) docs) and the symbols.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    pub id: String,
    pub name: String,
    pub mode: Mode,
    pub palette: Authoring,
    /// The theme's symbols: its hand, seeds and slots, read by [`crate::generators::from_file`].
    #[serde(default)]
    pub symbols: Option<toml::Table>,
    /// The palettes of the theme's other looks, by name, each authored as `palette` is.
    #[serde(default)]
    pub looks: BTreeMap<String, Authoring>,
}

/// A theme's palettes: as authored, in sRGB, and its Print palette when it has one.
#[derive(Clone, Debug)]
pub struct Palettes {
    pub theme: ThemeFile,
    pub colour: Palette,
    pub print: Option<Palette>,
    /// The other looks' palettes in sRGB, in name order (`[looks.<name>]`; none for most themes).
    pub looks: Vec<Palette>,
}

fn bad(why: impl std::fmt::Display) -> Error {
    Error::Check(format!("theme file: {why}"))
}

/// The theme's file path in the repository; `id` must be a plain lower-case name.
pub fn theme_path(id: &str) -> Result<String, Error> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err(Error::Usage(format!("`{id}` is not a theme id (lower-case letters, digits and `-`)")));
    }
    Ok(format!("pipelines/themes/{id}/theme.toml"))
}

/// Reads the theme `id`'s file through [`Repo::read`] (rule 8) and makes its palettes.
pub fn load(repo: &Repo, id: &str) -> Result<Palettes, Error> {
    load_with_bytes(repo, id).map(|(p, _)| p)
}

/// [`load`], with the theme file's bytes.
pub fn load_with_bytes(repo: &Repo, id: &str) -> Result<(Palettes, Vec<u8>), Error> {
    let path = theme_path(id)?;
    let bytes = repo
        .read(&path, MAX_THEME_BYTES)
        .map_err(|r| Error::Refused { what: format!("read theme {id}"), refusals: vec![r] })?
        .ok_or_else(|| Error::Usage(format!("no theme file {path}")))?;
    let p = palettes(&bytes)?;
    if p.theme.id != id {
        return Err(bad(format!("{path} names the theme `{}`", p.theme.id)));
    }
    Ok((p, bytes))
}

/// The parameters `palette.srgb` reads from a palette snapshot: the theme's mode and its
/// `[palette]` table as authored.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotParams {
    pub mode: Mode,
    pub palette: Authoring,
}

/// The palette snapshot of a theme file (R4 plan §3.3): `palette.srgb`'s id and version, and as
/// `params` the file's `mode` and `[palette]` table as written, so a pack's Colour palette names
/// an immutable record, never the editable theme file, and still rebuilds after the theme
/// changes. The file must make its palettes ([`palettes`]).
pub fn snapshot(bytes: &[u8]) -> Result<crate::snapshot::Snapshot, Error> {
    palettes(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
    let mut table: toml::Table = toml::from_str(text).map_err(|e| bad(e.message()))?;
    let mut params = toml::Table::new();
    for key in ["mode", "palette"] {
        let value = table.remove(key).ok_or_else(|| bad(format!("no `{key}`")))?;
        params.insert(key.to_owned(), value);
    }
    Ok(crate::snapshot::Snapshot { generator: PALETTE_SRGB.id.to_owned(), version: PALETTE_SRGB.version, params })
}

/// The palette snapshots of a theme file's other looks (`[looks.<name>]`, in name order), each
/// as [`snapshot`] makes the main one: `palette.srgb`'s id and version, and as `params` the file's
/// `mode` and that look's table as written, so `palette.srgb` derives each look's palette in a
/// pack exactly as it derives the main one. The file must make its palettes ([`palettes`]).
pub fn look_snapshots(bytes: &[u8]) -> Result<Vec<crate::snapshot::Snapshot>, Error> {
    palettes(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
    let table: toml::Table = toml::from_str(text).map_err(|e| bad(e.message()))?;
    let mode = table.get("mode").cloned().ok_or_else(|| bad("no `mode`"))?;
    let Some(looks) = table.get("looks") else { return Ok(Vec::new()) };
    let looks = looks.as_table().ok_or_else(|| bad("`looks` is not a table"))?;
    let mut out = Vec::with_capacity(looks.len());
    for look in looks.values() {
        let mut params = toml::Table::new();
        params.insert("mode".to_owned(), mode.clone());
        params.insert("palette".to_owned(), look.clone());
        out.push(crate::snapshot::Snapshot { generator: PALETTE_SRGB.id.to_owned(), version: PALETTE_SRGB.version, params });
    }
    Ok(out)
}

/// A theme file's bytes as its palettes: each role converted from Oklab and refused outside the
/// sRGB gamut (half a level of tolerance), the palette read back through `pack`, and the Print
/// palette made by `palette.print`.
pub fn palettes(bytes: &[u8]) -> Result<Palettes, Error> {
    if bytes.len() as u64 > MAX_THEME_BYTES {
        return Err(bad(format!("more than {MAX_THEME_BYTES} bytes")));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
    let theme: ThemeFile = toml::from_str(text).map_err(|e| bad(e.message()))?;
    let colour = colour(&theme)?;
    let print = theme.palette.print_look.as_ref().map(|id| print(&colour, id)).transpose()?;
    let looks = theme.looks.values().map(|a| srgb(theme.mode, a)).collect::<Result<Vec<_>, _>>()?;
    Ok(Palettes { theme, colour, print, looks })
}

/// The authored palette in sRGB, as `pack` reads it.
pub fn colour(theme: &ThemeFile) -> Result<Palette, Error> {
    srgb(theme.mode, &theme.palette)
}

/// A palette authored in Oklab for `mode`, in sRGB as `pack` reads it: what [`colour`] gives a
/// theme file and the `palette.srgb` transform a pack from the theme's palette snapshot.
pub fn srgb(mode: Mode, p: &Authoring) -> Result<Palette, Error> {
    let mut roles = BTreeMap::new();
    for (&role, a) in &p.roles {
        let channels = from_oklab(a.oklab).map(encode);
        if a.oklab.iter().any(|v| !v.is_finite()) || channels.iter().any(|&c| !(-0.5..=255.5).contains(&c)) {
            return Err(bad(format!("{role}: Oklab {:?} lies outside sRGB", a.oklab)));
        }
        if let Some(name) = &a.pattern {
            if !patterned(mode, role) {
                return Err(bad(format!(
                    "{role}: only {PATTERNED:?} (in World) may be painted with a pattern: every other role is measured, and a pattern has no one colour to measure"
                )));
            }
            if a.alpha.is_some() {
                return Err(bad(format!("{role}: a pattern or an alpha, not both")));
            }
            roles.insert(role, Paint::Pattern(name.clone()));
            continue;
        }
        let alpha = match a.alpha {
            None => 255,
            Some(_) if !translucent(mode, role) => {
                return Err(bad(format!(
                    "{role}: only {TRANSLUCENT:?} (and in World {SMUDGES:?}) may have an alpha: every other role is measured, and drawn, opaque"
                )));
            }
            Some(x) if (0.0..=1.0).contains(&x) => (x * 255.0).round() as u8,
            Some(x) => return Err(bad(format!("{role}: alpha {x} is not 0 to 1"))),
        };
        let [r, g, b] = channels.map(|c| c.round().clamp(0.0, 255.0) as u8);
        roles.insert(role, Paint::Colour(Colour([r, g, b, alpha])));
    }
    let palette = Palette { id: p.id.clone(), name: p.name.clone(), mode, roles, print: p.print.clone() };
    let text = toml::to_string(&palette).map_err(|e| Error::Encode(e.to_string()))?;
    read_palette(text.as_bytes(), &PackLimits::default()).map_err(|e| bad(format!("palette `{}`: {e}", p.id)))
}

/// The Print palette `id`, derived from `colour` by `palette.print`.
pub fn print(colour: &Palette, id: &ItemId) -> Result<Palette, Error> {
    let bytes = toml::to_string(colour).map_err(|e| Error::Encode(e.to_string()))?;
    let input = format!("palettes/{}.toml", colour.id);
    let out = (PALETTE_PRINT.run)(&format!("palettes/{id}.toml"), &[(input.as_str(), bytes.as_bytes())])?;
    read_palette(&out, &PackLimits::default()).map_err(|e| bad(e.to_string()))
}
