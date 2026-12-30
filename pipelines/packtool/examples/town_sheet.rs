//! Pictures of one small market town for a person to judge: the same streets, square and river
//! with rows of houses at three densities, from the edge of a town to its centre, and the same town inside a wall,
//! as it is first made and after a street and then a step of the wall have moved, what changed drawn lighter. Then the
//! same streets with nothing placed along them but a church in its yard, a hall and a round building, and the ground inside the wall
//! filled by two quarters at three densities, and after a street has moved. As SVG
//! (with a PNG made from it by any converter).
//!
//! `cargo run --release -p fantasymapcraft-packtool --example town_sheet -- <folder>`

use std::collections::BTreeSet;
use std::fmt::Write as _;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_city::{
    BackKey, BackStyle, Block, CityBudget, GateStyle, House, HouseKey, HouseKind, Line, PartKey, Quarter, Rederived, Row, RowStyle, Side, Standing, Step,
    StepKey, Street, TowerStyle, Town, TreeStyle, Wall, Yards, blocks, fill, rederive, rewall, rows,
};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, disc};
use fantasymapcraft_lines::{LinesBudget, route_spans};

type Error = Box<dyn std::error::Error>;

fn grid(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * 1024.0) as i64, (y * 1024.0) as i64)
}

fn shape(points: &[[f64; 2]]) -> Result<MultiPolygon, Error> {
    let ring = Ring::new(points.iter().map(|p| grid(p[0], p[1])), &Limits::default())?;
    Ok(MultiPolygon::new([Polygon::new(ring, [])]))
}

/// A kind of house `w` along the street and `d` deep.
fn kind(id: u32, w: f64, d: f64, weight: u32) -> HouseKind {
    HouseKind { id, footprint: GridRect::new(grid(-w / 2.0, -d / 2.0), grid(w / 2.0, d / 2.0)), weight }
}

/// A street through `points`, smooth, its steps numbered from `first`.
fn street(n: u64, first: u32, width: f64, points: &[[f64; 2]]) -> Result<Street, Error> {
    let steps: Vec<Step> = points.iter().zip(first..).map(|(p, key)| Step { key: StepKey(key), at: grid(p[0], p[1]) }).collect();
    let at: Vec<GridPoint> = steps.iter().map(|s| s.at).collect();
    let line = Line::Curved(route_spans(&at, true, &Limits::default(), &LinesBudget::default())?);
    Ok(Street { id: ObjectId::from_raw(n).ok_or("an id is not 0")?, width: Mu(width), line, steps })
}

/// A map unit here is about 9.8 m, as a City map draws its houses.
const UNITS_PER_METRE: f64 = 1.0 / 9.8;

/// The town: a high street that opens on a market square, a road to the bridge, back lanes.
fn town(density: f64, stagger: f64, yards: f64) -> Result<Town, Error> {
    let streets = vec![
        street(1, 0, 2.6, &[[0.0, 31.0], [11.0, 28.5], [22.0, 28.0], [31.5, 26.0], [44.0, 26.5], [56.0, 30.0], [70.0, 31.0]])?,
        street(2, 100, 2.2, &[[27.0, -2.0], [29.5, 8.0], [30.0, 17.0], [31.5, 26.0], [31.0, 35.5], [34.0, 45.0], [35.5, 60.0]])?,
        // Round the square's other sides.
        street(3, 200, 1.8, &[[31.0, 35.5], [38.0, 36.5], [45.0, 36.0], [44.0, 26.5]])?,
        // The back lanes.
        street(4, 300, 1.2, &[[5.0, 30.0], [8.5, 19.0], [17.0, 13.5], [30.0, 17.0], [42.0, 13.0], [53.0, 16.5], [56.0, 30.0]])?,
        street(5, 400, 1.1, &[[22.0, 28.0], [20.0, 20.5], [17.0, 13.5], [15.0, 4.0]])?,
        street(6, 500, 1.2, &[[11.0, 28.5], [13.5, 37.0], [22.0, 41.0], [34.0, 45.0]])?,
        street(7, 600, 1.1, &[[45.0, 36.0], [52.0, 39.5], [56.0, 30.0]])?,
        street(8, 700, 1.0, &[[42.0, 13.0], [43.0, 20.0], [44.0, 26.5]])?,
        street(9, 800, 1.0, &[[22.0, 28.0], [23.5, 34.5], [22.0, 41.0]])?,
    ];
    let mut rows = Vec::new();
    for s in &streets {
        // The high street and the square are lined with burghers' houses, the lanes with smaller ones.
        let style = usize::from(s.width.0 < 1.5);
        rows.extend([Side::Left, Side::Right].map(|side| Row { street: s.id, side, between: None, style }));
    }
    let style = |kinds: &[(f64, f64, u32)], widest: f64, density: f64, seed: u64| RowStyle {
        kinds: kinds.iter().zip(1..).map(|(&(w, d, weight), id)| kind(id, w, d, weight)).collect(),
        set_back: Mu(0.1),
        stagger: Mu(stagger),
        yards: Yards::of(yards, UNITS_PER_METRE),
        gap: [Mu(0.02), Mu(widest)],
        density,
        variety: 1.0,
        seed: Seed(seed),
    };
    let burgher = [(0.9, 1.3, 4), (1.0, 1.6, 6), (1.2, 1.9, 8), (1.4, 1.1, 3), (1.5, 2.2, 5), (1.9, 1.3, 3), (2.6, 1.4, 2), (0.7, 0.8, 1)];
    let lane = [(0.7, 1.0, 5), (0.7, 0.6, 2), (0.9, 1.3, 8), (1.0, 1.5, 7), (1.1, 0.9, 5), (1.4, 1.1, 5), (1.2, 1.8, 3), (1.9, 1.2, 2)];
    let river = river(&[[0.0, 47.0], [14.0, 49.0], [26.0, 53.5], [40.0, 51.0], [54.0, 47.5], [70.0, 49.0]], 2.2)?;
    let square = shape(&[[31.5, 26.0], [44.0, 26.5], [45.0, 36.0], [38.0, 36.5], [31.0, 35.5]])?;
    // Placed by hand: a church in its yard on the high street and a hall on the square.
    let church = shape(&[[14.3, 23.4], [17.0, 23.2], [17.0, 22.2], [18.4, 22.1], [18.5, 25.6], [17.1, 25.7], [17.1, 24.7], [14.4, 24.9]])?;
    let hall = shape(&[[38.2, 37.5], [41.8, 37.35], [41.9, 39.9], [38.3, 40.05]])?;
    Ok(Town { streets, rows, styles: vec![style(&burgher, 0.5, density, 11), style(&lane, 1.1, density, 12)], obstacles: vec![river, square, church, hall] })
}

/// A band `half` wide to each side of a smooth line.
fn river(points: &[[f64; 2]], half: f64) -> Result<MultiPolygon, Error> {
    let s = street(99, 0, 1.0, points)?;
    let Line::Curved(spans) = &s.line else { return Ok(MultiPolygon::empty()) };
    let side = |k: f64| spans.iter().flatten().map(move |p| [p.x as f64 / 1024.0, p.y as f64 / 1024.0 + k]).collect::<Vec<_>>();
    shape(&[side(half), side(-half).into_iter().rev().collect()].concat())
}

const SCALE: f64 = 18.0;

fn path(points: &[GridPoint], close: bool) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        let _ = write!(d, "{}{:.2} {:.2}", if i == 0 { 'M' } else { 'L' }, p.x as f64 / 1024.0 * SCALE, p.y as f64 / 1024.0 * SCALE);
    }
    if close {
        d.push('Z');
    }
    d
}

/// The wall's steps: a ring that the river, the high street and two others pass through.
fn wall_ring() -> [[f64; 2]; 11] {
    [[2.0, 24.0], [7.0, 12.0], [18.0, 7.0], [40.0, 7.5], [56.0, 11.0], [62.0, 22.0], [62.5, 38.0], [52.0, 55.0], [22.0, 56.5], [5.0, 50.0], [2.0, 38.0]]
}

fn wall() -> Wall {
    let ring = wall_ring();
    let square = |id, w, d| kind(id, w, d, 1).footprint;
    Wall {
        steps: ring.iter().zip(0..).map(|(p, key)| Step { key: StepKey(key), at: grid(p[0], p[1]) }).collect(),
        closed: true,
        width: Mu(0.7),
        towers: TowerStyle { kind: 1, footprint: square(1, 1.5, 1.5), spacing: Mu(7.0) },
        gates: GateStyle { kind: 2, footprint: square(2, 2.6, 1.7), opening: Mu(1.5) },
    }
}

/// A house, tower or gate, as it is stored and as it was worked out.
type Built<K = HouseKey> = (Standing<K>, House<K>);

/// A town inside its wall: what stands, and the ids of what an edit has just changed.
#[derive(Default)]
struct Walled {
    houses: Vec<Built>,
    parts: Vec<Built<PartKey>>,
    yards: Vec<(HouseKey, Ring)>,
    body: Vec<Ring>,
    changed: BTreeSet<ObjectId>,
}

/// Carries out a plan on what stands.
fn carry_out<K: Copy>(
    was: Vec<Built<K>>,
    plan: Rederived<K>,
    footprint: impl Fn(&House<K>) -> Option<GridRect>,
    next: &mut u64,
    changed: &mut BTreeSet<ObjectId>,
) -> Result<Vec<Built<K>>, Error> {
    let mut out: Vec<_> = was.into_iter().filter(|(s, _)| plan.keep.contains(&s.id)).collect();
    let created = plan.create.into_iter().map(|h| {
        *next += 1;
        (ObjectId::from_raw(*next), h)
    });
    for (id, h) in plan.update.into_iter().map(|(id, h)| (Some(id), h)).chain(created) {
        let (id, footprint) = (id.ok_or("an id is not 0")?, footprint(&h).ok_or("an unknown kind")?);
        changed.insert(id);
        out.push((Standing { id, key: h.key, kind: h.kind, footprint, xform: h.xform, by_hand: PlacementOverrides::default() }, h));
    }
    Ok(out)
}

fn rebuild(town: &Town, wall: &Wall, was: Walled, next: &mut u64) -> Result<Walled, Error> {
    let (limits, budget) = (Limits::default(), CityBudget::default());
    let mut changed = BTreeSet::new();
    let water = town.obstacles.get(..1).unwrap_or_default();
    let standing: Vec<_> = was.parts.iter().map(|p| p.0).collect();
    let plan = rewall(wall, &town.streets, water, &standing, &limits, &budget)?;
    let of = |h: &House<PartKey>| Some(if h.kind == wall.gates.kind { wall.gates.footprint } else { wall.towers.footprint });
    let parts = carry_out(was.parts, plan.parts, of, next, &mut changed)?;
    let mut town = town.clone();
    town.obstacles.extend(plan.ground);
    let standing: Vec<_> = was.houses.iter().map(|p| p.0).collect();
    let mut houses = rederive(&town, &standing, &limits, &budget)?;
    let yards = std::mem::take(&mut houses.yards);
    let of = |h: &House| {
        let style = town.rows.iter().find(|r| town.streets.iter().any(|s| s.id == r.street && s.steps.iter().any(|s| s.key == h.key.step)))?.style;
        town.styles.get(style)?.kinds.iter().find(|k| k.id == h.kind).map(|k| k.footprint)
    };
    let houses = carry_out(was.houses, houses, of, next, &mut changed)?;
    Ok(Walled { houses, parts, yards, body: plan.body.into_iter().map(|b| b.1).collect(), changed })
}

/// What a picture of quarters adds: the blocks' ground, the back buildings, and the landmarks with their colours.
struct Inside {
    blocks: Vec<Block>,
    backs: Vec<Built<BackKey>>,
    landmarks: Vec<(MultiPolygon, &'static str)>,
}

/// Each quarter's kinds of house are numbered from a multiple of this, and have roofs of their own.
const ROOFS: u32 = 20;

/// The sides of streets, a wall's ground and the quarters inside it, with a church, a hall and a round building placed by hand.
struct Filling {
    town: Town,
    wall: Wall,
    quarters: Vec<Quarter>,
    landmarks: Vec<(MultiPolygon, &'static str)>,
}

fn filling(density: f64, full: f64, stagger: f64, yards: f64) -> Result<Filling, Error> {
    let mut town = town(density, stagger, yards)?;
    town.rows.clear();
    town.obstacles.truncate(2);
    let churchyard = shape(&[[12.6, 23.2], [13.2, 20.6], [15.8, 19.3], [19.2, 20.6], [19.7, 24.2], [19.5, 27.0], [13.0, 27.3]])?;
    let church = shape(&[[14.3, 23.4], [17.0, 23.2], [17.0, 22.2], [18.4, 22.1], [18.5, 25.6], [17.1, 25.7], [17.1, 24.7], [14.4, 24.9]])?;
    let hall = shape(&[[38.2, 37.5], [41.8, 37.35], [41.9, 39.9], [38.3, 40.05]])?;
    let round = MultiPolygon::new([Polygon::new(disc(grid(46.3, 20.6), Mu(1.7), Mu(0.02), 64, &Limits::default())?, [])]);
    town.obstacles.extend([churchyard.clone(), hall.clone(), round.clone()]);
    let drawn = |kinds: &[(f64, f64, u32)], first: u32| kinds.iter().zip(first..).map(|(&(w, d, weight), id)| kind(id, w, d, weight)).collect::<Vec<_>>();
    let backs = |kinds: &[(f64, f64, u32)], full: f64| BackStyle { kinds: drawn(kinds, 100), yard: [Mu(0.1), Mu(0.9)], full };
    let sheds = [(0.5, 0.6, 2), (0.5, 1.1, 4), (0.6, 1.7, 5), (0.8, 0.7, 2), (0.8, 1.6, 3), (1.1, 0.8, 2), (1.5, 0.9, 2)];
    // The middle of the town, about the square and the high street, and the lanes about it up to the wall.
    let centre = shape(&[[10.0, 29.0], [21.0, 21.5], [29.5, 17.0], [43.0, 18.0], [51.0, 24.5], [56.0, 30.0], [45.0, 41.0], [34.0, 45.0], [22.5, 35.0]])?;
    // Large houses in their gardens by the east wall; small ones close together everywhere else.
    let gardens = shape(&[[43.5, 0.0], [70.0, 0.0], [70.0, 46.0], [53.0, 46.0], [52.5, 38.0], [56.0, 30.0], [51.0, 24.5], [43.5, 18.5]])?;
    let town_ground = shape(&wall_ring())?;
    let lane = town.styles[1].clone();
    let mut centre_houses = town.styles[0].clone();
    centre_houses.kinds.iter_mut().for_each(|k| k.id += ROOFS);
    let large = RowStyle {
        kinds: drawn(&[(2.0, 1.4, 5), (2.4, 1.5, 4), (1.7, 2.2, 3), (3.0, 1.6, 1)], 1 + 2 * ROOFS),
        gap: [Mu(0.3), Mu(2.2)],
        yards: Yards::of(0.8, UNITS_PER_METRE),
        density: density.min(0.9),
        ..lane.clone()
    };
    let small = [(0.6, 0.8, 5), (0.7, 1.0, 8), (0.6, 1.2, 6), (0.9, 0.8, 4), (1.2, 0.8, 2)];
    let tight = RowStyle { kinds: drawn(&small, 1), gap: [Mu(0.01), Mu(0.4)], yards: Yards::NONE, stagger: Mu(stagger / 2.0), ..lane };
    town.styles = vec![centre_houses, tight, large];
    let quarter = |id: u64, area: MultiPolygon, style: usize| -> Result<Quarter, Error> {
        Ok(Quarter { id: ObjectId::from_raw(id).ok_or("an id is not 0")?, area, style, backs: backs(&sheds, full), trees: TreeStyle::default() })
    };
    let quarters = vec![quarter(900, centre, 0)?, quarter(901, gardens, 2)?, quarter(902, town_ground, 1)?];
    Ok(Filling { town, wall: wall(), quarters, landmarks: vec![(churchyard, "#c9d0a0"), (church, "#7d7f86"), (hall, "#7d7f86"), (round, "#7d7f86")] })
}

/// [`rebuild`] for a town its quarters fill.
fn refill(f: &Filling, was: Walled, backs: Vec<Built<BackKey>>, next: &mut u64) -> Result<(Walled, Inside), Error> {
    let (limits, budget) = (Limits::default(), CityBudget::default());
    let mut changed = BTreeSet::new();
    let standing: Vec<_> = was.parts.iter().map(|p| p.0).collect();
    let plan = rewall(&f.wall, &f.town.streets, f.town.obstacles.get(..1).unwrap_or_default(), &standing, &limits, &budget)?;
    let of = |h: &House<PartKey>| Some(if h.kind == f.wall.gates.kind { f.wall.gates.footprint } else { f.wall.towers.footprint });
    let parts = carry_out(was.parts, plan.parts, of, next, &mut changed)?;
    let mut town = f.town.clone();
    town.obstacles.extend(plan.ground);
    let (houses, sheds): (Vec<_>, Vec<_>) = (was.houses.iter().map(|p| p.0).collect(), backs.iter().map(|p| p.0).collect());
    let mut filled = fill(&town, &f.quarters, &houses, &sheds, &[], &limits, &budget)?;
    let yards = std::mem::take(&mut filled.houses.yards);
    // The same kind has the same size in both styles only by its drawing: the footprint says which.
    let of = |h: &House| house_kind(&town, h);
    let houses = carry_out(was.houses, filled.houses, of, next, &mut changed)?;
    let of = |h: &House<BackKey>| f.quarters.iter().flat_map(|q| &q.backs.kinds).find(|k| k.id == h.kind).map(|k| k.footprint);
    let backs = carry_out(backs, filled.backs, of, next, &mut changed)?;
    let walled = Walled { houses, parts, yards, body: plan.body.into_iter().map(|b| b.1).collect(), changed };
    let blocks = blocks(&town, &limits, &budget)?;
    Ok((walled, Inside { blocks, backs, landmarks: f.landmarks.clone() }))
}

/// The drawing of a house by its kind and its size on the map: the two styles number their kinds alike.
fn house_kind(town: &Town, h: &House) -> Option<GridRect> {
    let size = |r: GridRect| ((r.max().x - r.min().x) as f64, (r.max().y - r.min().y) as f64);
    let [a, b, c, _] = *h.footprint.points() else { return None };
    let far = |p: GridPoint, q: GridPoint| ((p.x - q.x) as f64).hypot((p.y - q.y) as f64);
    let k = f64::from(h.xform.scale) / 65536.0;
    let (s, t) = (far(a, b) / k, far(b, c) / k);
    let off = |r: GridRect| {
        let (w, d) = size(r);
        ((w - s).abs() + (d - t).abs()).min((w - t).abs() + (d - s).abs())
    };
    let kinds = town.styles.iter().flat_map(|s| &s.kinds).filter(|k| k.id == h.kind).map(|k| k.footprint);
    kinds.min_by(|a, b| off(*a).total_cmp(&off(*b)))
}

/// Trees on what is left open in the blocks, in front yards too.
fn trees(out: &mut String, inside: &Inside, houses: &[House], yards: &[(HouseKey, Ring)]) {
    let f = |p: GridPoint| [p.x as f64 / 1024.0, p.y as f64 / 1024.0];
    // How far a point lies inside a ring, or outside it, less than 0.
    let depth = |p: [f64; 2], r: &Ring| {
        let (mut far, mut odd) = (f64::INFINITY, false);
        for (a, b) in r.edges().map(|(a, b)| (f(a), f(b))) {
            let d = [b[0] - a[0], b[1] - a[1]];
            let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            far = far.min((p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t));
            odd ^= (a[1] <= p[1]) != (b[1] <= p[1]) && p[0] < a[0] + d[0] * (p[1] - a[1]) / d[1];
        }
        if odd { far } else { -far }
    };
    let built: Vec<&Ring> = houses.iter().map(|h| &h.footprint).chain(inside.backs.iter().map(|b| &b.1.footprint)).collect();
    let built: Vec<&Ring> = built.into_iter().chain(inside.landmarks.iter().skip(1).flat_map(|l| l.0.rings())).collect();
    let mut word = 7u64;
    let mut draw = || {
        word = word.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (word >> 40) as f64 / (1u64 << 24) as f64
    };
    for (i, j) in (0..70).flat_map(|i| (0..58).map(move |j| (f64::from(i), f64::from(j)))) {
        let (p, r, stands) = ([i + draw(), j + draw()], 0.22 + 0.26 * draw(), draw() < 0.55);
        let open = inside.blocks.iter().any(|b| depth(p, &b.ground) > r) && built.iter().all(|b| depth(p, b) < -r * 0.8);
        let edge = yards.iter().any(|y| depth(p, &y.1).abs() < 0.1);
        if stands && open && !edge {
            let [x, y] = p.map(|v| v * SCALE);
            let _ = write!(
                out,
                "<circle cx='{x:.1}' cy='{y:.1}' r='{:.1}' fill='#6f8a4e' stroke='#3f5230' stroke-width='0.9'/><circle cx='{:.1}' cy='{:.1}' r='{:.1}' fill='#8aa562'/>",
                r * SCALE,
                x - r * 4.0,
                y - r * 4.0,
                r * SCALE * 0.5
            );
        }
    }
}

fn draw(town: &Town, houses: &[House], yards: &[(HouseKey, Ring)], walled: Option<&Walled>, inside: Option<&Inside>) -> String {
    let (w, h) = (70.0 * SCALE, 58.0 * SCALE);
    let mut out =
        format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'><rect width='{w}' height='{h}' fill='#dfd5b4'/>");
    // The river under the streets (so they bridge it), the square and the landmarks over them.
    let ground = |out: &mut String, range: std::ops::Range<usize>| {
        for (o, (fill, edge)) in town
            .obstacles
            .iter()
            .zip([("#8fb0b8", "#8a7a58"), ("#eee3c8", "none"), ("#7d7f86", "#4a3328"), ("#7d7f86", "#4a3328")])
            .take(range.end)
            .skip(range.start)
        {
            for r in o.rings() {
                let _ = write!(out, "<path d='{}' fill='{fill}' stroke='{edge}' stroke-width='1.2'/>", path(r.points(), true));
            }
        }
    };
    for b in inside.iter().flat_map(|i| &i.blocks) {
        let _ = write!(out, "<path d='{}' fill='#cfd0a0'/>", path(b.ground.points(), true));
    }
    ground(&mut out, 0..1);
    for (grow, colour) in [(0.12, "#8a7a58"), (0.0, "#eee3c8")] {
        for s in &town.streets {
            let Line::Curved(spans) = &s.line else { continue };
            let line: Vec<GridPoint> = spans.iter().flatten().copied().collect();
            let width = (s.width.0 + grow) * SCALE;
            let _ = write!(
                out,
                "<path d='{}' fill='none' stroke='{colour}' stroke-width='{width:.2}' stroke-linecap='round' stroke-linejoin='round'/>",
                path(&line, false)
            );
        }
    }
    ground(&mut out, 1..if inside.is_some() { 2 } else { 4 });
    for (shape, fill) in inside.iter().flat_map(|i| &i.landmarks) {
        for r in shape.rings() {
            let _ = write!(out, "<path d='{}' fill='{fill}' stroke='#4a3328' stroke-width='1.2'/>", path(r.points(), true));
        }
    }
    for (_, yard) in yards {
        let _ = write!(out, "<path d='{}' fill='#c3d3a0' stroke='#8fa06a' stroke-width='0.8'/>", path(yard.points(), true));
    }
    let changed = |id: &ObjectId| walled.is_some_and(|w| w.changed.contains(id));
    let of_houses = houses.iter().map(|h| {
        // A roof colour by the house's key, so it keeps its own at every density.
        let pick = u64::from(h.key.step.0 * 977 + h.key.ordinal * 31 + h.key.slot().cell[1].unsigned_abs() * 7).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
        let roofs = match h.kind / ROOFS {
            0 if inside.is_some() => ["#a58a5c", "#96794d", "#b0976a", "#8d7350", "#9f8358"],
            2 => ["#6f7f92", "#66758a", "#7b8a9a", "#5f6e80", "#75808a"],
            _ => ["#b5634a", "#a9573f", "#bd7052", "#9c5a48", "#8d6a50"],
        };
        let roof = roofs[(pick % 5) as usize];
        let new = walled.is_some_and(|w| w.houses.iter().any(|(s, o)| o == h && changed(&s.id)));
        (&h.footprint, if new { "#f2c14e" } else { roof })
    });
    let of_backs = inside.iter().flat_map(|i| &i.backs).map(|(s, h)| (&h.footprint, if changed(&s.id) { "#f2c14e" } else { "#75624c" }));
    for (footprint, roof) in of_houses.chain(of_backs) {
        let p = footprint.points();
        let _ = write!(out, "<path d='{}' fill='{roof}' stroke='#4a3328' stroke-width='1'/>", path(p, true));
        // The ridge runs along the longer side, the half away from the light darker.
        if let [a, b, c, d] = *p {
            let mid = |p: GridPoint, q: GridPoint| GridPoint::new((p.x + q.x) / 2, (p.y + q.y) / 2);
            let far = |p: GridPoint, q: GridPoint| (p.x - q.x).pow(2) + (p.y - q.y).pow(2);
            let [a, b, c, d] = if far(a, b) >= far(b, c) { [a, b, c, d] } else { [b, c, d, a] };
            let (r0, r1) = (mid(a, d), mid(b, c));
            let dark = if a.x + a.y + b.x + b.y > c.x + c.y + d.x + d.y { [a, b, r1, r0] } else { [d, c, r1, r0] };
            let _ = write!(
                out,
                "<path d='{}' fill='#2a1a14' fill-opacity='0.22'/><path d='{}' stroke='#4a3328' stroke-width='0.8'/>",
                path(&dark, true),
                path(&[r0, r1], false)
            );
        }
    }
    if let Some(i) = inside {
        trees(&mut out, i, houses, yards);
    }
    if let Some(w) = walled {
        for r in &w.body {
            let _ = write!(out, "<path d='{}' fill='#9a9488' stroke='#3f3a34' stroke-width='1'/>", path(r.points(), true));
        }
        for (s, h) in &w.parts {
            let fill = match (w.changed.contains(&s.id), h.key) {
                (true, _) => "#f2c14e",
                (false, PartKey::Gate { .. }) => "#c9b48a",
                _ => "#7f796e",
            };
            let _ = write!(out, "<path d='{}' fill='{fill}' stroke='#2f2a25' stroke-width='1.4'/>", path(h.footprint.points(), true));
        }
    }
    out.push_str("</svg>\n");
    out
}

fn main() -> Result<(), Error> {
    let Some(folder) = std::env::args().nth(1) else { return Err("give the folder to write to".into()) };
    for (name, density, stagger, yards) in [("sparse", 0.35, 0.3, Yards::EDGE), ("middling", 0.7, 0.2, 0.2), ("dense", 1.0, 0.12, Yards::CENTRE)] {
        let town = town(density, stagger, yards)?;
        let r = rows(&town, &Limits::default(), &CityBudget::default())?;
        let file = format!("{folder}/town-{name}.svg");
        std::fs::write(&file, draw(&town, &r.houses, &r.yards, None, None))?;
        println!(
            "{file}: {} houses on {} lots, {} with a yard, {} empty by density, {} with no room",
            r.houses.len(),
            r.lots,
            r.yards.len(),
            r.thinned,
            r.blocked
        );
    }
    let (mut town, mut wall, mut next) = (town(0.85, 0.15, 0.15)?, wall(), 0);
    let mut now = rebuild(&town, &wall, Walled::default(), &mut next)?;
    now.changed.clear();
    for edit in ["walled-town", "walled-street-moved", "walled-step-moved"] {
        match edit {
            // The way out to the north goes through the wall farther west.
            "walled-street-moved" => {
                town.streets[1] = street(2, 100, 2.2, &[[20.0, -2.0], [24.0, 7.0], [29.0, 17.0], [31.5, 26.0], [31.0, 35.5], [34.0, 45.0], [35.5, 60.0]])?
            }
            "walled-step-moved" => wall.steps[5].at = grid(66.0, 21.0),
            _ => {}
        }
        if edit != "walled-town" {
            now = rebuild(&town, &wall, now, &mut next)?;
        }
        let houses: Vec<House> = now.houses.iter().map(|h| h.1.clone()).collect();
        let file = format!("{folder}/{edit}.svg");
        std::fs::write(&file, draw(&town, &houses, &now.yards, Some(&now), None))?;
        let gates = now.parts.iter().filter(|p| matches!(p.1.key, PartKey::Gate { .. })).count();
        let (parts, changed) = (now.parts.len(), |id: &ObjectId| now.changed.contains(id));
        let (walls, rest) = (now.parts.iter().filter(|p| changed(&p.0.id)).count(), now.houses.iter().filter(|h| changed(&h.0.id)).count());
        println!("{file}: {gates} gates, {} towers, {walls} of them changed; {} houses, {rest} of them changed", parts - gates, houses.len());
    }
    let mut next = 0;
    for (name, density, full, stagger, yards) in
        [("sparse", 0.5, 0.2, 0.3, 0.35), ("middling", 0.8, 0.5, 0.2, 0.2), ("dense", 1.0, 0.95, 0.12, 0.1), ("street-moved", 0.8, 0.5, 0.2, 0.2)]
    {
        let mut f = filling(density, full, stagger, yards)?;
        let (mut now, mut inside) = refill(&f, Walled::default(), Vec::new(), &mut next)?;
        now.changed.clear();
        if name == "street-moved" {
            // The lane north of the high street bends farther west.
            f.town.streets[4] = street(5, 400, 1.1, &[[22.0, 28.0], [22.6, 20.0], [17.0, 13.5], [15.0, 4.0]])?;
            (now, inside) = refill(&f, now, inside.backs, &mut next)?;
        }
        let houses: Vec<House> = now.houses.iter().map(|h| h.1.clone()).collect();
        let file = format!("{folder}/quarter-{name}.svg");
        std::fs::write(&file, draw(&f.town, &houses, &now.yards, Some(&now), Some(&inside)))?;
        println!("{file}: {} houses, {} back buildings, {} of all that stands changed", houses.len(), inside.backs.len(), now.changed.len());
    }
    Ok(())
}
