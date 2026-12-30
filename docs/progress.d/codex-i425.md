# Live map scale and selected object sizes

D181 / #425 advances R5 World symbols, fills, names and editor Properties in doc,
format, derive, engine, tools and ui-egui: new maps store extent-calibrated ×40,
legacy maps keep their look, scale changes re-space fills in one undo step while
keeping hand edits, and selected symbols/labels share a relative Size control.
City/Battle calibration remains provisional; no roadmap checkbox changes.

Review round: tools cover default-scale click/box/lasso selection and adaptive
re-spacing; locked fills/layers are held and reported while the map setting changes,
with exact undo. Size checks share the fill work allowance; label transforms report
label drawing notices. ui-egui clears stale Size drafts on selection changes and
announces locked fill counts. Unrelated card wording restored.
