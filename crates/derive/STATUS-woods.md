# derive: trees and outcrops on Battle maps

Companion of the [card](README.md) (D338).

In a Battle map's Trees layer a placed symbol with parts in the role `shadow` is two instances of its one definition (`src/build/instances.rs`): what the shadow's parts
draw, as the object's consequence, and the rest in its place. The shadows go where a layer's water lines go, to the bottom of the core group, faded with their
user layer, and those of one strength in one user layer are one group (`layers::one_shadow`, as the layer ends): each in it at full strength, the group at the
shadow's own. So two shadows of a layer on the same ground are one, those of two layers two, every opacity counted once, and a crown is never darkened by the tree beside it. Every back end draws the list, so all of them have it. An object's own colour for the role
is kept; a pattern (a print look's) is left as it was, in the symbol. Other layers draw a symbol whole, its shadow with it, but for
what grows (`shadow_apart`: a slot that begins with `tree.`): in Props, Terrain and the rest each user layer's trees have one shadow too, directly beneath the first of
them in that layer, for at the bottom of the core group it would lie under painted rock: `tools/it::woods::trees_among_props_and_rocks_have_one_shadow_beneath_them`.
Guards: `tools/it::woods::the_shadows_of_a_wood_are_one_beneath_its_crowns`, `tools/it::woods::two_layers_of_trees_cast_two_shadows` (`tools` has the
commands to place one).

`symbols::RolePaints::without` leaves a role out. `styled_instance_list` and `instances_list`, a symbol by itself and ghosts, draw it whole.
- **A dab of rock** (`battle_outdoors::outcrop`), under four cells either way, has no room for a top inside its face and read as a pit: it is drawn pale, lit from the
  upper left. A piece that another rock which is shown touches, another object's or another layer's, is a part of a mass and no outcrop; what touches is worked out
  once a build, over the whole map, so tiles agree: `derive/it::outdoors::pieces_of_cliff_that_touch_are_a_mass`. A mass is drawn as ever: `derive/it::outdoors::a_dab_of_rock_is_an_outcrop_and_a_mass_stays_as_it_is`.
- **Height on a rock** (`src/build/outcrop_tops.rs`, D347, D350), on a map with `doc::MapSettings::raised_rocks`: an outcrop over some two cells rises to a short
  ridge off its middle, with facets light towards the upper left and dark away from it, coming in gently with the size; the largest have a broken block about the
  ridge, and cracks go along the edges. From the outline and the seed alone, whole for each piece, so tiles agree: `derive/it::outdoors::a_rock_across_tiles_is_one_rock`,
  `derive/lib::build::outcrop_tops::tests::a_top_is_small_and_near_its_rock_whatever_the_outline`. A map without the mark draws its rocks as before:
  `derive/it::outdoors::a_larger_outcrop_has_height_on_top_on_a_map_made_since`. A tile packed with them takes a fifth longer to draw.
- **Water runs through rock** that says so (`doc::Surface::water_through`; `battle_outdoors::dry`): it is drawn without what the shown water of the Water layer covers, its
  face along it, and is whole again where the water is hidden or gone; rock without the mark covers the water, as it was drawn before there was one:
  `derive/it::outdoors::water_runs_through_the_rock_that_says_so`. Only the stretches of the water near a piece of rock are looked at (`near`), of the whole piece, so tiles agree,
  and a host's builds keep what they made (`Sheets::dry`): about 10 ms for a cliff of 2,800 points once its water changed, under 2 ms a tile on a map with 74,000 points of water.
