# Preserve JSON float bits in app builds

The workspace serde_json dependency enables float_roundtrip for every app, replacing
local feature overrides in testkit and the feel rig. xtask json-floats checks the
workspace feature and member inheritance offline, and runs among ci checks.
format exercises the actual journal patch codec with seeded finite f64 values,
subnormals and neighbours of one, comparing bits. This protects D3b base
fingerprints, semantic hashes and replay from save/reopen drift; no roadmap
checkboxes change. JSON bundles/checkpoints, engine journal headers/outcomes and
recipes, MCP bodies, CLI input/output and feel-rig recordings all use serde_json.
The journal crate stores opaque bytes; format and engine own its JSON codecs.
