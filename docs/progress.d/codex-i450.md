# Layer and group size multipliers

D181 #450 extends the map content scale through optional layer and nested group multipliers. doc owns the bounded effective-scale chain; format carries sizes in bundles, patches and undo; derive uses it for symbols, names, bounds and caches. tools registers layer.set_size_multiplier with transactional fill re-spacing, preserved hand edits and reported locked fills; engine exposes sizes in queries and journals the patches. ui-egui provides keyboard and accessible Properties controls. Advances roadmap layer/group properties and symbol/name sizing; no roadmap checkbox changes.

Review round 1: tools grouping preserves equal size chains and refuses incompatible ones atomically; depth-limit/reorder and exact-undo guards added. ui-egui names size fields by layer/group and tests group keyboard edits and redraw. derive resolves effective scales once per populated node.
