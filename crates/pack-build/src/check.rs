//! The art relations of a pack's symbols, or of a theme's candidates before they are in one (R4 plan §3.2, §3.7 item 2; exit
//! criterion E6, "variants are a family, not copies"). Each relation is a rule a symbol (a candidate, below) or a
//! pair of variants keeps, and each has a failing fixture in packtool's `tests/it/check.rs`, drawn by its reference generator.
//!
//! - [`Relation::Readable`]: `pack` reads the file (`pack::read_symbol`, with the default
//!   limits), so the roles are in the mode's vocabulary and the geometry is canonical.
//! - [`Relation::InsideBox`] and [`Relation::AnchorInFootprint`]: every point lies in the
//!   symbol's box, and the anchor in its footprint. These are `pack`'s own rules, checked when the
//!   file is read; `check` names the refusal by its relation.
//! - [`Relation::InItsSlot`]: a candidate in a slot's folder fills that slot.
//! - [`Relation::Budget`]: the file's bytes, its parts and its points (every ring and line of
//!   every part) stay within [`Budget`], which is tighter than `pack`'s caps: art drawn a few
//!   map units wide needs no more. A file past the bytes is not read further; one past the parts
//!   or points is not compared with its siblings (its silhouette would cost the most); a
//!   silhouette or overlap past `geom`'s boolean budget is a finding here too.
//! - [`Relation::NotCut`]: no part touches the box's sides or top. A generator cuts its parts to
//!   its box, so a drawing that runs past the box still lies inside it, cut flat along the edge;
//!   touching the edge is how that shows. The base may stand on the box's bottom, but a symbol
//!   seen from above has no base, so its bottom is held as well (B1's shadows fall there). This holds
//!   whatever the parameters, where a generator's own parameter checks bound only its shape.
//! - [`Relation::WithinFootprint`]: the art stays over the ground it stands on, so neighbours
//!   placed by their footprints don't run into one another. Across, the drawing's bounds lie
//!   within the footprint's, give or take [`Rules::overhang`] of its width on each side; nothing
//!   hangs below the footprint by more than that share of its height; a symbol seen from above
//!   keeps the same margin at its top as well.
//! - [`Relation::Distinct`]: variants differ pairwise: two variants' silhouettes (the union of
//!   their fills), anchors laid on one another at 4× map size, overlap by less than
//!   [`Rules::copy_ceiling`] (intersection over union). A variant with no filled area has no
//!   silhouette to compare, which is a finding too, even alone in its slot (revisited when
//!   generators draw line parts).
//! - [`Relation::Family`]: and yet they are one family: each pair overlaps by at least
//!   [`Rules::family_floor`]. Drawings of strokes alone, with no body (a marsh's reeds, open ground), have no
//!   shape that could overlap, and neither do two drawings of a slot declared to be things lying apart
//!   ([`SCATTERED`]: loose houses, a ring of stones; at least three pieces, none of them
//!   half the whole) or lines and small bodies that lie otherwise each time ([`SPREAD`]:
//!   houses in clusters, a dry tree): what is held is the box round them, that they fill the same place. The latter are also
//!   held, each by itself, to covering enough of the middle of their box, or a village whose inner houses are gone would
//!   pass by the few left at its edge. A drawing of any other slot that has come to pieces is held to its shape.
//!
//! Variants are compared within their slot and, when they name one, their variant group (range
//! pieces are not held to the shape of a lone peak). Ratios are per mille and every measure is
//! exact integer arithmetic on the grid, so a report depends only on the files. Open lines count
//! towards the budget and the bounds but not the silhouette, which is filled area. Not checked
//! here: legibility at map size (the sheet's map band shows it to a person), palettes ([`crate::palette`]),
//! and a built pack's records (packtool's `ledger::check`, which runs these relations over the pack's symbols as well).
//!
//! **Measured on our own drawings.** The thresholds of [`Rules`] and the coverages of [`SPREAD`] were set on what our
//! generators draw. They hold a pack from outside to the same, and are to be looked at again with the first such packs.

use std::collections::BTreeMap;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_pack::{Geometry, PackError, PackLimits, PartKind, Symbol, View, read_symbol};

/// One candidate file: where it came from (relative to the theme's `candidates` folder, its
/// slot's folder first) and its bytes.
#[derive(Clone, Debug)]
pub struct Input {
    pub source: String,
    pub bytes: Vec<u8>,
}

/// The most one candidate may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The file's size, in bytes.
    pub bytes: u64,
    /// Parts.
    pub parts: u64,
    /// Points over all its parts' rings and lines.
    pub points: u64,
}

/// The thresholds `check` holds candidates to.
///
/// **Calibrated on W1's anchor sheet** (2026-11-27): Parchment's ink generators, 6 seeds per slot
/// on the sheet and 36 per slot measured (`gen parchment --seeds 1..36`), every one tighter than
/// P2's provisional values (budget 256 KiB, 64 parts, 16,384 points; ceiling 950; floor 250):
///
/// - The budget is about four times the largest candidate: a middle range piece, 4 parts, about
///   2,400 points, 37 KB. The kit's stipple specimen (57 KB, about 3,600 points) is within it.
/// - `copy_ceiling` 920: on the first anchor sheet (a72c074) hills 1 and 2 overlapped 915, and
///   922 to 932 in an earlier draw, and a person read them as one hill, as hill pairs at 920 to
///   954 at 36 seeds. Hills now vary in hump count, proportion, lean and shoulders: on the sheet
///   no pair of any slot reaches 862 (two broadleaves; the hills' highest is 749), and at 36 seeds
///   none reaches the ceiling (the highest are two peaks at 919 and two hills at 906). A
///   silhouette ignores faces and hatching, so the ceiling errs towards refusing: an earlier draw
///   of the peaks gave pairs at 920 to 940 that a person tells apart.
/// - `family_floor` 300: the lowest pair any Parchment slot draws in 36 seeds is 306 (a small
///   single hill beside a broad one with lesser humps behind: one family); the kit's pen (3 to
///   303) and ring (0 to 567) specimens, which are not families, still fall below it in places.
/// - `overhang` 125, unchanged: every Parchment candidate keeps within it (an eighth allows for
///   the pen's width at the feet and a crown leaning past its footprint's band).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub budget: Budget,
    /// Two variants whose silhouettes overlap by this much (per mille, intersection over union)
    /// or more are copies.
    pub copy_ceiling: u32,
    /// Two variants that overlap by less than this (per mille) are not one family.
    pub family_floor: u32,
    /// How far art may reach past its footprint, per mille of the footprint's width (across) or
    /// height (below, and above when seen from above).
    pub overhang: u32,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { budget: Budget { bytes: 160 << 10, parts: 16, points: 10240 }, copy_ceiling: 920, family_floor: 300, overhang: 125 }
    }
}

/// The slots whose drawings are several things lying apart, each elsewhere in every variant: `check` holds their variants to
/// the place they fill, where it holds every other slot's to one shape ([`Relation::Family`]).
pub const SCATTERED: [&str; 6] = [
    "landmark.stones.ring",
    "settlement.hamlet.loose",
    "settlement.town.close",
    "settlement.town.loose",
    "settlement.village.close",
    "settlement.village.loose",
];

/// The slots whose drawings are lines and small bodies that lie otherwise in every variant, whatever pieces they make: houses
/// in clusters with a few apart, the twigs and clumps of a dry tree, a pine's few clumps high on its trunk, a sea monster's necks, loops and arms
/// in each pose, an animal lying, leaping or on its feet, a creature of
/// legend in each of its poses. `check` holds these to the place they fill too, and, as a
/// box alone would not show that houses inside it are gone, to how much of its middle they cover: the least, per mille,
/// somewhat below the emptiest of two hundred drawings in either of our hands (Parchment's and Pencil's).
/// To be looked at again with the first packs from outside.
pub const SPREAD: [(&str, u32); 22] = [
    ("ornament.creature.centaur", 500),
    ("ornament.creature.cyclops", 710),
    ("ornament.creature.dragon", 660),
    ("ornament.creature.golem", 820),
    ("ornament.creature.mimic", 860),
    ("ornament.creature.warg", 670),
    ("ornament.creature.watcher", 570),
    ("ornament.land.camel", 520),
    ("ornament.land.elk", 500),
    ("ornament.land.kangaroo", 430),
    ("ornament.land.lion", 560),
    ("ornament.land.llama", 490),
    ("ornament.land.penguin", 580),
    ("ornament.land.stag", 420),
    ("ornament.sea.kraken", 460),
    ("ornament.sea.leviathan", 560),
    ("ornament.sea.serpent", 240),
    ("settlement.hamlet.clustered", 290),
    ("settlement.town.clustered", 230),
    ("settlement.village.clustered", 300),
    ("tree.dry", 140),
    ("tree.pine", 130),
];

/// A rule of [the module](self).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Relation {
    Readable,
    InsideBox,
    AnchorInFootprint,
    InItsSlot,
    Budget,
    NotCut,
    WithinFootprint,
    Distinct,
    Family,
}

impl Relation {
    /// Every relation, in the order a report lists them.
    pub const ALL: [Relation; 9] = [
        Relation::Readable,
        Relation::InsideBox,
        Relation::AnchorInFootprint,
        Relation::InItsSlot,
        Relation::Budget,
        Relation::NotCut,
        Relation::WithinFootprint,
        Relation::Distinct,
        Relation::Family,
    ];

    /// The relation in words.
    pub fn name(self) -> &'static str {
        match self {
            Relation::Readable => "pack reads it",
            Relation::InsideBox => "every point in the box",
            Relation::AnchorInFootprint => "the anchor in the footprint",
            Relation::InItsSlot => "in its slot's folder",
            Relation::Budget => "within the budget",
            Relation::NotCut => "not cut by its box",
            Relation::WithinFootprint => "the art over its footprint",
            Relation::Distinct => "variants differ pairwise",
            Relation::Family => "variants are one family",
        }
    }
}

/// A relation a candidate, or a pair of them, breaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub relation: Relation,
    /// The candidate, or the pair, by source.
    pub sources: Vec<String>,
    pub detail: String,
}

/// How the variants of a slot (and variant group, if they name one) compare: their count and
/// the least and most any two overlap (per mille; `None` with fewer than two compared).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotSummary {
    pub slot: String,
    pub group: Option<String>,
    pub variants: usize,
    pub overlap: Option<(u32, u32)>,
    /// For drawings of strokes alone, or of several things lying apart, the least any two's places (the boxes round them) overlap.
    pub place: Option<u32>,
}

/// What `check` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub candidates: usize,
    pub slots: Vec<SlotSummary>,
    pub findings: Vec<Finding>,
}

impl Report {
    /// Whether every relation held for every candidate.
    pub fn passed(&self) -> bool {
        self.findings.is_empty()
    }

    /// Whether `relation` failed for the candidate (or a pair holding the candidate) `source`.
    pub fn fails(&self, relation: Relation, source: &str) -> bool {
        self.findings.iter().any(|f| f.relation == relation && f.sources.iter().any(|s| s == source))
    }

    /// The report in words: each relation held or broken, each slot's overlaps, then every
    /// finding.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!("{} candidates in {} slots and groups", self.candidates, self.slots.len())];
        for relation in Relation::ALL {
            let n = self.findings.iter().filter(|f| f.relation == relation).count();
            let verdict = if n == 0 { "holds".to_owned() } else { format!("FAILS ({n})") };
            lines.push(format!("  {}: {verdict}", relation.name()));
        }
        for s in &self.slots {
            let overlap = s.overlap.map_or_else(|| "fewer than two compared".to_owned(), |(lo, hi)| format!("silhouettes overlap {lo} to {hi} per mille"));
            let group = s.group.as_ref().map_or_else(String::new, |g| format!(" (group {g})"));
            let place = s.place.map_or_else(String::new, |lo| format!(", their places at least {lo}"));
            lines.push(format!("  slot {}{group}: {} variants; {overlap}{place}", s.slot, s.variants));
        }
        for f in &self.findings {
            lines.push(format!("{}: {}: {}", f.sources.join(" and "), f.relation.name(), f.detail));
        }
        lines
    }
}

/// A variant waiting to be compared: its source, its silhouette and, where it is strokes alone or things lying apart, the
/// box round them.
type Variant = (String, MultiPolygon, Option<[GridPoint; 2]>);

/// Checks `inputs` against every relation under `rules`. Every candidate is checked, and every
/// pair of readable variants within budget in one slot and variant group; a relation broken is
/// a finding, never an error.
pub fn check(inputs: &[Input], rules: &Rules) -> Report {
    relations(inputs, rules, true)
}

/// [`check`] for a built pack's symbols (`check packs/<id>`), whose sources are their paths in
/// the pack: every relation but [`Relation::InItsSlot`], which is about a theme's candidate
/// folders.
pub fn check_symbols(inputs: &[Input], rules: &Rules) -> Report {
    relations(inputs, rules, false)
}

fn relations(inputs: &[Input], rules: &Rules, in_folders: bool) -> Report {
    let mut findings = Vec::new();
    let mut groups: BTreeMap<(String, Option<String>), Vec<Variant>> = BTreeMap::new();
    let mut order: Vec<(String, Option<String>)> = Vec::new();
    let limits = PackLimits::default();
    for input in inputs {
        let mut find = |relation, detail: String| findings.push(Finding { relation, sources: vec![input.source.clone()], detail });
        let size = u64::try_from(input.bytes.len()).unwrap_or(u64::MAX);
        if size > rules.budget.bytes {
            find(Relation::Budget, format!("{size} bytes or more, more than {}; not read further", rules.budget.bytes));
            continue;
        }
        let symbol = match read_symbol(&input.bytes, &limits) {
            Ok(symbol) => symbol,
            Err(error) => {
                find(refusal(&error), error.to_string());
                continue;
            }
        };
        let slot = symbol.slot().as_str().to_owned();
        if in_folders
            && let Some((folder, _)) = input.source.split_once('/')
            && folder != slot
        {
            find(Relation::InItsSlot, format!("in the folder of slot `{folder}`, but fills `{slot}`"));
        }
        if let Some(detail) = cut(&symbol) {
            find(Relation::NotCut, detail);
        }
        if let Some(detail) = overhang(&symbol, rules.overhang) {
            find(Relation::WithinFootprint, detail);
        }
        let (parts, points) = counts(&symbol);
        let mut within = true;
        if parts > rules.budget.parts {
            find(Relation::Budget, format!("{parts} parts, more than {}; not compared with its siblings", rules.budget.parts));
            within = false;
        }
        if points > rules.budget.points {
            find(Relation::Budget, format!("{points} points, more than {}; not compared with its siblings", rules.budget.points));
            within = false;
        }
        if !within {
            continue;
        }
        let shape = match silhouette(&symbol) {
            Ok(shape) if shape.is_empty() => {
                find(Relation::Distinct, "no filled area: no silhouette to compare with its siblings".into());
                continue;
            }
            Ok(shape) => shape,
            Err(e) => {
                find(Relation::Budget, format!("its silhouette is past the boolean budget: {e}"));
                continue;
            }
        };
        let key = (slot, symbol.info().variant_group.as_ref().map(|g| g.as_str().to_owned()));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        let strokes = symbol.parts().iter().all(|p| p.kind != PartKind::Fill);
        let spread = SPREAD.iter().find(|(slot, _)| *slot == key.0.as_str());
        if let Some((_, least)) = spread {
            match middle(&shape) {
                Ok(covered) if covered < *least => {
                    find(Relation::Family, format!("it covers {covered} per mille of the middle of its place, below {least}: some of it is missing"));
                }
                Ok(_) => {}
                Err(e) => find(Relation::Budget, format!("its middle is past the boolean budget: {e}")),
            }
        }
        let place = if strokes || spread.is_some() || (SCATTERED.contains(&key.0.as_str()) && scattered(&shape)) { around(&shape) } else { None };
        groups.entry(key).or_default().push((input.source.clone(), shape, place));
    }
    let mut summaries = Vec::with_capacity(order.len());
    for key in order {
        let variants = groups.remove(&key).unwrap_or_default();
        let mut overlap: Option<(u32, u32)> = None;
        let mut place: Option<u32> = None;
        for (i, (a, sa, pa)) in variants.iter().enumerate() {
            for (b, sb, pb) in variants.iter().skip(i + 1) {
                let pair = vec![a.clone(), b.clone()];
                let iou = match iou(sa, sb) {
                    Ok(iou) => iou,
                    Err(e) => {
                        findings.push(Finding { relation: Relation::Budget, sources: pair, detail: format!("their overlap is past the boolean budget: {e}") });
                        continue;
                    }
                };
                let kin = match (pa, pb) {
                    (Some(pa), Some(pb)) => boxes(*pa, *pb),
                    _ => iou,
                };
                overlap = Some(overlap.map_or((iou, iou), |(lo, hi)| (lo.min(iou), hi.max(iou))));
                if pa.is_some() && pb.is_some() {
                    place = Some(place.map_or(kin, |lo: u32| lo.min(kin)));
                }
                if iou >= rules.copy_ceiling {
                    findings.push(Finding {
                        relation: Relation::Distinct,
                        sources: pair,
                        detail: format!("silhouettes overlap {iou} per mille, at or above {}: copies, not variants", rules.copy_ceiling),
                    });
                } else if kin < rules.family_floor {
                    findings.push(Finding {
                        relation: Relation::Family,
                        sources: pair,
                        detail: format!(
                            "{} overlap {kin} per mille, below {}: not one family",
                            if pa.is_some() && pb.is_some() { "places" } else { "silhouettes" },
                            rules.family_floor
                        ),
                    });
                }
            }
        }
        let (slot, group) = key;
        summaries.push(SlotSummary { slot, group, variants: variants.len(), overlap, place });
    }
    Report { candidates: inputs.len(), slots: summaries, findings }
}

/// The relation a `pack` refusal breaks: its box and anchor rules and its byte limit by variant,
/// anything else as not readable.
fn refusal(error: &PackError) -> Relation {
    match error {
        PackError::AnchorOutsideFootprint => Relation::AnchorInFootprint,
        PackError::OutsideSymbol => Relation::InsideBox,
        PackError::FileTooLarge { .. } => Relation::Budget,
        PackError::Symbol { rule, .. } => refusal(rule),
        _ => Relation::Readable,
    }
}

/// The parts and the points over all of them.
fn counts(symbol: &Symbol) -> (u64, u64) {
    let len = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let points = symbol
        .parts()
        .iter()
        .map(|part| match &part.geometry {
            Geometry::Fill(region) => region.rings().map(|r| len(r.points().len())).sum(),
            Geometry::Line(line) => len(line.points().len()),
        })
        .fold(0u64, u64::saturating_add);
    (len(symbol.parts().len()), points)
}

/// The bounds of every part, fills and lines.
fn art_bounds(symbol: &Symbol) -> Option<GridRect> {
    symbol
        .parts()
        .iter()
        .filter_map(|part| match &part.geometry {
            Geometry::Fill(region) => region.bounds(),
            Geometry::Line(line) => GridRect::bounding(line.points().iter().copied()),
        })
        .reduce(GridRect::union)
}

/// Which of the box's sides and top a part touches, in words; `None` when none does. A symbol
/// seen from above has no base to stand on its box's bottom, so its bottom is held too.
fn cut(symbol: &Symbol) -> Option<String> {
    let art = art_bounds(symbol)?;
    let size = symbol.size();
    let seen_from_above = symbol.info().view == View::TopDown;
    let sides: Vec<&str> =
        [(art.min().x <= 0, "left"), (art.max().x >= size.x, "right"), (art.min().y <= 0, "top"), (seen_from_above && art.max().y >= size.y, "bottom")]
            .into_iter()
            .filter_map(|(touches, side)| touches.then_some(side))
            .collect();
    (!sides.is_empty()).then(|| format!("the art touches the box's {}: cut by it", sides.join(" and ")))
}

/// Where the art reaches past its footprint by more than `per_mille` of it, in words; `None`
/// when it does not.
fn overhang(symbol: &Symbol, per_mille: u32) -> Option<String> {
    let art = art_bounds(symbol)?;
    let foot = symbol.footprint().outer().bounds();
    let (fw, fh) = (foot.max().x - foot.min().x, foot.max().y - foot.min().y);
    let (mx, my) = (fw * i64::from(per_mille) / 1000, fh * i64::from(per_mille) / 1000);
    let mut past = Vec::new();
    let mut side = |name: &str, by: i64, margin: i64| {
        if by > margin {
            past.push(format!("{name} by {by} quanta (allowed {margin})"));
        }
    };
    side("left", foot.min().x - art.min().x, mx);
    side("right", art.max().x - foot.max().x, mx);
    side("below", art.max().y - foot.max().y, my);
    if symbol.info().view == View::TopDown {
        side("above", foot.min().y - art.min().y, my);
    }
    (!past.is_empty()).then(|| format!("the art reaches past its footprint: {}", past.join(", ")))
}

/// The union of `symbol`'s fills, moved so its anchor is the origin and scaled to 4× its map
/// size, so variants of other boxes or sizes compare as they are drawn. Each part is one region
/// (a canonical fill's rings, holes included, keep their winding), so the unions are one per part.
fn silhouette(symbol: &Symbol) -> Result<MultiPolygon, GeomError> {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let (num, den) = (4 * symbol.info().default_size, symbol.size().x.max(1));
    let a = symbol.anchor();
    let place = |p: &GridPoint| GridPoint::new(signed_scale(p.x - a.x, num, den), signed_scale(p.y - a.y, num, den));
    let mut out = MultiPolygon::empty();
    for part in symbol.parts() {
        if let Geometry::Fill(region) = &part.geometry {
            let loops: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().iter().map(place).collect()).collect();
            let shape = MultiPolygon::from_loops(&loops, &limits, &budget)?;
            out = if out.is_empty() { shape } else { boolean(&out, &shape, BoolOp::Union, &limits, &budget)? };
        }
    }
    Ok(out)
}

/// `v · num / den`, rounded half away from zero, exact.
fn signed_scale(v: i64, num: i64, den: i64) -> i64 {
    let (v, num, den) = (i128::from(v), i128::from(num), i128::from(den));
    let twice = 2 * v * num;
    let q = if twice >= 0 { (twice + den) / (2 * den) } else { (twice - den) / (2 * den) };
    i64::try_from(q).unwrap_or(0)
}

/// Whether `shape` is several things lying apart (loose houses, a ring of stones), no one of them half of it: as with
/// strokes alone, where each thing lies differs from variant to variant, and it is the place they fill that is held.
fn scattered(shape: &MultiPolygon) -> bool {
    let whole = shape.twice_area();
    let largest = shape.polygons().iter().map(|p| MultiPolygon::new([p.clone()]).twice_area()).max().unwrap_or(0);
    shape.polygons().len() >= 3 && 2 * largest < whole
}

/// The box round `shape`: its least and greatest corners.
fn around(shape: &MultiPolygon) -> Option<[GridPoint; 2]> {
    shape.bounds().map(|b| [b.min(), b.max()])
}

/// How much of the middle of the box round `shape`, three fifths of it each way, `shape` covers, per mille.
fn middle(shape: &MultiPolygon) -> Result<u32, GeomError> {
    let Some(b) = shape.bounds() else { return Ok(0) };
    let (dx, dy) = ((b.max().x - b.min().x) / 5, (b.max().y - b.min().y) / 5);
    let (min, max) = (GridPoint::new(b.min().x + dx, b.min().y + dy), GridPoint::new(b.max().x - dx, b.max().y - dy));
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let window = MultiPolygon::from_loops(&[[min, GridPoint::new(max.x, min.y), max, GridPoint::new(min.x, max.y)]], &limits, &budget)?;
    let covered = boolean(shape, &window, BoolOp::Intersection, &limits, &budget)?.twice_area();
    Ok(u32::try_from(covered * 1000 / window.twice_area().max(1)).unwrap_or(1000))
}

/// Intersection over union of two boxes, per mille.
fn boxes(a: [GridPoint; 2], b: [GridPoint; 2]) -> u32 {
    let area = |lo: GridPoint, hi: GridPoint| i128::from((hi.x - lo.x).max(0)) * i128::from((hi.y - lo.y).max(0));
    let shared = area(GridPoint::new(a[0].x.max(b[0].x), a[0].y.max(b[0].y)), GridPoint::new(a[1].x.min(b[1].x), a[1].y.min(b[1].y)));
    let either = area(a[0], a[1]) + area(b[0], b[1]) - shared;
    u32::try_from(1000 * shared / either.max(1)).unwrap_or(0)
}

/// Intersection over union of two silhouettes, per mille (empty ones never reach here).
fn iou(a: &MultiPolygon, b: &MultiPolygon) -> Result<u32, GeomError> {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let inter = boolean(a, b, BoolOp::Intersection, &limits, &budget)?.twice_area();
    let union = boolean(a, b, BoolOp::Union, &limits, &budget)?.twice_area();
    if union <= 0 {
        return Ok(1000);
    }
    Ok(u32::try_from(inter * 1000 / union).unwrap_or(1000))
}
