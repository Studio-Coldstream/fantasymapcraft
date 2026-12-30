# gpu: a retired surface whose work-done callback wgpu dropped is released, not charged forever (#223)

- `gpu`: the compositor's work-done callback owns a guard whose `Drop` marks the retired textures done, so a callback
  wgpu drops unrun (the rest of a batch, when an earlier user callback panics) releases them at the next `encode` or
  `submitted`, as one that runs does, instead of keeping them on the ledger for the compositor's lifetime. A second flag
  says whether it ran: `Compositor::settle` gives back every retired texture once the device's wait and the callbacks
  are through, and still reports a dropped one as `GpuError::Wait`, even one whose textures `encode` or `submitted`
  already let go (a flag those set as they let go of its entry). Two unit tests (no adapter) drop callbacks and run
  others.
- Crates: `gpu`. No roadmap item moves.
