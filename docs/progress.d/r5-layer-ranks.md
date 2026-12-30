# Numeric layer ranks for R5

R5 RK0 (D61 O1 A): xtask now uses numeric ranks with room between the existing L0–L8 layers, preserves strict downward dependencies, and groups Mermaid output by occupied rank. Reserve `tools` and `lines` in the planned crate map. This prepares R5’s command crate and line tools without renumbering existing ranks. Card labels retain their existing L-number form; determinism and Wasm keep their current crate coverage using rank cutoffs. No roadmap checkbox changes.

R5 RK0: xtask scans every library rank below the UI/host rank 80, including planned `tools` at 75. Regression tests cover mapped scan membership and rejection of normal upward dependencies involving intermediate ranks. AGENTS.md clarifies intermediate ranks. No roadmap checkbox changes.
