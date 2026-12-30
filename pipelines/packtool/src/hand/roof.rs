//! A hip roof from a footprint, seen from above: four faces that slope down from a ridge to the
//! eaves, lit or shaded by the hand's light, and the pen lines of its ridge and hips.
//!
//! The footprint is an axis-aligned rectangle (a lot's building, before R6's lots bring turned
//! ones). Every face rises at the same pitch, so the ridge runs along the longer side, inset from
//! each short end by half the short side, and the hips meet it at 45° from above; a square
//! footprint makes a pyramid. The faces tile the footprint exactly: their corners are the
//! footprint's corners and the ridge's ends, all on the grid. A face is **lit** when its downhill
//! direction points towards the light, so a roof is lit on the sides the light comes from. Ridge
//! and hips are drawn with the pen, tapering over a third of the hand's taper.

use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::pen::pen_line;
use super::{Hand, HandError, V, dot, region, union_all};
use crate::rng::Stream;

/// One face: its region and the direction its slope runs down.
#[derive(Clone, Debug)]
pub struct Face {
    pub region: MultiPolygon,
    pub down: V,
    pub lit: bool,
}

/// A hip roof: its faces (the two long ones, then the two hipped ends), the lit and shaded faces
/// as two regions, its ridge, and the pen lines of ridge and hips.
#[derive(Clone, Debug)]
pub struct HipRoof {
    pub faces: Vec<Face>,
    pub lit: MultiPolygon,
    pub shaded: MultiPolygon,
    pub ridge: [GridPoint; 2],
    pub lines: MultiPolygon,
}

/// The hip roof over `footprint` (at least 2 quanta each way), in `hand`.
pub fn hip_roof(hand: &Hand, rng: &mut Stream, footprint: GridRect) -> Result<HipRoof, HandError> {
    hand.check()?;
    let light = hand.light()?;
    let (min, max) = (footprint.min(), footprint.max());
    let (w, h) = (max.x - min.x, max.y - min.y);
    if w < 2 || h < 2 {
        return Err(HandError::Parameter("roof footprint"));
    }
    let p = GridPoint::new;
    let (nw, ne, se, sw) = (min, p(max.x, min.y), max, p(min.x, max.y));
    // The ridge along the longer side, inset by half the shorter one.
    let (r0, r1, faces) = if w >= h {
        let (y, inset) = (min.y + h / 2, h / 2);
        let (r0, r1) = (p(min.x + inset, y), p(max.x - inset, y));
        (r0, r1, [(vec![nw, ne, r1, r0], [0.0, -1.0]), (vec![sw, r0, r1, se], [0.0, 1.0]), (vec![nw, r0, sw], [-1.0, 0.0]), (vec![ne, se, r1], [1.0, 0.0])])
    } else {
        let (x, inset) = (min.x + w / 2, w / 2);
        let (r0, r1) = (p(x, min.y + inset), p(x, max.y - inset));
        (r0, r1, [(vec![nw, r0, r1, sw], [-1.0, 0.0]), (vec![ne, se, r1, r0], [1.0, 0.0]), (vec![nw, ne, r0], [0.0, -1.0]), (vec![sw, r1, se], [0.0, 1.0])])
    };
    let mut out = Vec::with_capacity(4);
    for (mut corners, down) in faces {
        corners.dedup();
        out.push(Face { region: region(&[corners])?, down, lit: dot(down, light) > 0.0 });
    }
    let lit = union_all(out.iter().filter(|f| f.lit).map(|f| f.region.clone()))?;
    let shaded = union_all(out.iter().filter(|f| !f.lit).map(|f| f.region.clone()))?;
    // Ridge and hips are firm lines: the pen tapers over a third of what it does elsewhere.
    let firm = Hand { taper: hand.taper / 3.0, ..hand.clone() };
    let mut strokes =
        vec![pen_line(&firm, rng, &[r0, nw])?, pen_line(&firm, rng, &[r0, sw])?, pen_line(&firm, rng, &[r1, ne])?, pen_line(&firm, rng, &[r1, se])?];
    if r0 != r1 {
        strokes.push(pen_line(&firm, rng, &[r0, r1])?);
    }
    Ok(HipRoof { faces: out, lit, shaded, ridge: [r0, r1], lines: union_all(strokes)? })
}
