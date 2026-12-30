# Crown shade follows each lobe, no slivers at the notches (R4.1)

- `pipelines/packtool` (`fantasymapcraft-packtool`): a new hand-kit primitive `crown::shade`, `Crown::of` (a crown from given discs, accepted only in the shape `crown` gives it: a 0.62 core and 3 to 32 lobes
  of 0.30 to 0.42 touching the radius and reaching inside the core, in order, within the hand's tolerance but never 0.01 of the radius more), and `Crown` keeps each disc's centre and radius behind private fields. The shade is what the crown keeps after a copy of it is moved towards the light, as before,
  but the copy is first closed by a disc of radius half the shade's depth: every notch of its outline, between two lobes
  or between a lobe and the core (where sparse lobes leave the core exposed), is filled with a fillet.
  Moved as it was, the copy's notch left a pointed wedge in the shade on the far side and a thin sliver at the notches
  on the light's side (owner feedback on the hand-kit sheet); now each lobe facing away from the light has a rounded
  crescent and the notches leave no corner. Per-lobe crescents (each disc less its own moved copy) were tried and
  dropped: they shade the inside of the crown along every lobe's hidden arc.
- The kit's `crown` specimen draws with it; the kit's specimens are version 3 and its expected digest changes with
  them. Other specimens and the reference hill are unchanged.
- Roadmap R4.1 stays `[~]`.
