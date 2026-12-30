//! Why the brush evaluator gave no result (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Explain, Message};
use fantasymapcraft_brush_model::BrushModelError;
use fantasymapcraft_brush_model::recipe::{Input, Output};
use fantasymapcraft_geom::GeomError;

/// A refusal from `brush`. Inputs are checked before the work they size; nothing is clamped,
/// dropped or drawn differently without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BrushError {
    /// The recipe's nib is not built yet: only the round nib is (the elliptical nib comes with the
    /// first brush that uses it).
    UnsupportedNib,
    /// A dynamics map reads an input this build does not evaluate.
    UnsupportedInput(Input),
    /// A dynamics map drives an output this build does not evaluate.
    UnsupportedOutput(Output),
    /// A curve has two neighbouring points less than `MIN_CURVE_STEP` apart in input, so its
    /// slopes may not be representable.
    CurveTooSteep,
    /// The recipe, ribbon, knot or override is not valid.
    Model(BrushModelError),
    /// A geometry operation refused (off the map, over a boolean or disc budget).
    Geom(GeomError),
    /// A tolerance or minimum feature size that is not a finite number, or a tolerance that is not
    /// positive.
    InvalidTolerance,
    /// The flattened spine would have more than `cap` vertices.
    TooManyVertices { cap: u32 },
    /// The body's outline has more vertices than the recipe's budget allows for its length.
    OverVertexBudget { vertices: u64, allowed: u64 },
    /// The caller's out-taper is not usable: its length is not a finite, non-negative number, or
    /// its factor was not a number from 0 to 1.
    BadTaper,
    /// A chain given to `body` has a vertex whose radius is not a finite, non-negative number.
    BadRadius,
    /// The out-taper's length differs from the one an earlier call of the same stroke gave.
    TaperChanged,
    /// Knots were added to a stroke after its pen-up.
    StrokeFinished,
    /// The brush is not a mark: a region's edge is not a lattice look.
    NotALatticeLook,
    /// The recipe has no lattice, or the ribbon's lattice pitch is 0.
    NoLattice,
    /// A term the lattice does not evaluate yet, named as the message says it.
    UnsupportedTerm(&'static str),
    /// One segment's halo covers more than `cap` lattice points: more than the sample store may hold.
    TooManyCells { cap: u64 },
    /// The stroke's samples would need more than `cap` pages.
    TooManyPages { cap: u32 },
    /// A dry tile would read more than `cap` lattice cells.
    TooManyTileCells { cap: u64 },
    /// A dry tile's contours have more than `cap` vertices.
    TooManyContourVertices { cap: u64 },
    /// A dry tile's contours have more than `cap` rings.
    TooManyRings { cap: u64 },
    /// A tone level that is not a number, or that every empty point would be inside.
    BadLevel,
    /// Rounding a dry tile's outlines to the map grid would lose, join or cross some of them, or
    /// let a tone level out of the one below it: details closer than the grid can hold.
    RoundingChangedTopology,
    /// The brush does not paint a region: the region stack and its edge are for region brushes.
    NotARegion,
    /// An edge of a new outline has no source segment within the snap tolerance, so its owner
    /// cannot be told.
    OwnerUnresolved,
    /// Carrying the owners of a stored coast whose touching points are paired otherwise now would
    /// read more than `cap` of its edges.
    TooManyOwnerReads { cap: u64 },
    /// A region's edge would need more than `cap` sample points at this level of detail.
    TooManyEdgeSamples { cap: u64 },
    /// A region's edge would put more than `cap` entries in one index of its validation cells.
    TooManyEdgeCells { cap: u64 },
    /// One pass over a region's edge would compare more than `cap` pairs of its parts.
    TooManyEdgePairs { cap: u64 },
    /// The index of a stroke's segments would need more than `cap` entries.
    TooManyIndexEntries { cap: u64 },
    /// Where a land stroke's rough edge is calmed near the pen is not usable numbers.
    BadCalm,
    /// A tail result was asked for a revision older than one already computed for the stroke.
    StaleRevision { revision: u64, newest: u64 },
}

impl BrushError {
    /// Whether it is a refusal by one of the rough edge's three budget limits (`region`'s
    /// `EdgeBudget`: its samples, its index entries, its pairs), and nothing else: the stroke's
    /// segment index ([`BrushError::TooManyIndexEntries`]) is not the edge's (#328 PR 3b1).
    pub fn is_edge_budget(&self) -> bool {
        matches!(self, BrushError::TooManyEdgeSamples { .. } | BrushError::TooManyEdgeCells { .. } | BrushError::TooManyEdgePairs { .. })
    }
}

/// A term's name as recipes write it (`snake_case`).
fn input_name(i: Input) -> &'static str {
    match i {
        Input::Pressure => "pressure",
        Input::Speed => "speed",
        Input::TiltAltitude => "tilt_altitude",
        Input::TiltAzimuth => "tilt_azimuth",
        Input::Direction => "direction",
        Input::Twist => "twist",
        Input::Distance => "distance",
        Input::Random => "random",
    }
}

fn output_name(o: Output) -> &'static str {
    match o {
        Output::Size => "size",
        Output::Load => "load",
        Output::NibAngle => "nib_angle",
        Output::Roughness => "roughness",
        Output::Softness => "softness",
        Output::Scatter => "scatter",
    }
}

fn int(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Explain for BrushError {
    fn message(&self) -> Message {
        use fantasymapcraft_base::Arg;
        match self {
            BrushError::UnsupportedNib => Message::new("This brush has an elliptical nib, which is not supported yet: only round nibs can be drawn."),
            BrushError::UnsupportedInput(i) => Message::new("This brush reacts to {input}, which is not supported yet: only pressure and speed are.")
                .with("input", Arg::Literal(input_name(*i).to_owned())),
            BrushError::UnsupportedOutput(o) => {
                Message::new("This brush changes its {output} while painting, which is not supported yet: only size, load and roughness are.")
                    .with("output", Arg::Literal(output_name(*o).to_owned()))
            }
            BrushError::CurveTooSteep => Message::new("A brush curve has two points too close together: they must be at least 1/65536 apart."),
            BrushError::Model(e) => e.message(),
            BrushError::Geom(e) => e.message(),
            BrushError::InvalidTolerance => Message::new("A stroke's tolerance or the map's smallest feature size is not a usable number."),
            BrushError::TooManyVertices { cap } => {
                Message::new("This stroke is too long or too detailed: its centre line would need more than {cap} points.").with("cap", *cap)
            }
            BrushError::OverVertexBudget { vertices, allowed } => {
                Message::new("This stroke's outline has {vertices} points, more than the {allowed} its brush allows for a stroke of this length.")
                    .with("vertices", int(*vertices))
                    .with("allowed", int(*allowed))
            }
            BrushError::BadTaper => Message::new("The taper at the end of this stroke is not a usable number."),
            BrushError::BadRadius => Message::new("A stroke has a width that is not a usable number."),
            BrushError::TaperChanged => Message::new("The taper at the end of this stroke changed while it was being drawn."),
            BrushError::StrokeFinished => Message::new("This stroke has ended: nothing more can be added to it."),
            BrushError::NotALatticeLook => Message::new("This brush paints a region, which has no texture of its own: only marks do."),
            BrushError::NoLattice => Message::new("This brush or stroke has no lattice, so its texture cannot be computed."),
            BrushError::UnsupportedTerm(term) => {
                Message::new("This brush has {term}, which is not supported yet.").with("term", Arg::Literal((*term).to_owned()))
            }
            BrushError::TooManyCells { cap } => {
                Message::new("This stroke is too large for its texture: one step of it covers more than {cap} texture points.").with("cap", int(*cap))
            }
            BrushError::NotARegion => Message::new("This brush does not paint a region, so it cannot paint land."),
            BrushError::OwnerUnresolved => {
                Message::new("This stroke could not be joined to the shape it was painted on: part of the new edge belongs to no stroke that could be found.")
            }
            BrushError::TooManyOwnerReads { cap } => Message::new(
                "This stroke could not be joined to the shape it was painted on: telling which strokes own the shape's edges would read more than {cap} of them.",
            )
            .with("cap", int(*cap)),
            BrushError::TooManyEdgeSamples { cap } => {
                Message::new("This shape's edge is too long to be drawn rough at this zoom: it would need more than {cap} points.").with("cap", int(*cap))
            }
            BrushError::TooManyEdgeCells { cap } => {
                Message::new("This shape's edge is too long for its roughness to be checked at this zoom: the check would cover more than {cap} cells.")
                    .with("cap", int(*cap))
            }
            BrushError::TooManyEdgePairs { cap } => {
                Message::new("This shape's edge is too crowded to be drawn rough at this zoom: checking it would take more than {cap} comparisons.")
                    .with("cap", int(*cap))
            }
            BrushError::TooManyPages { cap } => {
                Message::new("This stroke is too large for its texture: it would need more than {cap} texture pages.").with("cap", *cap)
            }
            BrushError::TooManyTileCells { cap } => {
                Message::new("This part of the stroke is too detailed to finish: it covers more than {cap} texture cells.").with("cap", int(*cap))
            }
            BrushError::TooManyContourVertices { cap } => {
                Message::new("This part of the stroke is too detailed to finish: its outline would need more than {cap} points.").with("cap", int(*cap))
            }
            BrushError::TooManyRings { cap } => {
                Message::new("This part of the stroke is too detailed to finish: it would have more than {cap} separate pieces.").with("cap", int(*cap))
            }
            BrushError::TooManyIndexEntries { cap } => Message::new(
                "This stroke is too large for its texture: it passes over the same ground so often that finding its parts would need more than {cap} index entries.",
            )
            .with("cap", int(*cap)),
            BrushError::BadCalm => Message::new("The pen's position near a land stroke's edge is not a usable number."),
            BrushError::StaleRevision { revision, newest } => Message::new(
                "A land stroke's edge was asked for an older state of the stroke ({revision}) after a newer one ({newest}); the older one is not drawn.",
            )
            .with("revision", int(*revision))
            .with("newest", int(*newest)),
            BrushError::BadLevel => Message::new("A brush has a tone level that is not a usable number."),
            BrushError::RoundingChangedTopology => Message::new(
                "This part of the stroke has texture details too close together to finish: rounding them to the map grid would change their shape.",
            ),
        }
    }
}

impl fmt::Display for BrushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for BrushError {}

impl From<BrushModelError> for BrushError {
    fn from(e: BrushModelError) -> Self {
        BrushError::Model(e)
    }
}

impl From<GeomError> for BrushError {
    fn from(e: GeomError) -> Self {
        BrushError::Geom(e)
    }
}

#[cfg(test)]
mod tests {
    //! [`BrushError::is_edge_budget`] (#328 PR 3b1, E9): true for exactly the rough edge's three
    //! budget limits. A unit test, not in the integration binary: the enum is `non_exhaustive`
    //! outside this crate, so only here can the match below have no wildcard.

    use super::*;

    /// Whether `e` is one of `region`'s `EdgeBudget` limits: written as a match with no wildcard, so a
    /// variant added to `BrushError` must be classified here before this compiles.
    fn an_edge_limit(e: &BrushError) -> bool {
        match e {
            BrushError::TooManyEdgeSamples { .. } | BrushError::TooManyEdgeCells { .. } | BrushError::TooManyEdgePairs { .. } => true,
            BrushError::UnsupportedNib
            | BrushError::UnsupportedInput(_)
            | BrushError::UnsupportedOutput(_)
            | BrushError::CurveTooSteep
            | BrushError::Model(_)
            | BrushError::Geom(_)
            | BrushError::InvalidTolerance
            | BrushError::TooManyVertices { .. }
            | BrushError::OverVertexBudget { .. }
            | BrushError::BadTaper
            | BrushError::BadRadius
            | BrushError::TaperChanged
            | BrushError::StrokeFinished
            | BrushError::NotALatticeLook
            | BrushError::NoLattice
            | BrushError::UnsupportedTerm(_)
            | BrushError::TooManyCells { .. }
            | BrushError::TooManyPages { .. }
            | BrushError::TooManyTileCells { .. }
            | BrushError::TooManyContourVertices { .. }
            | BrushError::TooManyRings { .. }
            | BrushError::BadLevel
            | BrushError::RoundingChangedTopology
            | BrushError::NotARegion
            | BrushError::OwnerUnresolved
            | BrushError::TooManyOwnerReads { .. }
            | BrushError::TooManyIndexEntries { .. }
            | BrushError::BadCalm
            | BrushError::StaleRevision { .. } => false,
        }
    }

    #[test]
    fn the_edge_budget_predicate_matches_exactly_the_edge_limits() {
        let every = [
            BrushError::UnsupportedNib,
            BrushError::UnsupportedInput(Input::Pressure),
            BrushError::UnsupportedOutput(Output::Size),
            BrushError::CurveTooSteep,
            BrushError::Model(BrushModelError::OutOfRange { field: "size" }),
            BrushError::Geom(GeomError::NotOnGrid),
            BrushError::InvalidTolerance,
            BrushError::TooManyVertices { cap: 1 },
            BrushError::OverVertexBudget { vertices: 2, allowed: 1 },
            BrushError::BadTaper,
            BrushError::BadRadius,
            BrushError::TaperChanged,
            BrushError::StrokeFinished,
            BrushError::NotALatticeLook,
            BrushError::NoLattice,
            BrushError::UnsupportedTerm("term"),
            BrushError::TooManyCells { cap: 1 },
            BrushError::TooManyPages { cap: 1 },
            BrushError::TooManyTileCells { cap: 1 },
            BrushError::TooManyContourVertices { cap: 1 },
            BrushError::TooManyRings { cap: 1 },
            BrushError::BadLevel,
            BrushError::RoundingChangedTopology,
            BrushError::NotARegion,
            BrushError::OwnerUnresolved,
            BrushError::TooManyOwnerReads { cap: 1 },
            BrushError::TooManyEdgeSamples { cap: 1 },
            BrushError::TooManyEdgeCells { cap: 1 },
            BrushError::TooManyEdgePairs { cap: 1 },
            BrushError::TooManyIndexEntries { cap: 1 },
            BrushError::BadCalm,
            BrushError::StaleRevision { revision: 1, newest: 2 },
        ];
        for e in &every {
            assert_eq!(e.is_edge_budget(), an_edge_limit(e), "{e:?}");
        }
        assert_eq!(every.iter().filter(|e| e.is_edge_budget()).count(), 3, "the edge's three limits");
    }
}
