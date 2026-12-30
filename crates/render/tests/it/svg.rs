//! The SVG writer: well-formed, stable, clipped by reference, in map units.

use fantasymapcraft_base::Quanta;
use fantasymapcraft_derive::{Backend, CancelToken, Defs, DisplayList, Item, NoProgress, Output, Paint, PathStyle, Target, TargetKind};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_render::write_svg;

use super::*;

/// The lines of a path's `d` as the writer gives them, read back in quanta: `M x y`, then steps
/// after `l` and points after `L`, a minus sign standing for the space before it.
pub fn points(d: &str) -> Vec<Vec<GridPoint>> {
    let spaced: String = d
        .chars()
        .flat_map(|c| {
            if c == '-' {
                vec![' ', c]
            } else if c.is_ascii_alphabetic() {
                vec![' ', c, ' ']
            } else {
                vec![c]
            }
        })
        .collect();
    let mut words = spaced.split_whitespace().peekable();
    let mut lines: Vec<Vec<GridPoint>> = Vec::new();
    let mut steps = false;
    while let Some(word) = words.next() {
        match word {
            "M" => lines.push(Vec::new()),
            "Z" => assert!(words.peek().is_none_or(|w| *w == "M"), "a ring goes on after its end"),
            "L" | "l" => {}
            x => {
                let (x, y): (i64, i64) = (x.parse().unwrap(), words.next().unwrap().parse().unwrap());
                let line = lines.last_mut().expect("a point before M");
                let from = line.last().copied().filter(|_| steps).unwrap_or(GridPoint::new(0, 0));
                line.push(GridPoint::new(from.x + x, from.y + y));
            }
        }
        if word.chars().all(|c| c.is_ascii_alphabetic()) {
            steps = word == "l";
        }
    }
    lines
}

/// [`points`] in map units.
pub fn points_mu(d: &str) -> Vec<Vec<(f64, f64)>> {
    points(d).into_iter().map(|line| line.into_iter().map(|p| (p.x as f64 / 1024.0, p.y as f64 / 1024.0)).collect()).collect()
}

fn scene() -> DisplayList {
    let mut defs = Defs::default();
    let sheet = px_rect(0, 0, 64, 48);
    let clip = defs.add_clip(sheet.clone()).unwrap();
    list(
        vec![
            group(CoreKind::WorldPaper, 1.0, None, vec![fill(sheet, PAPER)]),
            group(CoreKind::WorldLand, 1.0, Some(clip), vec![fill(rect(5, 7, 40 * Q + 1, 60 * Q), LAND)]),
            group(
                CoreKind::WorldWater,
                0.75,
                Some(clip),
                vec![Item::Path { geom: px_rect(30, 10, 70, 30), style: PathStyle::Stroke { width: Quanta(3) }, paint: Paint::Solid(Colour([1, 2, 3, 128])) }],
            ),
        ],
        defs,
    )
}

fn svg(dl: &DisplayList) -> String {
    let target = Target::vector(area(64, 48), TargetKind::Svg).unwrap();
    match CpuBackend.render(dl, target, &CancelToken::new(), &NoProgress).unwrap() {
        Output::Document { media_type, bytes } => {
            assert_eq!(media_type, "image/svg+xml");
            String::from_utf8(bytes).unwrap()
        }
        other => panic!("not a document: {other:?}"),
    }
}

/// A small well-formedness check: elements nest and close, attributes are quoted, names are
/// plain, there is one root and no text outside it. Returns the element names opened, in order.
fn well_formed(doc: &str) -> Vec<String> {
    let body = doc.strip_prefix("<?xml version=\"1.0\" encoding=\"UTF-8\"?>").expect("the XML declaration").trim();
    let mut open: Vec<String> = Vec::new();
    let mut names = Vec::new();
    let mut rest = body;
    let mut roots = 0;
    while let Some(start) = rest.find('<') {
        assert!(open.is_empty() && rest[..start].trim().is_empty() || !open.is_empty(), "text outside the root");
        let end = rest[start..].find('>').expect("an unclosed tag") + start;
        let tag = &rest[start + 1..end];
        assert!(!tag.contains('<'), "a tag inside a tag: {tag}");
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop().as_deref(), Some(name), "close tag order");
        } else {
            let selfclosing = tag.ends_with('/');
            let tag = tag.trim_end_matches('/');
            let name = tag.split_whitespace().next().unwrap();
            assert!(name.chars().all(|c| c.is_ascii_alphanumeric()), "element name {name}");
            // Attributes: name="value" pairs, values without quotes or angle brackets inside.
            let mut attrs = tag[name.len()..].trim();
            while !attrs.is_empty() {
                let eq = attrs.find("=\"").expect("a quoted attribute");
                let key = &attrs[..eq];
                assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':'), "attribute name {key}");
                let close = attrs[eq + 2..].find('"').expect("a closing quote") + eq + 2;
                assert!(!attrs[eq + 2..close].contains(['<', '>', '&']), "attribute value");
                attrs = attrs[close + 1..].trim_start();
            }
            if open.is_empty() {
                roots += 1;
            }
            names.push(name.to_owned());
            if !selfclosing {
                open.push(name.to_owned());
            }
        }
        rest = &rest[end + 1..];
    }
    assert!(open.is_empty(), "unclosed elements: {open:?}");
    assert!(rest.trim().is_empty(), "text after the root");
    assert_eq!(roots, 1, "one root element");
    names
}

#[test]
fn the_document_is_well_formed_and_the_same_every_time() {
    let dl = scene();
    let doc = svg(&dl);
    let names = well_formed(&doc);
    assert_eq!(names.first().map(String::as_str), Some("svg"));
    assert!(!names.iter().any(|n| n == "filter"), "no filters");
    assert_eq!(svg(&scene()), doc, "a rebuilt list writes the same bytes");
}

#[test]
fn clips_are_defined_once_and_every_reference_resolves() {
    let doc = svg(&scene());
    assert_eq!(doc.matches("<clipPath ").count(), 1, "one definition for the shared paper clip");
    for reference in doc.split("url(#").skip(1) {
        let id = &reference[..reference.find(')').unwrap()];
        assert!(doc.contains(&format!("id=\"{id}\"")), "{id} is defined");
    }
    assert_eq!(doc.matches("clip-path=\"url(#").count(), 2, "both clipped layers refer to it");
}

#[test]
fn the_view_box_is_the_area_in_map_units() {
    let doc = svg(&scene());
    // 64 × 48 pixels of 16 quanta are 1024 × 768 quanta: 1 × 0.75 map units.
    assert!(doc.contains("viewBox=\"0 0 1 0.75\""), "{}", &doc[..200.min(doc.len())]);
}

#[test]
fn writing_to_a_sink_gives_the_same_document() {
    let dl = scene();
    let mut sink = VecSink::default();
    write_svg(&dl, area(64, 48), &mut sink, &CancelToken::new(), &NoProgress).unwrap();
    assert_eq!(String::from_utf8(sink.0).unwrap(), svg(&dl));
}

#[test]
fn many_instances_define_each_symbol_once() {
    use fantasymapcraft_derive::pack::Role;

    use super::instances::{SIDE, at, fill_part, instance, line_part, paints, symbol};

    let mut defs = Defs::default();
    let tree = defs
        .add_symbol(symbol(
            "tree",
            vec![fill_part(Role::Forest, &[(0, SIDE), (SIDE, SIDE), (SIDE / 2, 0)]), line_part(Role::Ink, &[(SIDE / 2, SIDE), (SIDE / 2, SIDE / 2)], false)],
        ))
        .unwrap();
    let hill = defs.add_symbol(symbol("hill", vec![fill_part(Role::Ground, &[(0, SIDE), (SIDE, SIDE), (SIDE / 2, SIDE / 4)])])).unwrap();
    let day = paints(&[(Role::Forest, Paint::Solid(LAND)), (Role::Ground, Paint::Solid(PAPER)), (Role::Ink, Paint::Solid(Colour([20, 20, 20, 255])))]);
    let night = paints(&[(Role::Forest, Paint::Solid(WATER)), (Role::Ink, Paint::Solid(Colour([200, 200, 200, 255])))]);
    // Three hundred instances of three distinct symbol-and-paint pairs, interleaved; equal
    // paints in separate allocations are the same pair.
    let mut items = Vec::new();
    for i in 0..300 {
        let (x, y) = ((i % 20) * 50, (i / 20) * 50);
        let (s, p) = match i % 3 {
            0 => (tree, day.clone()),
            1 => (hill, Arc::new((*day).clone())),
            _ => (tree, night.clone()),
        };
        items.push(instance(s, at(x, y), &p));
    }
    let dl = list(items, defs);
    let doc = svg(&dl);
    well_formed(&doc);
    assert_eq!(doc.matches("<symbol ").count(), 3, "one definition per symbol and paints");
    assert_eq!(doc.matches("<use ").count(), 300, "one use per instance");
    for reference in doc.split("xlink:href=\"#").skip(1) {
        let id = &reference[..reference.find('"').unwrap()];
        assert!(doc.contains(&format!("<symbol id=\"{id}\"")), "{id} is defined");
    }
    assert_eq!(svg(&dl), doc, "the same bytes every time");

    // The same through the real derive path: three hundred placed symbols of three kinds and
    // thirty of a slot no pack has, from a map.
    use super::instances::{choice, placed_list, placed_map, placed_pack};
    use fantasymapcraft_doc::Xform as Placement;
    let pack = placed_pack();
    let mut placed = Vec::new();
    for i in 0..330i64 {
        let symbol = if i < 300 { Some(["crag-a", "crag-b", "crag-c"][(i % 3) as usize]) } else { None };
        placed.push((choice(&pack, symbol), Placement::at(fantasymapcraft_geom::GridPoint::new((i % 20) * 4096, (i / 20) * 4096))));
    }
    let map = placed_map(placed);
    let everything = fantasymapcraft_geom::GridRect::new(fantasymapcraft_geom::GridPoint::new(0, 0), fantasymapcraft_geom::GridPoint::new(1 << 20, 1 << 20));
    let dl = placed_list(&map, &pack, everything);
    assert_eq!(dl.defs().symbols().len(), 4, "the list defines each symbol once, the placeholder too");
    let doc = svg(&dl);
    well_formed(&doc);
    assert_eq!(doc.matches("<symbol ").count(), 4, "one definition per symbol and paints");
    assert_eq!(doc.matches("<use ").count(), 330, "one use per instance");
}

/// SC3 (#151): however a list is made, many instances of one symbol share one entry of its defs,
/// so the document defines the symbol once and the list reports its placeholder once.
#[test]
fn many_instances_of_one_symbol_give_one_symbol_however_the_list_is_made() {
    use fantasymapcraft_derive::pack::Role;
    use fantasymapcraft_derive::{Missing, Placeholder};

    use super::instances::{SIDE, at, fill_part, instance, paints, symbol};

    // Each instance defines its symbol anew, in an allocation of its own, as a list made one
    // instance at a time would.
    let painted = paints(&[(Role::Forest, Paint::Solid(LAND))]);
    let mut defs = Defs::default();
    let mut items = Vec::new();
    for i in 0..200 {
        let tree = defs.add_symbol(symbol("tree", vec![fill_part(Role::Forest, &[(0, SIDE), (SIDE, SIDE), (SIDE / 2, 0)])])).unwrap();
        let ghost = defs.add_placeholder(Placeholder::new(fantasymapcraft_geom::GridPoint::new(SIDE, SIDE), "lost/tree", Missing::NotFound).unwrap()).unwrap();
        items.push(instance(tree, at(i * 50, 0), &painted));
        items.push(instance(ghost, at(i * 50, 2 * SIDE), &painted));
    }
    let dl = list(items, defs);
    let doc = svg(&dl);
    well_formed(&doc);
    assert_eq!(doc.matches("<symbol ").count(), 2, "one definition for the tree and one for its placeholder");
    assert_eq!(doc.matches("<use ").count(), 400, "one use per instance");
    let reports: Vec<_> = dl.placeholders().collect();
    assert_eq!(reports.iter().map(|r| r.uses).collect::<Vec<_>>(), [200], "one report line, with every use");
}

/// SC3 (#151): paints are told apart only by what the symbol draws with them, so paint sets that
/// differ only in a role the symbol does not use, or in the width of lines it does not have, share
/// one `<symbol>`; a difference in a role it uses does not.
#[test]
fn paint_sets_differing_only_where_a_symbol_does_not_look_share_one_symbol() {
    use fantasymapcraft_base::Quanta;
    use fantasymapcraft_derive::RolePaints;
    use fantasymapcraft_derive::pack::{Mode, Role};

    use super::instances::{SIDE, at, fill_part, instance, line_part, symbol};

    let set = |roles: &[(Role, Paint)], width: i64| Arc::new(RolePaints::new(Mode::World, roles.iter().copied(), Quanta(width)).unwrap());
    let forest = (Role::Forest, Paint::Solid(LAND));
    let mut defs = Defs::default();
    let tree = defs.add_symbol(symbol("tree", vec![fill_part(Role::Forest, &[(0, SIDE), (SIDE, SIDE), (SIDE / 2, 0)])])).unwrap();
    let path = defs.add_symbol(symbol("path", vec![line_part(Role::Ink, &[(0, 0), (SIDE, SIDE)], false)])).unwrap();
    let unused = [
        set(&[forest], 64),
        set(&[forest, (Role::Ink, Paint::Solid(PAPER))], 64),
        set(&[forest, (Role::Ink, Paint::Solid(WATER)), (Role::Sea, Paint::Solid(PAPER))], 64),
        set(&[forest], 200),
    ];
    let ink = |c: Colour, width: i64| set(&[(Role::Ink, Paint::Solid(c)), (Role::Sea, Paint::Solid(c))], width);
    let mut items: Vec<Item> = unused.iter().map(|p| instance(tree, at(0, 0), p)).collect();
    // The line symbol: its ink and its width matter, the sea it does not use does not.
    items.push(instance(path, at(0, 0), &ink(PAPER, 64)));
    items.push(instance(path, at(0, 0), &set(&[(Role::Ink, Paint::Solid(PAPER)), (Role::Sea, Paint::Solid(WATER))], 64)));
    items.push(instance(path, at(0, 0), &ink(PAPER, 200)));
    items.push(instance(path, at(0, 0), &ink(WATER, 64)));
    // A role the tree uses, painted otherwise, is another definition.
    items.push(instance(tree, at(0, 0), &set(&[(Role::Forest, Paint::Solid(WATER))], 64)));
    let doc = svg(&list(items, defs));
    well_formed(&doc);
    // The tree in LAND, the tree in WATER, the path in PAPER at 64 and at 200, the path in WATER.
    assert_eq!(doc.matches("<symbol ").count(), 5, "{doc}");
    assert_eq!(doc.matches("<use ").count(), 9);
}

/// E1.4: a half-opaque user layer is written as one `<g opacity>` holding its objects, not an
/// opacity on each object, so a viewer composes the layer first and overlaps do not show through.
#[test]
fn a_half_opaque_layer_is_one_group() {
    use super::golden::opacity;
    let doc = opacity::svg(&opacity::list(&opacity::map(50)));
    assert_eq!(doc.matches("opacity=").count(), 1, "one opacity in the document, the layer's: {doc}");
    let at = doc.find("<g opacity=\"0.5\">").expect("the layer's group at its opacity");
    // The paths inside that group, to its closing tag.
    let (mut depth, mut paths) = (0usize, 0usize);
    for line in doc[at..].lines() {
        if line.starts_with("<g") {
            depth += 1;
        } else if line.starts_with("</g>") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if line.starts_with("<path") {
            paths += 1;
        }
    }
    assert_eq!(paths, 2, "both overlapping areas are inside the one group: {doc}");
    let opaque = opacity::svg(&opacity::list(&opacity::map(100)));
    assert!(!opaque.contains("opacity="), "an opaque layer writes no group of its own");
}

/// A long coast reads back point for point near the map's middle, also in a viewer that adds its
/// steps up in single precision; far out, where single precision has gaps, no error adds up.
#[test]
fn a_long_coast_reads_back_exactly() {
    for far in [0, (1i64 << 24) - 30_000, -(1i64 << 29)] {
        let top = (0..2000i64).map(|i| GridPoint::new(far + i * 37, (i * i) % 911));
        let region = Arc::new(MultiPolygon::new([Polygon::new(Ring::new(top.chain([GridPoint::new(far + 40_000, 90_000)]), &Limits::default()).unwrap(), [])]));
        let doc = svg(&list(vec![fill(region.clone(), LAND)], Defs::default()));
        let d = doc.split(" d=\"").nth(1).unwrap().split('"').next().unwrap();
        let stored: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().to_vec()).collect();
        assert_eq!(points(d), stored);
        // The same in single precision: what the viewer holds is the stored point as it can hold it.
        let mut at = (0f32, 0f32);
        let mut steps = false;
        let spaced = d.replace('-', " -").replace('M', " M ").replace('L', " L ").replace('l', " l ").replace('Z', " ");
        let mut words = spaced.split_whitespace();
        let mut stored = stored.iter().flatten();
        while let Some(word) = words.next() {
            let Ok(x) = word.parse::<f32>() else {
                steps = word == "l";
                continue;
            };
            let y: f32 = words.next().unwrap().parse().unwrap();
            at = if steps { (at.0 + x, at.1 + y) } else { (x, y) };
            let p = stored.next().unwrap();
            assert_eq!(at, (p.x as f32, p.y as f32));
        }
        assert!(stored.next().is_none());
    }
}
