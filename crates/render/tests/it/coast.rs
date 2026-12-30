//! A look's coast treatment in an export (R5 CO1b, D187): drawn through the real list builder by
//! the CPU reference and the SVG writer, on the water side of the coast only, and nowhere else.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_derive::pack::{Look, PackLimits, read_look};
use fantasymapcraft_derive::{Budget, CancelToken, DisplayList, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list, coast_treatment};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Line, LineEnd, LineShape, LineSide, Map, MapKind, MapMeta, ObjectContent, Payload, RiverPreset};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::write_svg;

use super::golden::lines::{land, poly};
use super::{at, render_in};

/// A World look with land and water but no water line, so the water's ink is drawn only by the
/// coast treatment.
const PLAIN: &str = r##"
id = "coast"
name = "Coast"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"
"##;

/// [`PLAIN`]'s land style's coast table: three ripples.
const RIPPLES: &str = r##"
[styles."world.land".coast]
smoothing = 0.5
ripples = { count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 } }
"##;

/// [`PLAIN`]'s land style's coast table with every part: shallows, hatching and ripples.
const EVERY_PART: &str = r##"
[styles."world.land".coast]
smoothing = 0.5
shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = "#a8d3d6" }
hatching = { near = 2.5, far = 6.0, spacing = 1.0, jitter = 0.5, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } }
ripples = { count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 } }
"##;

/// The island's half side, in map units, and the half side of the area drawn.
const HALF: f64 = 20.0;
const VIEW: i64 = 64;
/// Pixels across the area drawn: four a map unit.
const SIDE: u32 = 512;

fn look(text: &str) -> Look {
    read_look(text.as_bytes(), &PackLimits::default()).unwrap()
}

/// A square island in the middle of a World map.
fn map() -> Map {
    island(&mut Bookkeeping::default())
}

/// [`map`], its ids from `bk`.
fn island(bk: &mut Bookkeeping) -> Map {
    let half = 1024 << 8;
    let meta = MapMeta {
        id: MapId::from_bytes([0x41; 16]),
        kind: MapKind::World,
        title: "Coast".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: Seed(11),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, bk).unwrap();
    let island = land(bk, poly(&[(-HALF, -HALF), (HALF, -HALF), (HALF, HALF), (-HALF, HALF)]));
    map.with_new_object(CoreKind::WorldLand, None, island, bk).unwrap().0
}

fn view() -> GridRect {
    GridRect::new(GridPoint::new(-VIEW << 10, -VIEW << 10), GridPoint::new(VIEW << 10, VIEW << 10))
}

fn list(map: &Map, look: &Look) -> DisplayList {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let view = View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
    build_display_list(view, look, Lod::FULL, map.meta().extent, &Partition::none(), &mut work).unwrap().list
}

/// The centre of pixel `(x, y)` in map units, and its distance from the island (0 inside it).
fn centre(x: u32, y: u32) -> ((f64, f64), f64) {
    let mu = 2.0 * VIEW as f64 / f64::from(SIDE);
    let (cx, cy) = (-(VIEW as f64) + (f64::from(x) + 0.5) * mu, -(VIEW as f64) + (f64::from(y) + 0.5) * mu);
    let (dx, dy) = ((cx.abs() - HALF).max(0.0), (cy.abs() - HALF).max(0.0));
    ((cx, cy), (dx * dx + dy * dy).sqrt())
}

/// With ripples, an export differs from the same look's without them only on the water side of
/// the coast, within the treatment's reach of it (the outer ripple's distance, its pen and the
/// smoothing): nothing on the land, nothing farther out; and there three lines cross a ray out to
/// sea. The SVG says the same: the treatment's paths are added and nothing is taken away, and
/// read back under their fill rule they fill bands at sea only — nothing inside the island.
#[test]
fn ripples_are_drawn_on_the_water_side_within_their_reach_and_nowhere_else() {
    let map = map();
    let (plain, rippled) = (look(PLAIN), look(&format!("{PLAIN}{RIPPLES}")));
    let style = rippled.styles.values().find_map(|s| s.coast).unwrap();
    let reach = coast_treatment(&style, map.meta().seed).unwrap().reach() as f64 / 1024.0;
    let (before, after) = (list(&map, &plain), list(&map, &rippled));
    let (a, b) = (render_in(&before, view(), SIDE, SIDE), render_in(&after, view(), SIDE, SIDE));
    let px = 2.0 * VIEW as f64 / f64::from(SIDE);
    let mut changed = 0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let ((cx, cy), d) = centre(x, y);
            let same = at(&a, x, y) == at(&b, x, y);
            if cx.abs() < HALF - px && cy.abs() < HALF - px {
                assert!(same, "land changed at ({cx}, {cy})");
            } else if d > reach + px {
                assert!(same, "water {d} map units out changed, past the reach {reach}");
            } else if !same {
                changed += 1;
            }
        }
    }
    assert!(changed > 0, "nothing drawn by the coast");
    // Along a ray east from the middle of the east coast: three separate runs of ink.
    let row = SIDE / 2;
    let runs = (0..SIDE).map(|x| at(&a, x, row) != at(&b, x, row)).collect::<Vec<_>>().windows(2).filter(|w| !w[0] && w[1]).count();
    assert_eq!(runs, 6, "three ripples each side of the island cross the middle row");

    let svg = |dl: &DisplayList| {
        let mut out = super::VecSink(Vec::new());
        write_svg(dl, view(), &mut out, &CancelToken::new(), &NoProgress).unwrap();
        String::from_utf8(out.0).unwrap()
    };
    let (plain_svg, rippled_svg) = (svg(&before), svg(&after));
    let plain_paths = svg_doc(&plain_svg).paths;
    let rippled_paths = svg_doc(&rippled_svg).paths;
    let plain_lines: std::collections::BTreeSet<&str> = plain_paths.iter().map(|p| p.line.as_str()).collect();
    for path in &plain_paths {
        assert!(
            rippled_paths.iter().any(|p| p.line == path.line),
            "a path the plain look draws changed or vanished in the SVG: {}",
            &path.line[..80.min(path.line.len())]
        );
    }
    let added: Vec<&SvgPath> = rippled_paths.iter().filter(|p| !plain_lines.contains(p.line.as_str())).collect();
    assert!(!added.is_empty(), "the SVG draws the ripples");
    for path in &added {
        assert_eq!(path.fill, "#3d6470", "an added path is not in the water ink");
        for &(x, y) in path.rings.iter().flatten() {
            assert!(x.abs() > HALF + 0.5 || y.abs() > HALF + 0.5, "an added path leaves the water side at ({x}, {y})");
            let (dx, dy) = ((x.abs() - HALF).max(0.0), (y.abs() - HALF).max(0.0));
            let d = (dx * dx + dy * dy).sqrt();
            assert!(d <= reach + 1.0, "an added path reaches {d} map units out, past the reach {reach}");
        }
    }
    // The filled region, not just its vertices: the writer emits no fill-rule, so its paths
    // fill by the non-zero rule ([`inside_clip`]). A ripple is a closed band, so dropping its
    // inner ring, or winding it the same way as the outer, would fill the island inside it
    // while every vertex stayed at sea. Sample the fill itself instead.
    let any_filled = |pt: (f64, f64)| added.iter().any(|p| inside_clip(&p.rings, pt));
    // Inside the island nothing is filled: its centre, points across it, and a point a map
    // unit inside each coast.
    let mut island_points = vec![(0.0, 0.0), (HALF - 1.0, 0.0), (-(HALF - 1.0), 0.0), (0.0, HALF - 1.0), (0.0, -(HALF - 1.0))];
    island_points.extend([-15.0, -5.0, 5.0, 15.0].into_iter().flat_map(|gx| [-15.0, -5.0, 5.0, 15.0].map(move |gy| (gx, gy))));
    for pt in island_points {
        assert!(!any_filled(pt), "an added path fills the island at {pt:?}");
    }
    // Along the east ray each added path fills one band between the coast and the reach:
    // nothing inside the island, nothing past the reach.
    let step = 0.05;
    let samples = ((HALF + reach + 2.0) / step) as i64;
    for path in &added {
        let (mut runs, mut was) = (0, false);
        for k in 0..=samples {
            let x = k as f64 * step;
            let hit = inside_clip(&path.rings, (x, 0.0));
            if x < HALF {
                assert!(!hit, "an added path fills the island on the east ray at x={x}");
            } else if x - HALF > reach {
                assert!(!hit, "an added path fills past the reach on the east ray at x={x} (reach {reach})");
            }
            if hit && !was {
                runs += 1;
            }
            was = hit;
        }
        assert_eq!(runs, 1, "an added path fills one band on the east ray");
    }
    // Past the reach in the other directions nothing is filled either.
    for pt in [(HALF + reach + 2.0, 0.0), (-(HALF + reach + 2.0), 0.0), (0.0, HALF + reach + 2.0), (0.0, -(HALF + reach + 2.0))] {
        assert!(!any_filled(pt), "an added path fills past the reach at {pt:?}");
    }
}

/// [`map`] with a straight river from the middle of the island to its mouth half a map unit past
/// the east coast, 3 map units wide there.
fn with_river() -> Map {
    let mut bk = Bookkeeping::default();
    let map = island(&mut bk);
    let p = |x: f64| GridPoint::new((x * 1024.0) as i64, 0);
    let preset = RiverPreset { amplitude_mu: 0.0, wavelength_mu: 12.0, mouth_width_mu: 3.0, taper: 0.4, jaggedness: 0.0, irregularity: 0.0, bank_mu: None };
    let line = Line {
        shape: LineShape::River { preset, mouth: LineSide::Last, recipe_version: 1 },
        steps: vec![p(0.0), p(HALF + 0.5)],
        seed: Seed(5),
        ends: [LineEnd::Free, LineEnd::Coast],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    map.with_new_object(CoreKind::WorldWater, None, ObjectContent::new("River", Payload::Line(line)), &mut bk).unwrap().0
}

/// A river's mouth in an export (D189): across the mouth the picture is the shallows' alone, so
/// no ripple or hatch mark is drawn there while the shallows' tint runs on unbroken; beside the
/// mouth the marks are drawn. The SVG clips the marks (and not the shallows) at the mouth.
#[test]
fn a_mouth_cuts_the_ripples_and_hatching_but_not_the_shallows_in_an_export() {
    let map = with_river();
    let shallows_only = EVERY_PART.lines().filter(|l| !l.starts_with("hatching") && !l.starts_with("ripples")).collect::<Vec<_>>().join("\n");
    let (plain, every, shallows) = (look(PLAIN), look(&format!("{PLAIN}{EVERY_PART}")), look(&format!("{PLAIN}{shallows_only}")));
    let lists = [list(&map, &plain), list(&map, &every), list(&map, &shallows)];
    let [plain_px, every_px, shallows_px] = lists.each_ref().map(|l| render_in(l, view(), SIDE, SIDE));
    let (mut gap, mut beside) = (0, 0);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let ((cx, cy), _) = centre(x, y);
            let sea = cx - HALF;
            if !(0.5..7.0).contains(&sea) {
                continue;
            }
            if cy.abs() < 1.0 {
                assert_eq!(at(&every_px, x, y), at(&shallows_px, x, y), "a mark is drawn across the mouth at ({cx}, {cy})");
                assert_ne!(at(&every_px, x, y), at(&plain_px, x, y), "no shallows across the mouth at ({cx}, {cy})");
                gap += 1;
            } else if (8.0..16.0).contains(&cy.abs()) && at(&every_px, x, y) != at(&shallows_px, x, y) {
                beside += 1;
            }
        }
    }
    assert!(gap > 0 && beside > 0, "{gap} pixels across the mouth, {beside} marked beside it");

    let svg = |dl: &DisplayList| {
        let mut out = super::VecSink(Vec::new());
        write_svg(dl, view(), &mut out, &CancelToken::new(), &NoProgress).unwrap();
        String::from_utf8(out.0).unwrap()
    };
    let shallows_paths = svg_doc(&svg(&lists[2])).paths;
    let every_doc = svg_doc(&svg(&lists[1]));
    let (clips, every_paths) = (every_doc.clips, every_doc.paths);
    let shallows_lines: std::collections::BTreeSet<&str> = shallows_paths.iter().filter(|p| p.fill == "#a8d3d6").map(|p| p.line.as_str()).collect();
    let every_shallows: Vec<&SvgPath> = every_paths.iter().filter(|p| p.fill == "#a8d3d6").collect();
    assert!(!every_shallows.is_empty(), "the shallows are drawn");
    assert_eq!(every_shallows.len(), shallows_lines.len(), "the marks add no shallows path and take none away");
    assert!(every_shallows.iter().all(|p| shallows_lines.contains(p.line.as_str())), "a shallows path changed when the marks were added");
    // The mouth clip, told by what it does: beside the mouth is inside it, across the mouth is not.
    let mouth: Vec<_> = clips.iter().filter(|c| inside_clip(&c.rings, (HALF + 5.0, 10.0)) && !inside_clip(&c.rings, (HALF + 5.0, 0.0))).collect();
    assert_eq!(mouth.len(), 1, "one clip cuts across the mouth and not beside it, of {:?}", clips.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
    let (mouth_id, mouth_rings) = (&mouth[0].id, &mouth[0].rings);
    let ink: Vec<&SvgPath> = every_paths.iter().filter(|p| p.fill == "#3d6470").collect();
    assert!(!ink.is_empty(), "the marks are drawn");
    assert!(ink.iter().all(|p| p.clips.contains(mouth_id)), "every mark is in the group the mouth clip cuts");
    assert!(every_shallows.iter().all(|p| !p.clips.contains(mouth_id)), "no shallows path is in the group the mouth clip cuts");
    let ink_points: Vec<(f64, f64)> = ink.iter().flat_map(|p| p.rings.iter().flatten().copied()).collect();
    assert!(
        ink_points.iter().any(|&(x, y)| x > HALF && y.abs() < 1.5 && !inside_clip(mouth_rings, (x, y))),
        "a mark drawn across the mouth is cut by the clip"
    );
    assert!(
        ink_points.iter().any(|&(x, y)| x > HALF && (8.0..16.0).contains(&y.abs()) && inside_clip(mouth_rings, (x, y))),
        "a mark beside the mouth is kept by the clip"
    );
    assert!(every_shallows.iter().any(|p| inside_clip(&p.rings, (HALF + 3.0, 0.0))), "the shallows run on across the mouth, unclipped");
}

/// One `<path>` of an SVG document, read back: its whole line (to tell a path unchanged from
/// one merely alike in count), its fill, its rings in map units, and the clip ids of the
/// groups enclosing it.
struct SvgPath {
    line: String,
    fill: String,
    rings: Vec<Vec<(f64, f64)>>,
    clips: Vec<String>,
}

/// One `<clipPath>` definition: its id and its rings in map units.
struct SvgClip {
    id: String,
    rings: Vec<Vec<(f64, f64)>>,
}

/// An SVG document read back: its clip definitions by id, and its paths.
pub(crate) struct SvgDoc {
    clips: Vec<SvgClip>,
    paths: Vec<SvgPath>,
}

impl SvgDoc {
    /// The fill of the path seen at `p` (map units): the last drawn there whose clips all hold it.
    pub(crate) fn seen_at(&self, p: (f64, f64)) -> Option<&str> {
        let held = |id: &String| self.clips.iter().any(|c| c.id == *id && inside_clip(&c.rings, p));
        self.paths
            .iter()
            .rev()
            .filter(|path| path.fill != "none")
            .find(|path| inside_clip(&path.rings, p) && path.clips.iter().all(held))
            .map(|path| path.fill.as_str())
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.split(&format!(" {name}=\"")).nth(1)?.split('"').next()
}

/// An SVG document read back: its clip definitions by id, and its paths with the clips of
/// the groups holding them. The writer puts one element on a line, as the parser assumes.
pub(crate) fn svg_doc(doc: &str) -> SvgDoc {
    let (mut clips, mut paths, mut stack) = (Vec::new(), Vec::new(), Vec::<Option<String>>::new());
    for line in doc.lines() {
        if line.starts_with("<clipPath ") {
            if let (Some(id), Some(d)) = (attr(line, "id"), attr(line, "d")) {
                clips.push(SvgClip { id: id.to_owned(), rings: super::svg::points_mu(d) });
            }
        } else if line.starts_with("<g") {
            let clip = attr(line, "clip-path").and_then(|v| v.strip_prefix("url(#")).and_then(|v| v.strip_suffix(')')).map(str::to_owned);
            stack.push(clip);
        } else if line.starts_with("</g>") {
            stack.pop();
        } else if line.starts_with("<path ") {
            paths.push(SvgPath {
                line: line.to_owned(),
                fill: attr(line, "fill").unwrap_or_default().to_owned(),
                rings: super::svg::points_mu(attr(line, "d").unwrap_or_default()),
                clips: stack.iter().filter_map(|c| c.clone()).collect(),
            });
        }
    }
    SvgDoc { clips, paths }
}

/// Whether `p` is inside the region `rings` fill by the non-zero rule.
fn inside_clip(rings: &[Vec<(f64, f64)>], p: (f64, f64)) -> bool {
    let mut winding = 0i32;
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len().max(1)];
            let cross = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
            if a.1 <= p.1 {
                if b.1 > p.1 && cross > 0.0 {
                    winding += 1;
                }
            } else if b.1 <= p.1 && cross < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}
