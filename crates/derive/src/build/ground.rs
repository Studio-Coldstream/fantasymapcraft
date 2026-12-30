//! The ground under a placed symbol (R5 BI1b; N-W-07): a symbol's `ground` parts (the body of a
//! hill, of a mountain, of a castle's mound) are painted in the colour of the ground it stands on,
//! so a hill in a marsh is the marsh's colour and not a patch of plain land on it.
//!
//! **The colour** is the one at the symbol's place (its transform's origin, where it stands): the
//! look's ground, under every visible biome there in drawing order, each at the opacity its fade
//! has at that distance ([`super::biomes::alpha_at`]). Land of a later user layer covers the
//! biomes below it. A translucent layer or group is faded as one, as `build/layers.rs` composes
//! it. As on the map, biomes colour only the land shown: off every visible land region, or in a
//! visible lake, a symbol has the plain ground. Land and lakes count by their stored outlines, not
//! the rough edges drawn, so the last bit of a rough coast may differ. The distance is exact, from the stored area, whatever the zoom, so a symbol keeps its
//! colour while the view zooms and in every tile. One place, one colour: a symbol standing across
//! a biome's edge takes the colour of the side it stands on.
//!
//! **Its shade.** Where every body part is ground (a hill, a mountain), the opaque `shade` parts
//! keep their proportion to the ground ([`shaded`]): a peak in the tundra has a pale shaded side,
//! not a tan one. Where another body is shaded too (a castle's walls), the look's shade stays.
//!
//! A `ground` colour of the symbol's own (`StyleOverrides`) wins, as over the look's. A symbol
//! with no such part pays nothing; on a map without biomes the shapes are only listed. The same list says whether a
//! name's middle is on land ([`on_land`]). Symbols not on a map
//! (ghosts of a brush, [`super::instances::instances_list`]) have the look's ground.
//!
//! **Cost.** A shape's edges are put in rows of one height once a build, when a symbol first
//! stands within its bounds; the height is chosen so the rows hold at most a few times its edges,
//! however long those are, and there are at most a few to an edge, however far apart the edges lie. A
//! symbol reads the rows its fade reaches. All of it is charged.

use std::collections::BTreeMap;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::{CoreKind, LayerId, Map, NodeKind, PaintedKind, Payload, RefId};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::Colour;

use super::plumbing::{Cx, Notes, grown, steps};
use super::{biomes, land};
use crate::{DeriveError, Work};

/// The lowest row of edges, in quanta.
const MIN_ROW: i64 = 1024;

/// What colours the ground, listed at the first symbol that asks.
#[derive(Debug, Default)]
pub(super) struct State {
    ground: Option<Ground>,
}

/// The shapes over the ground and the user layers that draw them.
#[derive(Debug, Default)]
struct Ground {
    shapes: Vec<Shape>,
    /// The visible user layers of the land layer that have objects, in drawing order: every one
    /// the build composes (`layers::Composer::enter`).
    layers: Vec<Painted>,
    /// The land and the lakes as shown, by their place in `shapes`: biomes colour only the one
    /// without the other.
    land: Vec<usize>,
    lakes: Vec<usize>,
}

/// A biome, a land region or a lake, by its stored area.
#[derive(Debug)]
struct Shape {
    id: ObjectId,
    /// How far out it colours, in quanta: a biome's softness, else 0.
    softness: u32,
    /// Its bounds, its fade included.
    bounds: GridRect,
    rows: Option<Rows>,
}

impl Shape {
    /// How far outside the shape `p` is ([`Rows::distance`]), its edges put in rows the first time.
    fn distance(&mut self, map: &Map, p: GridPoint, work: &mut Work<'_>) -> Result<Option<f64>, DeriveError> {
        if !self.bounds.contains(p) {
            return Ok(None);
        }
        let rows = match self.rows.take() {
            Some(rows) => rows,
            None => Rows::of(map, self.id, work)?,
        };
        self.rows.insert(rows).distance(p, i64::from(self.softness), work)
    }
}

/// One user layer of the land layer.
#[derive(Debug)]
struct Painted {
    /// The translucent nodes it is in, itself included, outermost first, each with its opacity.
    scopes: Vec<(LayerId, f64)>,
    /// What it draws, in order: a shape with the biome's colour role, or `None` for land.
    covers: Vec<(usize, Option<RefId>)>,
}

impl Ground {
    /// Keeps `area` of object `id`; its place, or `None` for an empty one.
    fn keep(&mut self, id: ObjectId, bounds: Option<GridRect>, softness: u32) -> Option<usize> {
        let bounds = grown(bounds?, i64::from(softness));
        self.shapes.push(Shape { id, softness, bounds, rows: None });
        Some(self.shapes.len() - 1)
    }

    /// Whether any biome is shown: without one the ground is plain wherever there is land.
    fn is_coloured(&self) -> bool {
        self.layers.iter().flat_map(|l| &l.covers).any(|(_, role)| role.is_some())
    }

    /// The land layer of `cx`'s map, with its biomes, and the lakes.
    fn of(cx: &Cx<'_, '_>, work: &mut Work<'_>) -> Result<Ground, DeriveError> {
        let map = cx.map;
        let mut out = Ground::default();
        let Some(core) = map.layer(CoreKind::WorldLand).filter(|c| c.visible) else { return Ok(out) };
        // Parents come before their children, so one pass finds every node's scopes; a node missing
        // here is hidden.
        let mut scopes: BTreeMap<LayerId, Vec<(LayerId, f64)>> = BTreeMap::new();
        for node in &core.nodes {
            work.spend(1)?;
            let above = match node.parent {
                Some(p) => scopes.get(&p).cloned(),
                None => Some(Vec::new()),
            };
            let Some(mut own) = above.filter(|_| node.visible && node.opacity > 0) else { continue };
            if node.opacity < FULL_OPACITY {
                own.push((node.id, f64::from(node.opacity) / f64::from(FULL_OPACITY)));
            }
            scopes.insert(node.id, own.clone());
            let NodeKind::Layer { objects } = &node.kind else { continue };
            if objects.is_empty() {
                continue;
            }
            work.spend(steps(objects.len()))?;
            let (mut covers, mut biomes) = (Vec::new(), Vec::new());
            for &id in objects {
                if cx.leaves_out(id) {
                    continue;
                }
                match map.object(id).map(|o| o.payload()) {
                    Some(Payload::Biome(b)) => {
                        work.spend(steps(b.area.polygons().len()))?;
                        biomes.extend(out.keep(id, b.area.bounds(), b.softness).map(|i| (i, Some(b.colour.clone()))));
                    }
                    Some(Payload::Painted { kind: PaintedKind::Region, painted }) => {
                        work.spend(steps(painted.outline.ring_count()))?;
                        let Some(i) = out.keep(id, painted.outline.bounds(), 0) else { continue };
                        out.land.push(i);
                        covers.push((i, None));
                    }
                    _ => {}
                }
            }
            // A layer's biomes are drawn after its land (`build.rs`'s walk).
            covers.append(&mut biomes);
            out.layers.push(Painted { scopes: own, covers });
        }
        for id in land::visible_in(cx, CoreKind::WorldWater, work)? {
            if let Some(Payload::Painted { kind: PaintedKind::Region, painted }) = map.object(id).map(|o| o.payload()) {
                work.spend(steps(painted.outline.ring_count()))?;
                let lake = out.keep(id, painted.outline.bounds(), 0);
                out.lakes.extend(lake);
            }
        }
        Ok(out)
    }

    /// Whether any of the shapes `of` is at `p`.
    fn any(&mut self, of: fn(&Ground) -> &[usize], map: &Map, p: GridPoint, work: &mut Work<'_>) -> Result<bool, DeriveError> {
        for k in 0..of(self).len() {
            let shape = of(self).get(k).copied().and_then(|i| self.shapes.get_mut(i));
            if let Some(shape) = shape
                && shape.distance(map, p, work)?.is_some()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether land is shown at `p`, and no lake.
    fn is_land(&mut self, map: &Map, p: GridPoint, work: &mut Work<'_>) -> Result<bool, DeriveError> {
        Ok(self.any(|g| &g.land, map, p, work)? && !self.any(|g| &g.lakes, map, p, work)?)
    }

    /// The colour at `p` (see [`at`]).
    fn at(&mut self, cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, p: GridPoint, plain: Colour) -> Result<Option<Colour>, DeriveError> {
        if !self.is_coloured() {
            return Ok(None);
        }
        work.spend(steps(self.shapes.len()))?;
        let coloured = |(i, role): &(usize, Option<RefId>)| role.is_some() && self.shapes.get(*i).is_some_and(|s| s.bounds.contains(p));
        if !self.layers.iter().flat_map(|l| &l.covers).any(coloured) {
            return Ok(None);
        }
        if !self.is_land(cx.map, p, work)? {
            return Ok(None);
        }
        let solid = Colour([plain.0[0], plain.0[1], plain.0[2], 0xff]);
        let mut under = Mix::default().under(solid, 1.0);
        // The translucent layers and groups open now, outermost first, as `layers::Composer` keeps
        // them: each with what it was opened over.
        let mut open: Vec<(LayerId, f64, Mix)> = Vec::new();
        for layer in &self.layers {
            work.spend(1)?;
            let keep = open.iter().zip(&layer.scopes).take_while(|((a, ..), (b, _))| a == b).count();
            under = close(&mut open, keep, under);
            for &(id, opacity) in layer.scopes.iter().skip(keep) {
                open.push((id, opacity, std::mem::take(&mut under)));
            }
            for (i, role) in &layer.covers {
                let Some(shape) = self.shapes.get_mut(*i) else { continue };
                let Some(distance) = shape.distance(cx.map, p, work)? else { continue };
                under = match role {
                    Some(role) => under.under(biomes::colour_of(cx, notes, role), biomes::alpha_at(shape.softness, distance)),
                    None => under.under(solid, 1.0),
                };
            }
        }
        let [x, y, z] = close(&mut open, 0, under).rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
        let colour = Colour([x, y, z, plain.0[3]]);
        Ok((colour != plain).then_some(colour))
    }
}

/// What is painted at a point so far: its colour times its alpha, and its alpha, 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
struct Mix {
    rgb: [f64; 3],
    alpha: f64,
}

impl Mix {
    /// This with `over` painted on it at `opacity`.
    fn with(self, over: Mix, opacity: f64) -> Mix {
        let left = 1.0 - over.alpha * opacity;
        let mut rgb = self.rgb;
        for (c, o) in rgb.iter_mut().zip(over.rgb) {
            *c = *c * left + o * opacity;
        }
        Mix { rgb, alpha: self.alpha * left + over.alpha * opacity }
    }

    /// This under `colour` at `opacity`.
    fn under(self, colour: Colour, opacity: f64) -> Mix {
        let [r, g, b, a] = colour.0.map(f64::from);
        let alpha = a / 255.0;
        self.with(Mix { rgb: [r * alpha, g * alpha, b * alpha], alpha }, opacity)
    }
}

/// Closes the translucent nodes of `open` past the first `keep`, each faded as one over what it
/// was opened over.
fn close(open: &mut Vec<(LayerId, f64, Mix)>, keep: usize, mut inner: Mix) -> Mix {
    while open.len() > keep {
        let Some((_, opacity, outer)) = open.pop() else { break };
        inner = outer.with(inner, opacity);
    }
    inner
}

/// The colour of the ground at `p` where the look's ground is `plain`; `None` where nothing
/// colours it (see the [module](self) docs).
pub(super) fn at(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, p: GridPoint, plain: Colour) -> Result<Option<Colour>, DeriveError> {
    let mut ground = listed(cx, notes, work)?;
    let found = ground.at(cx, notes, work, p, plain);
    notes.ground.ground = Some(ground);
    found
}

fn listed(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>) -> Result<Ground, DeriveError> {
    notes.ground.ground.take().map_or_else(|| Ground::of(cx, work), Ok)
}

/// The colour of the ground at `p` where land is shown there and no lake, `plain` where nothing colours it; `None` on water.
pub(super) fn on_land(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, p: GridPoint, plain: Colour) -> Result<Option<Colour>, DeriveError> {
    let mut ground = listed(cx, notes, work)?;
    let land = ground.is_land(cx.map, p, work);
    notes.ground.ground = Some(ground);
    if !land? {
        return Ok(None);
    }
    Ok(Some(at(cx, notes, work, p, plain)?.unwrap_or(plain)))
}

/// `shade`, a look's shaded side of its `plain` ground, as it is on the ground `here`: each channel
/// in the same proportion to its ground's.
pub(super) fn shaded(shade: Colour, plain: Colour, here: Colour) -> Colour {
    let ([r, g, b, a], [pr, pg, pb, _], [hr, hg, hb, _]) = (shade.0, plain.0, here.0);
    let of = |s: u8, p: u8, h: u8| (f64::from(s) * f64::from(h) / f64::from(p.max(1))).round().clamp(0.0, 255.0) as u8;
    Colour([of(r, pr, hr), of(g, pg, hg), of(b, pb, hb), a])
}

/// A shape's edges in rows of one height, each edge in every row it reaches.
#[derive(Debug)]
struct Rows {
    y0: i64,
    height: i64,
    rows: Vec<Vec<[GridPoint; 2]>>,
}

impl Rows {
    /// The rows of biome or land `id`.
    fn of(map: &Map, id: ObjectId, work: &mut Work<'_>) -> Result<Rows, DeriveError> {
        let mut edges: Vec<[GridPoint; 2]> = Vec::new();
        let mut ring = |points: &mut dyn Iterator<Item = GridPoint>, len: usize| -> Result<(), DeriveError> {
            work.spend(steps(len))?;
            let (mut first, mut last) = (None, None);
            for p in points {
                edges.extend(last.map(|a| [a, p]));
                first = first.or(Some(p));
                last = Some(p);
            }
            edges.extend(last.zip(first).map(|(a, b)| [a, b]));
            Ok(())
        };
        match map.object(id).map(|o| o.payload()) {
            Some(Payload::Biome(b)) => b.area.rings().try_for_each(|r| ring(&mut r.points().iter().copied(), r.points().len()))?,
            Some(Payload::Painted { painted, .. }) => {
                for r in painted.outline.rings() {
                    ring(&mut r.chunks().flat_map(|c| c.points().iter().copied()), r.chunks().map(|c| c.points().len()).sum())?;
                }
            }
            _ => {}
        }
        Rows::new(&edges, work)
    }

    fn new(edges: &[[GridPoint; 2]], work: &mut Work<'_>) -> Result<Rows, DeriveError> {
        work.spend(steps(edges.len()))?;
        let spans = edges.iter().map(|[a, b]| (a.y.min(b.y), a.y.max(b.y)));
        let (mut y0, mut y1, mut total) = (i64::MAX, i64::MIN, 0i64);
        for (lo, hi) in spans.clone() {
            (y0, y1, total) = (y0.min(lo), y1.max(hi), total.saturating_add(hi - lo));
        }
        if y0 > y1 {
            return Ok(Rows { y0: 0, height: MIN_ROW, rows: Vec::new() });
        }
        // Rows this high are at most about three to an edge, and hold at most about five times the
        // edges, all together.
        let count = i64::try_from(edges.len()).unwrap_or(i64::MAX).max(1);
        let height = (total.max(y1 - y0) / count.saturating_mul(3)).saturating_add(1).max(MIN_ROW);
        let many = usize::try_from((y1 - y0) / height + 1).unwrap_or(1);
        work.spend(steps(many))?;
        let mut rows: Vec<Vec<[GridPoint; 2]>> = Vec::new();
        rows.resize_with(many, Vec::new);
        for (edge, (lo, hi)) in edges.iter().zip(spans) {
            let (from, to) = ((lo - y0) / height, (hi - y0) / height);
            work.spend(steps(usize::try_from(to - from + 1).unwrap_or(usize::MAX)))?;
            let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else { continue };
            rows.iter_mut().take(to + 1).skip(from).for_each(|r| r.push(*edge));
        }
        Ok(Rows { y0, height, rows })
    }

    /// How far outside the shape `p` is, in quanta: 0 inside or on its edge; `None` at `within`
    /// or further.
    fn distance(&self, p: GridPoint, within: i64, work: &mut Work<'_>) -> Result<Option<f64>, DeriveError> {
        let row = |y: i64| (y - self.y0).div_euclid(self.height);
        if let Some(here) = usize::try_from(row(p.y)).ok().and_then(|r| self.rows.get(r)) {
            work.spend(steps(here.len()))?;
            let mut winding = 0i64;
            for &[a, b] in here {
                let side = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x);
                if a.y <= p.y && b.y > p.y && side > 0 {
                    winding += 1;
                } else if b.y <= p.y && a.y > p.y && side < 0 {
                    winding -= 1;
                }
            }
            if winding != 0 {
                return Ok(Some(0.0));
            }
        }
        let mut best: Option<f64> = None;
        let (from, to) = (row(p.y - within).max(0), row(p.y + within));
        for r in from..=to {
            let Some(edges) = usize::try_from(r).ok().and_then(|r| self.rows.get(r)) else { break };
            work.spend(steps(edges.len()).saturating_add(1))?;
            for &[a, b] in edges {
                let d = to_edge(p, a, b);
                if best.is_none_or(|best| d < best) {
                    best = Some(d);
                }
            }
        }
        Ok(best.filter(|&d| d == 0.0 || d < within as f64))
    }
}

/// The distance from `p` to the edge `a`–`b`.
fn to_edge(p: GridPoint, a: GridPoint, b: GridPoint) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (vx, vy) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { ((vx * dx + vy * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (vx - dx * t, vy - dy * t);
    (x * x + y * y).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Budget, CancelToken, NoProgress};

    #[test]
    fn far_apart_edges_are_put_in_few_rows_and_found_there() {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let far = 1i64 << 30;
        let square = |y: i64| {
            let p = [GridPoint::new(0, y), GridPoint::new(8, y), GridPoint::new(8, y + 8), GridPoint::new(0, y + 8)];
            [[p[0], p[1]], [p[1], p[2]], [p[2], p[3]], [p[3], p[0]]]
        };
        let edges = [square(-far), square(far)].concat();
        let rows = Rows::new(&edges, &mut work).unwrap();
        assert!(rows.rows.len() <= 4 * edges.len(), "{} rows", rows.rows.len());
        assert_eq!(rows.distance(GridPoint::new(4, far + 4), 0, &mut work).unwrap(), Some(0.0));
        assert_eq!(rows.distance(GridPoint::new(4, 12 - far), 100, &mut work).unwrap(), Some(4.0));
        assert_eq!(rows.distance(GridPoint::new(4, 0), 100, &mut work).unwrap(), None);
    }
}
