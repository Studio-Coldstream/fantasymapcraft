# ui-egui: the Export sheet offers PDF, presets, crop, toggles and Export again (EX2b)

ui-egui exposes the R5.6 engine export options in the Export sheet: PNG, SVG and
vector PDF; screen and paper presets; PNG paper DPI; typed crops populated from
the current view; names and decoration toggles; and export.again after success.
Choices stay in the editor session. Engine refusals and completion notices stay
in the sheet and are announced through the live region. Exports remain registered
engine jobs with progress and cancellation, using the committed map.

Headless integration guards cover PDF command parameters, crop containment,
repeat eligibility, refusal without output, session choices and keyboard state.
No roadmap checkbox flips: the coordinator handles R5.6 roadmap text.

Regression evidence: all five `export::` tests failed with only the original
Export sheet restored (the updated dispatch and test observation hook retained).
PDF/presets, current-view crop and repeat controls were absent; refusal text was
absent from the sheet; keyboard traversal lacked the new controls. The expanded
keyboard guard also exercises paper DPI and crop fields appearing while focused.
Explicit egui scope IDs preserve focus across those conditional layout changes.

Offline departure: remote duplicate/claim searches and reading the uncached
suite accessibility/naming standards were unavailable under the operator's
no-network constraint; local main history was checked. The coordinator owns
claims, commits, PR, roadmap wording and the gate. The keyboard check received
an additional fix after two attempts: inspecting egui's ID construction proved
that child salts still include widget positions and require explicit scope IDs.
