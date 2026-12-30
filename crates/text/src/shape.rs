//! A line of text to shaped clusters in visual order. The run shaping is adapted from
//! storytold/craft-libs @ 2d9d096, `crates/font-catalog/src/shape.rs` (`shape_run`), MIT OR
//! Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: harfrust 0.16's `ShaperFont` and `shape` in place of 0.13's `Shaper`
//! and plan callback; no case or digit mapping, language or user features (the text styles of TE3
//! bring them); the glyphs grouped into clusters with their byte ranges, and missing glyphs
//! recorded instead of returned as plain glyph 0.
//!
//! **The steps.** (1) The line's bidi levels (UAX #9, `craft-text`) give its runs of one
//! direction, left to right as displayed. (2) Each run is cut where the face changes: a grapheme
//! (UAX #29) takes the first face of the set that has all its characters, else the first that has
//! its first character, so a base and its marks are never split between faces, and a letter after
//! one drawn in a fallback face goes back to the first face that has it (#859), except inside a
//! word of a script whose letters join (Arabic and the like), where a letter stays in the face of
//! the one before while that face has it. A grapheme with no letter or digit (spaces,
//! punctuation, signs) goes with its neighbours instead: it keeps the
//! face of the grapheme before it when the next letter or digit of the run is in that face too, or
//! when it ends the run, and takes the next one's face when it starts the run, as long as that
//! face has it; else it takes its own. So "λλ λλ" in a fallback face keeps its space in that face
//! (a space as wide as its words'), and a space between a fallback word and the style's own face
//! is in the style's own. A grapheme no face has keeps the face before it (its box drawn there).
//! (3) Each piece is shaped by HarfRust in its
//! direction, with the text around it as context (so Arabic joins across a face change), at
//! HarfRust's default cluster level (monotone graphemes: a cluster is never smaller than a
//! grapheme). (4) Glyphs with one cluster value form a [`ShapedCluster`]; its bytes run to the next
//! cluster's start in logical order. A right-to-left run's pieces are taken from its logical end,
//! and HarfRust gives each piece's glyphs left to right, so the line comes out in visual order.
//!
//! Everything is in font units (integers): shaping depends on no floating-point maths library.

use std::ops::Range;

use craft_text::bidi::{Direction as BidiDirection, Paragraph};
use harfrust::{Buffer, Direction, Script, ShapeOptions, ShaperFont};
use unicode_segmentation::UnicodeSegmentation;

use crate::font::FontSet;

/// One glyph of a cluster, in its face's font units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShapedGlyph {
    pub id: u32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub x_advance: i32,
}

/// The glyphs of one cluster: the unit a curve places rigidly.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShapedCluster {
    /// Bytes of the label's text this cluster draws, in logical order.
    pub text: Range<usize>,
    /// Index of the face in the set.
    pub face: usize,
    pub rtl: bool,
    /// Its script joins its letters (Arabic and the like): no tracking is added inside its runs.
    pub joining: bool,
    /// Glyphs left to right.
    pub glyphs: Vec<ShapedGlyph>,
    /// Some glyph is the face's missing glyph (glyph 0).
    pub missing: bool,
}

impl ShapedCluster {
    /// The cluster's advance in font units.
    pub fn advance(&self) -> i64 {
        self.glyphs.iter().map(|g| i64::from(g.x_advance)).sum()
    }
}

/// Scripts whose letters join, so letter spacing would break them (HP-07 §4.3).
const JOINING: &[Script] = &[
    Script::ADLAM,
    Script::ARABIC,
    Script::HANIFI_ROHINGYA,
    Script::MANDAIC,
    Script::MANICHAEAN,
    Script::MONGOLIAN,
    Script::NKO,
    Script::PHAGS_PA,
    Script::PSALTER_PAHLAVI,
    Script::SOGDIAN,
    Script::SYRIAC,
];

/// Characters that never need a glyph of their own: joiners, marks of direction, variation
/// selectors. They do not decide a grapheme's face.
fn ignorable(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Whether face `f` has every character of `grapheme` that needs a glyph.
fn covers(fonts: &FontSet, f: usize, grapheme: &str) -> bool {
    fonts.face(f).is_some_and(|face| grapheme.chars().filter(|&c| !ignorable(c)).all(|c| face.has_char(c)))
}

/// The face a grapheme asks for on its own: the first of the set that has all its characters,
/// else the first that has its first character; `None` when no face has that.
fn own_face(fonts: &FontSet, grapheme: &str) -> Option<usize> {
    (0..fonts.len()).find(|&f| covers(fonts, f, grapheme)).or_else(|| {
        let first = grapheme.chars().find(|&c| !ignorable(c))?;
        (0..fonts.len()).find(|&f| fonts.face(f).is_some_and(|face| face.has_char(first)))
    })
}

/// The script of a grapheme whose letters join the letters beside it (Arabic and the like), if it is one.
fn joining(grapheme: &str) -> Option<Script> {
    let script = grapheme.chars().find(|c| c.is_alphabetic()).map(|c| harfrust::unicode::script(u32::from(c)))?;
    JOINING.contains(&script).then_some(script)
}

/// A grapheme with no letter or digit (spaces, punctuation, signs, symbols): it goes with its
/// neighbours' face rather than asking for its own.
fn neutral(grapheme: &str) -> bool {
    grapheme.chars().filter(|&c| !ignorable(c)).all(|c| !c.is_alphanumeric())
}

/// The face for each grapheme of `text`: (byte range in `text`, face). See the [module](self)
/// docs, step (2).
fn faces(text: &str, fonts: &FontSet) -> Vec<(Range<usize>, usize)> {
    let graphemes: Vec<(Range<usize>, &str)> = text.grapheme_indices(true).map(|(at, g)| (at..at + g.len(), g)).collect();
    let own: Vec<Option<usize>> = graphemes.iter().map(|(_, g)| own_face(fonts, g)).collect();
    let neutrals: Vec<bool> = graphemes.iter().map(|(_, g)| neutral(g)).collect();
    let joins: Vec<Option<Script>> = graphemes.iter().map(|(_, g)| joining(g)).collect();
    // For each grapheme, the face of the next one that is not neutral, if any (one pass back).
    let mut next = vec![None; graphemes.len()];
    let mut ahead = None;
    for i in (0..graphemes.len()).rev() {
        next[i] = ahead;
        // A grapheme no face has says nothing of the face ahead.
        if !neutrals[i] && own[i].is_some() {
            ahead = own[i];
        }
    }
    let mut out: Vec<(Range<usize>, usize)> = Vec::new();
    for (i, (range, g)) in graphemes.into_iter().enumerate() {
        let previous = out.last().map(|(_, f)| *f);
        let between = if neutrals[i] {
            match (previous, next[i]) {
                (Some(p), Some(n)) if p == n => Some(p),
                (Some(p), None) => Some(p),
                (None, Some(n)) => Some(n),
                _ => None,
            }
            .filter(|&f| covers(fonts, f, g))
        } else if joins[i].is_some() && i > 0 && joins.get(i - 1) == Some(&joins[i]) {
            // Inside a word of a joining script, a letter stays in the face of the one before while
            // that face has it: a word is cut between faces only where it must be.
            previous.filter(|&f| covers(fonts, f, g))
        } else {
            None
        };
        let face = between.or(own[i]).or(previous).unwrap_or(0);
        match out.last_mut() {
            Some((r, f)) if *f == face => r.end = range.end,
            _ => out.push((range, face)),
        }
    }
    out
}

/// Shapes `line` (bytes `start..` of the label's text) into clusters, left to right as displayed.
pub(crate) fn shape_line(line: &str, start: usize, fonts: &FontSet) -> Vec<ShapedCluster> {
    let mut clusters = Vec::new();
    if line.is_empty() {
        return clusters;
    }
    let paragraph = Paragraph::new(line, BidiDirection::Auto);
    for run in paragraph.visual_runs(0..line.len()) {
        let rtl = run.is_rtl();
        let Some(run_text) = line.get(run.range.clone()) else { continue };
        let mut pieces = faces(run_text, fonts);
        if rtl {
            pieces.reverse();
        }
        for (range, face) in pieces {
            let piece = run.range.start + range.start..run.range.start + range.end;
            clusters.extend(shape_piece(line, piece, start, face, rtl, fonts));
        }
    }
    clusters
}

/// Shapes bytes `piece` of `line` with face `face` in one direction.
fn shape_piece(line: &str, piece: Range<usize>, start: usize, face: usize, rtl: bool, fonts: &FontSet) -> Vec<ShapedCluster> {
    let (Some(text), Some(face_ref)) = (line.get(piece.clone()), fonts.face(face)) else { return Vec::new() };
    let mut buffer = Buffer::new();
    let base = start + piece.start;
    for (offset, c) in text.char_indices() {
        // Text is bounded far below 4 GiB (`MAX_TEXT_BYTES`), so a byte offset fits a cluster.
        buffer.push(u32::from(c), u32::try_from(base + offset).unwrap_or(u32::MAX));
    }
    buffer.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
    buffer.guess_segment_properties();
    buffer.set_pre_context(line.get(..piece.start).unwrap_or(""));
    buffer.set_post_context(line.get(piece.end..).unwrap_or(""));
    let joining = buffer.script().is_some_and(|s| JOINING.contains(&s));
    let font = ShaperFont::new(face_ref.font());
    let shaped = harfrust::shape(&font, &mut buffer, ShapeOptions::new()).is_ok();
    let infos = if shaped { buffer.glyph_infos() } else { &[] };
    let positions = if shaped { buffer.glyph_positions() } else { &[] };
    // Each cluster's bytes run from its value to the next larger value (or the piece's end); the
    // smallest starts at the piece's start, so bytes HarfRust dropped (ignorables) stay counted.
    let mut starts: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let end_of = |v: usize| starts.get(starts.partition_point(|&s| s <= v)).copied().unwrap_or(start + piece.end);
    let first = starts.first().copied();
    let mut out: Vec<ShapedCluster> = Vec::new();
    let mut current: Option<usize> = None;
    for (info, pos) in infos.iter().zip(positions) {
        let glyph = ShapedGlyph { id: info.glyph_id, x_offset: pos.x_offset, y_offset: pos.y_offset, x_advance: pos.x_advance };
        let v = info.cluster as usize;
        match out.last_mut() {
            Some(c) if current == Some(v) => {
                c.missing |= glyph.id == 0;
                c.glyphs.push(glyph);
            }
            _ => {
                let from = if Some(v) == first { base } else { v };
                out.push(ShapedCluster { text: from..end_of(v), face, rtl, joining, glyphs: vec![glyph], missing: glyph.id == 0 });
                current = Some(v);
            }
        }
    }
    if out.is_empty() && !text.is_empty() {
        // Nothing came back (a shaping refusal, or a font that drops everything): the text is
        // kept as one empty cluster and reported missing, never dropped.
        out.push(ShapedCluster { text: base..start + piece.end, face, rtl, joining, glyphs: Vec::new(), missing: true });
    }
    out
}
