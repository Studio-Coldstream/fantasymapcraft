# R5 LI5a road networks: junctions, the network invariant, snapping and network commands

Roads become connected networks (D110, D112). `doc` adds the road junction, a small object at a point in a road layer
(`world.places`, `city.streets`), listed and locked like any object and not drawn, and a route's `junctions`, the steps
that meet one. One network invariant holds on every committed map: every junction a route names exists in a road
layer, every step that names one lies on it, each junction is met by at least two steps, a road meets a junction once
(a loop's two ends excepted), at most 16 arms meet at one, and an end that meets a junction meets nothing else. Reading
a map, and each transaction a recovery replays, checks it and refuses a broken one by name. Maps and patches written
before junctions keep their bytes and their semantic hash (digests recorded before the change), with no new encoding
version; ids a line names count towards the allocator, so a junction's id is never handed out again.

`tools` keeps the invariant in one routine, settle, through which `route.draw`, `route.edit`, `object.delete` and the
new `junction.move`, `junction.join`, `junction.dissolve` and `junction.find` all go: it works out the final state, removes
a junction left with one step and drops its last tag, checks every final road, every lock and the invariant, and only
then stages, so any refusal changes nothing. A road end may join a junction, a road or the nearest of either within an
explicit reach in map units (`{"snap": {"reach": …}}`, what a UI sends for its snapping distance), in one stated total
order, so the same drawing joins the same target whatever order the roads were drawn in. A T adds one step to the road
it meets and changes only that segment's dashes; moving a junction moves every road end there in one undo step;
deleting a road never moves another. `lines` adds exact nearest points and crossings on the grid; `engine` adds the
`junction` area; `derive` skips junctions without reporting them; the editor runs the new commands from its list of
all commands.

Advances R5.1 (LI5a of r5-plan row 47). No roadmap checkbox changes: LI5b draws junctions clean across layers, and the
road tool's snapping by default and its handles are the editor lane's. Crates: `doc`, `lines`, `format`, `derive`,
`engine`, `tools`, `ui-egui` (a test), `render` (a test fixture).
