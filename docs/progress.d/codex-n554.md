# region: card corrections and the tests the audit asked for (#554)

Corrected the `fantasymapcraft-region` card and status history against the current code:
exported API names and refusals, intact treatment spines, full-detail distance bounds,
coarse smoothing and grow tolerances, the cell floor, and completed engine integration.
Clarified the `GivenTreatment::of_treated` doc comment. Added integration guards for
same-owner tip cross-fades, reuse of fields by repeated tip styles, and ambiguous
address fallback across rings; strengthened the existing settle comparisons to require
exact equality without removing their topology, owner or distance assertions.
No roadmap item changed.

Each new guard failed under a temporary source mutation, restored afterwards: comparing
owners instead of style slots removed the junction blend; disabling style reuse gave the
returning Rocky run a separate field; reducing the ambiguity margin to exact ties chose
a nearest address instead of refusing the two close rings.
