# Translate parameter refusals

Engine parameter refusals now carry base messages with static complete English keys and literal field/code arguments. A literal-only invalid! macro preserves existing rule text. Serde diagnostics stay literal. Tools forward lower-layer messages intact rather than flattening them; those refusals lose the generic parameter prefix and route/preset wrapper labels. UI serde errors use the same helper; testkit uses the macro. Base serialization is unchanged.

Roadmap: R3.7 command-refusal contract and architecture §7.6 translation repair only; no roadmap checkbox changes.
