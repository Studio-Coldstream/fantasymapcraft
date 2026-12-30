//! A town wall's gate, drawn without the piece of road its drawing has ([`super::instances::draw`]).
//!
//! A gate's drawing shows the road it stands over, so that it can be placed on open ground by hand. One of a wall stands on a
//! street of the map's own, which is seldom as wide as that piece, bends, and need not cross the wall squarely: the piece would lie
//! beside it. So it is left out there, with the lines round it, and the street itself is seen through the gate.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{BoolOp, MultiPolygon, boolean, grow};
use fantasymapcraft_pack::{Geometry, Mode, PartKind, Role, Symbol, SymbolPart};

use super::land::budget;

/// How far from the road the lines round it are taken away, and how near to what stands over it lines stay, as shares of the box's
/// shorter side: a pen's line, half of it either side of the edge it is drawn along, is within both.
const BY_THE_ROAD: f64 = 1.0 / 100.0;
const BY_THE_HOUSE: f64 = 1.0 / 180.0;

/// `drawn` (`symbol`, or its shades made of dots) without the road `symbol` has; `None` where it has none, or that cannot be done.
pub(super) fn without_road(symbol: &Symbol, drawn: &Symbol, mode: Mode) -> Option<Arc<Symbol>> {
    let limits = Limits::default();
    let fills = |street: bool| -> MultiPolygon {
        let of = |p: &&SymbolPart| p.kind == PartKind::Fill && !mode.laid_over().contains(&p.role) && (p.role == Role::Street) == street;
        let regions = symbol.parts().iter().filter(of).filter_map(|p| if let Geometry::Fill(region) = &p.geometry { Some(region) } else { None });
        MultiPolygon::new(regions.flat_map(|r| r.polygons().iter().cloned()))
    };
    let (road, house) = (fills(true), fills(false));
    if road.is_empty() {
        return None;
    }
    let side = symbol.size().x.min(symbol.size().y) as f64;
    let wider = |region: &MultiPolygon, by: f64| grow(region, Mu(by * side / QUANTA_PER_MU as f64), Mu(4.0 / QUANTA_PER_MU as f64), &limits, &budget()).ok();
    let cut = |a: &MultiPolygon, b: &MultiPolygon| boolean(a, b, BoolOp::Difference, &limits, &budget()).ok();
    let road = cut(&wider(&road, BY_THE_ROAD)?, &wider(&house, BY_THE_HOUSE)?)?;
    let mut parts = Vec::with_capacity(drawn.parts().len());
    for part in drawn.parts().iter().filter(|p| p.role != Role::Street) {
        let geometry = match &part.geometry {
            Geometry::Fill(region) if part.kind == PartKind::Ink => {
                let left = cut(region, &road)?;
                if left.is_empty() {
                    continue;
                }
                Geometry::Fill(left)
            }
            other => other.clone(),
        };
        parts.push(SymbolPart { geometry, ..part.clone() });
    }
    Symbol::new(symbol.info().clone(), symbol.size(), symbol.anchor(), symbol.footprint().clone(), parts).ok().map(Arc::new)
}
