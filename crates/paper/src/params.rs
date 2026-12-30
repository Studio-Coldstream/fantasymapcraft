//! What the parameters draw: age folded into the drawn parameters, and the parameters that are
//! not drawn yet, reported (AGENTS.md rule 15).
//!
//! **Age** is the master control, as in the R3.3a spike, where a parameter that was not set
//! followed age. The document stores every parameter (`doc::PaperParams`), so here age *raises*
//! each drawn parameter instead: `1 − (1 − value)(1 − share)`, with `share` growing with age to
//! less than 1. So raising age or the parameter itself never lowers the result, a parameter
//! always still counts at full age, and a sheet of age 0 is exactly its parameters.
//!
//! **From recipe 10** age tears only an edge that is torn: jaggedness and wear at 0 stay 0 at any
//! age, so an old, dark sheet can have a straight, whole edge. Each is raised in full from [`TORN`]
//! up, where the recipe draws what recipe 9 does, and by a part that grows with it below, so there
//! is no jump between a straight edge and a hardly torn one.

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_doc::{PaperParams, PaperSheet};

/// How much of the way to 1 age takes each drawn parameter at age 1.
const AGE_JAGGEDNESS: f64 = 0.65;
const AGE_WEAR: f64 = 0.85;
const AGE_TINT: f64 = 0.75;
/// The stored jaggedness or wear from which age tears the edge in full (recipe 10).
pub(crate) const TORN: f64 = 0.2;

fn raised(value: f64, share: f64) -> f64 {
    1.0 - (1.0 - value) * (1.0 - share)
}

/// The parameters the sheet is drawn with, each 0 to 1, after age (see the [module](self)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// Edge displacement: wobble, roughness and fine fibre along the edge.
    pub jaggedness: f64,
    /// Edge wear: nicks, small tears, lost corners and rounder corners.
    pub wear: f64,
    /// Age tint: fresh cream (0) to old brown (1).
    pub tint: f64,
}

impl Drawn {
    /// The parameters recipe `recipe` draws for `params`, which are valid (each in `0..=1`).
    pub fn of(params: &PaperParams, recipe: u32) -> Self {
        let age = params.age;
        // How much of age's share a torn edge takes: all of it before recipe 10.
        let torn = |v: f64| if recipe >= crate::STRAIGHT_FROM { (v / TORN).min(1.0) } else { 1.0 };
        // Wear comes on late: age^1.25, as `age · ⁴√age`.
        let late = age * age.sqrt().sqrt();
        Self {
            jaggedness: raised(params.edge_jaggedness, AGE_JAGGEDNESS * age * torn(params.edge_jaggedness)),
            wear: raised(params.edge_wear, AGE_WEAR * late * torn(params.edge_wear)),
            tint: raised(params.tint, AGE_TINT * age),
        }
    }
}

/// A parameter the sheet has but this recipe does not draw yet (the spike's other features; N-W-26
/// and R5.8). Reported only when it would show: a value above 0, a fold line, a roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum NotDrawn {
    Stains,
    Foxing,
    Folds,
    Burn,
    Grain,
    /// The rolled sheet (D20, D23, D25), roadmap R5.8 (D91).
    Roll,
}

impl NotDrawn {
    /// The parameter's name, as the document's checks name it.
    pub fn param(self) -> &'static str {
        match self {
            NotDrawn::Stains => "paper.stains",
            NotDrawn::Foxing => "paper.foxing",
            NotDrawn::Folds => "paper.folds",
            NotDrawn::Burn => "paper.burn",
            NotDrawn::Grain => "paper.grain",
            NotDrawn::Roll => "paper.roll",
        }
    }

    /// The parameters of `sheet` that would show but are not drawn, in this enum's order.
    pub fn of(sheet: &PaperSheet) -> Vec<NotDrawn> {
        let p = &sheet.params;
        let set = [
            (NotDrawn::Stains, p.stains > 0.0 && sheet.recipe_version < crate::STAINS_FROM),
            (NotDrawn::Foxing, p.foxing > 0.0 && sheet.recipe_version < crate::FOXING_FROM),
            (NotDrawn::Folds, (p.folds.cols > 0 || p.folds.rows > 0) && sheet.recipe_version < crate::FOLDS_FROM),
            (NotDrawn::Burn, p.burn > 0.0 && sheet.recipe_version < crate::BURN_FROM),
            (NotDrawn::Grain, p.grain > 0.0 && sheet.recipe_version < crate::GRAIN_FROM),
            (NotDrawn::Roll, sheet.surface.is_some()),
        ];
        set.into_iter().filter_map(|(n, on)| on.then_some(n)).collect()
    }
}

impl Explain for NotDrawn {
    fn message(&self) -> Message {
        Message::new("The paper's {param} is not drawn yet; the sheet is shown without it.").with("param", Arg::Literal(self.param().to_owned()))
    }
}
