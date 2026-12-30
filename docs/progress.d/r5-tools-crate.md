# R5 TL0 commands crate and bounded object deletion

Added `tools` at rank 75 with an assembled registry and object point/list/describe/delete
commands. `engine` exposes shared helpers and reserves R5 command areas. Tests cover locks,
one-step undo, hostile parameters, oversized refusal and recovery of fitting restore records.

Advances R5.1 (TL0), E1.2's lock handling, E1.6's deletion bound and E6.4's registry sweep.
No roadmap checkbox changes. MCP, UI and CLI use the assembled registry. The engine's
existing process-local history is not restored after restart; committed deletion and pre-restart
undo patches recover. TL1 follows P1b-D3 to lift the single-record restoration bound.

Painted marks have no stored outline: point queries refuse visible marks explicitly and mark
metadata reports `bounds_supported: false`. No brush dependency was added.
