# R5 LI1b rivers with seeded irregularity, and recipe versions that keep saved rivers as they were

Rivers now name the recipe that draws them (D100). Version 1 is LI1's meander and stays the same bit for bit, so saved
rivers and LI1's sheet come out unchanged. Version 2, which new rivers get, adds an irregularity (0 to 1) that breaks
the even meander. Bends grow, shrink and stretch slowly along the river; now and then an apex has a kink (a sharper
turn) or starts a straighter stretch; the inlet's banks get rough edges. All of it is seeded and uses canonical
arithmetic. A version-2 outline is one region without holes: gaps where the banks fold are filled as water, and
joints hold a hairpin a few quanta wide together. Natural presets get irregularity 0.6, and so does `river.draw`'s default. `river.edit` and `river.reseed`
keep a river's version. An unknown version is refused by name, and so is an irregularity on a version-1 river. Files
and journal patches written before this load as version 1 with no irregularity. The semantic hash includes both new
fields, and its encoding is now version 2.

This advances R5.1 (LI1b, between LI2 and LI3). No roadmap checkbox changes. Crates: `lines` (the recipe), `doc` (the
stored fields, their checks and the hash), `tools` (defaults and versions), `packtool` (the sheet shows each natural
preset at irregularity 0.3, 0.6 and 1.0 beside "crack"). Tests only in `format` and `engine`.
