//! The refit of a display list for a close view (R5 CO2c, plan-co2 §4): what is stored as points a
//! pen's step apart is drawn as the curves through them (`geom::refit`).

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::Quanta;
use fantasymapcraft_doc::Map;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Refit, refit};

use crate::list::region_bytes;
use crate::{DeriveError, DisplayList, Work};

/// The pixels along the longer side of the view that shows a whole map: a refit takes no line
/// farther from where it is stored than one of them.
const WHOLE_MAP_PX: f64 = 1024.0;
/// What a view cannot show, in its pixels.
const UNSEEN_PX: f64 = 0.25;

/// The farthest [`refit_list`] takes a line from where it is stored, for a screen showing `map` at
/// `pixel` quanta a pixel; `None` when it takes none anywhere.
fn most(map: &Map, pixel: Quanta) -> Option<f64> {
    let extent = map.meta().extent;
    let most = (extent.max().x - extent.min().x).max(extent.max().y - extent.min().y) as f64 / WHOLE_MAP_PX;
    (pixel.0 as f64 * 2.0 <= most).then_some(most)
}

/// The area to build the list of `area` for when [`refit_list`] follows at `pixel` quanta a pixel:
/// what is stored just outside may be drawn inside.
pub fn refit_area(area: GridRect, pixel: Quanta, map: &Map) -> GridRect {
    let by = most(map, pixel).map_or(0, |m| m.ceil() as i64);
    let (min, max) = (area.min(), area.max());
    GridRect::new(GridPoint::new(min.x.saturating_sub(by), min.y.saturating_sub(by)), GridPoint::new(max.x.saturating_add(by), max.y.saturating_add(by)))
}

/// `list`, built for [`refit_area`] of `region`, as a screen showing it at `pixel` quanta a pixel draws it: every
/// region it fills, inks or clips by with its smooth edges as curves (`geom::refit`'s rules), so a
/// coast stays smooth however near it is seen. Placed symbols and letters are as they were.
///
/// For screens only: an export draws what is stored. The list is unchanged in a view less than
/// twice as close as one of the whole map. Each region is refitted by itself:
/// edges that one shares with another (a realm's along the coast) become the same curves, and two
/// regions closer than two pixels of that view may touch. A region `work`'s budget has no room for
/// keeps its stored edges wherever the list uses it, as does one a list that leaves things out ([`Work::leaving_out`]) has no
/// bytes for; a cancel ends it.
pub fn refit_list(mut list: DisplayList, region: GridRect, pixel: Quanta, map: &Map, work: &mut Work<'_>) -> Result<DisplayList, DeriveError> {
    let Some(most) = most(map, pixel) else { return Ok(list) };
    let how = Refit { area: region, tolerance: pixel.0 as f64 * UNSEEN_PX, most };
    // One answer for each stored region, kept beside it so that no other takes its address.
    let mut done: BTreeMap<*const MultiPolygon, [Arc<MultiPolygon>; 2]> = BTreeMap::new();
    for geom in list.regions_mut() {
        if let Some([_, drawn]) = done.get(&Arc::as_ptr(geom)) {
            *geom = Arc::clone(drawn);
            continue;
        }
        let stored = Arc::clone(geom);
        // Kept beside the stored one, and about as large.
        let fits = match work.hold(region_bytes(geom)) {
            Err(e) if !work.leaves_out(&e) => return Err(e),
            held => held.is_ok(),
        };
        if fits && let Some(curved) = refit(geom, &how, &map.meta().limits, &mut |steps| work.spend(steps).is_ok()) {
            *geom = Arc::new(curved);
        }
        work.check()?;
        done.insert(Arc::as_ptr(&stored), [stored, Arc::clone(geom)]);
    }
    Ok(list)
}
