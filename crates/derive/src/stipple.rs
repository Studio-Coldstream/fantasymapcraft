//! The `stipple` pattern: the tone of a symbol's shaded sides drawn as a pen's dots (D142).
//!
//! **Plain geometry.** A role a palette paints with the pattern [`STIPPLE`] is not a new kind of
//! paint: the symbol's parts of that role become dots ([`stippled`]), in the palette's `ink`
//! ([`dot_colours`]: a palette names a pattern, not the colour it is drawn in). The dots are part of
//! the symbol, so every instance shares them, they turn and scale with it, and every back end and
//! every size of picture draws the same ones.
//!
//! **What is stippled.** A role all of whose parts in the symbol are filled regions of kind
//! `shade`. A body's fill hides what is behind it and a line is a line, so a role with either is not
//! stippled, nor is a symbol past [`MAX_TESTS`] or [`MAX_DOTS`]: the caller draws the role in its
//! print grey ([`crate::pattern_grey`]) and says so.
//!
//! **Where the dots go.** Seeded by the symbol's id and placed by integer arithmetic alone, so they
//! are the same on every target. Parts of one tone lie over one another (a smudge is made of bands),
//! so a point's tone is how many of them cover it, up to the next body drawn over them. Candidates a
//! little off a fine lattice are taken in a seeded order, each kept when no dot is nearer than its
//! tone's [`SPACING`]: even but in no rows, closer together where the tone is deeper. Each dot lies
//! whole inside the first part that holds it, and none of one tone touch (parts with a body drawn
//! between them are two tones, each placed for itself). A part too narrow for a dot has none.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, blake3};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Colour, Geometry, Paint, Palette, PartKind, Role, Symbol, SymbolPart, palette_for};

/// The id palettes name the pattern by.
pub const STIPPLE: &str = "stipple";
/// The most dots a symbol is given.
pub const MAX_DOTS: usize = 1024;
/// The most work placing them may take: candidates times the points of the outlines each is tried
/// against.
pub const MAX_TESTS: i64 = 1 << 22;

// Lengths in quanta of the map, for a symbol placed at its default size.
/// A dot's radius: about the line of the packs' pens.
const RADIUS: i64 = 24;
/// The least distance between a dot and those before it, by how many parts cover it: one, two, and
/// so on, the last for that many or more.
const SPACING: [i64; 6] = [112, 96, 84, 75, 68, 64];
/// The candidates' lattice.
const PITCH: i64 = 28;
/// The smallest radius, in quanta of the symbol's box, a dot still has a shape at.
const LEAST_RADIUS: i64 = 12;

/// A dot's radii are up to 8/7 of its size, and its corners as far again as 13/12.
const _: () = assert!(SPACING[SPACING.len() - 1] * 7 * 12 > 2 * RADIUS * 8 * 13);

/// The roles of `symbol` drawn as dots, each with the dots' colour, when its parts are painted from
/// `colours` where it paints the role, else from `symbols` (`pack::palette_for`). Empty for a symbol
/// past [`MAX_TESTS`]. Cheap: no dot is placed.
pub fn dot_colours(symbol: &Symbol, colours: Option<&Palette>, symbols: Option<&Palette>) -> Vec<(Role, Colour)> {
    let mut dots = Vec::new();
    for &role in symbol.mode().roles() {
        let Some((palette, _)) = palette_for(role, colours, symbols) else { continue };
        let Some(Paint::Pattern(id)) = palette.paint(role) else { continue };
        let (Some(Paint::Colour(ink)), STIPPLE) = (palette.paint(Role::Ink), id.as_str()) else { continue };
        let mut parts = symbol.parts().iter().filter(|p| p.role == role).peekable();
        if parts.peek().is_some() && parts.all(|p| p.kind == PartKind::Shade && matches!(p.geometry, Geometry::Fill(_))) {
            dots.push((role, *ink));
        }
    }
    let roles: BTreeSet<Role> = dots.iter().map(|&(r, _)| r).collect();
    if !roles.is_empty() && tests(symbol, &roles).is_none() {
        dots.clear();
    }
    dots
}

/// What placing the dots of `roles` may take (see [`MAX_TESTS`]): `None` past it, or when a dot
/// would be too small for the box's grid.
pub(crate) fn tests(symbol: &Symbol, roles: &BTreeSet<Role>) -> Option<u64> {
    let pen = Pen::of(symbol)?;
    let mut total = 0i64;
    for region in symbol.parts().iter().filter(|p| roles.contains(&p.role)).filter_map(region) {
        for polygon in region.polygons() {
            let (lo, hi) = pen.cells(polygon);
            let cells = (hi.x - lo.x + 1).saturating_mul(hi.y - lo.y + 1);
            let points = polygon.rings().map(|r| i64::try_from(r.points().len()).unwrap_or(i64::MAX)).fold(0, i64::saturating_add);
            total = total.saturating_add(cells.saturating_mul(points));
        }
    }
    u64::try_from(total).ok().filter(|_| total <= MAX_TESTS)
}

/// `symbol` with its parts of `roles` (as [`dot_colours`] gives them) made of dots, under its own
/// id; every other part is as it was. `None` past a bound, or when nothing would be left of it.
pub fn stippled(symbol: &Symbol, roles: &BTreeSet<Role>) -> Option<Symbol> {
    tests(symbol, roles)?;
    let pen = Pen::of(symbol)?;
    let mut dots: BTreeMap<usize, Vec<Polygon>> = BTreeMap::new();
    let mut placed = 0usize;
    let mut tone: BTreeMap<(i64, i64), (usize, Option<usize>)> = BTreeMap::new();
    for (k, part) in symbol.parts().iter().enumerate() {
        if let (true, Some(region)) = (roles.contains(&part.role), region(part)) {
            pen.cover(region, k, &mut tone);
        } else if part.kind == PartKind::Fill {
            pen.dot(&std::mem::take(&mut tone), &mut dots, &mut placed)?;
        }
    }
    pen.dot(&tone, &mut dots, &mut placed)?;
    let parts = symbol.parts().iter().enumerate().filter_map(|(k, part)| {
        if !roles.contains(&part.role) {
            return Some(part.clone());
        }
        let geometry = Geometry::Fill(MultiPolygon::new(dots.remove(&k)?));
        Some(SymbolPart { role: part.role, kind: part.kind, geometry })
    });
    Symbol::new(symbol.info().clone(), symbol.size(), symbol.anchor(), symbol.footprint().clone(), parts.collect()).ok()
}

fn region(part: &SymbolPart) -> Option<&MultiPolygon> {
    match &part.geometry {
        Geometry::Fill(region) => Some(region),
        Geometry::Line(_) => None,
    }
}

/// The pen that dots one symbol: its lengths in quanta of the symbol's box, and its seed.
struct Pen {
    radius: i64,
    spacing: [i64; SPACING.len()],
    pitch: i64,
    seed: u64,
}

impl Pen {
    fn of(symbol: &Symbol) -> Option<Pen> {
        let of = |v: i64| v.saturating_mul(symbol.size().x) / symbol.info().default_size.max(1);
        let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive stipple v1");
        h.update(symbol.id().as_str().as_bytes());
        let mut word = [0u8; 8];
        word.copy_from_slice(h.finalize().get(..8)?);
        let pen = Pen { radius: of(RADIUS), spacing: SPACING.map(of), pitch: of(PITCH), seed: u64::from_le_bytes(word) };
        (pen.radius >= LEAST_RADIUS).then_some(pen)
    }

    /// Number `salt` of lattice cell `(i, j)`.
    fn number(&self, (i, j): (i64, i64), salt: u64) -> u64 {
        mix(mix(mix(self.seed ^ salt) ^ i as u64) ^ j as u64)
    }

    /// `v` more or less, by up to its `part`th, by the cell's number `salt`.
    fn about(&self, v: i64, part: i64, cell: (i64, i64), salt: u64) -> i64 {
        let most = v / part;
        v - most + (self.number(cell, salt) % (2 * most.unsigned_abs() + 1)) as i64
    }

    /// The candidate of a cell.
    fn at(&self, cell: (i64, i64)) -> GridPoint {
        let on = |i: i64, salt: u64| i * self.pitch + (self.number(cell, salt) % self.pitch.unsigned_abs()) as i64;
        GridPoint::new(on(cell.0, 1), on(cell.1, 2))
    }

    /// The dot's radii across and down.
    fn radii(&self, cell: (i64, i64)) -> (i64, i64) {
        (self.about(self.radius, 7, cell, 3), self.about(self.radius, 7, cell, 4))
    }

    /// The first and last cells whose candidates may lie in `polygon`.
    fn cells(&self, polygon: &Polygon) -> (GridPoint, GridPoint) {
        let b = polygon.outer().bounds();
        let cell = |p: GridPoint| GridPoint::new(p.x.div_euclid(self.pitch), p.y.div_euclid(self.pitch));
        (cell(b.min()), cell(b.max()))
    }

    /// Counts part `k` in the tone of each candidate it covers, and makes it the home of those whose
    /// dot it is the first to hold.
    fn cover(&self, region: &MultiPolygon, k: usize, tone: &mut BTreeMap<(i64, i64), (usize, Option<usize>)>) {
        let mut near = Vec::new();
        for polygon in region.polygons() {
            let (lo, hi) = self.cells(polygon);
            for j in lo.y..=hi.y {
                // Only the edges level with a dot of this row say whether it is inside, and clear.
                let (top, bottom) = (j * self.pitch - 2 * self.radius, (j + 1) * self.pitch + 2 * self.radius);
                near.clear();
                near.extend(polygon.rings().flat_map(Ring::edges).filter(|(a, b)| a.y.max(b.y) >= top && a.y.min(b.y) <= bottom));
                for i in lo.x..=hi.x {
                    let at = self.at((i, j));
                    if !covers(&near, at) {
                        continue;
                    }
                    let (n, home) = tone.entry((i, j)).or_default();
                    *n += 1;
                    let (rx, ry) = self.radii((i, j));
                    if home.is_none() && clear(&near, at, rx.max(ry) * 13 / 12 + 1) {
                        *home = Some(k);
                    }
                }
            }
        }
    }

    /// Places the dots of one tone in the parts that hold them; `None` past [`MAX_DOTS`].
    fn dot(&self, tone: &BTreeMap<(i64, i64), (usize, Option<usize>)>, dots: &mut BTreeMap<usize, Vec<Polygon>>, placed: &mut usize) -> Option<()> {
        let mut order: Vec<_> = tone.iter().filter_map(|(&cell, &(n, home))| Some((self.number(cell, 5), cell, n, home?))).collect();
        order.sort_unstable();
        let widest = self.spacing[0].max(1);
        // The dots placed, by squares as wide as the widest spacing: only a square's neighbours
        // can hold a dot too near.
        let mut near: BTreeMap<(i64, i64), Vec<GridPoint>> = BTreeMap::new();
        for (_, cell, n, home) in order {
            let at = self.at(cell);
            let spacing = self.spacing.get(n.saturating_sub(1)).or(self.spacing.last()).copied()?;
            let (x, y) = (at.x.div_euclid(widest), at.y.div_euclid(widest));
            let apart = |p: &GridPoint| squared(p.x - at.x, p.y - at.y) >= squared(spacing, 0);
            if !(y - 1..=y + 1).all(|y| (x - 1..=x + 1).all(|x| near.get(&(x, y)).is_none_or(|all| all.iter().all(apart)))) {
                continue;
            }
            *placed += 1;
            if *placed > MAX_DOTS {
                return None;
            }
            near.entry((x, y)).or_default().push(at);
            dots.entry(home).or_default().push(octagon(at, self.radii(cell))?);
        }
        Some(())
    }
}

/// A dot: eight points round `at`, `rx` across and `ry` down to its flat sides.
fn octagon(at: GridPoint, (rx, ry): (i64, i64)) -> Option<Polygon> {
    let (sx, sy) = (rx * 5 / 12, ry * 5 / 12);
    let points = [(rx, sy), (sx, ry), (-sx, ry), (-rx, sy), (-rx, -sy), (-sx, -ry), (sx, -ry), (rx, -sy)];
    let ring = Ring::new(points.map(|(x, y)| GridPoint::new(at.x + x, at.y + y)), &Limits::default()).ok()?;
    Some(Polygon::new(ring, []))
}

/// SplitMix64's finaliser.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn squared(x: i64, y: i64) -> i128 {
    i128::from(x) * i128::from(x) + i128::from(y) * i128::from(y)
}

/// Twice the area of the triangle `a`, `b`, `p`, signed.
fn cross(a: GridPoint, b: GridPoint, p: GridPoint) -> i128 {
    i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(p.x - a.x) * i128::from(b.y - a.y)
}

/// Whether rings wind round `p`, by those of their `edges` level with it.
fn covers(edges: &[(GridPoint, GridPoint)], p: GridPoint) -> bool {
    let mut winding = 0i64;
    for &(a, b) in edges {
        if a.y <= p.y && b.y > p.y && cross(a, b, p) > 0 {
            winding += 1;
        } else if a.y > p.y && b.y <= p.y && cross(a, b, p) < 0 {
            winding -= 1;
        }
    }
    winding != 0
}

/// Whether every one of `edges` is at least `reach` from `p`.
fn clear(edges: &[(GridPoint, GridPoint)], p: GridPoint, reach: i64) -> bool {
    let reach = squared(reach, 0);
    edges.iter().all(|&(a, b)| {
        let length = squared(b.x - a.x, b.y - a.y);
        let along = i128::from(p.x - a.x) * i128::from(b.x - a.x) + i128::from(p.y - a.y) * i128::from(b.y - a.y);
        if along <= 0 {
            squared(p.x - a.x, p.y - a.y) >= reach
        } else if along >= length {
            squared(p.x - b.x, p.y - b.y) >= reach
        } else {
            let off = cross(a, b, p);
            off * off >= reach * length
        }
    })
}
