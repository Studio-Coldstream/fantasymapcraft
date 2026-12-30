# A display-list build takes coast treatments worked out ahead (R5 CO1b part B2 step 5a-i)

- `derive`: `build_display_list_given` (a flat list, as `build_display_list`) takes `GivenCoasts`, one `GivenCoast`
  per land object, worked out whole by `GivenCoast::work_out` from the object's stored outline. A build takes one only
  when it was made from what the build would make it from: the same stored outline (its storage, which the given
  treatment holds, so the key reads nothing of the land; an equal outline in other storage is worked out), the same
  treatment (table and seed), level of detail, limits and budget. The object's id only finds it. Taken, it is cut as
  `region::treat_in` cuts its own, and the list is the one working it out gives, bit for bit, river mouths included
  (notices too, on land that does not coarsen). The build pays for the treatment's index down to the tile and the cut
  near it instead of for the treatment, and a budget short of that refuses. A treatment not given, or not matching,
  and land within its reach of the map's edge are worked out as before. Exports and every existing caller are
  unchanged. No caller yet: the canvas uses it in step 5a-ii.
- `region`: `GivenTreatment`, the whole coast's treatment worked out ahead and indexed (a tree over each area's rings
  and each ring's runs of edges), and `treated_in`, what `treat_in` gives a window, taken from it (the whole, uncut,
  where `treat_in` draws it so; else cut to what the window keeps; `None` near the map's edge) at what the window
  costs: a tile of a coast ten times longer costs about the same. `treat_in`'s first decisions are shared helpers, and
  `trim` no longer needs the treatment's working state; `treat_in`'s output is unchanged.
- Roadmap: R5.2 stays `[~]` (CO1b part B: the canvas's run is still to come).
