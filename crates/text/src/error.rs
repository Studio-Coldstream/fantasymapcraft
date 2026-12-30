//! Why a font or a label gave no result (the error contract of `base::message`), and what a
//! layout reports beside its result (rule 15: nothing is dropped or bent out of shape silently).

use std::fmt;
use std::ops::Range;

use fantasymapcraft_base::{Arg, Explain, Message, Mu};
use fantasymapcraft_geom::GeomError;

/// A refusal from `text`. Every call checks its inputs and refuses before it does the work.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TextError {
    /// A setting is not a finite number in its range.
    Parameter { name: &'static str, value: f64, min: f64, max: f64 },
    /// The font bytes are larger than [`crate::MAX_FONT_BYTES`].
    FontTooLarge { bytes: usize, max: usize },
    /// The bytes hold no font this crate can read at that index.
    NotAFont { index: u32 },
    /// The font's units per em are outside 16..=16384 (OpenType's range).
    BadUnitsPerEm { units: u16 },
    /// A font set needs at least one face and at most [`crate::MAX_FACES`].
    FaceCount { got: usize, max: usize },
    /// A label needs some text.
    NoText,
    /// More text than the budget allows, in bytes.
    TooMuchText { bytes: usize, max: usize },
    /// More lines than the budget allows.
    TooManyLines { got: usize, max: usize },
    /// More clusters (or glyphs) than the budget allows, counted after shaping and before any
    /// outline is drawn.
    TooManyClusters { got: usize, max: usize },
    /// The label's glyph outlines would have more vertices than the boolean budget, counted glyph
    /// by glyph as they are drawn, before any is kept.
    TooManyVertices { max: usize },
    /// A curve needs at least two different points.
    TooFewCurvePoints,
    /// A curve with more points than the budget allows.
    TooManyCurvePoints { got: usize, max: usize },
    /// A geometry operation refused (a glyph outside the map's extent, a boolean over budget).
    Geom(GeomError),
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Explain for TextError {
    fn message(&self) -> Message {
        match self {
            TextError::Parameter { name, value, min, max } => Message::new("The setting {name} is {value}; it must be a number from {min} to {max}.")
                .with("name", Arg::Literal((*name).to_owned()))
                .with("value", *value)
                .with("min", *min)
                .with("max", *max),
            TextError::FontTooLarge { bytes, max } => {
                Message::new("This font is {bytes} bytes; a font may be at most {max} bytes.").with("bytes", count(*bytes)).with("max", count(*max))
            }
            TextError::NotAFont { index } => Message::new("These bytes hold no readable font at index {index}.").with("index", i64::from(*index)),
            TextError::BadUnitsPerEm { units } => {
                Message::new("This font has {units} units per em; a font needs 16 to 16384.").with("units", i64::from(*units))
            }
            TextError::FaceCount { got, max } => {
                Message::new("A font set needs from 1 to {max} faces, not {got}.").with("got", count(*got)).with("max", count(*max))
            }
            TextError::NoText => Message::new("A label needs some text."),
            TextError::TooMuchText { bytes, max } => {
                Message::new("This label has {bytes} bytes of text; a label may have at most {max}.").with("bytes", count(*bytes)).with("max", count(*max))
            }
            TextError::TooManyLines { got, max } => {
                Message::new("This label has {got} lines; a label may have at most {max}.").with("got", count(*got)).with("max", count(*max))
            }
            TextError::TooManyClusters { got, max } => {
                Message::new("This label shapes to {got} letters or glyphs; a label may have at most {max}.").with("got", count(*got)).with("max", count(*max))
            }
            TextError::TooManyVertices { max } => {
                Message::new("This label's letters need more than {max} points. Use a smaller size or fewer letters.").with("max", count(*max))
            }
            TextError::TooFewCurvePoints => Message::new("A curve for a label needs at least two different points."),
            TextError::TooManyCurvePoints { got, max } => {
                Message::new("A curve for a label may have at most {max} points, not {got}.").with("got", count(*got)).with("max", count(*max))
            }
            TextError::Geom(e) => e.message(),
        }
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for TextError {}

impl From<GeomError> for TextError {
    fn from(e: GeomError) -> Self {
        TextError::Geom(e)
    }
}

/// `value` if it is finite and within `min..=max`, else the refusal naming it.
pub(crate) fn within(name: &'static str, value: f64, min: f64, max: f64) -> Result<f64, TextError> {
    if value.is_finite() && (min..=max).contains(&value) { Ok(value) } else { Err(TextError::Parameter { name, value, min, max }) }
}

/// Something a layout did that the user should know about. The layout is still made: these are
/// reported in the GUI and in CLI and automation results (rule 15), never dropped.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum LayoutWarning {
    /// No face in the set has a glyph for these characters (byte offset in the label's text, and
    /// the character). Each takes its place with its face's missing glyph, drawn as a box when
    /// `boxed` (the face's missing glyph has an outline), else blank.
    MissingGlyphs { chars: Vec<(usize, char)>, boxed: bool },
    /// A face maps these characters but their outlines could not be read (a damaged font, or one
    /// with no outlines); they take their place but draw nothing.
    UnreadableGlyphs { chars: Vec<(usize, char)> },
    /// The curve bends too tightly under these clusters (indices into [`crate::Layout::clusters`]):
    /// their baselines leave the layout's bound, or letters crowd or splay apart. `radius` is the
    /// tightest radius of curvature met, `deviation` the furthest a baseline end strays.
    TooTight { clusters: Range<usize>, radius: Mu, deviation: Mu },
    /// The text is longer than its curve by `by`; it runs on straight past the curve's end.
    Overflow { by: Mu },
    /// The curve runs right to left, so the label was laid along it the other way to read upright.
    Flipped,
}

impl LayoutWarning {
    /// `chars` as a message lists them.
    pub fn chars(chars: &[(usize, char)]) -> String {
        // The character as it was typed, and its code where a font to show it here may lack it too.
        let one = |c: char| if c.is_control() || c.is_whitespace() { format!("U+{:04X}", u32::from(c)) } else { format!("“{c}” (U+{:04X})", u32::from(c)) };
        chars.iter().map(|(_, c)| one(*c)).collect::<Vec<_>>().join(", ")
    }
}

/// A length as a message says it: to a hundredth of a map unit.
fn hundredths(mu: f64) -> f64 {
    (mu * 100.0).round() / 100.0
}

impl Explain for LayoutWarning {
    fn message(&self) -> Message {
        match self {
            LayoutWarning::MissingGlyphs { chars, boxed: true } => {
                Message::new("The letters of this style lack {chars}, shown as boxes. Choose another style, or write the name without.")
                    .with("chars", Arg::Literal(Self::chars(chars)))
            }
            LayoutWarning::MissingGlyphs { chars, boxed: false } => {
                Message::new("The letters of this style lack {chars}, left blank. Choose another style, or write the name without.")
                    .with("chars", Arg::Literal(Self::chars(chars)))
            }
            LayoutWarning::UnreadableGlyphs { chars } => {
                Message::new("The font could not give the shapes of {chars}, left blank. Choose another style.").with("chars", Arg::Literal(Self::chars(chars)))
            }
            LayoutWarning::TooTight { clusters, radius, deviation } => Message::new(
                "Its curve bends too sharply under letters {from} to {to} (radius {radius} map units): they stray up to {deviation} map units from it. Draw a gentler curve, or make the name smaller.",
            )
            .with("from", count(clusters.start + 1))
            .with("to", count(clusters.end))
            .with("radius", hundredths(radius.0))
            .with("deviation", hundredths(deviation.0)),
            LayoutWarning::Overflow { by } => Message::new(
                "It is {by} map units too long for its curve, so it goes on in a straight line past the ends. Draw a longer curve, or make the name smaller.",
            )
            .with("by", hundredths(by.0)),
            LayoutWarning::Flipped => Message::new("Its curve was drawn from right to left; the name follows it from left to right, to read upright."),
        }
    }
}
