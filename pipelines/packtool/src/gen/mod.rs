//! `gen`: themes, their slots' generators, and the candidates they write.
//!
//! A **generator** is a pure function of its parameters and a seed to one `pack::Symbol`, with an
//! id and a version (R4 plan §3.2). A **theme** names the slots it fills, each slot's generator
//! and the parameters it gives it. Two themes are built in: [`REFERENCE`], whose one slot is
//! filled by [`reference`] with its default parameters, and [`KIT`], one slot per hand-kit
//! primitive, filled by [`kit`]'s specimens (which take none). Every other theme is a theme file,
//! `pipelines/themes/<id>/theme.toml`, read through [`Repo::read`] (rule 8): its `[symbols]`
//! table gives the theme's hand, its seeds and its slots, each slot's generator (one of [`ink`]'s,
//! W1; [`prop`]'s, B1; [`town`]'s, C1) and every one of its parameters (see [`from_file`]).
//!
//! A generator never reads its theme directly: [`generate`] resolves a slot's parameters into a
//! [`Snapshot`] (canonical, named by its SHA-256) and draws from the snapshot as it reads back,
//! which is what `accept`, `build` and `check <pack>` do again to rebuild approved art (R4 plan
//! §3.3). Snapshots are written to `pipelines/snapshots/` only when art drawn from them is
//! accepted.
//!
//! A **candidate** is one generator's symbol for one seed, written as `pack` reads it to
//! `<out>/<theme>/candidates/<slot>/<generator>.v<version>.<seed>.toml`, under a comment naming
//! where it came from. Candidates are disposable and written only inside `target/pipeline/`
//! ([`crate::out`]); `accept` approves them into a pack ([`crate::accept`]).

pub mod ink;
pub mod kit;
pub mod marker;
pub mod pencil;
pub mod prop;
pub mod reference;
pub mod town;
pub mod vale;

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use fantasymapcraft_base::Seed;
use fantasymapcraft_pack::{Palette, Symbol};
use serde::Deserialize;

use crate::Error;
use crate::out::Out;
use crate::policy::Repo;
use crate::snapshot::Snapshot;

/// How a generator draws: from its parameters (a snapshot's `params` table) and a seed, or, for
/// one that takes no parameters, from a seed alone (its snapshot's table must then be empty).
#[derive(Clone, Copy, Debug)]
pub enum Draw {
    Params(fn(&toml::Table, Seed) -> Result<Symbol, Error>),
    Seed(fn(Seed) -> Result<Symbol, Error>),
}

/// A generator (see the [module](self) docs).
#[derive(Clone, Copy, Debug)]
pub struct Generator {
    pub id: &'static str,
    pub version: u32,
    pub draw: Draw,
}

impl Generator {
    /// The symbol of `seed` under `params`.
    pub fn run(&self, params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
        match self.draw {
            Draw::Params(draw) => draw(params, seed),
            Draw::Seed(_) if !params.is_empty() => Err(Error::Snapshot(format!("{} takes no parameters, but the snapshot gives some", self.id))),
            Draw::Seed(draw) => draw(seed),
        }
    }
}

/// The parameters a theme gives a slot's generator: a built-in theme's, made by a function, or a
/// theme file's table.
#[derive(Clone, Debug)]
pub enum Params {
    Built(fn() -> Result<toml::Table, Error>),
    Given(toml::Table),
}

/// A slot of a theme, the generator that fills it and the parameters the theme gives it (as a
/// table; [`Snapshot::of`] makes it canonical).
#[derive(Clone, Debug)]
pub struct Slot {
    pub id: Cow<'static, str>,
    pub generator: Generator,
    pub params: Params,
    /// The seeds `gen` runs for this slot when given none, from and to, where they are not the
    /// theme's.
    pub seeds: Option<[u64; 2]>,
}

impl Slot {
    /// The parameters the theme gives the slot's generator.
    pub fn params(&self) -> Result<toml::Table, Error> {
        match &self.params {
            Params::Built(make) => make(),
            Params::Given(table) => Ok(table.clone()),
        }
    }
}

/// A theme: its slots, the seeds `gen` runs when given none, and the palette its sheets paint
/// roles with (a theme file's colour palette; the reference sheet's fixed paints when `None`).
#[derive(Clone, Debug)]
pub struct Theme {
    pub id: Cow<'static, str>,
    pub slots: Cow<'static, [Slot]>,
    pub seeds: [u64; 2],
    pub palette: Option<Palette>,
    /// Symbols the theme's sheet stands its candidates beside, on a band of their own: each a
    /// slot and a seed, drawn as `gen` draws them (a theme file's `[symbols] beside`).
    pub beside: Vec<(String, u64)>,
    /// A Battle theme's room presets (joints, wall cap, wall shadow), a theme file's
    /// `[symbols.presets]`.
    pub presets: Option<prop::room::Presets>,
    /// The room its sheet draws below the bands, a theme file's `[symbols.vignette]` (it needs
    /// the presets).
    pub vignette: Option<prop::room::Vignette>,
}

/// The reference theme: one slot, `terrain.hill`, filled by [`reference`]; seeds 1 to 12.
pub const REFERENCE: Theme = Theme {
    id: Cow::Borrowed("reference"),
    slots: Cow::Borrowed(&[Slot {
        id: Cow::Borrowed(reference::SLOT),
        generator: Generator { id: reference::ID, version: reference::VERSION, draw: Draw::Params(reference_hill) },
        params: Params::Built(reference_params),
        seeds: None,
    }]),
    seeds: [1, 12],
    palette: None,
    beside: Vec::new(),
    presets: None,
    vignette: None,
};

/// The kit theme: one slot per hand-kit primitive, filled by [`kit`]; seeds 1 to 4.
pub const KIT: Theme = Theme {
    id: Cow::Borrowed("kit"),
    slots: Cow::Borrowed(&[
        specimen(kit::PEN, kit::pen),
        specimen(kit::HATCH, kit::hatching),
        specimen(kit::STIPPLE, kit::stippling),
        specimen(kit::CROWN, kit::crowned),
        specimen(kit::RIDGE, kit::ridge),
        specimen(kit::ROOF, kit::roof),
        specimen(kit::RING, kit::ringed),
    ]),
    seeds: [1, 4],
    palette: None,
    beside: Vec::new(),
    presets: None,
    vignette: None,
};

/// A kit slot: its specimen, which takes no parameters.
const fn specimen(id: &'static str, draw: fn(Seed) -> Result<Symbol, Error>) -> Slot {
    Slot { id: Cow::Borrowed(id), generator: Generator { id, version: kit::VERSION, draw: Draw::Seed(draw) }, params: Params::Built(no_params), seeds: None }
}

fn no_params() -> Result<toml::Table, Error> {
    Ok(toml::Table::new())
}

fn reference_params() -> Result<toml::Table, Error> {
    toml::Table::try_from(reference::Params::default()).map_err(|e| Error::Encode(format!("{}: its parameters could not be written: {e}", reference::ID)))
}

fn reference_hill(params: &toml::Table, seed: Seed) -> Result<Symbol, Error> {
    let params: reference::Params =
        toml::Value::Table(params.clone()).try_into().map_err(|e| Error::Snapshot(format!("{}: the snapshot's parameters do not read: {e}", reference::ID)))?;
    params.check()?;
    reference::generate(&params, seed)
}

/// Every generator of the built-in themes and every one a theme file may name, once each (what
/// `build` and `check <pack>` rebuild approved art with).
pub fn builtin() -> Vec<Generator> {
    let mut out: Vec<Generator> = Vec::new();
    for g in [&REFERENCE, &KIT]
        .into_iter()
        .flat_map(|t| t.slots.iter().map(|s| s.generator))
        .chain(ink::GENERATORS)
        .chain(prop::GENERATORS)
        .chain(town::GENERATORS)
        .chain(pencil::GENERATORS)
        .chain(marker::GENERATORS)
    {
        if !out.iter().any(|o| o.id == g.id) {
            out.push(g);
        }
    }
    out
}

/// The theme called `name`: a built-in one, or the theme file `pipelines/themes/<name>/theme.toml`
/// read through `repo` (rule 8), which must give symbol slots.
pub fn theme(repo: &Repo, name: &str) -> Result<Theme, Error> {
    if let Some(t) = [&REFERENCE, &KIT].into_iter().find(|t| t.id == name) {
        return Ok(t.clone());
    }
    let path = crate::palette::theme_path(name).map_err(|_| Error::UnknownTheme { theme: name.to_owned() })?;
    let bytes = repo
        .read(&path, crate::palette::MAX_THEME_BYTES)
        .map_err(|r| Error::Refused { what: format!("theme {name}"), refusals: vec![r] })?
        .ok_or_else(|| Error::UnknownTheme { theme: name.to_owned() })?;
    let theme = from_file(&bytes)?;
    if theme.id != name {
        return Err(Error::Snapshot(format!("{path} names the theme `{}`", theme.id)));
    }
    Ok(theme)
}

/// The most seeds one run of `gen` draws for a slot: a `--seeds` list's and a theme's or a slot's
/// own range alike.
pub const MAX_SEEDS: u64 = 1024;

/// Whether `[lo, hi]` is a seed range from low to high of at most [`MAX_SEEDS`] seeds (seeds
/// themselves may be any `u64`).
fn seed_range(r: [u64; 2]) -> bool {
    r[0] <= r[1] && r[1] - r[0] < MAX_SEEDS
}

/// The most slots a theme file may give: Parchment's 70, with its sea monsters, animals and creatures of legend, and room.
pub const MAX_SLOTS: usize = 128;

/// A theme file's `[symbols]` table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Symbols {
    /// The seeds `gen` runs when given none, from and to.
    seeds: [u64; 2],
    /// The theme's hand ([`crate::hand::Hand`]), given to every slot's generator as its `hand`.
    hand: toml::Table,
    /// The roof style preset ([`town::Roof`]), given to every roofed town generator as its `roof`.
    #[serde(default)]
    roof: Option<toml::Table>,
    slot: Vec<SlotFile>,
    /// Symbols the sheet stands the candidates beside ([`Theme::beside`]).
    #[serde(default)]
    beside: Vec<Beside>,
    /// A Battle theme's room presets ([`Theme::presets`]) and its sheet's room ([`Theme::vignette`]).
    #[serde(default)]
    presets: Option<toml::Table>,
    #[serde(default)]
    vignette: Option<toml::Table>,
}

/// One of `[symbols] beside`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Beside {
    slot: String,
    seed: u64,
}

/// One `[[symbols.slot]]`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotFile {
    id: String,
    generator: String,
    params: toml::Table,
    #[serde(default)]
    seeds: Option<[u64; 2]>,
}

/// A theme file's bytes as a theme: its palettes as [`crate::palette::palettes`] makes them (the
/// sheet paints with the colour one), and its `[symbols]`: the seeds, the hand, and each slot's
/// id, generator (one of [`ink::GENERATORS`], [`prop::GENERATORS`] or [`town::GENERATORS`]) and
/// parameters. Every slot's parameters are given whole: the hand is added to each as `hand`, the
/// slot's id as `slot` (a slot may give neither) and, to a roofed town generator's, the theme's
/// `[symbols.roof]` as `roof`, so a snapshot holds everything its symbols are drawn from; and the
/// generator checks the table, unknown or missing keys and ranges, before the theme is returned,
/// so a theme that names a parameter wrongly is refused at once, not when a seed draws. Refused: no
/// `[symbols]`, no slot or more than [`MAX_SLOTS`], a slot named twice, two slots whose symbols
/// share a name, an unknown generator, seeds out of order or more than [`MAX_SEEDS`] of them (the
/// theme's or a slot's own, which replace the theme's for that slot), a `beside` naming no slot of
/// the theme.
pub fn from_file(bytes: &[u8]) -> Result<Theme, Error> {
    let palettes = crate::palette::palettes(bytes)?;
    let file = &palettes.theme;
    let bad = |why: String| Error::Snapshot(format!("theme {}: {why}", file.id));
    let symbols: Symbols = file
        .symbols
        .clone()
        .ok_or_else(|| bad("no [symbols] table: the theme gives no symbol slots".into()))?
        .try_into()
        .map_err(|e: toml::de::Error| bad(format!("[symbols]: {}", e.message())))?;
    if symbols.slot.is_empty() || symbols.slot.len() > MAX_SLOTS {
        return Err(bad(format!("[symbols] gives 1 to {MAX_SLOTS} slots, not {}", symbols.slot.len())));
    }
    if !seed_range(symbols.seeds) {
        return Err(bad(format!("[symbols] seeds run from low to high, at most {MAX_SEEDS} of them")));
    }
    // The roof style preset, checked once whether or not a slot is roofed.
    if let Some(roof) = &symbols.roof {
        let preset: town::Roof = toml::Value::Table(roof.clone()).try_into().map_err(|e: toml::de::Error| bad(format!("[symbols.roof]: {}", e.message())))?;
        preset.check().map_err(|what| bad(format!("[symbols.roof]: the parameter `{what}` is out of range")))?;
    }
    let mut slots: Vec<Slot> = Vec::with_capacity(symbols.slot.len());
    let mut names: Vec<String> = Vec::with_capacity(symbols.slot.len());
    for s in symbols.slot {
        fantasymapcraft_pack::SlotId::new(s.id.as_str()).map_err(|_| bad(format!("`{}` is not a slot id", s.id)))?;
        if slots.iter().any(|o| o.id == s.id) {
            return Err(bad(format!("slot `{}` given twice", s.id)));
        }
        let generator = ink::GENERATORS
            .into_iter()
            .chain(prop::GENERATORS)
            .chain(town::GENERATORS)
            .chain(pencil::GENERATORS)
            .chain(marker::GENERATORS)
            .find(|g| g.id == s.generator)
            .ok_or_else(|| bad(format!("slot `{}`: no generator `{}`", s.id, s.generator)))?;
        let mut params = s.params;
        if params.insert("hand".into(), toml::Value::Table(symbols.hand.clone())).is_some() {
            return Err(bad(format!("slot `{}` gives its own hand; the theme's [symbols.hand] is every slot's", s.id)));
        }
        if params.insert("slot".into(), toml::Value::String(s.id.clone())).is_some() {
            return Err(bad(format!("slot `{}` names a slot in its parameters; its id is its slot", s.id)));
        }
        if params.contains_key("roof") {
            return Err(bad(format!("slot `{}` gives its own roof; the theme's [symbols.roof] is every roofed slot's", s.id)));
        }
        if town::ROOFED.contains(&generator.id) {
            let roof = symbols.roof.as_ref().ok_or_else(|| bad(format!("slot `{}` is roofed, but the theme gives no [symbols.roof]", s.id)))?;
            params.insert("roof".into(), toml::Value::Table(roof.clone()));
        }
        // Symbols are named `<name>.<seed>` in the pack: two slots of one name would give one file.
        let name = params.get("placed").and_then(|p| p.get("name")).and_then(toml::Value::as_str).unwrap_or_default().to_owned();
        if names.contains(&name) {
            return Err(bad(format!("slot `{}` names its symbols `{name}` as another slot does: each slot's `placed.name` is its own", s.id)));
        }
        names.push(name);
        if s.seeds.is_some_and(|r| !seed_range(r)) {
            return Err(bad(format!("slot `{}`: seeds run from low to high, at most {MAX_SEEDS} of them", s.id)));
        }
        let slot = Slot { id: Cow::Owned(s.id), generator, params: Params::Given(params), seeds: s.seeds };
        // Checked as a rebuild reads it: from its snapshot.
        let snapshot = Snapshot::read(&Snapshot::of(&slot)?.to_bytes()?)?;
        let checked = if prop::GENERATORS.iter().any(|g| g.id == generator.id) {
            prop::check(&generator, &snapshot.params)
        } else if town::GENERATORS.iter().any(|g| g.id == generator.id) {
            town::check(&generator, &snapshot.params)
        } else if pencil::GENERATORS.iter().any(|g| g.id == generator.id) {
            pencil::check(&generator, &snapshot.params)
        } else if marker::GENERATORS.iter().any(|g| g.id == generator.id) {
            marker::check(&generator, &snapshot.params)
        } else {
            ink::check(&generator, &snapshot.params)
        };
        checked.map_err(|e| bad(format!("slot `{}`: {e}", slot.id)))?;
        slots.push(slot);
    }
    let mut beside = Vec::with_capacity(symbols.beside.len());
    for b in symbols.beside {
        if !slots.iter().any(|s| s.id == b.slot) {
            return Err(bad(format!("[symbols] beside names `{}`, which is not a slot", b.slot)));
        }
        beside.push((b.slot, b.seed));
    }
    let presets = match &symbols.presets {
        Some(_) if file.mode != fantasymapcraft_pack::Mode::Battle => return Err(bad("[symbols.presets] are a Battle theme's".into())),
        Some(t) => {
            let p: prop::room::Presets =
                toml::Value::Table(t.clone()).try_into().map_err(|e: toml::de::Error| bad(format!("[symbols.presets]: {}", e.message())))?;
            p.check().map_err(|what| bad(format!("[symbols.presets]: the parameter `{what}` is out of range")))?;
            Some(p)
        }
        None => None,
    };
    let vignette = match &symbols.vignette {
        Some(_) if presets.is_none() => return Err(bad("[symbols.vignette] needs the room presets, [symbols.presets]".into())),
        Some(t) => {
            let v: prop::room::Vignette =
                toml::Value::Table(t.clone()).try_into().map_err(|e: toml::de::Error| bad(format!("[symbols.vignette]: {}", e.message())))?;
            let ids: Vec<&str> = slots.iter().map(|s| &*s.id).collect();
            v.check(&ids).map_err(|what| bad(format!("[symbols.vignette]: {what}")))?;
            Some(v)
        }
        None => None,
    };
    Ok(Theme { id: Cow::Owned(file.id.clone()), slots: Cow::Owned(slots), seeds: symbols.seeds, palette: Some(palettes.colour), beside, presets, vignette })
}

impl Theme {
    /// The theme's seeds when given none, in order; never more than [`MAX_SEEDS`].
    pub fn default_seeds(&self) -> Vec<Seed> {
        (self.seeds[0]..=self.seeds[1]).take(MAX_SEEDS as usize).map(Seed).collect()
    }

    /// `slot`'s seeds when given none: its own, or else the theme's; never more than
    /// [`MAX_SEEDS`] (a theme file's ranges are refused past it; a theme built in code is cut).
    pub fn seeds_of(&self, slot: &Slot) -> Vec<Seed> {
        let [lo, hi] = slot.seeds.unwrap_or(self.seeds);
        (lo..=hi).take(MAX_SEEDS as usize).map(Seed).collect()
    }

    /// The slot called `id`.
    pub fn slot(&self, id: &str) -> Result<&Slot, Error> {
        self.slots.iter().find(|s| s.id == id).ok_or_else(|| Error::UnknownSlot { theme: self.id.to_string(), slot: id.to_owned() })
    }

    /// Its slots' ids, in order.
    pub fn slot_ids(&self) -> Vec<&str> {
        self.slots.iter().map(|s| &*s.id).collect()
    }
}

/// One generator's symbol for one seed.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub slot: String,
    pub generator: &'static str,
    pub version: u32,
    pub seed: Seed,
    pub symbol: Symbol,
}

impl Candidate {
    /// Its file's name in its slot's folder.
    pub fn file_name(&self) -> String {
        format!("{}.v{}.{}.toml", self.generator, self.version, self.seed.0)
    }

    /// Its file: a comment naming the generator, version and seed, then the symbol as `pack`
    /// reads it. The same candidate gives the same bytes on every target.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let body = toml::to_string(&self.symbol).map_err(|e| Error::Encode(format!("{}: the symbol could not be written: {e}", self.file_name())))?;
        let head =
            format!("# Candidate {}: generator {} version {}, seed {} (packtool gen).\n", self.symbol.id().as_str(), self.generator, self.version, self.seed.0);
        Ok([head.into_bytes(), body.into_bytes()].concat())
    }
}

/// Runs `theme`'s generators, every slot or only `slot`, for each of `seeds`, in slot then seed
/// order.
pub fn generate(theme: &Theme, slot: Option<&str>, seeds: &[Seed]) -> Result<Vec<Candidate>, Error> {
    let slots: Vec<&Slot> = match slot {
        Some(id) => vec![theme.slot(id)?],
        None => theme.slots.iter().collect(),
    };
    let mut out = Vec::with_capacity(slots.len().saturating_mul(seeds.len()));
    for slot in slots {
        let g = slot.generator;
        // Drawn from the snapshot as it reads back, exactly as a rebuild draws.
        let snapshot = Snapshot::read(&Snapshot::of(slot)?.to_bytes()?)?;
        for &seed in seeds {
            out.push(Candidate { slot: slot.id.to_string(), generator: g.id, version: g.version, seed, symbol: g.run(&snapshot.params, seed)? });
        }
    }
    Ok(out)
}

/// [`generate`] with each slot's own seeds ([`Theme::seeds_of`]): what `gen` runs when given none.
pub fn generate_default(theme: &Theme, slot: Option<&str>) -> Result<Vec<Candidate>, Error> {
    let slots: Vec<&Slot> = match slot {
        Some(id) => vec![theme.slot(id)?],
        None => theme.slots.iter().collect(),
    };
    let mut out = Vec::new();
    for s in slots {
        out.extend(generate(theme, Some(&s.id), &theme.seeds_of(s))?);
    }
    Ok(out)
}

/// The folder of `theme`'s candidates under `out`.
pub fn candidates_dir(out: &Path, theme: &Theme) -> PathBuf {
    out.join(&*theme.id).join("candidates")
}

/// Writes `candidates` of `theme` under `out`. Each slot written is emptied of its earlier
/// candidates (regular `.toml` files only) first, so a sheet shows only this run's; other slots
/// are left as they are. Every folder and file goes through `out`'s checks before anything is
/// deleted or written. Returns the files written.
pub fn write(out: &Out, theme: &Theme, candidates: &[Candidate]) -> Result<Vec<PathBuf>, Error> {
    let io = |path: &Path, e: std::io::Error| Error::Io { path: path.display().to_string(), detail: e.to_string() };
    let root = candidates_dir(out.path(), theme);
    let mut slots: Vec<&str> = candidates.iter().map(|c| c.slot.as_str()).collect();
    slots.dedup();
    for slot in slots {
        let dir = out.dir(&root.join(slot))?;
        for entry in std::fs::read_dir(&dir).map_err(|e| io(&dir, e))? {
            let path = entry.map_err(|e| io(&dir, e))?.path();
            let regular = std::fs::symlink_metadata(&path).map_err(|e| io(&path, e))?.file_type().is_file();
            if regular && path.extension().is_some_and(|x| x == "toml") {
                std::fs::remove_file(&path).map_err(|e| io(&path, e))?;
            }
        }
    }
    let mut written = Vec::with_capacity(candidates.len());
    for c in candidates {
        let path = out.file(&root.join(&c.slot).join(c.file_name()))?;
        std::fs::write(&path, c.to_bytes()?).map_err(|e| io(&path, e))?;
        written.push(path);
    }
    Ok(written)
}
