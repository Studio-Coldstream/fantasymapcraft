//! Turning and resizing a whole stack: the stored coast is carried point by point, and what drew it becomes the base's runs, as
//! settling makes them, so each piece keeps its brush, its seed and its roughness. The rough edge is not stored: it is worked out from
//! the smooth coast in map units, so a resized one is as rough as it was, no coarser, though its notches are others.
//!
//! The strokes are not carried one by one: a stroke's body is made anew from its knots, to a tolerance of its own, and would not be the
//! carried body to the quantum, so the coast would shift where strokes meet.

use fantasymapcraft_geom::BooleanBudget;

use super::*;
use crate::outline::OwnerSpan;

/// Where a carried start of a span came from: its ring, and its place among that ring's.
type Place = (usize, usize);

impl Painted {
    /// The stack with every point of its coast put where `at` puts it (a turn and a resize of the plane: no mirror); `rough` says
    /// whether a brush has a rough edge. Land with no coast stays as it is. Refused where a point has no place, or nothing would be left.
    pub fn carried(&self, at: &dyn Fn(GridPoint) -> Option<GridPoint>, rough: &dyn Fn(&BrushRef) -> bool, limits: &Limits) -> Result<Painted, BrushModelError> {
        let Some(bounds) = self.outline.bounds() else { return Ok(self.clone()) };
        let gone = || BrushModelError::OutOfRange { field: "carried outline" };
        let at = |p: GridPoint| at(p).ok_or_else(gone);
        // Every start of a span, vertices among them: one along an edge rounds to a place beside it, and is a vertex then.
        let mut rings: Vec<Vec<(GridPoint, OwnerInterval)>> = Vec::with_capacity(self.outline.ring_count());
        for ring in self.outline.rings() {
            rings.push(ring.spans().map(|s| Ok((at(s.from)?, s.interval))).collect::<Result<_, BrushModelError>>()?);
        }
        let loops: Vec<Vec<GridPoint>> = rings.iter().map(|r| r.iter().map(|s| s.0).collect()).collect();
        let region = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
        if region.is_empty() {
            return Err(gone());
        }
        let outline = owned(region, &rings)?;
        let half = |a: i64, b: i64| a + (b - a) / 2;
        let middle = GridPoint::new(half(bounds.min().x, bounds.max().x), half(bounds.min().y, bounds.max().y));
        let to = at(middle)?;
        // The edge's noise goes with the land's middle.
        let by = GridPoint::new(to.x - middle.x, to.y - middle.y);

        let mut segments: BTreeMap<Owner, u64> = BTreeMap::new();
        for s in outline.rings().flat_map(|r| r.spans()) {
            let most = segments.entry(s.interval.owner).or_insert(0);
            *most = (*most).max(u64::from(s.interval.segment) + 1);
        }
        let mut runs = Vec::new();
        for run in self.base.iter().flat_map(|b| &b.runs) {
            let Some(&named) = segments.get(&Owner::BaseRun(run.id)) else { continue };
            let run = match run.settled {
                Some(_) => run.clone(),
                None => BaseRun::new(BaseRunContent { settled: Some(SettledRun { draw_scale: None, segments: named, tips: None }), ..run.to_content() })?,
            };
            runs.push(run.moved(by)?);
        }
        for entry in &self.entries {
            let Some(&named) = segments.get(&Owner::Entry(entry.id())) else { continue };
            let (brush, own) = match entry.content() {
                EntryContent::Ribbon(r) => (&r.brush, named),
                // Its tips may begin on a segment no coast is left of.
                EntryContent::Polygon(p) => (&p.brush, named.max(p.body.rings().map(|r| r.points().len() as u64).sum())),
            };
            runs.push(BaseRun::of_entry(entry, own, rough(brush))?.moved(by)?);
        }
        let outline = outline.with_owners(&|o| Owner::BaseRun(o.id()));
        let done = Painted { base: Some(Base { outline: outline.clone(), runs }), entries: Vec::new(), outline };
        done.validate(limits)?;
        Ok(done)
    }
}

impl BaseRun {
    /// The run settling makes of `entry`, whose body has `segments` source segments; `rough` says whether its brush has a rough edge.
    pub fn of_entry(entry: &Entry, segments: u64, rough: bool) -> Result<BaseRun, BrushModelError> {
        BaseRun::new(match entry.content() {
            EntryContent::Ribbon(r) => {
                let roughness = r.overrides.roughness.unwrap_or(1.0);
                let channels =
                    if rough { vec![Channel { output: RunOutput::Roughness, samples: vec![[0.0, roughness], [1.0, roughness]] }] } else { Vec::new() };
                BaseRunContent {
                    id: r.id,
                    brush: r.brush.clone(),
                    seed: r.seed,
                    overrides: r.overrides.clone(),
                    channels,
                    settled: Some(SettledRun { draw_scale: Some(r.draw_scale), segments, tips: None }),
                }
            }
            EntryContent::Polygon(p) => BaseRunContent {
                id: p.id,
                brush: p.brush.clone(),
                seed: p.seed,
                overrides: Default::default(),
                channels: Vec::new(),
                // Its tips go with it, by the same segment numbers its spans keep (R5 CO2a).
                settled: Some(SettledRun { draw_scale: None, segments, tips: p.tips.clone() }),
            },
        })
    }
}

/// `region` with its pieces owned as the `rings` it was made of, each a start of a span where it lies now. A piece between crossings
/// that rounding made is owned as the one before it.
fn owned(region: MultiPolygon, rings: &[Vec<(GridPoint, OwnerInterval)>]) -> Result<Outline, BrushModelError> {
    let mut places: BTreeMap<GridPoint, Place> = BTreeMap::new();
    for (r, ring) in rings.iter().enumerate() {
        for (i, (p, _)) in ring.iter().enumerate() {
            // Of two that fell together, the later: the piece that leaves the place.
            places.insert(*p, (r, i));
        }
    }
    let first = rings.iter().flatten().next().ok_or(BrushModelError::SpansMisaligned)?.1;
    let mut spans = Vec::new();
    for ring in region.rings() {
        let points = ring.points();
        let mut last = points.iter().rev().find_map(|p| places.get(p)).and_then(|&(r, i)| rings.get(r)?.get(i)).map_or(first, |s| s.1);
        let mut own = Vec::with_capacity(points.len());
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let place = places.get(&a).copied();
            if let Some(s) = place.and_then(|(r, i)| rings.get(r)?.get(i)) {
                last = s.1;
            }
            own.push(OwnerSpan { from: a, interval: last });
            // Those of its line's starts that still lie on it.
            let Some((ring, i)) = place.and_then(|(r, i)| Some((rings.get(r)?, i))) else { continue };
            let mut at = a;
            for (p, interval) in ring.iter().cycle().skip(i + 1).take(ring.len()) {
                if *p == at {
                    last = *interval;
                    continue;
                }
                if !along(a, b, at, *p) {
                    break;
                }
                (at, last) = (*p, *interval);
                own.push(OwnerSpan { from: at, interval: last });
            }
        }
        spans.push(own);
    }
    Outline::new(region, spans)
}

/// Whether `p` lies on `a → b`, past `at` and before `b`.
fn along(a: GridPoint, b: GridPoint, at: GridPoint, p: GridPoint) -> bool {
    let d = |p: GridPoint, q: GridPoint| (i128::from(q.x) - i128::from(p.x), i128::from(q.y) - i128::from(p.y));
    let ((ex, ey), (px, py)) = (d(a, b), d(a, p));
    let ahead = |(x, y): (i128, i128)| x * ex + y * ey > 0;
    ex * py - ey * px == 0 && ahead(d(at, p)) && ahead(d(p, b))
}
