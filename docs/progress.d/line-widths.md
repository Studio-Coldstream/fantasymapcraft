# Roads and rivers as wide as suits the map

A road, trail, sea route or river drawn without a style of its own now takes widths that follow the map's size. On a new World map (2048 map units across) a road was 1.6 units wide, under one pixel on a 1000-pixel picture; it is 6.4 now, and a river's mouth 16, the River brush's. Lines already on a map keep the widths stored with them.

The commands' description of a fill's and a spray's `spacing` said map units; it is multiplied by the map's symbol size, and now says so.

Crates: `tools` (`route.draw`, `route.edit`, `river.draw`, `scatter.fill`, `scatter.spray`). Roadmap: R5.1.
