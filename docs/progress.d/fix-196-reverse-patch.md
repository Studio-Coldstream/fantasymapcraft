# Road junctions: a faded road over an opaque one opens a mouth in it (#196)

Where a road in a faded layer meets an opaque road below it at a junction, the opaque road's casing no longer shows
through the faded road's fill. A reverse patch in the road fill colour is drawn in the lower road's layer, right
after its casing, where the faded fill lies over it, so the faded road opens a mouth in the opaque road (D121: the
opaque road's fill colour at full strength where its casing was, at any opacity). Such a junction is no longer
reported as a faint seam; the notice now names only a road joined over a faded one below it, where that patch is
drawn. At most two booleans per composed group at a junction for the patches (each charged), besides the in-between
checks. The render golden of a T across two layers (one at 60 %) changes accordingly. Design note road-networks v2.2 §6.

Follows up R5.1 (LI5b). No roadmap checkbox changes. Crates: `derive`, `render` (its golden).
