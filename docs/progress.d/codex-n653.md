# Spray clicks fill their brush circle

#653 changes `ui-egui`, `scatter` and `tools` (R5 V5b1, E3.3/SC4).
Mountains, Hills, Forests and Scatter clicks, including Space, Space and
movement within five screen points of the press, preview a disc and commit
exactly its ghosts through one scatter.spray, one undo step. Holding still
does not accumulate symbols. Density, spacing, Keep on land and exclusions
apply; a positive-density disc with no surviving candidate tries its centre,
with the same footprint mask checks. Sea refusals still explain why.

Previously the UI refused stationary samples before previewing; automation's
scatter.preview and scatter.spray accepted the samples but scatter rejected
the lengthless path. Both now use the same half_width disc. Every path with
length retains the existing placement algorithm. No format or recipe changes,
and no roadmap boxes flip.

Regression tests first failed for the four click brushes (ghosts, circle,
save/reopen and undo), sea feedback, keyboard/small movement, and one-sample
commands. The existing Land/Sea click coverage is preserved; it already
passed before this fix. The hostile-input check now refuses an empty spine;
a single point is valid and tested as a disc instead.

Validation: all 743 tests of the three changed crates passed, plus the final
scatter recheck. fmt, clippy (all targets, warnings denied), cards, tools,
secrets and wasm passed. Checks ran offline with six build jobs and nice.
The final determinism replay passed all 60 cases and its comparison with the
pre-change replay was equal. Separately, all 39 existing length-bearing spray
results matched before/after exactly, including placements and reports;
temporary diagnostic printing was removed.
