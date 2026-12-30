# text: card corrections and the tests the audit asked for (#565)

The `fantasymapcraft-text` card now states the missing-glyph reporting exactly (a blank missing
glyph is unboxed; a cluster whose characters all have coverage names them all), the curve bound
against the lifted (offset) curve, the flip's identical placement for `Centre` only (`Start` and
`End` swap), the exact `advance` definition, the `UnreadableGlyphs` and joining-script tracking
invariants, and the face sanity checks. Three tests guard them: a damaged glyph is unreadable but
keeps its advance, Arabic ignores nonzero tracking, and a blank missing glyph reports `boxed`
false. No roadmap item changed.
