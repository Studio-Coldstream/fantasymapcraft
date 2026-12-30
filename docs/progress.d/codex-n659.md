# Turn names through stored intent and the shared layout

#659 slice 1 advances R5.5 text and R5.6 export in doc, text, derive, tools and render; no roadmap checkbox changes.
Point turns are a default-zero u16 in LabelOverrides::rotation, using doc::object::ROTATION_STEPS.
Zero is absent from JSON and keeps the old tag-4 hash bytes; nonzero uses payload tag 8, its u16, then the old label fields. Format 0 needs no migration; another additive field can use its own tag.
Canonical frames put the turn into glyph, halo and selection/export geometry. Curve turns rotate stored points about their mean, so turning back restores them. object.transform accepts names and mixed batches atomically; moves and typography edits retain a point turn.
Remaining slices: the single-name box and live drag preview/cancel, then canvas/layers keys and mixed-selection handles. Curves take relative turns; they have no stored absolute angle. No new Properties panel or turn field (symbols have none).
