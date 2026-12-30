# fantasymapcraft-city: status

Companion of the [card](README.md): what was measured, and what is known to be weak.

## Measured

- Of 71 towers and gates on a wall round a town a moved step leaves at least 77.5 % bit for bit (it is two stretches of twelve), a moved street 94.4 %.
- On 40 blocks and about 2,140 houses, moving one step 1.6 map units leaves at the least 98.3 % of the houses bit for bit (straight streets) and 97.1 %
  (smooth); moving a crossing with both its streets 97.0 % and 95.1 %.
- One edit on about 5,700 houses and 1,520 stretches: 68 ms with straight streets, 100 ms with smooth ones. The same streets filled by one quarter
  (5,250 houses, 150 back buildings): 119 ms straight and 201 ms smooth, of which finding the 360 blocks takes 26 and 55 ms. At the least 98.8 % of the
  buildings stay bit for bit. Medians of 60; release, one thread of a Ryzen 9 5900X under heavy other load (the slowest edits took up to 450 ms).
- Laid out only near the edit (`rederive_near`, `fill_near`; what was done by hand carried out once first), the same edits: rows 10 ms straight and 18 ms
  smooth (slowest 13 and 25 ms) where the whole town takes 54 and 91 ms; filled by a quarter 63 ms and 105 ms (slowest 91 and 150 ms) where it takes 115
  and 182 ms. Blocks are still found on the whole town (24 and 52 ms of that), and the part worked out reaches twice the reach past the edit (`edit_timing`).

## Refusals, keys and hostile numbers

- Settings are refused by name, towns that contradict themselves and work past the budget are refused, and hostile
  numbers never panic: `city/it::hostile::settings_out_of_range_are_refused_by_name`,
  `city/it::hostile::a_town_that_contradicts_itself_is_refused`, `city/it::hostile::work_past_the_budget_is_refused`,
  `city/it::hostile::streets_and_houses_from_hostile_numbers`. A key is stored and read back:
  `city/it::hostile::a_house_key_is_stored_as_a_slot_and_read_back`.
- Walls that make no sense are refused by name and hostile numbers never panic: `city/it::walls::walls_that_make_no_sense_are_refused_by_name`,
  `city/it::walls::walls_streets_and_water_from_hostile_numbers`, `city/it::walls::work_for_water_with_very_many_edges_is_counted`.
  `city/it::walls::a_tower_or_gate_key_is_stored_as_a_slot_and_read_back`.
- Refusals, order, keys and hostile numbers: `city/it::quarters::quarters_that_make_no_sense_are_refused_and_order_does_not_matter`,
  `city/it::quarters::a_back_buildings_and_a_trees_key_are_stored_as_slots_no_house_has`, `city/it::quarters::quarters_and_blocks_from_hostile_numbers`.

## Known weak

- **Rows.** The outside of a sharp bend has an open corner (rows start square to the step); the corner house and the next may stand up to the
  narrowest house's width and a gap apart; a lot whose ground another street claims stays empty even when that claim is not built; the houses next to a
  newly inserted step change their looks (and whether they have a yard); a house in a lot that was cut has no yard, nor has one before ground that an
  unbuilt lot holds.
- **Walls.** Only straight stretches; a tower at every step, however slight the bend; a gate grows deeper as it grows wider, being one
  drawing scaled; a street that runs along close by a wall may lie under it and its towers, seldom even beside its own gate (reported, not avoided); a
  bank where a bridge passes close by has no tower; a street that meets it at less than 30° gets a gate too narrow for it.
- **Quarters.** Opening a block (a street on its edge taken away, or its end dragged off the street it meets) empties all of it, however large, but for what was
  changed by hand; the houses come back with the street, but with new ids. A street's side that
  looks onto two quarters is built in the style of the one with the greater share of it as far as the next step; a strip of a quarter narrower than its houses may get none. A back
  building may stand behind a lot whose own house found no room. While a back building whose
  kind was chosen by hand does not fit its place, `fill` places the houses twice. A place behind a lot that a better place claims stays empty even when that one
  is not built, so a full quarter has fewer back buildings than would fit. A landmark wider than the street between two steps is offered no place there.
- **Trees.** A tree stands where its cell's point lies in a block and in its quarter and the whole crown is clear; trees may touch each other and may stand in a
  front yard. Nothing makes way for a tree. Only the cells of blocks are looked at, so a quarter drawn far past its town costs what the
  town does: `city/it::quarters::a_quarter_drawn_far_past_its_town_has_the_trees_of_its_blocks`.
- **Near an edit.** The part of the town worked out reaches twice the reach past the edit, and with the default town look the reach of a quarter is about 440
  map units (two ranks of back buildings, yards and trees), so on a capital an edit still lays out about half of the town again (about 1,000 of 2,100
  houses on a town 1,460 map units across). `fill_near` finds the blocks on the whole town every time. Its reports name only what was laid out again (a house
  changed by hand and in the way elsewhere is not named again). A block the edit opened is found as buildings of a quarter in no block; the houses of a
  street's own row are left out of that, as they stand anywhere.
- **A second look.** After a plan that let nothing go, carried out, a second one with nothing changed changes nothing (the near tests check it after every
  edit). A deleted house whose key moved with its lot used to count as standing for the trees (the plan's `update` named it; #867 review), so a second look
  made the trees it had kept off. A plan that lets one go is not settled: the one let go stands as an ordinary building, an obstacle, in the way of
  trees about it, so the next plan may remove them (one step later, it settles). `tools` lays the whole town out after such a plan.

## #871: terraced rows (the commands in `tools`)

`houses.row` and `houses.quarter` take `terraced` (`doc::HouseStyle::terraced`, off when left out, but for a new quarter in the town's core: D262, below): the houses stand wall to wall, as a terrace. `houses::town` gives such a style's kinds a footprint as wide as the drawing's walls are drawn (`Drawer::walled`: every part but the `shade`, across, a line part as far as its stroke reaches, half of `derive::build::symbol_line_width` past it, past the footprint too (#878 review); front and back as before), so a house's shadow falls on its neighbour and, with a gap of 0, the walls touch; and no stagger, so the fronts stand on one line. A house standing in a terraced row is read with the same footprint (its row found by `city::row_styles`, a quarter's by its owner), so it is kept as it stands. Off, nothing changes: `agent_town`'s picture without it is byte for byte what it was. On a straight street at density 1 and gap 0, neighbouring walls are 0.01 map units apart, where without it the shadow keeps about 2.6 between them; the share of the street they line rises with the density; no two overlap; fronts lie within 0.05 of one line (1.6 without); some seeds still give front yards (D249); a step moved at one end leaves every house of the other stretch as it stood: `tools/lib::houses::town::tests::a_terraced_row_stands_wall_to_wall_on_one_line`. Houses drawn with a stroked outline: no two neighbours' drawn covers (`derive::instance_list`'s, the stroke included) overlap: `tools/lib::houses::town::tests::a_terraced_row_of_stroked_houses_keeps_their_strokes_apart`. The near and whole equivalence test lays every other of its rows terraced. On `agent_town`'s walled quarter it lays 162 houses where 128 stood. Weak: where two runs of lots meet, mid-stretch and at a step, the walls are up to a narrow house's width apart; an L-shaped drawing's walls are its whole L, so a gap stays beside its narrower part; about half the quarter's lots there are still blocked, by the main gates' footprints (#876) and at corners.

D262, the town's core terraced by default. A new quarter whose `terraced` is left out is terraced when at least half of its area lies inside a closed town wall that does not cross itself (`crates/tools/src/houses/walled.rs`); a quarter made before any wall, beside an open wall or mostly outside a closed one is not; told `false` it is not, and an edited quarter keeps its value when a wall comes later: `tools/it::houses::a_quarter_in_the_walled_core_is_terraced_unless_told_otherwise`. The half is measured exactly, no crossing rounded to the grid: a slanted wall through a quarter with a hole, cutting both between grid points, gives exactly half as the core and a hundredth of a quantum to either side as not and as the core, where the grid boolean gets one of them wrong, and a wall along three of a quarter's sides counts each once: `tools/lib::houses::walled::tests::half_inside_is_exact_where_a_slanted_wall_cuts_between_grid_points_holes_included`. A bow tie with unequal lobes makes no core, though its large lobe alone would: `tools/lib::houses::walled::tests::a_wall_that_crosses_itself_makes_no_core_however_lopsided`. One work allowance (`MAX_CORE_WORK`) serves all the walls of one command; walls whose bounds miss the quarter cost one unit and are not built; past the allowance the command is refused with a message saying to choose `terraced`, and a cancel stops it: `tools/lib::houses::walled::tests::the_allowance_covers_every_wall_of_a_command_and_a_cancel_stops_it`. With `terraced` given, no wall is read. Left out of a new quarter, the command declares that it reads the whole map, so a wall pending beneath it that is withdrawn works it out again, as if the wall had never been drawn: `tools/it::houses::a_quarter_over_a_pending_wall_that_is_withdrawn_is_worked_out_without_it`. Not tested: that older maps keep their drawing (nothing stored is read anew, by reading `fill`). Why the walled old town and not the quarters nearest the square: a closed wall says plainly where the old town is, where "nearest the square" would need a distance of our own choosing. `agent_town` leaves `terraced` out of its walled quarter now and gets it by the default.
