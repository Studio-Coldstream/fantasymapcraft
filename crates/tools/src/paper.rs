//! The paper's wear (D239; mockup 07's Wear section): `paper.adjust` sets the parameters of the
//! map's paper sheet in one undo step, keeping the sheet's recipe (as a river's edits keep its,
//! D100): a sheet made by an older recipe keeps what it is given but does not draw what its recipe
//! does not. What is left out stays. The result names the parameters set but not drawn (AGENTS.md
//! rule 15), as `paper::NotDrawn` reports them, so a caller without a canvas is told too.
//!
//! `paper.roll` (D239 RP3) rolls the sheet at the edges named, reshapes its roll or lays it flat;
//! its result and notice say where the roll is drawn (a PNG of the whole map) and where the sheet
//! is still flat.

use fantasymapcraft_base::{Explain, Message, Seed};
use fantasymapcraft_doc::paper::MAX_FOLDS;
use fantasymapcraft_doc::{Folds, Map, PaperMarks, RollEdges, RollSurface};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_paper::{NotDrawn, STRAIGHT_FROM};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "paper.adjust",
        title: "Adjust the paper",
        summary: "Sets the paper's age, edge raggedness, edge wear, tint and its other wear in one undo step, each from 0 to 1, or gives it a new seed. What is left out stays. An old, dark sheet has a straight, whole edge with `edge_jaggedness`, `edge_wear` and `burn` at 0. The sheet keeps its recipe; the result lists the settings that are set but that it does not draw.",
        beginner: "Make the paper older or newer, more ragged or more worn.",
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
        id: "paper.roll",
        title: "Roll the paper",
        summary: "Rolls the paper's sheet at the edges named, or lays it flat with none, and sets how far it turns, how loose and tapered it is, how it leans and waves and how wide its ends open, in one undo step. With `whole_map`, as a new roll has it, the whole map lies flat and the rolls are more paper beyond it; without, the map runs into them. The added paper is of the same sheet, so its stains and tears move. What is left out stays. The canvas and an export of the whole map draw it rolled; a preview and an export of a part of the map draw the sheet flat, which the result says.",
        beginner: "Roll the map's edges up like an old scroll, or lay it flat.",
        area: Area::Paper,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<Roll>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: roll,
    },
    ToolSpec {
        id: "paper.place_marks",
        title: "Place the paper's marks",
        summary: "Puts the paper's marks (its stains, spots, burn, folds and grain) just above the paper, under everything painted on it, or over everything on the map, and shows or hides them, in one undo step. What is left out stays.",
        beginner: "Show the paper's stains and folds under the map or over it, or hide them.",
        area: Area::Paper,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<PlaceMarks>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: marks_deps,
        run: place_marks,
    },
];

/// `paper.place_marks`'s parameters (D240): at least one; each left out stays as it is.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceMarks {
    /// Over everything on the map (true), or just above the paper, under everything painted on it
    /// (false, as a new map has them).
    #[serde(default)]
    pub over_all: Option<bool>,
    /// Whether the marks are shown (true at a new map).
    #[serde(default)]
    pub visible: Option<bool>,
}

impl ParamType for PlaceMarks {
    fn check(&self) -> Result<(), ToolError> {
        if self.over_all.is_none() && self.visible.is_none() {
            return Err(fantasymapcraft_engine::invalid!("over_all", "give over_all, visible, or both"));
        }
        Ok(())
    }
}

/// An edge of the sheet that rolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// `paper.roll`'s parameters (D239 RP3). Each left out stays as it is; a sheet not rolled yet
/// needs its edges first.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Roll {
    /// The edges that roll; none lays the sheet flat.
    #[serde(default)]
    pub edges: Option<Vec<Edge>>,
    /// How far each roll turns, 0.4 to 1.6 turns.
    #[serde(default)]
    pub turns: Option<f64>,
    /// 0 (rolled tight) to 1 (loose and wide).
    #[serde(default)]
    pub looseness: Option<f64>,
    /// −1 to 1: each roll narrows toward one end.
    #[serde(default)]
    pub taper: Option<f64>,
    /// −1 to 1: each roll's axis leans off its edge.
    #[serde(default)]
    pub skew: Option<f64>,
    /// 0 to 1: how much each roll waves along its length.
    #[serde(default)]
    pub waviness: Option<f64>,
    /// 0 to 1: how much wider than its middle each roll opens at its first and its last end.
    #[serde(default)]
    pub flare: Option<[f64; 2]>,
    /// Whether the whole map lies flat between the rolls, which are then more paper beyond it (true, as a new roll has it), or runs
    /// into them (false).
    #[serde(default)]
    pub whole_map: Option<bool>,
}

impl ParamType for Roll {
    fn check(&self) -> Result<(), ToolError> {
        let shares = [("looseness", self.looseness), ("waviness", self.waviness)];
        for (name, v) in shares {
            if v.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                return Err(fantasymapcraft_engine::invalid!(name, "must be from 0 to 1"));
            }
        }
        for (name, v) in [("taper", self.taper), ("skew", self.skew)] {
            if v.is_some_and(|v| !(-1.0..=1.0).contains(&v)) {
                return Err(fantasymapcraft_engine::invalid!(name, "must be from -1 to 1"));
            }
        }
        if self.turns.is_some_and(|v| !(0.4..=1.6).contains(&v)) {
            return Err(fantasymapcraft_engine::invalid!("turns", "must be from 0.4 to 1.6"));
        }
        if self.flare.is_some_and(|f| f.iter().any(|v| !(0.0..=1.0).contains(v))) {
            return Err(fantasymapcraft_engine::invalid!("flare", "each end must be from 0 to 1"));
        }
        if self.edges.as_ref().is_some_and(|e| (1..e.len()).any(|i| e[..i].contains(&e[i]))) {
            return Err(fantasymapcraft_engine::invalid!("edges", "names an edge twice"));
        }
        let shaped =
            [self.turns, self.looseness, self.taper, self.skew, self.waviness].iter().any(Option::is_some) || self.flare.is_some() || self.whole_map.is_some();
        if self.edges.as_ref().is_some_and(Vec::is_empty) && shaped {
            return Err(fantasymapcraft_engine::invalid!("edges", "a flat sheet has no roll to shape: name the edges that roll"));
        }
        if self.edges.is_none() && !shaped {
            return Err(fantasymapcraft_engine::invalid!("edges", "give the edges, or what to change about the roll"));
        }
        Ok(())
    }
}

/// `paper.adjust`'s parameters. Each left out stays as it is; each share is 0 (none) to 1 (most).
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adjust {
    /// How old the paper is: browner, darkest along its border, which painted land hides unless
    /// `paper.place_marks` puts the marks `over_all`. Age tears no edge by itself: it only tears
    /// further one that `edge_jaggedness` or `edge_wear` has torn (on a sheet made by a paper recipe
    /// before 10, any edge, which the result says).
    #[serde(default)]
    pub age: Option<f64>,
    /// How ragged the whole edge is torn; 0 leaves it straight.
    #[serde(default)]
    pub edge_jaggedness: Option<f64>,
    /// Nicks, small tears and lost corners bitten out of the edge, transparent; 0 for none.
    #[serde(default)]
    pub edge_wear: Option<f64>,
    /// From fresh cream to old brown.
    #[serde(default)]
    pub tint: Option<f64>,
    /// Tide marks and cup rings; drawn from paper recipe 2.
    #[serde(default)]
    pub stains: Option<f64>,
    /// Small brown spots; drawn from paper recipe 3.
    #[serde(default)]
    pub foxing: Option<f64>,
    /// Burnt stretches of the edge, charred and eaten into the sheet; drawn from paper recipe 4.
    #[serde(default)]
    pub burn: Option<f64>,
    /// The surface's grain; drawn from paper recipe 6.
    #[serde(default)]
    pub grain: Option<f64>,
    /// Fold lines across, 0 to 16; drawn from paper recipe 5.
    #[serde(default)]
    pub fold_cols: Option<u8>,
    /// Fold lines down, 0 to 16; drawn from paper recipe 5.
    #[serde(default)]
    pub fold_rows: Option<u8>,
    /// The seed of the paper's texture: the same settings with another seed wear differently.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl Adjust {
    fn shares(&self) -> [(&'static str, Option<f64>); 8] {
        [
            ("age", self.age),
            ("edge_jaggedness", self.edge_jaggedness),
            ("edge_wear", self.edge_wear),
            ("tint", self.tint),
            ("stains", self.stains),
            ("foxing", self.foxing),
            ("burn", self.burn),
            ("grain", self.grain),
        ]
    }
}

impl ParamType for Adjust {
    fn check(&self) -> Result<(), ToolError> {
        for (name, v) in self.shares() {
            if v.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                return Err(fantasymapcraft_engine::invalid!(name, "must be from 0 to 1"));
            }
        }
        for (name, n) in [("fold_cols", self.fold_cols), ("fold_rows", self.fold_rows)] {
            if n.is_some_and(|n| n > MAX_FOLDS) {
                return Err(fantasymapcraft_engine::invalid!(name, "must be a whole number from 0 to 16"));
            }
        }
        Ok(())
    }
}

/// Reads and writes the paper.
fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Paper]), 0)
}

/// Reads the paper (there must be one) and writes the map's settings.
fn marks_deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet { reads: Keys::of([Key::Paper, Key::Settings]), writes: Keys::of([Key::Settings]), ids: 0 }
}

/// Stores the marks' place, or none when it is the default, so a map that never placed them and
/// one placed back where they start are the same map.
fn place_marks(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<PlaceMarks>(params)?;
    let map = tx.map()?;
    if map.paper().is_none() {
        return Err(ToolError::Failed(Message::new("The map has no paper yet: choose a paper first.")));
    }
    let was = map.settings().clone();
    let now = was.paper_marks.unwrap_or(PaperMarks::DEFAULT);
    let marks = PaperMarks { over_all: p.over_all.unwrap_or(now.over_all), visible: p.visible.unwrap_or(now.visible) };
    let mut settings = was.clone();
    settings.paper_marks = (marks != PaperMarks::DEFAULT).then_some(marks);
    let changed = settings != was;
    if changed {
        tx.apply(Patch::Settings { settings })?;
    }
    Ok(Outcome::value(json!({"over_all": marks.over_all, "visible": marks.visible, "changed": changed})))
}

/// Rolls the sheet, reshapes its roll or lays it flat, in one step; a roll made here starts as a
/// gentle one turn, its seed the map's.
fn roll(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Roll>(params)?;
    let map = tx.map()?;
    let was = map.paper().ok_or_else(|| ToolError::Failed(Message::new("The map has no paper yet: choose a paper first.")))?.clone();
    let mut sheet = was.clone();
    let edges = p.edges.as_ref().map(|e| RollEdges {
        top: e.contains(&Edge::Top),
        bottom: e.contains(&Edge::Bottom),
        left: e.contains(&Edge::Left),
        right: e.contains(&Edge::Right),
    });
    sheet.surface = match (edges, was.surface.clone()) {
        (Some(RollEdges { top: false, bottom: false, left: false, right: false }), _) => None,
        (edges, Some(now)) => Some(shaped(&p, RollSurface { edges: edges.unwrap_or(now.edges), ..now })),
        (Some(edges), None) => Some(shaped(
            &p,
            RollSurface {
                turns: 1.0,
                looseness: 0.3,
                taper: 0.0,
                skew: 0.0,
                waviness: 0.2,
                edges,
                corner_curl: 0.0,
                end_flare: [0.0, 0.0],
                seed: map.meta().seed,
                whole_map: true,
            },
        )),
        (None, None) => return Err(ToolError::Failed(Message::new("The paper is not rolled yet: name the edges that roll first."))),
    };
    let changed = sheet != was;
    if changed {
        tx.apply(Patch::Paper { sheet: Some(sheet.clone()) })?;
    }
    let roll = sheet.surface.as_ref().map(|r| {
        let edges: Vec<&str> = [(r.edges.top, "top"), (r.edges.bottom, "bottom"), (r.edges.left, "left"), (r.edges.right, "right")]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect();
        json!({
            "edges": edges, "turns": r.turns, "looseness": r.looseness, "taper": r.taper, "skew": r.skew,
            "waviness": r.waviness, "flare": r.end_flare, "whole_map": r.whole_map,
        })
    });
    let not_drawn: Vec<&str> = NotDrawn::of(&sheet).into_iter().map(NotDrawn::param).collect();
    let mut out = Outcome::value(json!({ "roll": roll, "changed": changed, "not_drawn": not_drawn }));
    if fantasymapcraft_derive::rolled::no_room(tx.map()?) {
        out.notices.push(fantasymapcraft_derive::Notice::NoRoomForRolls.message());
    } else if sheet.surface.is_some() {
        out.notices
            .push(Message::new("The canvas and an export of the whole map show the roll; a preview and an export of a part of the map show the sheet flat."));
    }
    Ok(out)
}

/// `now` with what `p` gives.
fn shaped(p: &Roll, now: RollSurface) -> RollSurface {
    RollSurface {
        turns: p.turns.unwrap_or(now.turns),
        looseness: p.looseness.unwrap_or(now.looseness),
        taper: p.taper.unwrap_or(now.taper),
        skew: p.skew.unwrap_or(now.skew),
        waviness: p.waviness.unwrap_or(now.waviness),
        end_flare: p.flare.unwrap_or(now.end_flare),
        whole_map: p.whole_map.unwrap_or(now.whole_map),
        ..now
    }
}

fn adjust(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Adjust>(params)?;
    let was = tx.map()?.paper().ok_or_else(|| ToolError::Failed(Message::new("The map has no paper yet: choose a paper first.")))?.clone();
    let mut sheet = was.clone();
    let q = &mut sheet.params;
    for (slot, v) in [
        (&mut q.age, p.age),
        (&mut q.edge_jaggedness, p.edge_jaggedness),
        (&mut q.edge_wear, p.edge_wear),
        (&mut q.tint, p.tint),
        (&mut q.stains, p.stains),
        (&mut q.foxing, p.foxing),
        (&mut q.burn, p.burn),
        (&mut q.grain, p.grain),
    ] {
        *slot = v.unwrap_or(*slot);
    }
    q.folds = Folds { cols: p.fold_cols.unwrap_or(q.folds.cols), rows: p.fold_rows.unwrap_or(q.folds.rows) };
    sheet.seed = p.seed.map_or(sheet.seed, Seed);
    let changed = sheet != was;
    if changed {
        tx.apply(Patch::Paper { sheet: Some(sheet.clone()) })?;
    }
    let not_drawn: Vec<&str> = NotDrawn::of(&sheet).into_iter().map(NotDrawn::param).collect();
    let q = &sheet.params;
    let mut out = Outcome::value(json!({
        "paper": {
            "age": q.age, "edge_jaggedness": q.edge_jaggedness, "edge_wear": q.edge_wear, "tint": q.tint,
            "stains": q.stains, "foxing": q.foxing, "burn": q.burn, "grain": q.grain,
            "fold_cols": q.folds.cols, "fold_rows": q.folds.rows, "seed": sheet.seed.0,
        },
        "changed": changed,
        "not_drawn": not_drawn,
    }));
    if changed && sheet.recipe_version < STRAIGHT_FROM && q.age > 0.0 && q.edge_jaggedness == 0.0 && q.edge_wear == 0.0 {
        out.notices.push(Message::new(
            "This paper was made by an earlier version, in which age tears the edge whatever its raggedness and wear. For a straight edge, set the paper again, then adjust it.",
        ));
    }
    Ok(out)
}
