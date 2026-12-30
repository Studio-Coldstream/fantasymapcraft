# Important symbols first within fills and groups

D181 amended (#451): tools shares stable specialisation/retained-history ordering between
object.list and ui-egui's accessible layer rows. Engine exposes read-only query history;
recency is session-local and forgotten on reopening or history eviction. Document, drawing
order and undo steps are unchanged. R5 layer-list refinement; no roadmap checkbox changes.

Review round: tools shares one lazy recency lookup per listing and orders each node once;
ui-egui caches ordering by session view and history length. Generic-only lists skip history.
Automation again lists tombstones after live objects with include_children, while rows hide
them. Regressions cover clearing tombstones, grouped fills, redo recency and cache reuse.
