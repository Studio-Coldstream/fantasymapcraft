//! E5.1, shaping (N-S-11): clusters are never split, the bidi order is kept, and missing glyphs
//! are reported.

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_text::{Anchor, Face, FontSet, Layout, LayoutWarning, TextBudget, layout};
use unicode_segmentation::UnicodeSegmentation;

use crate::{along, arc, at, font_bytes, style, table_range};

/// The texts: decomposed accents, Latin ligatures, Devanagari conjuncts with vowel signs, joined
/// Arabic, pointed Hebrew, and all of them on one line.
const TEXTS: [&str; 6] = ["Cafe\u{301} Gru\u{308}n", "fjord office ffle", "क्षत्रिय नगरी", "سلام عليكم", "שָׁלוֹם", "Saint-Ce\u{301}re קִרְיָה क्षेत्र مدينة"];

/// The clusters' byte ranges cover the text's non-line-break bytes exactly once.
fn partition(text: &str, l: &Layout) {
    let mut covered = vec![0u8; text.len()];
    for c in &l.clusters {
        for b in c.text.clone() {
            covered[b] += 1;
        }
    }
    for (b, n) in covered.iter().enumerate() {
        let expected = u8::from(text.as_bytes()[b] != b'\n');
        assert_eq!(*n, expected, "{text:?}: byte {b} is in {n} clusters");
    }
}

#[test]
fn clusters_are_never_split() {
    let curve = arc(0.0, 400.0, 400.0, 0.62, 0.88);
    for text in TEXTS {
        let boundaries: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).chain([text.len()]).collect();
        for l in [at(text, &style(20.0)), along(text, &style(20.0), &curve)] {
            partition(text, &l);
            for c in &l.clusters {
                // A cluster starts and ends between graphemes: a base keeps its marks, a conjunct
                // its parts.
                assert!(boundaries.contains(&c.text.start) && boundaries.contains(&c.text.end), "{text:?}: cluster {:?} splits a grapheme", c.text);
                // Every glyph of the cluster is drawn by the cluster's one frame: within its box,
                // grown by an em for marks that overhang.
                let along = [(c.end[0] - c.start[0]) / c.advance.0.max(1e-9), (c.end[1] - c.start[1]) / c.advance.0.max(1e-9)];
                for g in &l.glyphs[c.glyphs.clone()] {
                    for p in g.outline.rings().flat_map(|r| r.points()) {
                        let (x, y) = (p.x as f64 / 1024.0 - c.start[0], p.y as f64 / 1024.0 - c.start[1]);
                        let u = x * along[0] + y * along[1];
                        let v = x * along[1] - y * along[0];
                        assert!(u > -20.0 && u < c.advance.0 + 20.0 && v > -30.0 && v < 40.0, "{text:?}: a glyph of cluster {:?} leaves its frame", c.text);
                    }
                }
            }
            // Nothing in these texts is missing from the set.
            assert!(!l.warnings.iter().any(|w| matches!(w, LayoutWarning::MissingGlyphs { .. })), "{text:?}: {:?}", l.warnings);
        }
    }
    // Marks join their base in one cluster, and Arabic letters shape to joined forms: the word
    // shaped alone has other glyphs than its letters shaped one by one.
    let accent = at("e\u{301}", &style(20.0));
    assert_eq!(accent.clusters.len(), 1);
    let word = at("سلم", &style(20.0));
    let letters: Vec<u32> = ["س", "ل", "م"].iter().flat_map(|c| at(c, &style(20.0)).glyphs.into_iter().map(|g| g.id)).collect();
    let mut joined: Vec<u32> = word.glyphs.iter().map(|g| g.id).collect();
    joined.reverse();
    assert_ne!(joined, letters, "Arabic letters did not join");
}

/// Clusters left to right as placed at a point.
fn visual(l: &Layout) -> Vec<(usize, bool, f64)> {
    let mut v: Vec<(usize, bool, f64)> = l.clusters.iter().map(|c| (c.text.start, c.rtl, c.start[0])).collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}

#[test]
fn mixed_direction_text_keeps_its_order() {
    // A left-to-right line with a Hebrew name in it: Latin reads left to right, the Hebrew right to
    // left, and the Hebrew stays between the Latin words around it.
    let text = "Port שַׁעַר הַדָּגִים East";
    let hebrew = text.find('ש').unwrap()..text.find(" East").unwrap();
    for l in [at(text, &style(20.0)), along(text, &style(20.0), &arc(0.0, 2000.0, 2000.0, 0.7, 0.8))] {
        partition(text, &l);
        let v = visual(&l);
        let order: Vec<usize> = v.iter().map(|c| c.0).collect();
        let first_hebrew = order.iter().position(|b| hebrew.contains(b)).unwrap();
        let last_hebrew = order.iter().rposition(|b| hebrew.contains(b)).unwrap();
        assert!(order[..first_hebrew].iter().all(|b| *b < hebrew.start), "Latin before the name: {order:?}");
        assert!(order[last_hebrew + 1..].iter().all(|b| *b >= hebrew.end), "Latin after the name: {order:?}");
        assert!(order[..first_hebrew].windows(2).all(|w| w[0] < w[1]), "Latin reads left to right");
        let name: Vec<usize> = order[first_hebrew..=last_hebrew].iter().copied().filter(|b| hebrew.contains(b)).collect();
        assert!(name.windows(2).all(|w| w[0] > w[1]), "the Hebrew reads right to left: {name:?}");
        assert!(
            v.iter().filter(|c| hebrew.contains(&c.0) && text[c.0..].starts_with(|ch: char| !ch.is_whitespace())).all(|c| c.1),
            "Hebrew clusters are right to left"
        );
    }
    // A right-to-left line with a number in it: the line's first word is rightmost, and the
    // number's digits still read left to right.
    let text = "שער 1234";
    let v = visual(&at(text, &style(20.0)));
    let order: Vec<usize> = v.iter().map(|c| c.0).collect();
    assert_eq!(*order.last().unwrap(), 0, "the first word is rightmost: {order:?}");
    let digits: Vec<usize> = order.iter().copied().filter(|b| text.as_bytes()[*b].is_ascii_digit()).collect();
    assert!(digits.len() == 4 && digits.windows(2).all(|w| w[0] < w[1]), "digits read left to right: {digits:?}");
    assert!(order.iter().position(|b| *b == digits[0]).unwrap() < order.iter().position(|b| *b == 0).unwrap());
}

#[test]
fn missing_glyphs_are_reported() {
    // Tifinagh and Han are in no face of the set; Hebrew comes from a fallback face.
    let text = "Tamazgha ⵜⴰ 東 עיר";
    let l = at(text, &style(20.0));
    let (missing, boxed): (Vec<(usize, char)>, bool) = l
        .warnings
        .iter()
        .find_map(|w| match w {
            LayoutWarning::MissingGlyphs { chars, boxed } => Some((chars.clone(), *boxed)),
            _ => None,
        })
        .expect("missing characters are reported");
    let expected: Vec<(usize, char)> = text.char_indices().filter(|(_, c)| matches!(c, 'ⵜ' | 'ⴰ' | '東')).collect();
    assert_eq!(missing, expected);
    assert!(boxed, "the face's missing glyph has a box, and the report says so");
    // They still take their place, drawn as the face's missing-glyph box, never dropped.
    partition(text, &l);
    for (b, _) in &expected {
        let c = l.clusters.iter().find(|c| c.text.contains(b)).unwrap();
        assert!(c.missing && c.advance.0 > 0.0);
        assert!(l.glyphs[c.glyphs.clone()].iter().any(|g| g.id == 0 && !g.outline.is_empty()), "the box is drawn");
    }
    // Covered text, from any face of the set, is not reported.
    let covered = at("Tamazgha עיר", &style(20.0));
    assert!(covered.warnings.is_empty(), "{:?}", covered.warnings);
    // In a cluster with a missing glyph, only the characters no face has are named: a covered
    // accent on an uncovered base is not.
    let l = at("Ta ⵜ\u{301}", &style(20.0));
    let named: Vec<char> = l
        .warnings
        .iter()
        .find_map(|w| match w {
            LayoutWarning::MissingGlyphs { chars, .. } => Some(chars.iter().map(|(_, c)| *c).collect()),
            _ => None,
        })
        .unwrap();
    assert_eq!(named, vec!['ⵜ']);
}

#[test]
fn a_blank_missing_glyph_is_reported_unboxed() {
    // The Hebrew stand-in's missing glyph is a box. Empty glyph 0 in a copy of its bytes (its
    // loca span set to the span's start, in the face's own loca format): the same missing
    // character is then reported blank instead of boxed, at the same advance.
    let raw = font_bytes("Noto Sans Hebrew", "Regular");
    let (head, _) = table_range(raw, b"head");
    let (loca, _) = table_range(raw, b"loca");
    let mut blank = raw.to_vec();
    if i16::from_be_bytes([raw[head + 50], raw[head + 51]]) == 0 {
        blank[loca + 2..loca + 4].copy_from_slice(&raw[loca..loca + 2]);
    } else {
        blank[loca + 4..loca + 8].copy_from_slice(&raw[loca..loca + 4]);
    }
    let lay = |face: Face| {
        let set = FontSet::new(vec![Arc::new(face)]).unwrap();
        layout("ⵜ", &style(20.0), &set, &Anchor::Point(GridPoint::new(0, 0)), &Limits::default(), &TextBudget::default()).unwrap()
    };
    let report = |l: &Layout| {
        l.warnings
            .iter()
            .find_map(|w| match w {
                LayoutWarning::MissingGlyphs { chars, boxed } => Some((chars.clone(), *boxed)),
                _ => None,
            })
            .expect("missing characters are reported")
    };
    let (boxed, blanked) = (lay(Face::from_static(raw, 0).unwrap()), lay(Face::new(blank, 0).unwrap()));
    assert_eq!(report(&boxed), (vec![(0, 'ⵜ')], true), "the sound face's missing glyph is a box");
    assert_eq!(report(&blanked), (vec![(0, 'ⵜ')], false), "a blank missing glyph is left blank, and the report says so");
    assert!(!boxed.glyphs[0].outline.is_empty() && blanked.glyphs[0].outline.is_empty());
    assert!(
        !blanked.warnings.iter().any(|w| matches!(w, LayoutWarning::UnreadableGlyphs { .. })),
        "a blank glyph is read as blank, not as an outline that could not be read"
    );
    assert_eq!(blanked.clusters[0].advance, boxed.clusters[0].advance);
}

#[test]
fn negative_tracking_and_lone_marks_stay_upright_and_inside_the_footprint() {
    let line = [crate::grid(0.0, 0.0), crate::grid(400.0, 0.0)];
    let arch = arc(0.0, 400.0, 400.0, 0.62, 0.88);
    for (text, tracking) in [("ill", -0.5), ("Wave", 1.0), ("\u{301}ab", 0.0), ("\u{301}", 0.0), ("Tilt ill", -0.4)] {
        let s = fantasymapcraft_text::TextStyle { tracking, halo: 0.1, ..style(20.0) };
        for l in [at(text, &s), along(text, &s, &line), along(text, &s, &arch)] {
            // Every cluster reads upright: its baseline runs left to right, and its ink rises
            // above it (the letters here have no descenders).
            for c in &l.clusters {
                assert!(c.end[0] >= c.start[0], "{text:?} {tracking}: cluster {:?} runs backwards", c.text);
                for g in &l.glyphs[c.glyphs.clone()] {
                    if let Some(b) = g.outline.bounds() {
                        let base = c.start[1].max(c.end[1]);
                        assert!((b.max().y as f64) / 1024.0 <= base + 2.0, "{text:?} {tracking}: cluster {:?} hangs upside down", c.text);
                    }
                }
            }
            // The footprint holds the ink and the halo, whatever the spacing.
            let limits = fantasymapcraft_base::Limits::default();
            let budget = fantasymapcraft_geom::BooleanBudget::default();
            for region in [&l.ink, l.halo.as_ref().unwrap()] {
                let outside = fantasymapcraft_geom::boolean(region, &l.footprint, fantasymapcraft_geom::BoolOp::Difference, &limits, &budget).unwrap();
                assert!(outside.is_empty(), "{text:?} {tracking}: {} twice-area outside the footprint", outside.twice_area());
            }
            assert!(!l.warnings.iter().any(|w| matches!(w, LayoutWarning::TooTight { .. })), "{text:?} {tracking}: {:?}", l.warnings);
        }
    }
}

#[test]
fn tracking_is_skipped_inside_joining_scripts() {
    // Arabic letters join, so no tracking is added between their clusters: at nonzero tracking
    // every cluster starts and advances exactly as at zero tracking. (The set's Arabic stand-in
    // covers these texts.)
    for text in ["سلام", "سلام عليكم"] {
        let zero = at(text, &style(20.0));
        for tracking in [0.5, -0.3] {
            let l = at(text, &fantasymapcraft_text::TextStyle { tracking, ..style(20.0) });
            assert_eq!(
                l.clusters.iter().map(|c| c.start).collect::<Vec<_>>(),
                zero.clusters.iter().map(|c| c.start).collect::<Vec<_>>(),
                "{text:?} at tracking {tracking}: a cluster moved"
            );
            assert_eq!(
                l.clusters.iter().map(|c| c.advance).collect::<Vec<_>>(),
                zero.clusters.iter().map(|c| c.advance).collect::<Vec<_>>(),
                "{text:?} at tracking {tracking}: an advance changed"
            );
        }
    }
    // Outside a joining script tracking does move the clusters, so the comparison above is not
    // vacuous.
    let zero = at("abc", &style(20.0));
    let moved = at("abc", &fantasymapcraft_text::TextStyle { tracking: 0.5, ..style(20.0) });
    assert_ne!(
        moved.clusters.iter().map(|c| c.start).collect::<Vec<_>>(),
        zero.clusters.iter().map(|c| c.start).collect::<Vec<_>>(),
        "Latin at nonzero tracking is placed as at zero tracking"
    );
}

/// Each cluster's text with the face it is drawn in, in logical order.
fn faces_of(text: &str, l: &Layout) -> Vec<(String, usize)> {
    let mut clusters: Vec<_> = l.clusters.iter().map(|c| (c.text.start, text[c.text.clone()].to_owned(), c.face)).collect();
    clusters.sort();
    clusters.into_iter().map(|(_, t, f)| (t, f)).collect()
}

/// A letter the first face lacks is drawn in a fallback face, and the letters after it go back to
/// the first face that has them, even when the fallback face has them too (#859). Spaces and
/// punctuation between two fallback letters stay in their face; between a fallback letter and the
/// first face's, they are in the first face. A base and its marks stay in one face.
#[test]
fn letters_after_a_fallback_letter_go_back_to_the_first_face() {
    // Source Serif 4 has no Devanagari; Noto Sans Devanagari has Latin as well.
    let faces = [("Source Serif 4", "Regular"), ("Noto Sans Devanagari", "Regular")].map(|(f, s)| Arc::new(Face::from_static(font_bytes(f, s), 0).unwrap()));
    assert!(!faces[0].has_char('क') && "onFe ,.".chars().all(|c| faces[1].has_char(c)), "the test needs a fallback face with Latin");
    let fonts = FontSet::new(faces.into()).unwrap();
    let lay = |text: &str| {
        faces_of(text, &layout(text, &style(20.0), &fonts, &Anchor::Point(GridPoint::new(0, 0)), &Limits::default(), &TextBudget::default()).unwrap())
    };

    let text = "Hold Kaकon Fen";
    let got = lay(text);
    assert!(got.iter().all(|(t, f)| *f == usize::from(t.contains('क'))), "only the Devanagari letter is in the fallback face: {got:?}");

    // Between two fallback words, the space and the comma stay in their face, so the gap is as
    // wide as the words' own; a space next to a Latin word is in the first face.
    let text = "कक, कक Fen.";
    let got = lay(text);
    let space_before_fen = got.iter().rposition(|(t, _)| t == " ").unwrap();
    for (i, (t, f)) in got.iter().enumerate() {
        let fallback = t.contains('क') || (t == "," || t == " ") && i < space_before_fen;
        assert_eq!(*f, usize::from(fallback), "{t:?} in {got:?}");
    }

    // A base and its combining mark go together, into the first face that has both.
    let text = "ab\u{915}\u{93F}cd";
    let got = lay(text);
    assert!(got.iter().any(|(t, f)| t == "\u{915}\u{93F}" && *f == 1) && got.iter().filter(|(t, _)| t.is_ascii()).all(|(_, f)| *f == 0), "{got:?}");

    // Mixed direction, the crate's own chain: Hebrew words (and the comma between them) in the
    // Hebrew face, the Latin after them back in the first.
    let text = "Port שַׁעַר, הַדָּגִים East";
    let got = faces_of(text, &at(text, &style(20.0)));
    let hebrew = text.find('ש').unwrap()..text.find(" East").unwrap();
    let mut at_byte = 0;
    for (t, f) in &got {
        let start = text[at_byte..].find(t.as_str()).unwrap() + at_byte;
        at_byte = start + t.len();
        let expected = usize::from(hebrew.contains(&start));
        assert_eq!(*f, expected, "{t:?} at {start} in {got:?}");
    }
}
