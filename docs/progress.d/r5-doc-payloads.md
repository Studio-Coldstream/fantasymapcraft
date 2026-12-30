# Placed symbols, fill areas, generation records and layer opacity in the document

R5 DM1 (R5.1, R5.3, R5.7 groundwork). `doc`: `Payload::Instance` (a symbol chosen by slot or pinned to one pack's symbol, by
document-owned ids; a canonical placement; the fill area and slot it came from; what the user changed on it),
`Payload::FillArea` (an area's shape and parameters), generation records on the map, user-layer and group opacity
(stored, not drawn until LO1), which core layers take the new kinds, and `Payload::remap_ids`, the one walk of a
payload's ids. Every new field is in the semantic hash (encoding 1). `format`: three patches, `NodeRename`,
`NodeOpacity` and `ObjectMeta`; undo uses `ObjectMeta` for name and lock changes. `engine`: re-keying walks every
payload kind through `doc`, so a symbol or fill area committed behind an edit that derives ids is re-keyed, not
refused. Renaming a layer and its opacity are refused under locks, like any edit. `brush-model`: a region
reader with one vertex budget over all rings, which a fill area's shape reads through. No commands and no drawing
yet. Crates: `brush-model`, `doc`, `format`, `engine`. No roadmap checkbox changes.
