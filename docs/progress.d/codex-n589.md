# render: the PDF writer's memory estimate is measured, with an instance- and pattern-heavy case (#589)
Crates: render, engine; R5.6 EX1 PDF export memory measurement (no roadmap status flips).

The PDF writer now reserves 512 bytes per expanded unit, down from 2048, plus the
unchanged fixed MiB. Three isolated Linux runs per case with the counting allocator
(`cargo test -j 4 -p fantasymapcraft-engine --test memory -- pdf`, offline, optimized
test profile) gave identical writer peaks in all three runs. The estimate below is
for the writer alone; display-list construction has its own engine admission.

| Case | Expanded units | Writer estimate (bytes) | Worst writer peak (bytes) | Estimate / peak |
| --- | ---: | ---: | ---: | ---: |
| comb_pdf | 3,607 | 2,895,360 | 434,780 | 6.66 |
| small_pdf | 5,401 | 3,813,888 | 479,908 | 7.95 |
| instances_patterns_pdf | 140,001 | 72,729,088 | 21,549,993 | 3.37 |

The worst peak/unit is 153.93 bytes: 512 gives over 3.3 times that rate without
counting the fixed allowance, in the measured cases. Each pattern use builds its own
stream (about 2 KiB), so a two-point patterned line part (7 units) keeps nearer 1.6×;
labels with halos are not measured yet. Existing per-use pattern charging suffices, so no
separate instance charge is needed. The previous cost was over 13 times this rate.
Every PDF case asserts writer peak <= writer estimate, in the child and again in the parent from its report, and retains the end-to-end
engine export's admission check and hard allocator limit on its second export.

The new fixture is our own triangle symbol and half-tile pattern, authored inline
in the memory harness (CC0-1.0 pack). It stores a frozen fill with 10,000 placed
instances. Since the map builder does not yet emit patterns (FL1), the writer probe
installs a pattern on their ground role after derivation; the ordinary engine
export also runs on the stored map with solid roles. The probe pads to the old
allocator high-water mark so earlier construction cannot hide its peak. This
covers per-instance expansion and per-use pattern streams/resources together.
