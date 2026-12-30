//! What a wet edge (H2) needs: the boundary samples and the geometry before displacement.

use super::*;

/// One sample of a stored outline's boundary with its displacement before validation, as
/// [`derive`] computes it: what a wet edge imitates at the level of the boundary (H2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundarySample {
    /// The ring of the stored outline: its polygon, and 0 for the outer ring, then the holes.
    pub polygon: usize,
    pub ring: usize,
    /// The piece of the stored outline the sample is on: its ends.
    pub piece: [GridPoint; 2],
    /// The owner of the piece of boundary the sample is on.
    pub owner: Owner,
    /// The point of the stored outline, in quanta.
    pub pos: [f64; 2],
    /// The fields summed at the sample and their weights: the sample's own owner, then the next
    /// owner along the ring and the one before, each with weight 0 away from a junction.
    pub blend: [(Owner, f64); 3],
    /// The smoothed outward unit normal; `None` where nothing is displaced (no field has a value
    /// there, or the ring has no chord).
    pub normal: Option<[f64; 2]>,
    /// The cross-faded sum of the owners' fields along the normal, in quanta, before the limit.
    pub raw: f64,
    /// The clearance and curvature limit on its size, in quanta; infinite where neither applies.
    pub limit: f64,
    /// The displacement before validation: the normal times `raw` kept within the limit.
    pub displacement: [f64; 2],
}

/// The samples of `outline`'s boundary at `lod`, ring by ring in the stored order, each with its
/// normal, its owners' cross-fade and its displacement before validation: exactly the samples
/// [`derive`] displaces. Empty when nothing is displaced at this level of detail. Refused as
/// [`derive`] refuses.
pub fn boundary_samples(outline: &Outline, styles: &dyn OwnerStyles, lod: Lod, budget: &EdgeBudget) -> Result<Vec<BoundarySample>, BrushError> {
    let Prepared { geometry, flat, .. } = prepare(outline, styles, lod, budget)?;
    let mut out = Vec::new();
    if flat {
        return Ok(out);
    }
    let work = Work::new(budget.max_pairs);
    for (ri, ring) in geometry.rings.iter().enumerate() {
        for (pi, piece) in ring.pieces.iter().enumerate() {
            let steps = piece.steps(geometry.step_of(piece));
            for i in 0..steps {
                let off = piece.len * (i as f64 / steps as f64);
                let pos = piece.at(off);
                let shift = geometry.displace(ri, pi, off, pos, &work);
                work.check()?;
                let blend = shift.parts.map(|(w, style)| (geometry.owners.get(style).copied().unwrap_or(piece.owner), w));
                let (polygon, ring, owner) = (ring.polygon, ring.ring, piece.owner);
                out.push(BoundarySample {
                    polygon,
                    ring,
                    piece: [piece.a, piece.b],
                    owner,
                    pos,
                    blend,
                    normal: shift.normal,
                    raw: shift.raw,
                    limit: shift.limit,
                    displacement: shift.disp,
                });
            }
        }
    }
    Ok(out)
}

/// One piece of a stored outline as [`edge_geometry`] gives it: one owner over part of one edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgePiece {
    pub a: GridPoint,
    pub b: GridPoint,
    /// Its owner's field in [`EdgeGeometry::fields`].
    pub field: usize,
    /// How many equal steps its samples cut it into: sample `i` is at `i ÷ steps` of the way from
    /// `a` to `b`, for `i` from 0 to `steps − 1`.
    pub steps: u64,
}

/// One ring of a stored outline as pieces in ring order.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeRing {
    pub polygon: usize,
    pub ring: usize,
    pub pieces: Vec<EdgePiece>,
}

/// One owner's field as [`derive`] reads it at a level of detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeField {
    pub owner: Owner,
    /// The amplitude after the slope limit ([`EdgeStyle::limited_amp`]), in quanta; 0 for an owner
    /// that is smooth, or silent at this level of detail.
    pub amp: f64,
    /// The owner's band-limited noise at this level of detail.
    pub fractal: Fractal,
}

/// Which points rings drawn together fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    /// Where the winding number is not zero: a stored outline (outer rings counter-clockwise,
    /// holes clockwise) and its displaced form.
    NonZero,
    /// Where the winding number, counting a counter-clockwise ring (an outer ring's way) as +1, is
    /// above zero: so clockwise rings drawn over others take away from them. A tail's fill
    /// ([`crate::tail::TailFill`]) unites and subtracts this way without a boolean.
    Positive,
}

/// The geometry of a rough edge before any sample is displaced: what a wet edge (H2) needs to
/// compute [`boundary_samples`] itself. The pieces, their steps and the fields are those
/// [`derive`] uses; the displacement of a sample follows the [module](super) docs from them.
/// [`EdgeGeometry::filled`] is the other kind: rings to fill as they are, nothing displaced.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeGeometry {
    pub rings: Vec<EdgeRing>,
    pub fields: Vec<EdgeField>,
    /// Half of `l_j`, the length over which two owners' fields cross-fade, in quanta.
    pub fade: f64,
    /// Nothing is displaced at this level of detail.
    pub flat: bool,
    /// How the rings fill: [`FillRule::NonZero`] for an outline's edge.
    pub rule: FillRule,
    /// How many of the rings, at the end, are a tip's hulls ([`EdgeGeometry::filled_with_tips`]):
    /// convex loops all turned one way, drawn after the others with counts that saturate, so any
    /// number of them may overlap. 0 for an outline's edge.
    pub tips: usize,
}

impl EdgeGeometry {
    /// Closed loops (at least three points each; shorter ones are left out) to be filled as they
    /// are by `rule`, nothing displaced: one piece per edge, one sample per piece, all of one
    /// smooth field of `owner`. What a wet pass draws for a tail's fill ([`crate::tail`]).
    pub fn filled(loops: &[Vec<GridPoint>], owner: Owner, rule: FillRule) -> EdgeGeometry {
        let rings = loops
            .iter()
            .filter(|l| l.len() >= 3)
            .enumerate()
            .map(|(i, l)| EdgeRing {
                polygon: i,
                ring: 0,
                pieces: l.iter().zip(l.iter().cycle().skip(1)).map(|(&a, &b)| EdgePiece { a, b, field: 0, steps: 1 }).collect(),
            })
            .collect();
        let smooth = EdgeStyle::smooth(Seed(0));
        EdgeGeometry { rings, fields: vec![EdgeField { owner, amp: 0.0, fractal: smooth.fractal(Lod::FULL) }], fade: 0.0, flat: true, rule, tips: 0 }
    }

    /// [`EdgeGeometry::filled`] by [`FillRule::Positive`] of a region's `rings` (an outline:
    /// outer rings counter-clockwise, holes clockwise, the winding 0 or 1 everywhere) with `tips`
    /// over them: convex loops all turned one way (as outer rings to add, the other way to take
    /// away), any number of them overlapping. A GPU fill counts the region exactly and the tips
    /// with saturating counts, which is exact for loops of one sign however deep they overlap; it
    /// refuses tips that are not simple convex loops or not all turned one way.
    pub fn filled_with_tips(rings: &[Vec<GridPoint>], tips: &[Vec<GridPoint>], owner: Owner) -> EdgeGeometry {
        let mut all: Vec<Vec<GridPoint>> = rings.to_vec();
        all.extend(tips.iter().cloned());
        let mut g = EdgeGeometry::filled(&all, owner, FillRule::Positive);
        g.tips = tips.iter().filter(|l| l.len() >= 3).count();
        g
    }
}

/// The pieces, sample steps and fields of `outline`'s rough edge at `lod` (see [`EdgeGeometry`]).
/// Refused as [`boundary_samples`] refuses.
pub fn edge_geometry(outline: &Outline, styles: &dyn OwnerStyles, lod: Lod, budget: &EdgeBudget) -> Result<EdgeGeometry, BrushError> {
    let Prepared { geometry, flat, .. } = prepare(outline, styles, lod, budget)?;
    let fields = geometry.prep.iter().zip(&geometry.owners).map(|(p, &owner)| EdgeField { owner, amp: p.amp, fractal: p.fractal }).collect();
    let rings = geometry
        .rings
        .iter()
        .map(|r| EdgeRing {
            polygon: r.polygon,
            ring: r.ring,
            pieces: r.pieces.iter().map(|p| EdgePiece { a: p.a, b: p.b, field: p.style, steps: p.steps(geometry.step_of(p)) }).collect(),
        })
        .collect();
    Ok(EdgeGeometry { rings, fields, fade: geometry.fade, flat, rule: FillRule::NonZero, tips: 0 })
}
