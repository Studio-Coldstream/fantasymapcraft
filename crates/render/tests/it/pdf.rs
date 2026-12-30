use super::*;
use fantasymapcraft_derive::{Pattern, TargetKind};
use fantasymapcraft_render::pdf;

pub fn bytes(dl: &DisplayList, area: GridRect) -> Vec<u8> {
    pdf::to_bytes(dl, area, None, None, &CancelToken::new(), &NoProgress).unwrap()
}

/// The PDF's vector paths are the display list's outlines, scaled from map units to points.
/// 0.002 pt allows PDF decimal serialization and f32 conversion (under three grid quanta).
pub fn outlines_match(dl: &DisplayList, area: GridRect, expected: &[MultiPolygon]) {
    let encoded = bytes(dl, area);
    let read = craft_pdf::paths::import(&encoded, Default::default()).unwrap();
    let page = &read.pages[0];
    assert_eq!(page.omitted_text, 0, "labels must be vector outlines");
    assert_eq!(page.omitted_images, 0, "vector content must stay vector");
    assert_eq!(page.paths.len(), expected.len());
    for (got, want) in page.paths.iter().zip(expected) {
        let mut rings = Vec::new();
        let mut points = Vec::new();
        for el in got.elements() {
            match el {
                vello_cpu::kurbo::PathEl::MoveTo(p) => {
                    assert!(points.is_empty(), "previous contour must be closed");
                    points.push(*p);
                }
                vello_cpu::kurbo::PathEl::LineTo(p) => points.push(*p),
                vello_cpu::kurbo::PathEl::ClosePath => rings.push(std::mem::take(&mut points)),
                other => panic!("unexpected curve {other:?}"),
            }
        }
        assert!(points.is_empty());
        let want: Vec<_> = want.rings().collect();
        assert_eq!(rings.len(), want.len());
        for (got, want) in rings.iter().zip(want) {
            let want: Vec<_> = want
                .points()
                .iter()
                .map(|p| ((p.x as f64 - area.min().x as f64) / 1024.0 * 0.75, (p.y as f64 - area.min().y as f64) / 1024.0 * 0.75))
                .collect();
            assert_eq!(got.len(), want.len());
            // PDF rectangle commands normalize starting corner and winding. A single
            // contour may reverse without changing its fill; compound glyph paths must
            // retain the relative winding of every contour (including holes).
            let cyclic = |points: &[(f64, f64)]| {
                (0..got.len()).any(|start| {
                    got.iter().cycle().skip(start).take(got.len()).zip(points).all(|(g, w)| (g.x - w.0).abs() < 0.002 && (g.y - w.1).abs() < 0.002)
                })
            };
            let reversed: Vec<_> = want.iter().rev().copied().collect();
            assert!(cyclic(&want) || (rings.len() == 1 && cyclic(&reversed)), "PDF contour differs from SVG: {got:?} versus {want:?}");
        }
    }
}

#[test]
fn a_pdf_reads_back_with_its_paths_and_no_jpeg() {
    let map = super::labels::named_map(true);
    let area = map.meta().extent;
    let dl = super::labels::named_list(&map, area);
    // Add a stroked path beside the land and outlined labels, using the same display list.
    let mut items = dl.items().to_vec();
    items.push(Item::Path {
        geom: rect(1024, 1024, 2048, 2048),
        style: PathStyle::Stroke { width: fantasymapcraft_base::Quanta(64) },
        paint: Paint::Solid(LAND),
    });
    let dl = DisplayList::new(items, dl.defs().clone(), dl.view_id(), dl.lod()).unwrap();
    let data = bytes(&dl, area);
    assert!(!data.windows(10).any(|s| s == b"/DCTDecode"));
    let read = craft_pdf::paths::import(&data, Default::default()).unwrap();
    let mut n = 0;
    let mut stack: Vec<_> = dl.items().iter().collect();
    while let Some(i) = stack.pop() {
        match i {
            Item::Group { items, .. } => stack.extend(items),
            Item::Path { .. } | Item::Glyphs { .. } => n += 1,
            Item::Instance { symbol, .. } => {
                n += match dl.defs().symbol(*symbol).unwrap() {
                    fantasymapcraft_derive::SymbolDef::Art(art) => art.parts().len(),
                    fantasymapcraft_derive::SymbolDef::Placeholder(p) => p.pieces().len(),
                }
            }
        }
    }
    assert_eq!(read.pages[0].paths.len(), n, "each path or glyph run remains one vector path");
    assert_eq!(read.pages[0].omitted_images, 0);
}

#[test]
fn hostile_extents_empty_lists_and_huge_pages_never_panic() {
    let dl = list(vec![], Default::default());
    assert!(bytes(&dl, area(64, 64)).starts_with(b"%PDF-"));
    let mut defs = Defs::default();
    let clip = defs.add_clip(Arc::new(MultiPolygon::default())).unwrap();
    let hidden = list(vec![group(CoreKind::WorldLand, 1.0, Some(clip), vec![fill(px_rect(0, 0, 32, 32), LAND)])], defs);
    let read = craft_pdf::paths::import(&bytes(&hidden, area(64, 64)), Default::default()).unwrap();
    assert!(read.pages[0].paths.is_empty(), "an empty clip must hide its children");
    let extreme = GridRect::new(GridPoint::new(i64::MIN, i64::MIN), GridPoint::new(i64::MAX, i64::MAX));
    assert!(pdf::to_bytes(&dl, extreme, None, None, &CancelToken::new(), &NoProgress).is_err());
    for width in [0.0, f64::NAN, f64::INFINITY, 1e30] {
        let size = fantasymapcraft_render::svg::Size { width, height: 100.0, unit: fantasymapcraft_render::svg::Unit::Mm };
        assert!(pdf::to_bytes(&dl, area(64, 64), Some(size), None, &CancelToken::new(), &NoProgress).is_err());
    }
    let t = Target::vector(area(64, 64), TargetKind::Pdf).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(CpuBackend.render(&dl, t, &cancel, &NoProgress), Err(fantasymapcraft_derive::RenderError::Cancelled)));
}

#[test]
fn far_crops_and_large_maps_fit_a_page_without_stretching() {
    use vello_cpu::kurbo::Shape;
    for (x, side) in [(20_000, 2), (0, 20_000)] {
        let area = GridRect::new(GridPoint::new(x * 1024, 0), GridPoint::new((x + side) * 1024, side * 1024));
        let mut defs = Defs::default();
        let symbol = defs
            .add_symbol(super::instances::symbol(
                "far",
                vec![super::instances::fill_part(fantasymapcraft_derive::pack::Role::Ground, &[(0, 0), (1024, 0), (1024, 1024), (0, 1024)])],
            ))
            .unwrap();
        let roles = super::instances::paints(&[(fantasymapcraft_derive::pack::Role::Ground, Paint::Solid(WATER))]);
        let dl = list(
            vec![fill(rect(x * 1024, 0, (x + side) * 1024, side * 1024), LAND), super::instances::instance(symbol, super::instances::at(x * 1024, 0), &roles)],
            defs,
        );
        if side == 2 {
            let read = craft_pdf::paths::import(&bytes(&dl, area), Default::default()).unwrap();
            let b = read.pages[0].paths[0].bounding_box();
            assert!(b.x0 >= 0.0 && b.y0 >= 0.0 && b.x1 <= read.pages[0].crop_box.x1 && b.y1 <= read.pages[0].crop_box.y1);
        }
        let data = pdf::to_bytes(
            &dl,
            area,
            Some(fantasymapcraft_render::svg::Size { width: 297.0, height: 210.0, unit: fantasymapcraft_render::svg::Unit::Mm }),
            None,
            &CancelToken::new(),
            &NoProgress,
        )
        .unwrap();
        let read = craft_pdf::paths::import(&data, Default::default()).unwrap();
        let page = &read.pages[0];
        assert!(page.paths.len() > 1, "the distant instance also survives");
        for path in &page.paths {
            let b = path.bounding_box();
            assert!(b.x0 >= 0.0 && b.y0 >= -0.002 && b.x1 <= page.crop_box.x1 + 0.002 && b.y1 <= page.crop_box.y1 + 0.002);
        }
        let bounds = page.paths[0].bounding_box();
        assert!(bounds.x0 >= 0.0 && bounds.y0 >= -0.002 && bounds.x1 <= page.crop_box.x1 + 0.002 && bounds.y1 <= page.crop_box.y1 + 0.002);
        assert!((bounds.width() - bounds.height()).abs() < 0.002, "a square stays square, like SVG meet");
        assert!(bounds.x0 > 0.0, "centred on the landscape page");
    }
}

/// Test-only PDF oracle: independent interpreter/rasterizer, transparent background.
pub(crate) fn rendered(data: &[u8], side: u32) -> Vec<u8> {
    let doc = craft_pdf::open_slice(data, None).unwrap();
    let page = &doc.pages()[0];
    let options = craft_pdf::raster::Options {
        size: Some([side, side]),
        scale: [side as f32 / page.render_dimensions().0, side as f32 / page.render_dimensions().1],
        ..Default::default()
    };
    let back = craft_pdf::raster::render(page, &Default::default(), &Default::default(), &options).unwrap();
    assert!(back.diagnostics.is_empty());
    back.bytes().to_vec()
}

#[test]
fn instances_patterns_clips_and_opacity_match_the_display_list() {
    use super::instances::*;
    use fantasymapcraft_derive::pack::Role;
    use vello_cpu::kurbo::Shape;
    let mut defs = Defs::default();
    let geom = [(0, 0), (1024, 0), (1024, 512), (0, 512)];
    let sym = defs.add_symbol(symbol("pdf-proof", vec![fill_part(Role::Ground, &geom), line_part(Role::Ink, &[(0, 512), (1024, 512)], false)])).unwrap();
    let pattern = Pattern::new(GridPoint::new(256, 256), Some(PAPER), vec![(rect(0, 0, 128, 256), WATER)]).unwrap();
    let paint = Paint::Pattern(defs.add_pattern(Arc::new(pattern)).unwrap());
    let roles = paints(&[(Role::Ground, paint), (Role::Ink, Paint::Solid(LAND))]);
    let xf = [1.0, 0.5, -0.25, 1.0, 512.0, 256.0];
    let clip = defs.add_clip(rect(0, 0, 1280, 1600)).unwrap();
    let dl = list(vec![group(CoreKind::WorldLand, 0.5, Some(clip), vec![instance(sym, xf, &roles)])], defs);
    let area = area(128, 128);
    let data = bytes(&dl, area);
    let read = craft_pdf::paths::import(&data, Default::default()).unwrap();
    assert!(read.pages[0].clips_seen > 0);
    let bounds = read.pages[0].paths[0].bounding_box();
    let mapped: Vec<_> = geom
        .iter()
        .map(|&(x, y)| ((xf[0] * x as f64 + xf[2] * y as f64 + xf[4]) / 1024.0 * 0.75, (xf[1] * x as f64 + xf[3] * y as f64 + xf[5]) / 1024.0 * 0.75))
        .collect();
    for (got, want) in
        [(bounds.x0, mapped.iter().map(|p| p.0).fold(f64::INFINITY, f64::min)), (bounds.y1, mapped.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max))]
    {
        assert!((got - want).abs() < 0.002);
    }
    let back = rendered(&data, 256);
    let cpu = super::render_in(&dl, area, 256, 256);
    // Compare interior pixels: both independent antialiasers may disagree at edges.
    let mut compared = 0;
    for y in 2..254usize {
        for x in 2..254usize {
            let i = (y * 256 + x) * 4;
            let want = &cpu.rgba()[i..i + 4];
            if [i - 8, i + 8, i - 2 * 256 * 4, i + 2 * 256 * 4].iter().all(|&j| &cpu.rgba()[j..j + 4] == want) {
                // Both outputs are premultiplied RGBA.
                for k in 0..4 {
                    let v = want[k];
                    assert!(back[i + k].abs_diff(v) <= 3, "({x},{y}) channel {k}: {} vs {v}", back[i + k]);
                }
                compared += 1;
            }
        }
    }
    assert!(compared > 1000);
}

#[test]
fn glyph_fill_and_colour_match_the_svg() {
    let map = super::labels::named_map(false);
    let area = map.meta().extent;
    let dl = super::labels::named_list(&map, area);
    let back = rendered(&bytes(&dl, area), 512);
    let cpu = super::render_in(&dl, area, 512, 512);
    let mut ink = 0;
    for (got, want) in back.as_chunks::<4>().0.iter().zip(cpu.rgba().as_chunks::<4>().0) {
        if want[3] == 255 {
            for k in 0..4 {
                assert!(got[k].abs_diff(want[k]) <= 3);
            }
            ink += 1;
        }
    }
    assert!(ink > 100, "filled glyph interiors and their colours survive readback");
}

#[test]
fn pdf_budget_counts_inline_symbols_and_patterns_at_every_use() {
    use super::instances::*;
    use fantasymapcraft_derive::pack::Role;
    let mut defs = Defs::default();
    let sym = defs.add_symbol(symbol("budget", vec![fill_part(Role::Ground, &[(0, 0), (1024, 0), (1024, 1024), (0, 1024)])])).unwrap();
    // Our own 1024 disjoint marks in a tile: a cheap symbol can expand a costly pattern.
    let mark = Arc::new(MultiPolygon::new((0..1024).map(|i| rect(i * 4, 0, i * 4 + 2, 2).polygons()[0].clone())));
    let marks = vec![(mark.clone(), WATER)];
    let pat = Paint::Pattern(defs.add_pattern(Arc::new(Pattern::new(GridPoint::new(4096, 4096), Some(PAPER), marks).unwrap())).unwrap());
    let plain = paints(&[(Role::Ground, Paint::Solid(LAND))]);
    let patterned = paints(&[(Role::Ground, pat)]);
    let scene =
        |n, paints: &Arc<fantasymapcraft_derive::RolePaints>| list((0..n).map(|_| instance(sym, super::instances::at(0, 0), paints)).collect(), defs.clone());
    let need = |dl: &DisplayList| pdf::required_bytes(dl, &CancelToken::new());
    let empty = need(&scene(0, &plain)).unwrap();
    let one = need(&scene(1, &plain)).unwrap();
    let many = need(&scene(200, &plain)).unwrap();
    let outline = need(&list(vec![fill(rect(0, 0, 1024, 1024), LAND)], Defs::default())).unwrap();
    assert!(one >= outline && outline > empty, "a symbol costs what its outline does as a path");
    assert!(many - empty >= 200 * (one - empty), "inline geometry is charged at each instance");
    let pattern_one = need(&scene(1, &patterned)).unwrap();
    assert!(pattern_one > one);
    let marks = need(&list(vec![fill(mark, WATER)], Defs::default())).unwrap();
    assert!(marks > outline, "points are charged");
    assert!(pattern_one - one >= marks - empty, "a pattern costs what its marks do as a path");
    assert!(need(&scene(200, &patterned)).unwrap() - empty >= 200 * (pattern_one - empty), "each transformed pattern stream is charged");
    assert!(need(&scene(33_000, &patterned)).is_err(), "pattern points alone must trip the scene bound");
}

#[test]
fn pdf_progress_tracks_vertices_before_finishing() {
    #[derive(Default)]
    struct Reports(std::sync::RwLock<Vec<(u64, u64)>>);
    impl fantasymapcraft_derive::Progress for Reports {
        fn report(&self, done: u64, total: u64) {
            self.0.write().unwrap().push((done, total));
        }
    }
    // One large item: counting items instead of vertices never reaches an intermediate share.
    let g = MultiPolygon::new((0..4000).map(|i| rect(i * 4, 0, i * 4 + 2, 2).polygons()[0].clone()));
    let dl = list(vec![fill(Arc::new(g), LAND)], Default::default());
    let reports = Reports::default();
    pdf::to_bytes(&dl, area(64, 64), None, None, &CancelToken::new(), &reports).unwrap();
    let reports = reports.0.read().unwrap();
    assert!(reports.iter().any(|&(done, total)| done > total / 4 && done < total * 3 / 4), "progress advances with vertices during the one item");
    assert!(reports.windows(2).all(|p| p[0].0 <= p[1].0));
}

/// The symbols of a clipped group of one object are clipped as one: its slanting edge is as one fill's of that outline, in the raster
/// and in the PDF, however many fills end there. In the SVG it is a mask: a viewer lays a clip path on each fill.
#[test]
fn a_clipped_objects_edge_is_painted_once() {
    use fantasymapcraft_derive::pack::Role;
    let tri = Ring::new([(7, 5), (120, 118), (7, 118)].map(|(x, y)| GridPoint::new(x * 1024, y * 1024 + 300)), &Limits::default()).unwrap();
    let outline = Arc::new(MultiPolygon::new([Polygon::new(tri.with_winding(fantasymapcraft_geom::Winding::CounterClockwise), [])]));
    let mut defs = Defs::default();
    let clip = Some(defs.add_clip(outline.clone()).unwrap());
    let part = |k: i64| super::instances::fill_part(Role::Ground, &[(0, 0), (4096, 0), (4096, 4096 - 32 * k), (0, 4096 - 32 * k)]);
    let roles = super::instances::paints(&[(Role::Ground, Paint::Solid(LAND))]);
    let strip = |k: i64| defs.add_symbol(super::instances::sized(&format!("strip{k}"), 4096, vec![part(k)])).unwrap();
    let placed: Vec<_> = (0..8).map(strip).collect();
    let strips: Vec<Item> = placed.into_iter().map(|s| super::instances::instance(s, [32.0, 0.0, 0.0, 32.0, 0.0, 0.0], &roles)).collect();
    let object = Some(fantasymapcraft_base::ObjectId::from_raw(9).unwrap());
    let opacity = fantasymapcraft_derive::Opacity::OPAQUE;
    let many = Item::Group { layer: CoreKind::WorldTerrain, object, consequence: false, opacity, clip, items: strips };
    let (many, one) = (list(vec![many], defs), list(vec![fill(outline, LAND)], Defs::default()));
    let area = area(128, 128);
    let worst = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst(super::render_in(&many, area, 128, 128).rgba(), super::render_in(&one, area, 128, 128).rgba()) <= 2);
    assert!(worst(&rendered(&bytes(&many, area), 128), &rendered(&bytes(&one, area), 128)) <= 3);
    let mut svg = super::VecSink::default();
    fantasymapcraft_render::write_svg(&many, area, &mut svg, &CancelToken::new(), &NoProgress).unwrap();
    let svg = String::from_utf8(svg.0).unwrap();
    assert!(svg.contains("<mask id=\"mask0\"") && svg.contains("<g mask=\"url(#mask0)\"") && !svg.contains("clip-path"), "{svg}");
}
