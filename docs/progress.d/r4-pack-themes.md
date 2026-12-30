# Pack themes, exact inheritance, aliases and style schemas

`pack` advances R4.1 S2: bounded theme files, exact `PackKey` dependencies and parent chains,
rename aliases, line and label classes with line/text schemas, exact font references, symbol slot
sets, treatment/fill references and ornament schemas. Existing theme-less looks remain readable.
Schemas and resolution only; rendering and font loading stay with later R4 stages. Hostile sweeps
cover the new tables. R4.1 remains in progress; no roadmap checkbox flips.

`pack` (R4 S2) now resolves omitted reference packs locally, refuses local inheritance cycles and missing targets, rejects aliases shadowing any pack symbol, and distinguishes look theme mode errors from manifest mode errors. Regression tests and the hostile whole-pack sweep cover these contracts; empty manifest dependencies stay omitted on serialization. No roadmap checkbox changes.

Round 2: `pack` rejects local treatment/fill/ornament references until same-kind definition tables exist, and checks the 64-theme local inheritance limit at load. Explicit owning packs remove theme scans from local parent traversal; id resolution no longer rebuilds owned-id sets. Regression tests cover reference entries/cycles, cross-kind and symbol targets, and the depth boundary. R4 S2 only; no roadmap checkbox changes.
