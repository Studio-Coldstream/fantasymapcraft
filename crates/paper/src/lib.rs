//! FantasyMapCraft `paper` (layer 4): weathered paper from its parameters (N-W-15, D12, D17), as a
//! pure function of the stored sheet, the page and nothing else (r5-plan §3.2).
//!
//! [`sheet`] ports the R3.3a vector-paper spike's edge displacement, edge wear and age tint (our
//! own code, `plan/spikes/vector-paper`):
//!
//! - the **trim outline** ([`Sheet::outline`]): the page rectangle with its edge displaced inward by
//!   jaggedness and worn by nicks, small tears and lost corners ([`edge`]), one canonical `geom`
//!   region, which is also the mask the map is clipped to (D17a);
//! - the **age tint** ([`Sheet::colour`]): the sheet's colour from fresh cream to old brown, and
//!   [`aged_colour`], a look's paper colour aged along the same ramp (D105);
//! - what the parameters draw after age ([`Drawn`]), and what they ask for that is **not drawn
//!   yet** ([`NotDrawn`]: stains, foxing, folds, burn, grain and the roll; AGENTS.md rule 15).
//!
//! **Canonical** (architecture §4.3): the outline is built from `+ − × ÷ √`, `floor` and `ceil`,
//! `base::canon` and this crate's own noise only; this crate's `clippy.toml` bans the platform's
//! maths library. Work split across a [`Parallel`] is joined in order, so one worker and many give
//! the same sheet.
//!
//! **Recipe** ([`RECIPE`]): the sheet's stored `recipe_version` names the recipe that draws it; a
//! change of output needs a new version, and a version this crate does not make is refused.
//!
//! `derive` draws the sheet into the display list (PA2). Not here: the Paper tab (the editor lane),
//! stains, foxing and folds (N-W-26, after R5's exit), the roll (R5.8, D91).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod edge;
mod error;
pub mod fibre;
pub mod fold;
pub mod fox;
pub mod grain;
pub mod mottle;
mod noise;
mod params;
mod poster;
pub mod roll;
pub mod stain;
mod tint;
pub mod tone;

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU, Quanta};
use fantasymapcraft_doc::PaperSheet;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::Colour;

pub use edge::{MARGIN_SHARE, MAX_SAMPLES};
pub use error::PaperError;
pub use params::{Drawn, NotDrawn};
pub use tint::{aged_colour, tint_colour};

/// A recipe's id and version, stored with the sheet (`PaperSheet::recipe_version`) so old papers
/// keep their look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Recipe {
    pub id: &'static str,
    pub version: u32,
}

/// The paper recipe this crate makes for a new sheet: version 2 draws stains ([`stain`]), version
/// 3 foxing too ([`fox`]), version 4 the burnt edge and its char ([`edge`]), version 5 the folds
/// ([`fold`]), version 6 the grain ([`grain`]), version 7 the mottle ([`mottle`]), version 8 the edge's tone ([`tone`] and the rim,
/// [`edge::RIM_BANDS`]), version 9 the fibres with the grain ([`fibre`]), version 10 the
/// straight edge of a sheet whose edge is not torn, however old ([`Drawn`]).
pub const RECIPE: Recipe = Recipe { id: "paper", version: 10 };

/// The recipe versions this crate draws, oldest first: a sheet keeps the look of the version it
/// was made with. Version 1 is the edge and the tint; version 2 adds the stains, version 3 the foxing, version 4 the burn, version 5 the folds, version 6 the grain, version 7 the mottle, version 8 the edge's tone, version 9 the fibres, version 10 the straight edge.
pub const RECIPES: [u32; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

/// The first recipe version that draws stains.
pub const STAINS_FROM: u32 = 2;

/// The first recipe version that draws foxing.
pub const FOXING_FROM: u32 = 3;

/// The first recipe version that draws burn.
pub const BURN_FROM: u32 = 4;

/// The first recipe version that draws folds.
pub const FOLDS_FROM: u32 = 5;

/// The first recipe version that draws grain.
pub const GRAIN_FROM: u32 = 6;

/// The first recipe version that draws the mottle (from the sheet's age).
pub const MOTTLE_FROM: u32 = 7;

/// The first recipe version that draws the edge's tone: the vignette, the grime and the rim (from
/// the sheet's age).
pub const TONE_FROM: u32 = 8;

/// The first recipe version that draws the fibres, with the grain.
pub const FIBRES_FROM: u32 = 9;

/// The first recipe version whose edge only jaggedness, wear and burn tear: with all three at 0 the
/// sheet is the whole page, corners and all, at any age.
pub const STRAIGHT_FROM: u32 = 10;

/// The shortest page side paper is made for, in map units.
pub const MIN_SIDE_MU: f64 = 16.0;

/// A sheet of paper on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// The trim outline: where the paper is, inside the page and within [`Sheet::margin`] of its
    /// edge everywhere along it.
    pub outline: MultiPolygon,
    /// The sheet's opaque colour (the age tint).
    pub colour: Colour,
    /// How deep the band along the page's edge is that the paper's edge lies in, in quanta.
    pub margin: Quanta,
    /// The parameters drawn, after age.
    pub drawn: Drawn,
    /// The parameters set but not drawn yet, to be told to the user (rule 15); empty when every
    /// set parameter is drawn.
    pub not_drawn: Vec<NotDrawn>,
    /// The vignette and its light (recipe 8), the mottle (recipe 7), the grime (recipe 8), the
    /// stains (recipe 2), the foxing (recipe 3), the rim (recipe 8), the char of a burnt edge
    /// (recipe 4) and the folds (recipe 5), translucent, drawn in order over the sheet; none from a
    /// recipe before them or when the sheet has none of them.
    pub marks: Vec<stain::Mark>,
    /// The grain (recipe 6) and, from recipe 9, the fibres: tiles a caller repeats over the sheet,
    /// beneath the marks; none from a recipe before it, at no grain, or on a page too large for it
    /// (then in `not_drawn`).
    pub grain: Vec<grain::GrainTile>,
}

/// The most points the sheet `paper` makes on `page` is made of, for a caller that admits it
/// before it is made: its edge's samples and the marks its recipe and parameters ask for. 0 for a
/// page too small for a sheet; another paper [`sheet`] refuses is counted as if it were made.
pub fn sheet_points(paper: &PaperSheet, page: GridRect) -> u64 {
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    if w.min(h) < MIN_SIDE_MU * QUANTA_PER_MU as f64 {
        return 0;
    }
    let p = &paper.params;
    let samples = edge_of(paper, w, h).1.sample_count();
    let aged = p.age > 0.0;
    let parts = [
        (1, true, samples),
        (STAINS_FROM, p.stains > 0.0, stain::MAX_STAIN_POINTS),
        (FOXING_FROM, p.foxing > 0.0, fox::MAX_FOX_POINTS),
        (BURN_FROM, p.burn > 0.0, edge::CHAR_BANDS.len() as u64 * 4 * samples),
        (FOLDS_FROM, true, fold::points(p.folds.cols, p.folds.rows, page)),
        (GRAIN_FROM, p.grain > 0.0, grain::MAX_GRAIN_POINTS),
        (FIBRES_FROM, p.grain > 0.0, fibre::MAX_FIBRE_POINTS),
        // The bands of a field do not overlap: kept to the sheet, they share its outline once.
        (MOTTLE_FROM, aged, mottle::MAX_MOTTLE_POINTS + mottle::FIELDS.len() as u64 * samples),
        (TONE_FROM, aged, tone::MAX_TONE_POINTS + 3 * samples),
        // Each band of the rim has the outline on one side, and is kept to it.
        (TONE_FROM, aged, edge::RIM_BANDS.len() as u64 * 3 * samples),
    ];
    parts.into_iter().filter(|&(from, on, _)| on && paper.recipe_version >= from).map(|(.., points)| points).sum()
}

/// The sheet `paper` makes on `page` without its marks and grain: [`sheet`]'s outline, colour,
/// margin and drawn parameters, refused for the same papers and pages, at a small part of an aged
/// sheet's cost, for a caller that draws no marks. Grain the page is too large for is not said.
pub fn bare_sheet(paper: &PaperSheet, page: GridRect, limits: &Limits, parallel: &dyn Parallel) -> Result<Sheet, PaperError> {
    begun(paper, page, limits, parallel).map(|(_, sheet)| sheet)
}

/// The parameters `paper`'s recipe draws and its edge on a page `w` × `h` quanta.
fn edge_of(paper: &PaperSheet, w: f64, h: f64) -> (Drawn, edge::Edge) {
    let (p, recipe) = (&paper.params, paper.recipe_version);
    let drawn = Drawn::of(p, recipe);
    let burn = if recipe >= BURN_FROM { p.burn } else { 0.0 };
    // A straight edge has sharp corners, which round as it is torn.
    let round = if recipe >= STRAIGHT_FROM { (drawn.jaggedness.max(drawn.wear) / params::TORN).min(1.0) } else { 1.0 };
    (drawn, edge::Edge::new(w, h, &drawn, round, burn, paper.seed.0))
}

/// A sheet's edge, and the sheet before its marks and grain.
fn begun(paper: &PaperSheet, page: GridRect, limits: &Limits, parallel: &dyn Parallel) -> Result<(edge::Edge, Sheet), PaperError> {
    paper.validate().map_err(PaperError::Invalid)?;
    if !RECIPES.contains(&paper.recipe_version) {
        return Err(PaperError::UnknownRecipe { version: paper.recipe_version });
    }
    page.min().check(limits)?;
    page.max().check(limits)?;
    let (w, h) = (page.max().x - page.min().x, page.max().y - page.min().y);
    if (w.min(h) as f64) < MIN_SIDE_MU * QUANTA_PER_MU as f64 {
        return Err(PaperError::PageTooSmall);
    }
    let (drawn, edge) = edge_of(paper, w as f64, h as f64);
    let points = edge.walk(page.min(), parallel)?;
    let outline = MultiPolygon::from_loops(&[points], limits, &BooleanBudget::default())?;
    let (colour, margin, not_drawn) = (tint_colour(drawn.tint), Quanta(edge.margin() as i64), NotDrawn::of(paper));
    Ok((edge, Sheet { outline, colour, margin, drawn, not_drawn, marks: Vec::new(), grain: Vec::new() }))
}

/// The sheet `paper` makes on `page` (the paper's rectangle in map quanta, normally the map's
/// extent). Refused, before any work, when the paper's parameters are invalid, its recipe version
/// is not one of [`RECIPES`], the page is outside `limits` or its shorter side is below
/// [`MIN_SIDE_MU`].
pub fn sheet(paper: &PaperSheet, page: GridRect, limits: &Limits, parallel: &dyn Parallel) -> Result<Sheet, PaperError> {
    let (edge, bare) = begun(paper, page, limits, parallel)?;
    let (outline, drawn) = (&bare.outline, &bare.drawn);
    let mut marks = Vec::new();
    let kept = |marks: &mut Vec<stain::Mark>, made: Vec<stain::Mark>| -> Result<(), PaperError> {
        for mark in made {
            let region = boolean(outline, &mark.region, BoolOp::Intersection, limits, &BooleanBudget::default())?;
            if !region.is_empty() {
                marks.push(stain::Mark { region, ..mark });
            }
        }
        Ok(())
    };
    let Colour([r, g, b, _]) = tint_colour(drawn.tint);
    let (age, sharp) = (paper.params.age, paper.recipe_version >= STRAIGHT_FROM);
    // The paper's own tone first, beneath the rest, each mark kept to the sheet: the vignette and
    // its light, the mottle, then the grime along the edge.
    let (vignette, grime) = match paper.recipe_version >= TONE_FROM {
        true => tone::tone(age, [r, g, b], page, outline, paper.seed.0, sharp, limits)?,
        false => (Vec::new(), Vec::new()),
    };
    kept(&mut marks, vignette)?;
    if paper.recipe_version >= MOTTLE_FROM {
        kept(&mut marks, mottle::mottle(age, [r, g, b], page, paper.seed.0, sharp, limits)?)?;
    }
    kept(&mut marks, grime)?;
    if paper.recipe_version >= STAINS_FROM {
        marks.extend(stain::stains(paper.params.stains, page, paper.seed.0, limits)?);
    }
    if paper.recipe_version >= FOXING_FROM {
        marks.extend(fox::foxing(paper.params.foxing, page, paper.seed.0, limits)?);
    }
    // The darkened rim just inside the edge, under the char.
    if paper.recipe_version >= TONE_FROM && age > 0.0 {
        let [r, g, b] = poster::Ink::Grime.of([r, g, b]);
        for (band, &(_, alpha)) in edge.rim_bands(page.min(), parallel)?.into_iter().zip(edge::RIM_BANDS.iter()) {
            let band = MultiPolygon::from_loops(&band, limits, &BooleanBudget::default())?;
            let a = (alpha * age * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
            kept(&mut marks, vec![stain::Mark { region: band, colour: Colour([r, g, b, a]) }])?;
        }
    }
    // The char: each band's pieces along the burnt runs, inside the sheet.
    for (pieces, &(_, [r, g, b], alpha)) in edge.char_bands(page.min(), parallel)?.into_iter().zip(edge::CHAR_BANDS.iter()) {
        if pieces.is_empty() {
            continue;
        }
        let band = MultiPolygon::from_loops(&pieces, limits, &BooleanBudget::default())?;
        let region = boolean(outline, &band, BoolOp::Intersection, limits, &BooleanBudget::default())?;
        if !region.is_empty() {
            let a = (alpha * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
            marks.push(stain::Mark { region, colour: Colour([r, g, b, a]) });
        }
    }
    if paper.recipe_version >= FOLDS_FROM {
        let folds = paper.params.folds;
        // The folds run past the sheet at both ends: each kept to it.
        kept(&mut marks, fold::folds(folds.cols, folds.rows, age, page, paper.seed.0, limits)?)?;
    }
    // Grain the page is too large for is left out and said (rule 15).
    let (grain, grain_left_out) = match paper.recipe_version >= GRAIN_FROM {
        true => match grain::grain(paper.params.grain, page, paper.seed.0, limits)? {
            Some(tiles) => (tiles, false),
            None => (Vec::new(), true),
        },
        false => (Vec::new(), false),
    };
    // The fibres join the grain: two more tiles, or with the grain left out and said.
    let (grain, grain_left_out) = match paper.recipe_version >= FIBRES_FROM && !grain_left_out {
        true => match fibre::fibres(paper.params.grain, page, paper.seed.0, limits)? {
            Some(tiles) => (grain.into_iter().chain(tiles).collect(), false),
            None => (Vec::new(), true),
        },
        false => (grain, grain_left_out),
    };
    let mut not_drawn = bare.not_drawn;
    if grain_left_out {
        not_drawn.push(NotDrawn::Grain);
        not_drawn.sort();
    }
    Ok(Sheet { not_drawn, marks, grain, ..bare })
}
