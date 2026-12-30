# Land can be dressed with rivers, mountains, hills and forests

- New command `world.dress` (N-W-24, HP-08's dress pass): from a seed and how much of each, it draws river systems that run from high ground to the sea, mountain ranges with hills round them, and forests (pines in the north, broadleaves in the south) on any land, painted or generated. Everything it draws is an ordinary river or fill; the whole is one undo step; `replace` takes the last dressing away first. A dressing never places more symbols than one deletion removes: on a map whose symbols are small beside it (any large one), they are drawn larger and farther apart, and it says so.
- In the app it runs from All commands; its own place in the editor, names and towns are left.
- Crates: `worldgen` (`dress_land`, recipe `worldgen.dress` v1), `tools`, `testkit` (a step in the reference session).
