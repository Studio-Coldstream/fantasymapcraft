# A palette's pattern paint is drawn in its role's print grey (#216)

`derive` draws a role a palette paints with a pattern (a print look's sea, forests and realms) in that role's print grey as a solid colour until patterns are drawn (FL1), and reports it (`Notice::PatternGrey`, which replaces `Notice::Unpainted`). This covers placed symbols' parts (`RolePaints::from_palettes`, which left them unpainted), realms (drawn in a stand-in colour before) and label text and halos (left undrawn before). The new `derive::pattern_grey` gives the grey. Print looks now read without colour (N-S-30, 05-themes §4.1).

Crates: `derive` (and `render`'s specimen example's wording). No roadmap checkbox changes.
