# derive: the builder split by payload kind, move-only (R5.1)

- `crates/derive/src/build.rs` is now the public types, the paper sheet and the object dispatch; painted regions
  (`build/regions.rs`), painted mark groups (`build/marks.rs`), the shared plumbing (`build/plumbing.rs`), the partition cut
  (`build/partition.rs`) and the cached derivation (`build/derivation.rs`) moved out, so the R5 PRs that add instances,
  layers, labels, lines, realms and paper each add one module and one dispatch arm. No behaviour change; the test inventory
  of derive, render, gpu, engine, tools and testkit is identical. Crate: `derive`; roadmap item R5.1 (DV0).
