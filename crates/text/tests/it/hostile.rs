//! The hostile-input and limits sweep: every setting is bounded before work; malformed fonts,
//! empty and huge text, absurd sizes and curves are refused or laid out, never a panic or a hang.

use std::sync::Arc;

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_text::{Anchor, Face, FontSet, LayoutWarning, MAX_FACES, MAX_FONT_BYTES, TextBudget, TextError, TextStyle, layout};

use crate::{Q, Stream, font_bytes, fonts, grid, style, table_range};

fn refused_as<T: std::fmt::Debug>(result: Result<T, TextError>, setting: &str) {
    match result {
        Err(TextError::Parameter { name, .. }) => assert_eq!(name, setting),
        other => panic!("{setting}: expected a refusal naming it, got {other:?}"),
    }
}

fn origin() -> Anchor<'static> {
    Anchor::Point(GridPoint::new(0, 0))
}

#[test]
fn every_setting_out_of_range_is_refused_by_name() {
    let (limits, budget, set) = (Limits::default(), TextBudget::default(), fonts());
    let line = [grid(0.0, 0.0), grid(100.0, 0.0)];
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e9, 1e12] {
        let base = style(10.0);
        for (name, s) in [
            ("size", TextStyle { size: Mu(v), ..base }),
            ("tracking", TextStyle { tracking: v, ..base }),
            ("leading", TextStyle { leading: v, ..base }),
            ("weight", TextStyle { weight: v, ..base }),
            ("halo", TextStyle { halo: v, ..base }),
        ] {
            refused_as(layout("Name", &s, &set, &origin(), &limits, &budget), name);
        }
        refused_as(layout("Name", &base, &set, &Anchor::Curve { points: &line, offset: v, flip: false }, &limits, &budget), "offset");
        refused_as(layout("Name", &base, &set, &origin(), &limits, &TextBudget { tolerance_em: v, ..budget }), "tolerance_em");
    }
    // Sizes too small to see and too large to be a label are refused, not drawn.
    for v in [0.0, 1e-6, 1e5] {
        refused_as(layout("Name", &style(v), &set, &origin(), &limits, &budget), "size");
    }
}

#[test]
fn labels_past_the_budget_are_refused_before_work() {
    let (limits, budget, set, s) = (Limits::default(), TextBudget::default(), fonts(), style(10.0));
    assert_eq!(layout("", &s, &set, &origin(), &limits, &budget), Err(TextError::NoText));
    let huge = "Name ".repeat(100_000);
    assert!(matches!(layout(&huge, &s, &set, &origin(), &limits, &budget), Err(TextError::TooMuchText { .. })));
    // Raising the budget past the crate's ceiling does not lift it.
    let unbounded = TextBudget { max_text_bytes: usize::MAX, max_lines: usize::MAX, max_clusters: usize::MAX, max_curve_points: usize::MAX, ..budget };
    assert!(matches!(layout(&huge, &s, &set, &origin(), &limits, &unbounded), Err(TextError::TooMuchText { .. })));
    let lines = "a\n".repeat(40);
    assert!(matches!(layout(&lines, &s, &set, &origin(), &limits, &budget), Err(TextError::TooManyLines { .. })));
    let small = TextBudget { max_clusters: 8, ..budget };
    assert!(matches!(layout("Nine chars", &s, &set, &origin(), &limits, &small), Err(TextError::TooManyClusters { .. })));
    assert!(layout("Eight ch", &s, &set, &origin(), &limits, &small).is_ok());
    let many: Vec<GridPoint> = (0..5000).map(|i| GridPoint::new(i * Q, 0)).collect();
    assert!(matches!(
        layout("Name", &s, &set, &Anchor::Curve { points: &many, offset: 0.0, flip: false }, &limits, &budget),
        Err(TextError::TooManyCurvePoints { .. })
    ));
    for points in [vec![], vec![grid(1.0, 1.0)], vec![grid(1.0, 1.0); 3]] {
        assert_eq!(layout("Name", &s, &set, &Anchor::Curve { points: &points, offset: 0.0, flip: false }, &limits, &budget), Err(TextError::TooFewCurvePoints));
    }
    // Outside the map's extent: the anchor, a curve point, or glyphs that would run past the edge.
    let edge = 1_000_000 * Q;
    assert!(matches!(layout("Name", &s, &set, &Anchor::Point(GridPoint::new(edge + 1, 0)), &limits, &budget), Err(TextError::Geom(_))));
    let off = [GridPoint::new(0, 0), GridPoint::new(i64::MAX, 0)];
    assert!(matches!(layout("Name", &s, &set, &Anchor::Curve { points: &off, offset: 0.0, flip: false }, &limits, &budget), Err(TextError::Geom(_))));
    assert!(matches!(layout("Name", &style(5000.0), &set, &Anchor::Point(GridPoint::new(edge - Q, 0)), &limits, &budget), Err(TextError::Geom(_))));
    // Font sets: none, or too many.
    assert!(matches!(FontSet::new(Vec::new()), Err(TextError::FaceCount { .. })));
    let face = Arc::new(Face::from_static(font_bytes("Noto Sans Hebrew", "Regular"), 0).unwrap());
    assert!(matches!(FontSet::new(vec![face; MAX_FACES + 1]), Err(TextError::FaceCount { .. })));
    assert!(matches!(Face::new(vec![0; MAX_FONT_BYTES + 1], 0), Err(TextError::FontTooLarge { .. })));
}

#[test]
fn malformed_font_bytes_are_refused_or_lay_out() {
    let real = font_bytes("Noto Sans Hebrew", "Regular");
    let mut stream = Stream::new(0xf0);
    let mut inputs: Vec<Vec<u8>> = vec![Vec::new(), b"not a font".to_vec(), vec![0; 12], b"OTTO".to_vec(), b"ttcf\0\x01\0\0\0\0\0\x02".to_vec()];
    for cut in [4usize, 12, 64, 300, 1000, real.len() / 3, real.len() / 2, real.len() - 1] {
        inputs.push(real[..cut].to_vec());
    }
    for _ in 0..40 {
        let mut bytes = real.to_vec();
        for _ in 0..1 + stream.word() % 64 {
            let at = (stream.word() % bytes.len() as u64) as usize;
            bytes[at] = stream.word() as u8;
        }
        inputs.push(bytes);
    }
    for bytes in inputs {
        lay_out_any(bytes);
    }
    // The real face at an index it does not have.
    assert!(matches!(Face::from_static(real, 3), Err(TextError::NotAFont { index: 3 })));
}

/// Whatever the bytes, a face is refused or a label in it is laid out or refused; a laid-out label
/// reports what it could not draw.
fn lay_out_any(bytes: Vec<u8>) {
    let Ok(face) = Face::new(bytes, 0) else { return };
    let Ok(set) = FontSet::new(vec![Arc::new(face)]) else { return };
    let line = [grid(0.0, 0.0), grid(60.0, -10.0), grid(120.0, 0.0)];
    for anchor in [Anchor::Point(GridPoint::new(0, 0)), Anchor::Curve { points: &line, offset: 0.5, flip: false }] {
        if let Ok(l) = layout("עיר Ab", &style(10.0), &set, &anchor, &Limits::default(), &TextBudget::default()) {
            let missing = l.warnings.iter().any(|w| matches!(w, LayoutWarning::MissingGlyphs { .. }));
            assert_eq!(l.clusters.iter().any(|c| c.missing && !c.text.is_empty()), missing, "missing glyphs and their report agree");
        }
    }
}

#[test]
fn hammered_font_bytes_never_panic() {
    let seed = font_bytes("Noto Sans Hebrew", "Regular");
    hammer(&HammerConfig::new("text fonts", 300), seed, |bytes| lay_out_any(bytes.to_vec()));
}

#[test]
fn absurd_sizes_and_curves_are_laid_out_or_refused() {
    let (limits, budget, set) = (Limits::default(), TextBudget::default(), fonts());
    // The smallest size collapses on the grid; the largest is laid out in full.
    for size in [fantasymapcraft_text::MIN_SIZE_MU, fantasymapcraft_text::MAX_SIZE_MU] {
        let l = layout("Ab עי", &style(size), &set, &origin(), &limits, &budget).unwrap();
        assert_eq!(l.clusters.len(), 5);
    }
    let mut stream = Stream::new(0xabc);
    let curves: Vec<Vec<GridPoint>> = vec![
        // A zig-zag of single quanta, a curve that doubles back on itself, one far longer than its
        // label, one far shorter, and seeded scribbles.
        (0..200).map(|i| GridPoint::new(i, i % 2)).collect(),
        vec![grid(0.0, 0.0), grid(100.0, 0.0), grid(0.0, 0.0), grid(100.0, 0.0)],
        vec![grid(-900_000.0, 0.0), grid(900_000.0, 0.0)],
        vec![grid(0.0, 0.0), grid(0.001, 0.0)],
    ]
    .into_iter()
    .chain((0..20).map(|_| (0..2 + stream.word() % 30).map(|_| grid(stream.range(-50.0, 50.0), stream.range(-50.0, 50.0))).collect()))
    .collect();
    for (i, points) in curves.iter().enumerate() {
        for offset in [-8.0, 0.0, 3.0] {
            let s = TextStyle { halo: 0.2, ..style(4.0) };
            match layout("Scribble\nתל 2", &s, &set, &Anchor::Curve { points, offset, flip: false }, &limits, &budget) {
                Ok(l) => assert_eq!(l.clusters.len(), 12, "curve {i}: every cluster is placed"),
                Err(e) => assert!(matches!(e, TextError::TooFewCurvePoints | TextError::Geom(_)), "curve {i}: {e:?}"),
            }
        }
    }
}

#[test]
fn glyph_geometry_is_counted_against_one_budget_before_work() {
    // A face whose every glyph fits the boolean budget on its own, in a label that does not: the
    // label's vertices are counted as they are drawn, and it is refused before the union.
    let (limits, set) = (Limits::default(), fonts());
    let fine = TextBudget { tolerance_em: fantasymapcraft_text::MIN_TOLERANCE_EM, ..TextBudget::default() };
    let s = style(200.0);
    let one = layout("@", &s, &set, &origin(), &limits, &fine).unwrap();
    let per_glyph: usize = one.ink.rings().map(|r| r.points().len()).sum();
    let tight = TextBudget { boolean: fantasymapcraft_geom::BooleanBudget { max_vertices: per_glyph * 3, ..fine.boolean }, ..fine };
    assert!(layout("@", &s, &set, &origin(), &limits, &tight).is_ok(), "one glyph fits");
    assert!(matches!(layout("@@@@@@@@", &s, &set, &origin(), &limits, &tight), Err(TextError::TooManyVertices { .. })));
}

/// A TrueType font built here, byte by byte (our own fixture: no outline from any real font):
/// glyph 1, mapped from 'A', is `contours` hairpins, each a quadratic curve out to a far control
/// point and the same curve back, so it encloses nothing however finely it is flattened.
fn hairpin_font(contours: u16) -> Vec<u8> {
    let be16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_be_bytes());
    let be32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_be_bytes());
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[40..42].copy_from_slice(&1000u16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&1000u16.to_be_bytes()); // yMax
    head[50..52].copy_from_slice(&1u16.to_be_bytes()); // long loca
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800u16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
    let mut maxp = Vec::new();
    be32(&mut maxp, 0x0001_0000);
    for v in [2, 4 * contours, contours, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0] {
        be16(&mut maxp, v);
    }
    let mut hmtx = Vec::new();
    for v in [500u16, 0, 1000, 0] {
        be16(&mut hmtx, v);
    }
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        be16(&mut cmap, v);
    }
    be32(&mut cmap, 12);
    // Format 4: 'A' to glyph 1, and the closing segment.
    for v in [4u16, 32, 0, 4, 4, 1, 0, 0x41, 0xFFFF, 0, 0x41, 0xFFFF, 1u16.wrapping_sub(0x41), 1, 0, 0] {
        be16(&mut cmap, v);
    }
    let mut glyph = Vec::new();
    be16(&mut glyph, contours);
    for v in [0u16, 0, 1000, 1000] {
        be16(&mut glyph, v);
    }
    for c in 0..contours {
        be16(&mut glyph, 4 * c + 3);
    }
    be16(&mut glyph, 0);
    for _ in 0..contours {
        glyph.extend_from_slice(&[1, 0, 1, 0]);
    }
    // Each hairpin: out from (0, 0) to (1000, 0) round (500, 1000), and back the same way.
    for (k, axis) in [[0i16, 500, 500, -500], [0, 1000, -1000, 1000]].iter().enumerate() {
        for c in 0..contours {
            for (i, d) in axis.iter().enumerate() {
                // The first point of each later contour starts again from (0, 0).
                let d = if c > 0 && i == 0 { if k == 0 { -500 } else { -1000 } } else { *d };
                glyph.extend_from_slice(&d.to_be_bytes());
            }
        }
    }
    let mut loca = Vec::new();
    for v in [0u32, 0, glyph.len() as u32] {
        be32(&mut loca, v);
    }
    let tables: [(&[u8; 4], Vec<u8>); 7] =
        [(b"cmap", cmap), (b"glyf", glyph), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx), (b"loca", loca), (b"maxp", maxp)];
    let mut font = Vec::new();
    be32(&mut font, 0x0001_0000);
    for v in [7u16, 64, 2, 48] {
        be16(&mut font, v);
    }
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        font.extend_from_slice(*tag);
        be32(&mut font, 0);
        be32(&mut font, offset as u32);
        be32(&mut font, data.len() as u32);
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * tables.len() + body.len();
    }
    font.extend(body);
    font
}

#[test]
fn glyphs_that_resolve_to_nothing_are_charged_what_they_were_flattened_into() {
    // Every hairpin glyph resolves to nothing, but each was flattened into thousands of points:
    // a long label of them is refused part way, before it is kept, not drawn for free.
    let (limits, s) = (Limits::default(), style(100.0));
    let set = FontSet::new(vec![Arc::new(Face::new(hairpin_font(20), 0).unwrap())]).unwrap();
    let fine = TextBudget { tolerance_em: fantasymapcraft_text::MIN_TOLERANCE_EM, ..TextBudget::default() };
    let one = layout("A", &s, &set, &origin(), &limits, &fine).unwrap();
    assert!(one.ink.is_empty() && one.glyphs.len() == 1, "a hairpin encloses nothing");
    let tight = TextBudget { boolean: fantasymapcraft_geom::BooleanBudget { max_vertices: 20_000, ..fine.boolean }, ..fine };
    assert!(layout("A", &s, &set, &origin(), &limits, &tight).is_ok(), "one glyph is within the budget");
    let many = "A".repeat(60);
    assert!(matches!(layout(&many, &s, &set, &origin(), &limits, &tight), Err(TextError::TooManyVertices { .. })));
}

#[test]
fn a_glyph_placed_twice_past_the_budget_is_refused_before_the_second_is_kept() {
    // One glyph takes about 0.6 of the budget: alone it fits, twice it does not, and the label is
    // refused as its second glyph is drawn (a refusal of the union would be a geometry error).
    let (limits, set) = (Limits::default(), fonts());
    let fine = TextBudget { tolerance_em: fantasymapcraft_text::MIN_TOLERANCE_EM, ..TextBudget::default() };
    let s = style(200.0);
    let one = layout("@", &s, &set, &origin(), &limits, &fine).unwrap();
    let per_glyph: usize = one.ink.rings().map(|r| r.points().len()).sum();
    let tight = TextBudget { boolean: fantasymapcraft_geom::BooleanBudget { max_vertices: per_glyph * 5 / 3, ..fine.boolean }, ..fine };
    assert!(layout("@", &s, &set, &origin(), &limits, &tight).is_ok(), "one glyph fits");
    assert!(matches!(layout("@@", &s, &set, &origin(), &limits, &tight), Err(TextError::TooManyVertices { .. })));
}

#[test]
fn a_damaged_glyph_is_unreadable_but_keeps_its_place() {
    // Damage a copy of the Hebrew face at runtime: flip `head`'s indexToLocFormat, so every
    // glyph offset is misread and no outline can be drawn whole. Shaping reads no loca data, so
    // the damaged label's glyphs, clusters and advances are the sound face's, with empty outlines.
    let raw = font_bytes("Noto Sans Hebrew", "Regular");
    let (head, _) = table_range(raw, b"head");
    let mut damaged = raw.to_vec();
    let format: i16 = if i16::from_be_bytes([raw[head + 50], raw[head + 51]]) == 0 { 1 } else { 0 };
    damaged[head + 50..head + 52].copy_from_slice(&format.to_be_bytes());
    let lay = |face: Face| {
        let set = FontSet::new(vec![Arc::new(face)]).unwrap();
        layout("אבג", &style(10.0), &set, &origin(), &Limits::default(), &TextBudget::default()).unwrap()
    };
    let (sound, broken) = (lay(Face::from_static(raw, 0).unwrap()), lay(Face::new(damaged, 0).unwrap()));
    let mut named: Vec<(usize, char)> = broken
        .warnings
        .iter()
        .find_map(|w| match w {
            LayoutWarning::UnreadableGlyphs { chars } => Some(chars.clone()),
            _ => None,
        })
        .expect("unreadable glyphs are reported");
    named.sort_unstable();
    assert_eq!(named, "אבג".char_indices().collect::<Vec<_>>());
    assert!(!broken.warnings.iter().any(|w| matches!(w, LayoutWarning::MissingGlyphs { .. })), "{:?}", broken.warnings);
    // The same glyphs in the same clusters, drawing nothing where the sound face draws, and the
    // pen still steps by the sound advances.
    assert_eq!(broken.glyphs.iter().map(|g| g.id).collect::<Vec<_>>(), sound.glyphs.iter().map(|g| g.id).collect::<Vec<_>>());
    assert!(sound.glyphs.iter().all(|g| !g.outline.is_empty()) && broken.glyphs.iter().all(|g| g.outline.is_empty()));
    assert_eq!(
        broken.clusters.iter().map(|c| (c.text.clone(), c.start, c.advance)).collect::<Vec<_>>(),
        sound.clusters.iter().map(|c| (c.text.clone(), c.start, c.advance)).collect::<Vec<_>>()
    );
}
