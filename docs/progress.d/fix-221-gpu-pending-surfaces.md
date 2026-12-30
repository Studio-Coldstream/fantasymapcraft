# gpu: `Compositor::settle` waits for the work-done callbacks, not only the device (#221)

- `gpu`: a retired surface is released by wgpu's work-done callback, which runs on whichever thread's poll or submission
  collects it, possibly after another thread's wait for the device has returned. The ledger test read the charge right
  after its own wait and failed once on the Windows box (Dx12 WARP). `Compositor::settle` (native only) waits for the
  device and then for the compositor's callbacks themselves (a rendezvous channel the callback closes), then gives the
  retired textures back; a callback wgpu dropped unrun is `GpuError::Wait` (a lost device still panics inside wgpu).
  The two surface tests use it, and a new test holds the callbacks on another thread to reproduce the case, failing if
  no round held them.
- Crates: `gpu`. No roadmap item moves.
