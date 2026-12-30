# `engine`: a never-evicted ledger account for the GPU's textures (R5 EH1b, #86)

- `Accounts::surfaces`: what the host reports its GPU textures hold, each at its size (D135): the tile atlas, the
  canvas target, the pending target and consequence surfaces, the wet overlays and page mirrors. Set with
  `Session::set_surface_bytes`, kept by every measurement, counted in `held`, never evicted: the caches give way at
  once (`cache_allowance` shrinks by it), the scheduler's looks and then history at the next measurement or `work`
  call, and job admission sees it. `Session::surface_allowance` is the most the surfaces may hold beside everything
  else held but the caches (0 when unmeasured), for the host to size atlas slots and the compositor's surface budget.
- Crates: `engine` (card updated). Roadmap: R5.2's GPU canvas prerequisite (V4b reports the bytes and reads the
  allowance); no roadmap flip.
