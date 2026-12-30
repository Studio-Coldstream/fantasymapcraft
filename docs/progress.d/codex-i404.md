# Save the place name being typed before writing the map

`ui-egui` commits the Label tool's draft through its existing `label.add` path before Ctrl S or Save as… writes a snapshot. Saving keeps Label in hand and returns the keyboard to the canvas for the next name; empty fields add nothing. Map replacements (Open, New and Close) commit the draft before deciding whether to ask about unsaved edits.

Regression coverage reopens each saved file, checks the name and Saved title, and checks that saving an empty field adds nothing. This fixes #404 within the existing R5 V7 label and D170 explicit-saving work; no roadmap checkbox changes.

Review fixes: saving refuses while edits remain pending or a stroke is open, with an explanation instead of writing an incomplete snapshot. A refused `label.add` keeps the typed draft and its warning and stops the save. Regression tests cover Close and New counting the draft as unsaved and preserving it in the departing map’s file, plus refused saves leaving the file unchanged and the name in the field or map. Cancel at the unsaved prompt continues to leave Label put away (accepted F4).
