//! What a drawing shows on the page, in numbers: every line, area, symbol and letter that meets it, each clip with it, as far as it
//! meets the page and no farther. Two drawings that show the same are the same picture at any zoom, whatever lies outside.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{ObjectId, Quanta};
use fantasymapcraft_derive::{Defs, DeriveError, DisplayList, Item, Opacity, Paint, PathStyle, Pattern, RolePaints, SymbolDef, SymbolRef, Work, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

/// One thing drawn, as far as it meets the page.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    /// An area or a line: its edges that come near the page, and whether it covers the page's corner.
    Shape {
        style: PathStyle,
        paint: Painted,
        near: [u8; 32],
    },
    Symbol {
        def: SymbolDef,
        xform: Xform,
        paints: Arc<RolePaints>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Painted {
    Solid([u8; 4]),
    Pattern(Arc<Pattern>),
}

/// It, with the groups it is drawn in from the outermost on: their opacity, and their clip as it lies on the page.
#[derive(Clone, Debug, PartialEq)]
struct Leaf {
    seen: Seen,
    groups: Vec<(Opacity, Option<[u8; 32]>)>,
}

/// What a list draws on the page, bottom first, by object; `None` for what is no object's alone.
pub(super) struct Page {
    leaves: Vec<(Option<ObjectId>, Leaf)>,
    /// What it takes, in bytes.
    bytes: u64,
}

/// An edge's ends, in [`parts`] of a quantum, the lesser first.
type Edge = ([i64; 2], [i64; 2]);

impl Page {
    /// What `list` draws on `page`, charged to `work`: a step for each thing and each edge looked at, and what it keeps.
    pub(super) fn of(list: &DisplayList, page: GridRect, work: &mut Work<'_>) -> Result<Page, DeriveError> {
        let mut reader = Reader { defs: list.defs(), page, clips: BTreeMap::new(), leaves: Vec::new(), bytes: 0, work };
        reader.items(list.items(), None, &mut Vec::new())?;
        Ok(Page { leaves: reader.leaves, bytes: reader.bytes })
    }

    /// The leaf at the `k`th of the places `of`.
    fn leaf(&self, of: Option<&Vec<usize>>, k: usize) -> Option<&Leaf> {
        self.leaves.get(*of?.get(k)?).map(|l| &l.1)
    }

    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The objects it draws something of.
    pub(super) fn objects(&self) -> BTreeSet<ObjectId> {
        self.leaves.iter().filter_map(|l| l.0).collect()
    }

    /// The objects drawn otherwise in `other`, and whether what is no object's alone is; or the order they are drawn in.
    pub(super) fn differs(&self, other: &Page, work: &mut Work<'_>) -> Result<(BTreeSet<ObjectId>, bool), DeriveError> {
        type Places = BTreeMap<Option<ObjectId>, Vec<usize>>;
        let both = (self.leaves.len() as u64).saturating_add(other.leaves.len() as u64);
        work.spend(both)?;
        if self.leaves == other.leaves {
            return Ok((BTreeSet::new(), false));
        }
        // A place for each leaf, and at most a list for each.
        work.has_room_for(both.saturating_mul((size_of::<usize>() * 2 + size_of::<(Option<ObjectId>, Vec<usize>)>() * 2) as u64))?;
        let of = |p: &Page| {
            let mut by: Places = BTreeMap::new();
            for (i, (id, _)) in p.leaves.iter().enumerate() {
                by.entry(*id).or_default().push(i);
            }
            by
        };
        let (a, b) = (of(self), of(other));
        let mut changed: Vec<Option<ObjectId>> = Vec::new();
        for id in a.keys().chain(b.keys().filter(|id| !a.contains_key(id))) {
            work.spend(1)?;
            let count = |by: &Places| by.get(id).map_or(0, Vec::len);
            if count(&a) != count(&b) || (0..count(&a)).any(|k| self.leaf(a.get(id), k) != other.leaf(b.get(id), k)) {
                changed.push(*id);
            }
        }
        let whole = changed.is_empty() || changed.contains(&None);
        Ok((changed.into_iter().flatten().collect(), whole))
    }
}

struct Reader<'a, 'w, 'x> {
    defs: &'a Defs,
    page: GridRect,
    /// Each clip on the page, worked out once: `None` where it leaves nothing of the page.
    clips: BTreeMap<usize, Option<[u8; 32]>>,
    leaves: Vec<(Option<ObjectId>, Leaf)>,
    bytes: u64,
    work: &'w mut Work<'x>,
}

impl Reader<'_, '_, '_> {
    fn keep(&mut self, bytes: usize) -> Result<(), DeriveError> {
        self.bytes = self.bytes.saturating_add(bytes as u64);
        self.work.hold(Some(bytes as u64))
    }

    fn items(&mut self, items: &[Item], object: Option<ObjectId>, groups: &mut Vec<(Opacity, Option<[u8; 32]>)>) -> Result<(), DeriveError> {
        let page = self.page;
        for item in items {
            self.work.spend(1)?;
            let seen = match item {
                Item::Group { object: own, opacity, clip, items, .. } => {
                    let clip = match clip {
                        None => None,
                        Some(c) => {
                            let Some(region) = self.defs.clip(*c) else { continue };
                            let key = Arc::as_ptr(region).addr();
                            let at = match self.clips.get(&key) {
                                Some(at) => *at,
                                None => {
                                    self.keep(size_of::<(usize, Option<[u8; 32]>)>() * 2)?;
                                    let at = self.on_page(region, 0)?;
                                    self.clips.insert(key, at);
                                    at
                                }
                            };
                            let Some(at) = at else { continue };
                            Some(at)
                        }
                    };
                    groups.push((*opacity, clip));
                    let read = self.items(items, own.or(object), groups);
                    groups.pop();
                    read?;
                    continue;
                }
                Item::Path { geom, style, paint } => {
                    // A corner of a line may reach farther out than half its width.
                    let reach = match style {
                        PathStyle::Stroke { width: Quanta(w) } => w.saturating_mul(4),
                        PathStyle::Fill => 0,
                        PathStyle::Hairline => 1024,
                    };
                    let paint = match paint {
                        Paint::Solid(c) => Painted::Solid(c.0),
                        Paint::Pattern(p) => match self.defs.pattern(*p) {
                            Some(p) => Painted::Pattern(Arc::clone(p)),
                            None => continue,
                        },
                    };
                    self.on_page(geom, reach)?.map(|near| Seen::Shape { style: *style, paint, near })
                }
                Item::Glyphs { run } => {
                    self.on_page(run.ink(), 0)?.map(|near| Seen::Shape { style: PathStyle::Fill, paint: Painted::Solid(run.colour().0), near })
                }
                Item::Instance { symbol, xform, paints } => self.defs.symbol(*symbol).and_then(|def| {
                    let far = def.size();
                    let at = [[0, 0], [far.x, 0], [far.x, far.y], [0, far.y]].map(|[x, y]| {
                        let [x, y] = xform.apply(x as f64, y as f64);
                        GridPoint::new(x.round() as i64, y.round() as i64)
                    });
                    let meets = GridRect::bounding(at).is_some_and(|b| b.intersects(&page));
                    meets.then(|| Seen::Symbol { def: def.clone(), xform: *xform, paints: Arc::clone(paints) })
                }),
            };
            if let Some(seen) = seen {
                self.keep(size_of::<(Option<ObjectId>, Leaf)>() * 2 + size_of_val(groups.as_slice()))?;
                self.leaves.push((object, Leaf { seen, groups: groups.clone() }));
            }
        }
        Ok(())
    }

    /// `region` as far as it meets the page grown by `reach`: its edges there, whatever ring they are of and wherever that begins, and
    /// whether it covers the page's corner. `None` where it draws nothing there. Charged a step for each edge.
    fn on_page(&mut self, region: &MultiPolygon, reach: i64) -> Result<Option<[u8; 32]>, DeriveError> {
        let (near, parts) = (near_to(self.page, reach), parts(self.page));
        let corner = near.min();
        let (mut edges, mut inside) = (Vec::new(), false);
        for ring in region.rings() {
            self.work.spend(ring.points().len() as u64)?;
            // Beside what is kept, doubled as a list grows.
            self.work.has_room_for(((edges.len() + ring.points().len()) as u64).saturating_mul(2 * size_of::<Edge>() as u64))?;
            for (a, b) in ring.edges() {
                if meets(a, b, near) {
                    edges.push(as_seen(a, b, near, parts));
                }
                if (a.y > corner.y) != (b.y > corner.y) {
                    let side = i128::from(b.x - a.x) * i128::from(corner.y - a.y) - i128::from(corner.x - a.x) * i128::from(b.y - a.y);
                    inside ^= (side > 0) == (b.y > a.y);
                }
            }
        }
        if edges.is_empty() && !inside {
            return Ok(None);
        }
        edges.sort_unstable();
        let mut h = Hasher::new();
        h.update(&[u8::from(inside)]);
        for (a, b) in edges {
            for v in [a[0], a[1], b[0], b[1]] {
                h.update(&v.to_le_bytes());
            }
        }
        Ok(Some(h.finalize()))
    }
}

/// The most pixels an export has across its longer side.
const MOST_PIXELS: f64 = 16_384.0;
/// The parts of one of those pixels that two lines have to lie nearer to each other than, to be one. A line's far corner may be rounded to
/// the grid elsewhere, and it then lies otherwise on the page by so little that no picture has it.
const PARTS_OF_PIXEL: f64 = 256.0;

/// The parts of a quantum that is on `page`: 64 at least, more on a page so small that the largest export has pixels of less than a few
/// quanta.
fn parts(page: GridRect) -> f64 {
    let side = (page.max().x - page.min().x).max(page.max().y - page.min().y).max(1);
    (MOST_PIXELS * PARTS_OF_PIXEL / side as f64).max(64.0)
}

/// The objects of which `list` draws something past `page`, what follows from them (ripples, shadows) aside. What a clip leaves of one is
/// told by its box. Charged a step for each thing and each corner looked at, a symbol's once.
pub(super) fn past(list: &DisplayList, page: GridRect, work: &mut Work<'_>) -> Result<BTreeSet<ObjectId>, DeriveError> {
    let mut walk = Walk { defs: list.defs(), near: near_to(page, 0), symbols: BTreeMap::new(), past: BTreeSet::new(), work };
    walk.items(list.items(), None, None)?;
    Ok(walk.past)
}

struct Walk<'a, 'w, 'x> {
    defs: &'a Defs,
    /// The page: what lies on its edge itself, rounded, is not past it.
    near: GridRect,
    /// The box round what each symbol draws, in its own units.
    symbols: BTreeMap<usize, GridRect>,
    past: BTreeSet<ObjectId>,
    work: &'w mut Work<'x>,
}

impl Walk<'_, '_, '_> {
    fn bounds(&mut self, region: &MultiPolygon) -> Result<Option<GridRect>, DeriveError> {
        self.work.spend(region.rings().map(|r| r.points().len() as u64).sum())?;
        Ok(region.bounds())
    }

    fn items(&mut self, items: &[Item], object: Option<ObjectId>, clip: Option<GridRect>) -> Result<(), DeriveError> {
        for item in items {
            self.work.spend(1)?;
            let drawn = match item {
                Item::Group { consequence: true, .. } => continue,
                Item::Group { object: own, clip: by, items, .. } => {
                    let by = match by.and_then(|c| self.defs.clip(c)) {
                        None => clip,
                        Some(region) => match (self.bounds(region)?, clip) {
                            (Some(b), None) => Some(b),
                            (Some(b), Some(c)) if b.intersects(&c) => Some(both(b, c)),
                            _ => continue,
                        },
                    };
                    self.items(items, own.or(object), by)?;
                    continue;
                }
                Item::Path { geom, style, .. } => {
                    let half = if let PathStyle::Stroke { width: Quanta(w) } = style { w / 2 } else { 0 };
                    let by = |p: GridPoint, d: i64| GridPoint::new(p.x.saturating_add(d), p.y.saturating_add(d));
                    self.bounds(geom)?.map(|b| GridRect::new(by(b.min(), -half), by(b.max(), half)))
                }
                Item::Glyphs { run } => self.bounds(run.ink())?,
                Item::Instance { symbol, xform, .. } => match self.symbol(*symbol)? {
                    Some(part) => {
                        let (lo, hi) = (part.min(), part.max());
                        GridRect::bounding([[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]].map(|[x, y]| {
                            let [x, y] = xform.apply(x as f64, y as f64);
                            GridPoint::new(x.round() as i64, y.round() as i64)
                        }))
                    }
                    None => None,
                },
            };
            let left = drawn.and_then(|b| match clip {
                Some(c) => b.intersects(&c).then(|| both(b, c)),
                None => Some(b),
            });
            if let (Some(b), Some(id)) = (left, object)
                && !(self.near.contains(b.min()) && self.near.contains(b.max()))
            {
                self.past.insert(id);
            }
        }
        Ok(())
    }

    /// The box round what `symbol` draws, worked out and charged once.
    fn symbol(&mut self, symbol: SymbolRef) -> Result<Option<GridRect>, DeriveError> {
        if let Some(found) = self.symbols.get(&symbol.index()) {
            return Ok(Some(*found));
        }
        let made = match self.defs.symbol(symbol) {
            Some(SymbolDef::Art(s)) => {
                let points = s.parts().iter().map(|p| match &p.geometry {
                    fantasymapcraft_pack::Geometry::Fill(region) => region.rings().map(|r| r.points().len()).sum(),
                    fantasymapcraft_pack::Geometry::Line(line) => line.points().len(),
                });
                self.work.spend(points.sum::<usize>() as u64)?;
                crate::symbol_list::drawn_box(s)
            }
            Some(SymbolDef::Placeholder(p)) => GridRect::new(GridPoint::new(0, 0), p.size()),
            None => return Ok(None),
        };
        self.work.hold(Some(size_of::<(usize, GridRect)>() as u64 * 2))?;
        self.symbols.insert(symbol.index(), made);
        Ok(Some(made))
    }
}

/// What two boxes that meet share.
fn both(a: GridRect, b: GridRect) -> GridRect {
    GridRect::new(GridPoint::new(a.min().x.max(b.min().x), a.min().y.max(b.min().y)), GridPoint::new(a.max().x.min(b.max().x), a.max().y.min(b.max().y)))
}

/// `page` grown by `reach`, and a little for what is rounded.
fn near_to(page: GridRect, reach: i64) -> GridRect {
    let (lo, hi, by) = (page.min(), page.max(), reach + 2);
    GridRect::new(GridPoint::new(lo.x - by, lo.y - by), GridPoint::new(hi.x + by, hi.y + by))
}

/// The edge `a → b` as far as it goes in `near`, its ends in `parts` of a quantum.
fn as_seen(a: GridPoint, b: GridPoint, near: GridRect, parts: f64) -> Edge {
    let (from, to) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
    let [t0, t1] = within(from, to, near).unwrap_or([0.0, 1.0]);
    let at = |t: f64| [0, 1].map(|i| ((from[i] + (to[i] - from[i]) * t) * parts).round() as i64);
    let (a, b) = (at(t0), at(t1));
    if a <= b { (a, b) } else { (b, a) }
}

/// The part of the segment `a → b` in `r`, from 0 to 1 along it.
fn within(a: [f64; 2], b: [f64; 2], r: GridRect) -> Option<[f64; 2]> {
    let (lo, hi) = ([r.min().x as f64, r.min().y as f64], [r.max().x as f64, r.max().y as f64]);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for i in 0..2 {
        let d = b[i] - a[i];
        if d == 0.0 {
            if a[i] < lo[i] || a[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (from, to) = ((lo[i] - a[i]) / d, (hi[i] - a[i]) / d);
        t0 = t0.max(from.min(to));
        t1 = t1.min(from.max(to));
    }
    (t0 <= t1).then_some([t0, t1])
}

/// Whether the segment `a → b` meets `r`.
pub(super) fn meets(a: GridPoint, b: GridPoint, r: GridRect) -> bool {
    let (lo, hi) = (r.min(), r.max());
    if a.x.max(b.x) < lo.x || a.x.min(b.x) > hi.x || a.y.max(b.y) < lo.y || a.y.min(b.y) > hi.y {
        return false;
    }
    // Its box meets the rectangle: it passes by only with all corners on one side.
    let side = |x: i64, y: i64| (i128::from(b.x - a.x) * i128::from(y - a.y) - i128::from(b.y - a.y) * i128::from(x - a.x)).signum();
    let sides = [side(lo.x, lo.y), side(hi.x, lo.y), side(hi.x, hi.y), side(lo.x, hi.y)];
    !(sides.iter().all(|s| *s > 0) || sides.iter().all(|s| *s < 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::QUANTA_PER_MU;

    /// However small the page, two lines taken for one lie no more than a 256th of a pixel apart in the largest export.
    #[test]
    fn lines_taken_for_one_are_one_in_the_largest_export() {
        for side in [2, 16, 100, 1024, 4096, 60_000] {
            let half = side * QUANTA_PER_MU / 2;
            let page = GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half));
            let pixel = (side * QUANTA_PER_MU) as f64 / MOST_PIXELS;
            let a = GridPoint::new(0, 0);
            let seen = |y: i64| as_seen(a, GridPoint::new(half * 65_536, y), near_to(page, 0), parts(page));
            // How far apart two lines from the middle are at the page's edge, by how far apart their far ends are.
            let far = (1..).map(|k| 1i64 << k).find(|&y| seen(y) != seen(0)).unwrap();
            // The farthest still taken for one, and the measure itself.
            assert!(far as f64 / 2.0 / 65_536.0 <= pixel / PARTS_OF_PIXEL, "{side}: {far}");
            assert!(1.0 / parts(page) <= pixel / 256.0, "{side}");
        }
    }
}
