# Land at a set width, without the knob; the A/B mapping in every recording (R3.8, D60)

- `engine`: the development pack's Land-rough has a constant mouse speed → pressure curve (land draws at the brush's
  set width; only the mouse tapers change its size) and no end taper. The knob the owner saw was the end taper on top
  of the mouse's out-taper: together they took the last ~11 px of every mouse land stroke below the recipe's smallest
  size, a 10 px stub with a round cap after the head; with the slowing at pen-up swelling the head (the "sausage").
- `brush`: `hand::speed_sets_pressure`, false for a constant curve (a set width).
- `fantasymapcraft-feelrig`: the speed knob leaves a set-width recipe's curve as it is, so the rig draws land as the
  engine's recipe does; each recording carries `land_ab` (which wet edge was A and which B; older files still read);
  `replay --land-wet A|B` and the replay's printout read it.
- `testkit`: the conformance Hand and the corpus reader follow the same rule.
- Roadmap R3.8 stays `[~]`: the A/B is to be repeated before CONCEPT §9 item 2 closes.
- Review round 1 (#69): the corpus reader checks every recipe's recorded body knobs against the recipe's bounds (as
  the rig does) and refuses a stroke of a recipe the pack does not have; a test guards the land stroke's end (no stub).
