//! The edge style of every owner of a painted region's outline, from the recipes a caller can
//! resolve (P1-6: what `derive` draws a region's rough edge with), and where an owner's edge
//! changes along it, each run's (R5 CO2a's shore tips).

use std::collections::BTreeMap;

use fantasymapcraft_base::{Arg, Explain, Message, Seed};
use fantasymapcraft_brush_model::painted::RunOutput;
use fantasymapcraft_brush_model::{BaseRun, BrushRef, EntryContent, Overrides, Owner, Painted, Recipe, Tips};

use super::edge::EdgeStyle;
use fantasymapcraft_brush::BrushError;

/// What the rough edge reads its owners' styles from ([`crate::derive`] and the rest of
/// [`crate::edge`]): each owner's style, and for an owner whose edge changes along it (shore
/// tips), each run's, by the source segment it starts at. A map of owners to styles is one with no
/// runs; [`EdgeStyles`] is what [`edge_styles`] gives.
pub trait OwnerStyles {
    /// `owner`'s style, and its runs when its edge changes along it (each run's first source
    /// segment and style, the first at segment 0, the first segments increasing; empty
    /// otherwise). `None` for an owner without a style.
    fn style_runs(&self, owner: &Owner) -> Option<(&EdgeStyle, &[(u32, EdgeStyle)])>;

    /// Every owner with a style, in order.
    fn styled_owners(&self) -> Box<dyn Iterator<Item = Owner> + '_>;
}

impl OwnerStyles for BTreeMap<Owner, EdgeStyle> {
    fn style_runs(&self, owner: &Owner) -> Option<(&EdgeStyle, &[(u32, EdgeStyle)])> {
        self.get(owner).map(|s| (s, &[][..]))
    }

    fn styled_owners(&self) -> Box<dyn Iterator<Item = Owner> + '_> {
        Box::new(self.keys().copied())
    }
}

impl<T: OwnerStyles + ?Sized> OwnerStyles for &T {
    fn style_runs(&self, owner: &Owner) -> Option<(&EdgeStyle, &[(u32, EdgeStyle)])> {
        (**self).style_runs(owner)
    }

    fn styled_owners(&self) -> Box<dyn Iterator<Item = Owner> + '_> {
        (**self).styled_owners()
    }
}

/// Every style `styles` gives the owners `owners` lists: an owner's runs' when it has runs, its
/// own otherwise.
pub(crate) fn styles_of<'s>(styles: &'s dyn OwnerStyles, owners: impl Iterator<Item = Owner> + 's) -> impl Iterator<Item = &'s EdgeStyle> + 's {
    owners.filter_map(|o| styles.style_runs(&o)).flat_map(|(own, runs)| runs.is_empty().then_some(own).into_iter().chain(runs.iter().map(|(_, s)| s)))
}

/// Every owner's edge style, and the runs of those whose edge changes along it (a polygon fill's
/// or a settled run's shore tips, R5 CO2a): what [`edge_styles`] gives and the edge reads
/// ([`OwnerStyles`]). An owner with runs has its first run's style as its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdgeStyles {
    owners: BTreeMap<Owner, EdgeStyle>,
    runs: BTreeMap<Owner, Vec<(u32, EdgeStyle)>>,
}

impl EdgeStyles {
    pub fn new() -> EdgeStyles {
        EdgeStyles::default()
    }

    /// Gives `owner` one style along its whole edge (and no runs).
    pub fn insert(&mut self, owner: Owner, style: EdgeStyle) {
        self.runs.remove(&owner);
        self.owners.insert(owner, style);
    }

    /// Gives `owner` a style per run of its source segments: `runs` (first segment, style), as
    /// [`OwnerStyles::style_runs`] lists them. One run is one style along the whole edge; none
    /// gives nothing.
    pub fn insert_runs(&mut self, owner: Owner, runs: Vec<(u32, EdgeStyle)>) {
        match runs.as_slice() {
            [] => {}
            [(_, one)] => self.insert(owner, *one),
            [(_, first), ..] => {
                self.owners.insert(owner, *first);
                self.runs.insert(owner, runs);
            }
        }
    }

    /// `owner`'s own style (its first run's when it has runs).
    pub fn get(&self, owner: &Owner) -> Option<&EdgeStyle> {
        self.owners.get(owner)
    }

    /// `owner`'s runs (empty when its edge has one style).
    pub fn runs(&self, owner: &Owner) -> &[(u32, EdgeStyle)] {
        self.runs.get(owner).map_or(&[][..], Vec::as_slice)
    }

    /// The style of `owner`'s edge at its source segment `segment`; before its first run (which a
    /// tip table never has: its first run is at 0), the first run's, its own.
    pub fn at(&self, owner: &Owner, segment: u32) -> Option<&EdgeStyle> {
        let runs = self.runs(owner);
        match runs.partition_point(|&(first, _)| first <= segment).checked_sub(1) {
            Some(k) => runs.get(k).map(|(_, s)| s),
            None => self.owners.get(owner),
        }
    }

    /// Each owner with its own style, in order (its runs, where it has them: [`EdgeStyles::runs`]).
    pub fn iter(&self) -> std::collections::btree_map::Iter<'_, Owner, EdgeStyle> {
        self.owners.iter()
    }

    /// The owners with a style, in order.
    pub fn keys(&self) -> impl Iterator<Item = &Owner> {
        self.owners.keys()
    }

    /// Every style the edge may draw: each owner's runs' when it has runs, its own otherwise.
    pub fn values(&self) -> impl Iterator<Item = &EdgeStyle> {
        styles_of(self, self.owners.keys().copied())
    }

    /// How many owners have a style.
    pub fn len(&self) -> usize {
        self.owners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }

    /// How many runs the owners with runs have, over all of them.
    pub fn run_count(&self) -> usize {
        self.runs.values().map(Vec::len).sum()
    }
}

impl OwnerStyles for EdgeStyles {
    fn style_runs(&self, owner: &Owner) -> Option<(&EdgeStyle, &[(u32, EdgeStyle)])> {
        self.owners.get(owner).map(|s| (s, self.runs(owner)))
    }

    fn styled_owners(&self) -> Box<dyn Iterator<Item = Owner> + '_> {
        Box::new(self.owners.keys().copied())
    }
}

impl<'a> IntoIterator for &'a EdgeStyles {
    type Item = (&'a Owner, &'a EdgeStyle);
    type IntoIter = std::collections::btree_map::Iter<'a, Owner, EdgeStyle>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl From<BTreeMap<Owner, EdgeStyle>> for EdgeStyles {
    fn from(owners: BTreeMap<Owner, EdgeStyle>) -> EdgeStyles {
        EdgeStyles { owners, runs: BTreeMap::new() }
    }
}

impl FromIterator<(Owner, EdgeStyle)> for EdgeStyles {
    fn from_iter<I: IntoIterator<Item = (Owner, EdgeStyle)>>(iter: I) -> EdgeStyles {
        EdgeStyles::from(iter.into_iter().collect::<BTreeMap<_, _>>())
    }
}

/// What [`edge_styles`] could not draw as the stack asks, each brush once in the order met: the
/// brushes `recipe` did not give (a stroke, a settled run or a shore tip, drawn smooth), and the
/// shore tips whose recipe was given but whose edge [`EdgeStyle::of`] refused (each tip's run drawn
/// smooth, the other runs and owners as they ask).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unstyled {
    pub missing: Vec<BrushRef>,
    pub refused: Vec<RefusedTip>,
}

/// A shore tip whose recipe was found but whose edge [`EdgeStyle::of`] refused (R5 CO2a): not a
/// region brush, a term a region's edge does not evaluate, or a size past the edge's limits at the
/// table's draw scale. Its runs are drawn smooth.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedTip {
    pub brush: BrushRef,
    pub why: BrushError,
}

impl Explain for RefusedTip {
    /// What a person is told of it, in a list's notices and the editor's looks alike.
    fn message(&self) -> Message {
        Message::new("The shore tip {brush} cannot be drawn: {reason} Its stretch of coast is drawn smooth.")
            .with("brush", Arg::Literal(format!("{} {}", self.brush.id.as_str(), self.brush.version)))
            .with("reason", Arg::Text(self.why.message().english()))
    }
}

/// Every owner of `painted`'s outline with its edge style, and what it could not draw as the stack
/// asks ([`Unstyled`]).
///
/// - A ribbon entry: its recipe's edge at the ribbon's draw scale, seed and overrides
///   ([`EdgeStyle::of`]). A ribbon whose brush `recipe` does not give is drawn smooth, and its
///   brush is listed.
/// - A polygon entry without tips: smooth. A polygon fill has no stroke whose pixel lengths the
///   recipe's could be fixed by. With tips ([`PolygonEntry::tips`], R5 CO2a), each run of its
///   source segments has its tip's edge: the tip's recipe at the table's draw scale, with the
///   entry's seed. A tip whose brush `recipe` does not give draws its run smooth, and its brush
///   is listed ([`Unstyled::missing`]); so does one whose edge [`EdgeStyle::of`] refuses
///   ([`Unstyled::refused`]). A change of tip along the edge cross-fades as a change of owner does.
/// - A base run settling made from a ribbon ([`BaseRun::settled`] with a draw scale, P1b-O6): the
///   ribbon's own edge, its recipe at the draw scale, seed and overrides it kept, with the
///   roughness its `Roughness` channel holds (the edge program's one input along a run); a run
///   whose brush `recipe` does not give is drawn smooth and listed, as a ribbon is. A run settling
///   made from a polygon fill with tips ([`SettledRun::tips`]): the fill's runs, as above. Any
///   other base run (a polygon fill settled without tips, or a run made otherwise): smooth.
///
/// An owner the stack does not list (which `brush-model` refuses) is drawn smooth.
///
/// Refused as [`EdgeStyle::of`] refuses: a ribbon or a settled ribbon run whose recipe is not a
/// region brush or has a term a region's edge does not evaluate (a shore tip's refusal is noted
/// instead, above).
/// Refused too: a settled run whose roughness channel changes along it by more than
/// [`CHANNEL_FIT`] (as a `Roughness` map on a ribbon is).
///
/// [`PolygonEntry::tips`]: fantasymapcraft_brush_model::PolygonEntry::tips
/// [`SettledRun::tips`]: fantasymapcraft_brush_model::SettledRun::tips
pub fn edge_styles<'r>(painted: &Painted, recipe: impl Fn(&BrushRef) -> Option<&'r Recipe>) -> Result<(EdgeStyles, Unstyled), BrushError> {
    let mut styles = EdgeStyles::new();
    let mut unstyled = Unstyled::default();
    for entry in &painted.entries {
        let owner = Owner::Entry(entry.id());
        match &**entry {
            EntryContent::Ribbon(r) => {
                let style = match recipe(&r.brush) {
                    Some(found) => EdgeStyle::of(found, r.seed, r.draw_scale, &r.overrides)?,
                    None => {
                        note(&mut unstyled.missing, &r.brush);
                        EdgeStyle::smooth(r.seed)
                    }
                };
                styles.insert(owner, style);
            }
            EntryContent::Polygon(p) => match &p.tips {
                Some(tips) => styles.insert_runs(owner, tip_runs(tips, p.seed, &Overrides::default(), &recipe, &mut unstyled)),
                None => styles.insert(owner, EdgeStyle::smooth(p.seed)),
            },
        }
    }
    for run in painted.base.iter().flat_map(|b| &b.runs) {
        let owner = Owner::BaseRun(run.id);
        let settled = run.settled.as_ref();
        if let Some(tips) = settled.and_then(|s| s.tips.as_ref()) {
            styles.insert_runs(owner, tip_runs(tips, run.seed, &run_overrides(run)?, &recipe, &mut unstyled));
            continue;
        }
        let style = match settled.and_then(|s| s.draw_scale) {
            Some(draw_scale) => match recipe(&run.brush) {
                Some(found) => EdgeStyle::of(found, run.seed, draw_scale, &run_overrides(run)?)?,
                None => {
                    note(&mut unstyled.missing, &run.brush);
                    EdgeStyle::smooth(run.seed)
                }
            },
            None => EdgeStyle::smooth(run.seed),
        };
        styles.insert(owner, style);
    }
    for owner in painted.outline.owners() {
        if styles.get(&owner).is_none() {
            styles.insert(owner, EdgeStyle::smooth(Seed(0)));
        }
    }
    Ok((styles, unstyled))
}

/// Lists `brush` among those not given, once.
fn note(missing: &mut Vec<BrushRef>, brush: &BrushRef) {
    if !missing.contains(brush) {
        missing.push(brush.clone());
    }
}

/// Each run of a tip table with its tip's edge: the recipe `recipe` gives, at the table's draw
/// scale, with `seed` and `overrides`. A run whose recipe `recipe` does not give, or whose edge
/// [`EdgeStyle::of`] refuses, is drawn smooth, and its brush is noted in `unstyled`: one tip
/// never takes the detail of the others.
fn tip_runs<'r>(
    tips: &Tips,
    seed: Seed,
    overrides: &Overrides,
    recipe: &impl Fn(&BrushRef) -> Option<&'r Recipe>,
    unstyled: &mut Unstyled,
) -> Vec<(u32, EdgeStyle)> {
    let overrides = Overrides { moved: tips.moved, ..overrides.clone() };
    let mut runs = Vec::with_capacity(tips.runs.len());
    for run in &tips.runs {
        let style = match recipe(&run.brush).map(|found| EdgeStyle::of(found, seed, tips.draw_scale, &overrides)) {
            Some(Ok(style)) => style,
            Some(Err(why)) => {
                if !unstyled.refused.iter().any(|t| t.brush == run.brush) {
                    unstyled.refused.push(RefusedTip { brush: run.brush.clone(), why });
                }
                EdgeStyle::smooth(seed)
            }
            None => {
                note(&mut unstyled.missing, &run.brush);
                EdgeStyle::smooth(seed)
            }
        };
        runs.push((run.first_segment, style));
    }
    runs
}

/// How far a channel sampled along a base run may stray from the values it was fitted to, as a
/// fraction of its range (0 to 1): the δ of τ_settle (plan P1b §5, "Settling comparators").
pub const CHANNEL_FIT: f64 = 1.0 / 256.0;

/// A settled run's overrides as its edge reads them: its roughness from its `Roughness` channel
/// when it has one (the channel is the edge program's input along the run; settling writes the
/// ribbon's override there, 1 without one).
fn run_overrides(run: &BaseRun) -> Result<Overrides, BrushError> {
    let Some(channel) = run.channels.iter().find(|c| c.output == RunOutput::Roughness) else { return Ok(run.overrides.clone()) };
    let (lo, hi) = channel.samples.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &[_, v]| (lo.min(v), hi.max(v)));
    if hi - lo > CHANNEL_FIT {
        return Err(BrushError::UnsupportedTerm("a roughness that changes along a region's edge"));
    }
    let mean = channel.samples.iter().map(|&[_, v]| v).sum::<f64>() / channel.samples.len().max(1) as f64;
    Ok(Overrides { roughness: Some(mean), ..run.overrides.clone() })
}
