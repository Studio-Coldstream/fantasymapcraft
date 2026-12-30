# The transform box: turn and resize handles on placed symbols, by pointer and keyboard (R5 V5b2, E3.1, N-S-08)

- `ui-egui`: with Select in hand and only placed symbols selected, a box is drawn round them with four corner
  handles that resize (proportions kept) and a turning handle on a stem, sized in screen points and hit as point
  handles are at any zoom. One symbol turns and resizes about its own anchor, in its own turned box; several turn
  and resize about the box's centre, their places carried round it. A drag previews the turned or resized outlines
  with a readout (degrees, or the size factor) and sends one `object.transform` on release, one undo step; Shift
  turns in 15° steps; Escape cancels; a drag from the body still moves the selection. Held keys are dropped, said,
  on Escape (ignored until let go), when the map loses focus, or when another tool is taken.
- `ui-egui`: the same by keyboard with the map focused: R and Shift R turn 15° either way, + and − resize by 1.25
  (rebindable `canvas.turn_…` and `canvas.size_…`); held keys add up in the preview and are sent once let go; each
  change is said politely. The handles are AccessKit graphics objects (no action, not focusable) in a group named for the selection, their descriptions
  naming the keys.
- `ui-egui`: a selection that also holds other objects, more than 1024 symbols or a locked symbol has no box, and
  the status line says why (R or + says it too). Properties gains Mirror for placed symbols (`flip: toggle`).
- `tools`: `object.transform` takes `about: [x, y]` with `rotate_by` or `scale_by`: every anchor is carried round the
  point (the rounded turn's canonical sine and cosine, then the factor, half-even to the grid) as each symbol turns
  or scales, in one transaction, so CLI and MCP turn a group as the editor does. `transform::TurnScale` is that
  rounding as a pure step on one `Xform`; the command applies it and the editor's preview draws it, so the preview
  is what is stored. Not an exact inverse: turning back about a point can leave an anchor a quantum off per axis. Refused past the widest map,
  without a turn or scale by a factor, beside a move or typed value, and for labels.
- Roadmap: V5 is complete (Library, spray brushes, transform handles), so R5.3's editor part is done; its `[x]` is
  left to the coordinator's roadmap change.
- Tests: `ui-egui/it::transform::*`,
  `ui-egui/lib::canvas::transform::tests::the_angle_of_a_vector_inverts_the_canonical_sine_and_cosine`,
  `tools/it::symbol::a_turn_or_scale_about_a_point_carries_the_anchors_round_it_in_one_undo_step`,
  `tools/it::symbol::turning_about_a_point_and_back_moves_an_anchor_at_most_one_quantum` and a hunt case.
