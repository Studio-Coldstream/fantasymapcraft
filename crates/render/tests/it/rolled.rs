//! The rolled sheet's view (D239 RP2b, RP2c): a flat mesh draws its picture exactly, the nearer face
//! hides the one behind whatever their order, a face turned over shows the back without the map, a
//! face towards the sun is lighter and one away darker, a raised face shadows the table and the
//! sheet away from the sun and hides the sky beside it, and bad sizes, windows and a cancel are
//! refused.

use fantasymapcraft_derive::{CancelToken, InOrder, Pixels, RenderError};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::rolled::{self, Over, Picture, Rolled, Surface, Zone, draw_over, front_area, over_area, projected_bounds};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> GridRect {
    GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1))
}

/// All of the sheet has left the table: the faces are all there is of it.
const ALL: [Zone; 1] = [Zone { origin: [-1e300, 0.0], outward: [1.0, 0.0] }];

fn draw(surface: &Surface, front: &Picture, back: [u8; 3], area: GridRect, width: u32, height: u32, cancel: &CancelToken) -> Result<Pixels, RenderError> {
    rolled::draw(Rolled { surface, zones: &ALL, back, flat: None }, front, area, width, height, cancel)
}

/// A picture of `w` × `h` pixels whose every pixel differs from its neighbours.
fn pattern(w: u32, h: u32) -> Pixels {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend([(x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y) * 5 % 256) as u8, 255]);
        }
    }
    Pixels::new(w, h, rgba).unwrap()
}

/// One colour.
fn plain(w: u32, h: u32, c: [u8; 4]) -> Pixels {
    Pixels::new(w, h, c.repeat((w * h) as usize)).unwrap()
}

/// A flat grid mesh over `area`, `n` cells a side, every vertex at height `z` with normal `normal`.
/// Positions, flat places, normals and triangles.
type Mesh = (Vec<[f64; 3]>, Vec<[f64; 2]>, Vec<[f64; 3]>, Vec<[u32; 3]>);

fn grid(area: GridRect, n: usize, z: f64, normal: [f64; 3]) -> Mesh {
    let (x0, y0) = (area.min().x as f64, area.min().y as f64);
    let (dx, dy) = ((area.max().x - area.min().x) as f64 / n as f64, (area.max().y - area.min().y) as f64 / n as f64);
    let (mut pos, mut flat, mut normals, mut tris) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for j in 0..=n {
        for i in 0..=n {
            let p = [x0 + i as f64 * dx, y0 + j as f64 * dy];
            pos.push([p[0], p[1], z]);
            flat.push(p);
            normals.push(normal);
        }
    }
    let id = |i: usize, j: usize| (j * (n + 1) + i) as u32;
    for j in 0..n {
        for i in 0..n {
            tris.push([id(i, j), id(i, j + 1), id(i + 1, j + 1)]);
            tris.push([id(i, j), id(i + 1, j + 1), id(i + 1, j)]);
        }
    }
    (pos, flat, normals, tris)
}

#[test]
fn a_flat_mesh_facing_up_draws_its_picture_exactly() {
    let area = rect(0, 0, 64_000, 48_000);
    let picture = pattern(64, 48);
    let (pos, flat, normals, tris) = grid(area, 8, 0.0, [0.0, 0.0, 1.0]);
    let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
    let out = draw(&surface, &Picture { pixels: &picture, area }, [200, 190, 170], area, 64, 48, &CancelToken::new()).unwrap();
    assert_eq!(out.rgba(), picture.rgba(), "flat paper facing up is its picture");
}

#[test]
fn the_nearer_face_hides_the_one_behind_in_either_order() {
    let area = rect(0, 0, 40_000, 40_000);
    // The picture's left half red, its right half blue.
    let mut rgba = Vec::new();
    for _ in 0..40 {
        for x in 0..40 {
            rgba.extend(if x < 20 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
        }
    }
    let picture = Pixels::new(40, 40, rgba).unwrap();
    // Two squares over the same place on screen: the red one raised (and moved so it lands there),
    // the blue one on the table.
    let square = |flat_x: f64, z: f64| {
        let corners = [[0.0, 0.0], [0.0, 20_000.0], [20_000.0, 20_000.0], [20_000.0, 0.0]];
        let pos: Vec<[f64; 3]> = corners.iter().map(|c| [c[0] + 10_000.0 + 0.2 * z, c[1] + 10_000.0 + 0.2 * z, z]).collect();
        let flat: Vec<[f64; 2]> = corners.iter().map(|c| [flat_x + c[0] * 0.5, 10_000.0 + c[1] * 0.5]).collect();
        (pos, flat)
    };
    let (red_pos, red_flat) = square(2_000.0, 5_000.0);
    let (blue_pos, blue_flat) = square(22_000.0, 0.0);
    let up = [[0.0, 0.0, 1.0]; 8];
    let picture = Picture { pixels: &picture, area };
    let drawn = |red_first: bool| {
        let (mut pos, mut flat) = (Vec::new(), Vec::new());
        let order = if red_first { [(&red_pos, &red_flat), (&blue_pos, &blue_flat)] } else { [(&blue_pos, &blue_flat), (&red_pos, &red_flat)] };
        for (p, f) in order {
            pos.extend_from_slice(p);
            flat.extend_from_slice(f);
        }
        let tris = [[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let surface = Surface { positions: &pos, flat: &flat, normals: &up, triangles: &tris, rim: &[] };
        draw(&surface, &picture, [200, 190, 170], area, 40, 40, &CancelToken::new()).unwrap()
    };
    let (a, b) = (drawn(true), drawn(false));
    assert_eq!(a.rgba(), b.rgba(), "the order of the faces does not matter");
    let at = |p: &Pixels, x: usize, y: usize| p.rgba()[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4].to_vec();
    let middle = at(&a, 20, 20);
    assert!(middle[0] > 200 && middle[2] < 50, "the raised red face is in front: {middle:?}");
}

#[test]
fn a_face_turned_over_shows_the_back_and_light_follows_the_normal() {
    let area = rect(0, 0, 32_000, 32_000);
    let grey = plain(32, 32, [128, 128, 128, 255]);
    let picture = Picture { pixels: &grey, area };
    let one = |normal: [f64; 3], mirrored: bool| {
        let (mut pos, flat, normals, tris) = grid(area, 4, 0.0, normal);
        if mirrored {
            for p in &mut pos {
                p[0] = 32_000.0 - p[0];
            }
        }
        let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
        let out = draw(&surface, &picture, [230, 220, 200], area, 32, 32, &CancelToken::new()).unwrap();
        out.rgba()[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4].to_vec()
    };
    let up = one([0.0, 0.0, 1.0], false);
    assert_eq!(up, [128, 128, 128, 255], "flat and up: as the picture");
    // Turned over: the paper's back, not the picture, lit from below as the table bounces light.
    let back = one([0.0, 0.0, 1.0], true);
    assert!(back[0] > back[2] && back[0] != 128, "the back's paper colour, not the map: {back:?}");
    assert!(back[0] < 230, "the back faces the table, darker than the paper in full light: {back:?}");
    // Towards the sun (up and to the top left) lighter, away from it darker.
    let s = (0.5f64).sqrt();
    let towards = one([-0.5 * s, -0.5 * s, s], false);
    let away = one([0.5 * s, 0.5 * s, s], false);
    assert!(towards[0] > 128 && away[0] < 128, "lit {towards:?}, shaded {away:?}");
}

#[test]
fn bad_sizes_and_windows_and_a_cancel_are_refused() {
    let area = rect(0, 0, 10_000, 10_000);
    let picture = plain(10, 10, [10, 20, 30, 255]);
    let (pos, flat, normals, tris) = grid(area, 2, 0.0, [0.0, 0.0, 1.0]);
    let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
    let p = Picture { pixels: &picture, area };
    let go = CancelToken::new();
    assert!(matches!(draw(&surface, &p, [0; 3], area, 0, 10, &go), Err(RenderError::TooLarge { .. })));
    assert!(matches!(draw(&surface, &p, [0; 3], area, 16_385, 10, &go), Err(RenderError::TooLarge { .. })));
    assert!(matches!(draw(&surface, &p, [0; 3], rect(0, 0, 0, 10), 10, 10, &go), Err(RenderError::EmptyArea)));
    let stop = CancelToken::new();
    stop.cancel();
    assert!(matches!(draw(&surface, &p, [0; 3], area, 10, 10, &stop), Err(RenderError::Cancelled)));
    // A face whose index is past the vertices is passed over, not a panic.
    let bad = [[0, 1, 99]];
    let broken = Surface { triangles: &bad, ..surface };
    let none = draw(&broken, &p, [0; 3], area, 10, 10, &go).unwrap();
    assert!(none.rgba().iter().all(|&b| b == 0), "the broken face is not drawn");
    // Nor is a face with a vertex that is not a number, far off or past the coordinates' range.
    for bad in [f64::NAN, f64::INFINITY, 1e200] {
        let mut wild = pos.clone();
        wild[0] = [bad, 0.0, 0.0];
        let tris = [[0u32, 1, 4]];
        let one = Surface { positions: &wild, triangles: &tris, ..surface };
        let none = draw(&one, &p, [0; 3], area, 10, 10, &go).unwrap();
        assert!(none.rgba().iter().all(|&b| b == 0), "a face with a vertex at {bad} is not drawn");
    }
    // A window at the far ends of the grid draws (nothing here) without overflowing.
    assert!(draw(&surface, &p, [0; 3], rect(i64::MIN, i64::MIN, i64::MAX, i64::MAX), 10, 10, &go).is_ok());
    assert_eq!(projected_bounds(&Surface { triangles: &[], ..surface }), None);
}

#[test]
fn a_raised_face_casts_its_shadow_away_from_the_sun_and_hides_the_sky_near_it() {
    let area = rect(0, 0, 40_000, 40_000);
    let grey = plain(40, 40, [128, 128, 128, 255]);
    let picture = Picture { pixels: &grey, area };
    // A square 5000 quanta over the table, facing up, and (with `floor`) the sheet under it all.
    let drawn = |floor: bool| {
        let (mut pos, mut flat, mut normals, mut tris) = grid(rect(15_000, 15_000, 25_000, 25_000), 2, 5_000.0, [0.0, 0.0, 1.0]);
        if floor {
            let (p, f, n, t) = grid(area, 8, 0.0, [0.0, 0.0, 1.0]);
            let base = pos.len() as u32;
            pos.extend(p);
            flat.extend(f);
            normals.extend(n);
            tris.extend(t.iter().map(|t| t.map(|i| i + base)));
        }
        let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
        draw(&surface, &picture, [230, 220, 200], area, 160, 160, &CancelToken::new()).unwrap()
    };
    // The pixel at (`x`, `y`) thousand quanta.
    let at = |p: &Pixels, x: usize, y: usize| {
        let i = (y * 4 * 160 + x * 4) * 4;
        p.rgba()[i..i + 4].to_vec()
    };
    // On the table: the sun is up and to the top left, so the shadow falls down and to the right.
    let table = drawn(false);
    let (shadow, beside, open) = (at(&table, 21, 27), at(&table, 12, 20), at(&table, 10, 10));
    assert_eq!(open, [0, 0, 0, 0], "the open table, far from the square, is left clear");
    assert!(shadow[3] > 0 && shadow[..3] == [0, 0, 0], "the shadow is translucent black: {shadow:?}");
    assert!(beside[3] > 0 && beside[3] < shadow[3], "beside the square on its sunny side only the sky is hidden: {beside:?} against {shadow:?}");
    // On the sheet: darker in the square's shadow than in the open, which is its picture.
    let sheet = drawn(true);
    assert_eq!(at(&sheet, 5, 35), [128, 128, 128, 255], "the open sheet is its picture");
    assert!(at(&sheet, 21, 27)[0] < 100, "the sheet in the square's shadow is darker: {:?}", at(&sheet, 21, 27));
    // The square itself sees the whole sky and the sun: its picture.
    assert_eq!(at(&sheet, 18, 18), [128, 128, 128, 255]);
}

#[test]
fn a_shadow_softens_with_the_height_of_what_casts_it() {
    // A square at two heights over a wide table, moved so that its shadow lands in the same place,
    // the shadow's right edge read along one row, clear of the square on screen: the higher
    // square's edge fades over more pixels (the 4° sun's penumbra widens with the distance) and
    // has no step where the fade begins on the lit side.
    let area = rect(0, 0, 200_000, 200_000);
    let grey = plain(40, 40, [128, 128, 128, 255]);
    let picture = Picture { pixels: &grey, area: rect(0, 0, 40_000, 40_000) };
    let edge = |z: f64| {
        let (dx, dy) = (0.46 * z, 0.72 * z);
        let (mut pos, flat, normals, tris) = grid(rect(40_000, 40_000, 120_000, 120_000), 4, z, [0.0, 0.0, 1.0]);
        for p in &mut pos {
            p[0] -= dx;
            p[1] -= dy;
        }
        let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
        let out = draw(&surface, &picture, [230, 220, 200], area, 800, 800, &CancelToken::new()).unwrap();
        // Row 320 (y = 80 000 quanta), x from 118 000 to 135 000 quanta: the table only.
        let row: Vec<u8> = (472..540).map(|x| out.rgba()[(320 * 800 + x) * 4 + 3]).collect();
        let deep = *row.iter().max().unwrap();
        assert!(deep > 60, "a shadow at height {z}: {row:?}");
        let fade = row.iter().filter(|&&a| a > deep / 10 && a < deep - deep / 10).count();
        let jump = row.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap_or(0);
        (fade, jump, deep)
    };
    let ((low, _, _), (high, jump, deep)) = (edge(4_000.0), edge(60_000.0));
    assert!(high > low + 2, "the higher square's shadow is softer: {high} pixels of fade against {low}");
    assert!(jump < deep / 3, "the soft edge has no step: a jump of {jump} in {deep}");
}

/// The `value` of attribute `name` in the first element of `doc` that starts with `element`.
fn attribute<'a>(doc: &'a str, element: &str, name: &str) -> &'a str {
    let at = doc.find(element).unwrap_or_else(|| panic!("no {element}"));
    let tag = &doc[at..at + doc[at..].find('>').unwrap()];
    let from = tag.find(&format!(" {name}=\"")).unwrap_or_else(|| panic!("{element} has no {name}")) + name.len() + 3;
    &tag[from..from + tag[from..].find('"').unwrap()]
}

/// RFC 4648 base64, padded (the test's own decoder).
fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for quad in text.as_bytes().chunks(4) {
        let n = quad.iter().take_while(|&&c| c != b'=').count();
        let v = quad[..n].iter().fold(0u32, |v, &c| (v << 6) | u32::from(value(c))) << (6 * (4 - n));
        out.extend(&v.to_be_bytes()[1..n]);
    }
    out
}

/// D242: a rolled sheet's SVG is the flat map's document (the same `viewBox` and declared size)
/// holding exactly the rolled PNG as one picture over the whole of it; its PDF, on the flat map's
/// page, shows the same pixels when read back by an independent reader.
#[test]
fn a_rolled_svg_holds_the_rolled_png_and_a_rolled_pdf_shows_it() {
    use super::{LAND, PAPER, VecSink, fill, group, list};
    use fantasymapcraft_derive::{Defs, NoProgress, Target};
    use fantasymapcraft_doc::CoreKind;
    use fantasymapcraft_render::rolled::{Document, Out, write_rolled_document_within, write_rolled_png_within};
    use fantasymapcraft_render::svg::{Size, Unit, write_svg_sized};
    let (w, h) = (96, 64);
    // A map unit a pixel, so the PDF's page is 72 by 48 points.
    let mu = |n: i64| n * 1024;
    let area = rect(0, 0, mu(96), mu(64));
    let land = super::rect(mu(24), mu(12), mu(72), mu(52));
    let dl = list(vec![group(CoreKind::WorldLand, 1.0, None, vec![fill(super::rect(0, 0, mu(96), mu(64)), PAPER), fill(land, LAND)])], Defs::default());
    // Tilted away from the sun: darker than the flat picture, so the view is not the picture.
    let (pos, flat, normals, tris) = grid(area, 4, 0.0, [0.3, 0.4, 0.866]);
    let surface = Surface { positions: &pos, flat: &flat, normals: &normals, triangles: &tris, rim: &[] };
    let rolled = Rolled { surface: &surface, zones: &ALL, back: [200, 190, 170], flat: None };
    let target = Target::raster(area, w, h).unwrap();
    let (go, budget) = (CancelToken::new(), 1 << 30);
    let mut png = VecSink::default();
    write_rolled_png_within(&dl, target, (rolled, &InOrder), &mut png, &go, &NoProgress, budget).unwrap();
    let mut by_threads = VecSink::default();
    let threads = fantasymapcraft_base::parallel::Threads(3);
    write_rolled_png_within(&dl, target, (rolled, &threads), &mut by_threads, &go, &NoProgress, budget).unwrap();
    assert!(by_threads.0 == png.0, "however many threads shade it");
    let (_, _, view) = super::export::decode(&png.0);
    assert_ne!(view.as_slice(), super::render_in(&dl, area, w, h).rgba(), "the view is shaded, not the flat picture");
    for size in [None, Some(Size { width: 150.0, height: 100.0, unit: Unit::Mm })] {
        let mut svg = VecSink::default();
        write_rolled_document_within(&dl, Out { target, document: Document::Svg(size) }, (rolled, &InOrder), &mut svg, &go, &NoProgress, budget).unwrap();
        let svg = String::from_utf8(svg.0).unwrap();
        let mut plain = VecSink::default();
        write_svg_sized(&dl, area, size, &mut plain, &go, &NoProgress).unwrap();
        let plain = String::from_utf8(plain.0).unwrap();
        for name in ["viewBox", "width", "height"] {
            assert_eq!(attribute(&svg, "<svg", name), attribute(&plain, "<svg", name), "{name} as the flat document's");
        }
        let view_box: Vec<&str> = attribute(&svg, "<svg", "viewBox").split(' ').collect();
        let covers: Vec<&str> = ["x", "y", "width", "height"].iter().map(|n| attribute(&svg, "<image", n)).collect();
        assert_eq!(covers, view_box, "the picture covers the whole document");
        assert_eq!(svg.matches("<image").count(), 1);
        assert!(!svg.contains("<path"), "the map is in the picture, not drawn again");
        let href = attribute(&svg, "<image", "xlink:href");
        assert_eq!(unbase64(href.strip_prefix("data:image/png;base64,").unwrap()), png.0, "the picture is the rolled PNG");

        let mut pdf = VecSink::default();
        write_rolled_document_within(
            &dl,
            Out { target, document: Document::Pdf(size, Some("Rolled\0 up")) },
            (rolled, &InOrder),
            &mut pdf,
            &go,
            &NoProgress,
            budget,
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&pdf.0).contains(">Rolled up</"), "the document has its title, less what its metadata cannot hold");
        let doc = craft_pdf::open_slice(&pdf.0, None).unwrap();
        let page = &doc.pages()[0];
        let (pw, ph) = page.render_dimensions();
        // The page as the flat map's PDF has it.
        let flat_pdf = fantasymapcraft_render::pdf::to_bytes(&dl, area, size, None, &go, &NoProgress).unwrap();
        let flat_doc = craft_pdf::open_slice(&flat_pdf, None).unwrap();
        assert_eq!(flat_doc.pages()[0].render_dimensions(), (pw, ph), "the page as the flat map's");
        if size.is_some() {
            continue; // On a sheet the picture is centred with a margin: compared without one.
        }
        let options = craft_pdf::raster::Options { size: Some([w, h]), scale: [w as f32 / pw, h as f32 / ph], ..Default::default() };
        let back = craft_pdf::raster::render(page, &Default::default(), &Default::default(), &options).unwrap();
        assert!(back.diagnostics.is_empty());
        let back = back.bytes();
        let mut compared = 0;
        for y in 2..h as usize - 2 {
            for x in 2..w as usize - 2 {
                let i = (y * w as usize + x) * 4;
                let want = &view[i..i + 4];
                // Away from the land's edges, where the two readers' sampling may differ.
                let near = |v: usize, edges: [usize; 2]| edges.iter().any(|&e| v.abs_diff(e) <= 2);
                if !near(x, [24, 72]) && !near(y, [12, 52]) {
                    for k in 0..4 {
                        assert!(back[i + k].abs_diff(want[k]) <= 3, "({x},{y}) channel {k}: {} vs {}", back[i + k], want[k]);
                    }
                    compared += 1;
                }
            }
        }
        assert!(compared > 1000, "{compared} pixels compared");
    }
}

/// A land-covered page on an aged sheet with its top and left edges rolled, its flat picture at
/// `px` pixels a side, and the rolled sheet.
pub(crate) fn rolled_map(px: u32) -> (GridRect, Pixels, fantasymapcraft_derive::RolledPaper) {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_derive::{Budget, NoProgress, Work, rolled_paper};
    use fantasymapcraft_doc::{RollEdges, RollSurface};
    let map = super::paper::map();
    let mut sheet = map.paper().unwrap().clone();
    let edges = RollEdges { top: true, bottom: false, left: true, right: false };
    sheet.surface = Some(RollSurface {
        turns: 1.2,
        looseness: 0.4,
        taper: 0.0,
        skew: 0.3,
        waviness: 0.3,
        edges,
        corner_curl: 0.0,
        end_flare: [0.2, 0.2],
        seed: Seed(5),
        whole_map: false,
    });
    let map = map.with_paper(Some(sheet)).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::new(1 << 32).unwrap(), &cancel, &NoProgress);
    let rolled = rolled_paper(&map, &InOrder, &mut work).unwrap().expect("the sheet rolls");
    let page = map.meta().extent;
    let flat = super::render_in(&super::paper::list(&map), page, px, px);
    (page, flat, rolled)
}

/// `over` (premultiplied) laid on the colour `under`.
fn laid(over: &[u8], under: [f64; 3]) -> [f64; 3] {
    let through = 1.0 - f64::from(over[3]) / 255.0;
    [0, 1, 2].map(|k| f64::from(over[k]) + under[k] * through)
}

/// RP2e: the picture laid over the flat sheet gives the rolled view the exports draw wherever a roll
/// has moved the paper, and its shadow on the rest, with only the part of the flat picture and of
/// the window [`front_area`] and [`over_area`] name; the flat sheet's torn edge is left as it is.
#[test]
fn the_roll_laid_over_the_flat_picture_is_the_rolled_view() {
    const PX: u32 = 384;
    let (page, flat, rolled) = rolled_map(PX);
    let mesh = &rolled.mesh;
    let surface = Surface { positions: &mesh.positions, flat: &mesh.flat, normals: &mesh.normals, triangles: &mesh.triangles, rim: &mesh.rim };
    let zones: Vec<Zone> = rolled.starts.iter().map(|&(origin, outward)| Zone { origin, outward }).collect();
    let table = [90, 110, 130];
    let go = CancelToken::new();
    let sheet = Rolled { surface: &surface, zones: &zones, back: rolled.back, flat: None };
    let whole = rolled::draw(sheet, &Picture { pixels: &flat, area: page }, page, PX, PX, &go).unwrap();

    let q = (page.max().x - page.min().x) / i64::from(PX);
    let at_px = |x0: i64, y0: i64, x1: i64, y1: i64| rect(page.min().x + x0 * q, page.min().y + y0 * q, page.min().x + x1 * q, page.min().y + y1 * q);
    let cropped = |r: [i64; 4]| {
        let mut rgba = Vec::new();
        for y in r[1]..r[3] {
            let row = ((y * i64::from(PX) + r[0]) * 4) as usize;
            rgba.extend_from_slice(&flat.rgba()[row..row + ((r[2] - r[0]) * 4) as usize]);
        }
        Pixels::new((r[2] - r[0]) as u32, (r[3] - r[1]) as u32, rgba).unwrap()
    };
    // Over the top left `w` × `h` pixels of the page, with only the part of the flat picture needed.
    let check = |w: i64, h: i64, within: f64| {
        let window = at_px(0, 0, w, h);
        let needed = front_area(&surface, &zones, window, page).expect("the roll is in the window");
        let down = |v: i64| ((v - page.min().x) / q - 1).max(0);
        let up = |v: i64| ((v - page.min().x) / q + 2).min(i64::from(PX));
        let part = [down(needed.min().x), down(needed.min().y), up(needed.max().x), up(needed.max().y)];
        let front = cropped(part);
        let front = Picture { pixels: &front, area: at_px(part[0], part[1], part[2], part[3]) };
        let size = [w as u32, h as u32];
        let over = draw_over(&surface, Some(&front), rolled.back, Over { zones: &zones, table }, (window, size), &InOrder, &go).unwrap();

        let reach = over_area(&surface, &zones, window).expect("there is a roll to draw");
        let (mut moved, mut shaded, mut clear) = (0, 0, 0);
        for y in 0..h {
            for x in 0..w {
                let (i, j) = (((y * i64::from(PX) + x) * 4) as usize, ((y * w + x) * 4) as usize);
                let (o, v) = (&over.rgba()[j..j + 4], &whole.rgba()[i..i + 4]);
                let (cx, cy) = (page.min().x + x * q + q / 2, page.min().y + y * q + q / 2);
                let inside = cx >= reach.min().x && cx < reach.max().x && cy >= reach.min().y && cy < reach.max().y;
                assert!(inside || o[3] == 0, "nothing is drawn outside the area named, at {x}, {y}: {o:?}");
                match o[3] {
                    0 => clear += 1,
                    255 => moved += 1,
                    _ => shaded += 1,
                }
                let shown = laid(o, laid(&flat.rgba()[i..i + 4], table.map(f64::from)));
                let want = laid(v, table.map(f64::from));
                for k in 0..3 {
                    assert!((shown[k] - want[k]).abs() <= within, "{w} wide, at {x}, {y}: {shown:?}, the whole view {want:?} (laid {o:?})");
                }
            }
        }
        assert!(moved > 1000 && shaded > 100 && clear > 1000, "{w} wide: the roll, its shadow and the flat sheet are seen: {moved}, {shaded}, {clear}");
    };
    // Rounding alone; a part of the page has coarser light maps, so its shadows' edges differ some.
    check(i64::from(PX), i64::from(PX), 2.0);
    check(200, 160, 48.0);
    // Away from the rolls there is nothing to draw and no picture to make.
    let far = at_px(300, 300, 380, 380);
    assert!(over_area(&surface, &zones, far).is_none() && front_area(&surface, &zones, far, page).is_none());
}

/// #801: the mesh's whole cells end in steps short of the torn edge. Where the sheet lies flat its
/// edge is the flat picture's own; on the roll the cells the outline cuts fill the steps.
#[test]
fn the_torn_edge_of_a_rolled_sheet_is_not_stepped() {
    const PX: u32 = 384;
    let (page, flat, rolled) = rolled_map(PX);
    let mesh = &rolled.mesh;
    let surface = Surface { positions: &mesh.positions, flat: &mesh.flat, normals: &mesh.normals, triangles: &mesh.triangles, rim: &mesh.rim };
    let zones: Vec<Zone> = rolled.starts.iter().map(|&(origin, outward)| Zone { origin, outward }).collect();
    let view = |surface: &Surface| {
        rolled::draw(
            Rolled { surface, zones: &zones, back: rolled.back, flat: None },
            &Picture { pixels: &flat, area: page },
            page,
            PX,
            PX,
            &CancelToken::new(),
        )
        .unwrap()
    };
    let whole = view(&surface);
    // The top and left edges roll: the bottom right quarter lies flat, clear of their shadows.
    let mut torn = 0;
    for y in PX as usize / 2..PX as usize {
        for x in PX as usize / 2..PX as usize {
            let i = (y * PX as usize + x) * 4;
            let (got, want) = (&whole.rgba()[i..i + 4], &flat.rgba()[i..i + 4]);
            assert_eq!(got, want, "the flat sheet's picture at {x}, {y}");
            torn += usize::from(want[3] > 0 && want[3] < 255);
        }
    }
    assert!(torn > 50, "the torn edge is there: {torn} pixels");
    let paper = |p: &Pixels| p.rgba().chunks(4).filter(|c| c[3] == 255).count();
    let (with, without) = (paper(&whole), paper(&view(&Surface { rim: &[], ..surface })));
    assert!(with > without + 50, "the cells the edge cuts are drawn on the roll: {with} pixels of paper, {without} without them");
}
