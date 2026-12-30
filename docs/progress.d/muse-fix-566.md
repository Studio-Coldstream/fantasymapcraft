# worldgen: card corrections and the tests the audit asked for (#566)

- `fantasymapcraft-worldgen`: corrected the crate card against the code (invariants 1–8, contracts and
  status), widened the hostile sweeps to land detail 0–10 and outline detail 0–8, and added tests for the
  finest-detail caps, the reported vertex count, and `landmasses + islets` equalling the polygon count.
  One module doc comment in `lib.rs` now says the digest tests pin the land's geometry, which is what
  they hash.
- No roadmap item changed.

- Review fixes: exercise actual ring-cap drops at the internal cleanup boundary and verify their
  notice with share and count satisfied; qualify stored shore tips and zero-share wording.
