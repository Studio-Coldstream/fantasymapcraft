# Lines, labels, realms and decorations in the document

R5 DM2 (R5.1; groundwork for R5.4, R5.5, R5.6). `doc`: `Payload::Line` (a river with its preset and mouth, or a road,
trail or sea route with its style; its steps, seed and what each end meets, as `lines` takes them),
`Payload::Label` (text, style, a point or curve anchor, alignment, overrides), `Payload::Realm` (colour role, parent
and intent shape; its name is the object's), `Payload::Decoration` (compass, scale bar, frame), which core layers
take them, and their ids in `Payload::remap_ids` (with `Payload::named_ids`). Every new field is in the semantic hash
(encoding 1: new tags only); steps, curves and realm shapes are read against their caps. `format` and `engine`: no
code change; their tests now save, patch, re-key and recover the new kinds. `RefId` keeps exactly its bytes, so
the memory ledger's charge for it is what it retains, and P1b M0's walk and model account for every payload kind. No commands and no drawing yet (LI2,
LI3, TE2, TE3, EX3). Crates: `doc`. No roadmap checkbox changes.
