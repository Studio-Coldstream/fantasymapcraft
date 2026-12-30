//! Every content of a pack with symbols the program has carried, and that each symbol a map could name of it by its exact drawing
//! is shown by the pack carried now: by the same drawing, or by the one the pack declares in its place (`pack::resolve_item`).
//! A pack raised to a new version adds a row; one raised without its history, or carried without its ledger, fails here.

use std::sync::Arc;

use fantasymapcraft_pack::{ItemId, Pack, PackId, PackKey, resolve_item};
use fantasymapcraft_tools::packs::host_packs;

/// One content the program has carried, as a map names it.
struct Carried {
    pack: &'static str,
    version: u32,
    /// Its content hash.
    content: &'static str,
    /// Its symbols: `castle.1-4` are four.
    symbols: &'static str,
    unshown: Unshown,
}

/// Symbols no drawing of now is shown for, and why: a map that names one shows a marked placeholder and says so.
struct Unshown {
    /// As in [`Carried::symbols`]; [`ALL`] of them.
    of: &'static str,
    why: &'static str,
    /// The version of the pack that lacks the record of them; the next has to have it.
    while_at: Option<u32>,
}

const ALL: &str = "*";
const NONE: Unshown = Unshown { of: "", why: "", while_at: None };

/// Oldest first for each pack; a row is never changed or taken out.
const CARRIED: &[Carried] = &[
    Carried {
        pack: "battle-stone-and-timber",
        version: 3,
        content: "426cc0bec38d8cbaf2a04fa8ce2e48629fc09a6738d3a9a225a7c6007720d22a",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 chair.1-4 chest.1-4 counter.1-4 \
         crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 portcullis.1-4 rack.1-4 rubble.1-4 rug.1-4 sacks.1-4 \
         sarcophagus.1-4 secret-door.1-4 stairs.1-4 statue.1-4 table.1-4 trapdoor.1-4 well.1-4 window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 3,
        content: "ee675d26834a3e3b3c3ad2c1e0d3238adf7ccce295dc895111f337c7ac994a50",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 chair.1-4 chest.1-4 counter.1-4 \
         crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 portcullis.1-4 rack.1-4 rubble.1-4 rug.1-4 sacks.1-4 \
         sarcophagus.1-4 secret-door.1-4 stairs.1-4 statue.1-4 table.1-4 trapdoor.1-4 well.1-4 window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 4,
        content: "dbfc925d230139b11e46847a53e33b6759066860abf61b5cbe5235746101755e",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 chair.1-4 chest.1-4 counter.1-4 \
         crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 portcullis.1-4 rack.1-4 rubble.1-4 rug.1-4 sacks.1-4 \
         sarcophagus.1-4 secret-door.1-4 set-chair.11-14 set-table-four.11-14 set-table-six.11-14 stairs.1-4 statue.1-4 \
         table.1-4 trapdoor.1-4 well.1-4 window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 5,
        content: "e952006cd9ef7c86389dcd9f383cb5ebf2bc52c46ee2d2f80aaa14f310304a8b",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 chair.1-4 chest.1-4 counter.1-4 \
         crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 portcullis.1-4 rack.1-4 rubble.1-4 rug.1-4 sacks.1-4 \
         sarcophagus.1-4 secret-door.1-4 set-chair.11-14 set-table-four.11-14 set-table-six.11-14 stairs.1-4 statue.1-4 \
         table.1-4 trapdoor.1-4 well.1-4 window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 6,
        content: "85b39f96e3d204c4322704867ed5361be0f97381eb3331de4f21d59f7e9dfe43",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 chair.1-4 chest.1-4 counter.1-4 \
         crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 portcullis.1-4 rack.1-4 rubble.1-4 rug.1-4 sacks.1-4 \
         sarcophagus.1-4 secret-door.1-4 set-chair.11-14 set-table-four.11-14 set-table-six.11-14 stairs.1-4 statue.1-4 \
         table.1-4 trapdoor.1-4 well.1-4 window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 7,
        content: "86073549bd47bce82c5e83ed36af5fac6f8d6cf82f1dd51a17d1350d960f1cc1",
        symbols: "altar.1-4 arch.1-4 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 broadleaf.1-4 bush.1-3 \
         chair.1-4 chest.1-4 conifer.1-3 counter.1-4 crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 \
         portcullis.1-4 rack.1-4 reeds.1-3 rocks.1-3 rubble.1-4 rug.1-4 sacks.1-4 sarcophagus.1-4 secret-door.1-4 \
         set-chair.11-14 set-table-four.11-14 set-table-six.11-14 stairs.1-4 statue.1-4 table.1-4 trapdoor.1-4 well.1-4 \
         window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "battle-stone-and-timber",
        version: 8,
        content: "875534aedd41162c440e4612531978f455b9ac2f72c18d87cca8c0906b52d8aa",
        symbols: "altar.1-4 arch.1-4 bare.1-2 barrel.1-4 bed.1-4 bench.1-4 bookshelf.1-4 boulder.1-4 brazier.1-4 broadleaf.1-4 bush.1-3 \
         chair.1-4 chest.1-4 conifer.1-3 counter.1-4 crate.1-4 door.1-4 double-door.1-4 fire.1-4 ladder.1-4 pillar.1-4 \
         portcullis.1-4 rack.1-4 reeds.1-3 rocks.1-3 rubble.1-4 rug.1-4 sacks.1-4 sarcophagus.1-4 secret-door.1-4 \
         set-chair.11-14 set-table-four.11-14 set-table-six.11-14 stairs.1-4 statue.1-4 table.1-4 trapdoor.1-4 well.1-4 \
         window.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "city-market-town",
        version: 3,
        content: "1e1d933775d32414d2fb8c698ab1035a5c4fb956e211af076c5218cc8c2377f9",
        symbols: "bridge.1-4 church.1-4 gate.1-4 hall.1-4 hedge.1-4 house-large.1-4 house-medium.1-4 house-small.1-4 quay.1-4 row.1-4 \
         tower.1-4 tree.1-4 wall.1-4 wall-corner.1-4",
        unshown: Unshown { of: ALL, why: "the pack was made before packs kept a record", while_at: Some(4) },
    },
    Carried {
        pack: "city-market-town",
        version: 4,
        content: "183a6cbfe0a7478f1a1e70a92abc76a064202d2725b33f7ef5a2e60221a41178",
        symbols: "abbey.1-4 bridge.1-4 cathedral.1-4 church.1-4 gate.1-4 guildhall.1-4 hall.1-4 hedge.1-4 house-large.1-4 \
         house-medium.1-4 house-small.1-4 inn.1-4 market-cross.1-4 mill.1-4 quay.1-4 rotunda.1-4 row.1-4 tower.1-4 tree.1-4 \
         wall.1-4 wall-corner.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "dev-world",
        version: 1,
        content: "f767d0de2521306e7b090d62f0272d11043be0ad445d727b7df624dab8b449bb",
        symbols: "hill-a hill-b mountain-a mountain-b mountain-c town tree-broadleaf tree-conifer",
        unshown: Unshown { of: ALL, why: "plain shapes for tests, with no record", while_at: None },
    },
    Carried {
        pack: "dev-world",
        version: 2,
        content: "a819c84db8652a34ca6887569c1519f13795385bc101aa3a33ead681eb829e44",
        symbols: "hill-a hill-b mountain-a mountain-b mountain-c town tree-broadleaf tree-conifer",
        unshown: Unshown { of: ALL, why: "plain shapes for tests, with no record", while_at: None },
    },
    Carried {
        pack: "dev-world",
        version: 3,
        content: "9cf385dcd38e6484c591ff6d602689e6b6f6b80d6cebc562381207c2378dc410",
        symbols: "hill-a hill-b mountain-a mountain-b mountain-c town tree-broadleaf tree-conifer",
        unshown: NONE,
    },
    Carried {
        pack: "world-marker",
        version: 1,
        content: "088323b18c9f7803fb089b5849ccda692ca100ac2988ec0aa04f0a75fa82bcf0",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.2-5 city.1-4 compass.1-4 conifer.1-6 hamlet.1-4 hill.1-6 marsh.1-6 \
         mountain.1-6 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.2-5 stones.1-4 temple.1-4 \
         tower.1-4 town.1-4 village.2-5 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-marker",
        version: 1,
        content: "b733962a7ba7e857359602f59ab102e93340827798920a325d7d4a51eba4aa44",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.2-5 city.1-4 compass.1-4 conifer.1-6 hamlet.1-4 hill.1-6 marsh.1-6 \
         mountain.1-6 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.2-5 stones.1-4 temple.1-4 \
         tower.1-4 town.1-4 village.2-5 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-marker",
        version: 2,
        content: "eed8d00584a209ef57ef1bf505343374bd4dc390e0097d0026b70d290584b6fc",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.2-5 city.1-4 compass.1-4 conifer.1-6 hamlet.1-4 hill.1-6 marsh.1-6 \
         mountain.1-6 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.2-5 stones.1-4 temple.1-4 \
         tower.1-4 town.1-4 village.2-5 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-marker",
        version: 3,
        content: "57f27add40572b5023d41d8adb2093a23849129107712f99ace09297dd38f7ac",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.2-5 city.1-4 compass.1-4 conifer.1-6 hamlet.1-4 hill.1-6 marsh.1-6 \
         mountain.1-6 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.2-5 stones.1-4 temple.1-4 \
         tower.1-4 town.1-4 village.2-5 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 2,
        content: "02d9bd19c227ea1443332baadd90d6b7e5a3e8d62b5a967f7800b4023599a08b",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 3,
        content: "040c960d6fa2bd7b89d161df0d6938721cf95c13d72aeff2ad0913f10ea97690",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 4,
        content: "6aede3807b93a03245e10125838d750edff0c3288a072e58169a9415da2540a3",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 5,
        content: "051cf679e6846ad3c57d26a725cc178fef58bb67ecc8686899b644660ed6d8e4",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 6,
        content: "c71814bb85f478f486067fd854f9d899b4128064a3fb54f238aac43026590d0c",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 7,
        content: "21a3da5d0811a7806f6656de262b045242ec4f963ae8decf93a6a562c5b58bcc",
        symbols: "broadleaf.1-6 castle.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 hamlet.1-4 hill.1-6 mountain.1-6 \
         port.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 8,
        content: "d3d29e33ed73b763df1e2d63930c1301c67ea1b8c325a74ac983fa6d07e472e3",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 \
         hamlet.1-4 hill.1-6 low-mountain.1-4 marsh.1-6 mountain.1-6 plain.1-6 port.1-4 range-left.1-6 range-middle.1-6 \
         range-right.1-6 ruin.1-4 soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 8,
        content: "df7111d85d9fbe4b2e1098d506ee878fc21a4f79dba9bcd800d153a0a1c9d592",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 \
         hamlet.1-4 hill.1-6 low-mountain.1-4 marsh.1-6 mountain.1-6 plain.1-6 port.1-4 range-left.1-6 range-middle.1-6 \
         range-right.1-6 ruin.1-4 soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 8,
        content: "ec0d2666e6b06cafa70443210d6caf4d4f183a1fa0700910172c5df68e8ed0a6",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 compass-ornate.1-2 compass-plain.1-2 conifer.1-6 \
         hamlet.1-4 hill.1-6 low-mountain.1-4 marsh.1-6 mountain.1-6 plain.1-6 port.1-4 range-left.1-6 range-middle.1-6 \
         range-right.1-6 ruin.1-4 soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 9,
        content: "98ee1859fa0a05a09787dc4da29bf1a1cc69baf25b307b4e86d0014be61a21e0",
        symbols: "arrow.1-4 bold-hill.4-7 boulder.5-8 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 compass-ornate.1-2 \
         compass-plain.1-2 conifer.1-6 field.1-4 hamlet.1-4 hill.1-6 loose-hamlet.6-9 loose-town.1-4 loose-village.1-4 \
         low-mountain.1-4 marsh.1-6 mountain.1-6 open-broadleaf.1-4 plain.1-6 port.1-4 range-left.1-6 range-middle.1-6 \
         range-right.1-6 ruin.1-4 soft-hill.1-4 stone-ring.5-8 stones.1-4 temple.1-4 tents.5-8 timber-bridge.1-4 tower.1-4 \
         town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 10,
        content: "85924a092e92a8600899fb0e55c0fe73cfea1faa1a90004ef2bebbc79917860c",
        symbols: "arrow.1-4 bare-tree.1-4 bold-hill.4-7 boulder.5-8 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 \
         clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass-lettered.1-4 compass-ornate.1-2 \
         compass-plain.1-2 conifer.1-6 corner.1-4 dry-tree.7-10 field.1-4 hamlet.1-4 hill.1-6 loose-hamlet.6-9 loose-town.1-4 \
         loose-village.1-4 low-mountain.1-4 low-mountain-more.1-6 marsh.1-6 mountain.1-6 open-broadleaf.1-4 plain.1-6 port.1-4 \
         range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 soft-hill.1-4 stone-ring.5-8 stones.1-4 temple.1-4 tents.5-8 \
         timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 11,
        content: "0071561dd23bee9cbe12b7b43e6542b65d29b85cc70faa56edc11345604fddf4",
        symbols: "arrow.1-4 bare-tree.1-4 bold-hill.4-7 boulder.5-8 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 \
         clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass-lettered.1-4 compass-ornate.1-2 \
         compass-plain.1-2 conifer.1-6 corner.1-4 creature-centaur.1-4 creature-cyclops.1-4 creature-dragon.1-4 \
         creature-golem.1-4 creature-mimic.1-4 creature-warg.1-4 creature-watcher.1-4 dry-tree.7-10 field.1-4 hamlet.1-4 \
         hill.1-6 land-bear.1-4 land-camel.1-4 land-elephant.1-4 land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 \
         land-penguin.1-4 land-stag.1-4 lighthouse.1-4 loose-hamlet.6-9 loose-town.1-4 loose-village.1-4 low-mountain.1-4 \
         low-mountain-hatched.1-6 low-mountain-more.1-6 marsh.1-6 mountain.1-6 open-broadleaf.1-4 plain.1-6 port.1-4 \
         pyramid.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 sea-kraken.1-4 sea-leviathan.1-4 sea-serpent.1-4 \
         slender-conifer.1-4 soft-hill.1-4 stone-ring.5-8 stones.1-4 temple.1-4 temple-columns.1-4 tents.5-8 timber-bridge.1-4 \
         tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 12,
        content: "f0078fbd3fe2d12b91d06159365d71bd1d4d167592231254155743d40dd4be92",
        symbols: "arches.1-4 arrow.1-4 bare-tree.1-4 bold-hill.4-7 boulder.5-8 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 \
         close-town.1-4 close-village.1-4 clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass-lettered.1-4 \
         compass-ornate.1-2 compass-plain.1-2 compass-star.1-2 conifer.1-6 corner.1-4 corner-stepped.1-2 \
         corner-stepped-double.3-4 creature-centaur.1-4 creature-cyclops.1-4 creature-dragon.1-4 creature-golem.1-4 \
         creature-mimic.1-4 creature-warg.1-4 creature-watcher.1-4 dam.1-4 dry-tree.7-10 field.1-4 hamlet.1-4 hill.1-6 keep.1-4 \
         land-bear.1-4 land-camel.1-4 land-elephant.1-4 land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 \
         land-penguin.1-4 land-stag.1-4 lighthouse.1-4 loose-hamlet.6-9 loose-town.1-4 loose-village.1-4 low-mountain.1-4 \
         low-mountain-fine.1-6 low-mountain-hatched.1-6 low-mountain-more.1-6 marsh.1-6 mountain.1-6 open-broadleaf.1-4 \
         pine.1-4 plain.1-6 port.1-4 pyramid.1-4 range-left.1-6 range-middle.1-6 range-right.1-6 ruin.1-4 sea-kraken.1-4 \
         sea-leviathan.1-4 sea-serpent.1-4 slender-conifer.1-4 soft-hill.1-4 stone-ring.5-8 stones.1-4 temple.1-4 \
         temple-columns.1-4 tents.5-8 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-parchment",
        version: 13,
        content: "6b9cfe86d91944773db05bfe8e6e9b9c1f2273bc6e9da4a4c15067fc43dfc127",
        symbols: "arches.1-4 arrow.1-4 bare-tree.1-4 bold-hill.4-7 boulder.5-8 bridge.1-4 broadleaf.1-6 castle.1-4 cave.1-4 city.1-4 \
         close-town.1-4 close-village.1-4 clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass-lettered.1-4 \
         compass-ornate.1-2 compass-plain.1-2 compass-star.1-2 conifer.1-6 corner-stepped-double.3-4 corner-stepped.1-2 \
         corner.1-4 creature-centaur.1-4 creature-cyclops.1-4 creature-dragon.1-4 creature-golem.1-4 creature-mimic.1-4 \
         creature-warg.1-4 creature-watcher.1-4 dam.1-4 dry-tree.7-10 field.1-4 hamlet.1-4 hill.1-6 keep.1-4 land-bear.1-4 \
         land-camel.1-4 land-elephant.1-4 land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 land-penguin.1-4 \
         land-stag.1-4 lighthouse.1-4 loose-hamlet.6-9 loose-town.1-4 loose-village.1-4 low-mountain-fine.1-6 \
         low-mountain-hatched.1-6 low-mountain-more.1-6 low-mountain-short.1-4 low-mountain-short.6 low-mountain-short.8 \
         low-mountain.1-4 marsh.1-6 mountain.1-6 open-broadleaf.1-4 pine.1-4 plain.1-6 port.1-4 pyramid.1-4 range-left.1-6 \
         range-middle.1-6 range-right.1-6 ruin.1-4 sea-kraken.1-4 sea-leviathan.1-4 sea-serpent.1-4 slender-conifer.1-4 \
         soft-hill.1-4 stone-ring.5-8 stones.1-4 temple-columns.1-4 temple.1-4 tents.5-8 timber-bridge.1-4 tower.1-4 town.1-4 \
         village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 4,
        content: "a2d07b6aa2210b25eeeb949025696623f8541bd74a5b5ed83e9ffe47738bc86d",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 range-left.1-4 \
         range-middle.1-4 range-right.1-4 ruin.1-4 town.1-4 village.1-4",
        unshown: Unshown { of: "broadleaf.1-4 conifer.1-4", why: "its trees were half as large again (D253)", while_at: None },
    },
    Carried {
        pack: "world-pencil",
        version: 5,
        content: "3702cb954080073acadfc103ba8c9f618945cdffee2ced01674ac6cdf9417a87",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 5,
        content: "6af5a071139cf5ba542736d499efa3acb13c64f25a9ed3469d8fb8ad999d184d",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 range-left.1-4 \
         range-middle.1-4 range-right.1-4 ruin.1-4 town.1-4 village.1-4",
        unshown: Unshown { of: "broadleaf.1-4 conifer.1-4", why: "its trees were half as large again (D253)", while_at: None },
    },
    Carried {
        pack: "world-pencil",
        version: 6,
        content: "6c1de33dd44187b30062c595e721d9a2ce0ac7e8484ffda778ce12fb8fc4a8d1",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 6,
        content: "a36432312edd9fa8b4032f45967739d9181aa4c218dca05e6b50de10a2e55e55",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 6,
        content: "d52c6d5cc6a397955ec13c156fa65bbb4ec891534a031162d550cfa490ec7db3",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 7,
        content: "386efc1c32e917645175e7ab0326cefceda9e2cbe9e197b6c39a9172e13c30ba",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 8,
        content: "8a5eb964c28f5ae6c46dc96ac00126c2138cab4e6367cc9572a96a7bb5c0bbfc",
        symbols: "broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 mountain.1-4 port.1-4 \
         range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 temple.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 9,
        content: "c74ee83b24c017f4a9f0ab59a9c837615d8365d0c930476b24fa9be2c5bfa487",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 \
         low-mountain.1-4 marsh.1-6 mountain.1-4 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 \
         soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 9,
        content: "c9671b43cfcd8f32d5c7d7b2a51df84887cf3befae9bba1f95686706d104aade",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 \
         low-mountain.1-4 marsh.1-6 mountain.1-4 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 \
         soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 9,
        content: "e87ea7b48974467a72a2e2ea32af2758af252dbd5562c0ab4605c0f74e040f97",
        symbols: "arrow.1-4 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 hamlet.1-4 hill.1-4 \
         low-mountain.1-4 marsh.1-6 mountain.1-4 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 \
         soft-hill.1-4 stones.1-4 temple.1-4 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 10,
        content: "804bad861aa09c89b120f4482299bfb480342fd79ae591d5102bec522f1a97ba",
        symbols: "arrow.1-4 bold-hill.9-12 boulder.5-8 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 compass.1-4 conifer.1-4 \
         field.5-8 hamlet.1-4 hill.1-4 loose-hamlet.7-10 loose-town.1-4 loose-village.4-7 low-mountain.1-4 marsh.1-6 \
         mountain.1-4 open-broadleaf.1-4 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 \
         soft-hill.1-4 stone-ring.1-4 stones.1-4 temple.1-4 tents.10-13 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 11,
        content: "fff91d8172d29c864f6d0a0e5ef7266cbaffd9a174eae409d0fe79c0bca451a6",
        symbols: "arrow.1-4 bare-tree.1-4 bold-hill.9-12 boulder.5-8 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 \
         clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass.1-4 compass-lettered.1-4 conifer.1-4 corner.1-4 \
         dry-tree.1-4 field.5-8 hamlet.1-4 hill.1-4 loose-hamlet.7-10 loose-town.1-4 loose-village.4-7 low-mountain.1-4 \
         low-mountain-more.1-6 marsh.1-6 mountain.1-4 open-broadleaf.1-4 plain.1-6 port.1-4 range-left.1-4 range-middle.1-4 \
         range-right.1-4 ruin.1-4 soft-hill.1-4 stone-ring.1-4 stones.1-4 temple.1-4 tents.10-13 timber-bridge.1-4 tower.1-4 \
         town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 12,
        content: "e763ac9fb6aabcb2457a973353b0db8deb9bf9608f418db6f9bcdc23a703847e",
        symbols: "arrow.1-4 bare-tree.1-4 bold-hill.9-12 boulder.5-8 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 \
         clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass.1-4 compass-lettered.1-4 conifer.1-4 corner.1-4 \
         creature-centaur.1-4 creature-cyclops.1-4 creature-dragon.1-4 creature-golem.1-4 creature-mimic.1-4 creature-warg.1-4 \
         creature-watcher.1-4 dry-tree.1-4 field.5-8 hamlet.1-4 hill.1-4 land-bear.1-4 land-camel.1-4 land-elephant.1-4 \
         land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 land-penguin.1-4 land-stag.1-4 lighthouse.1-4 \
         loose-hamlet.7-10 loose-town.1-4 loose-village.4-7 low-mountain.1-4 low-mountain-hatched.1-6 low-mountain-more.1-6 \
         marsh.1-6 mountain.1-4 open-broadleaf.1-4 plain.1-6 port.1-4 pyramid.1-4 range-left.1-4 range-middle.1-4 \
         range-right.1-4 ruin.1-4 sea-kraken.1-4 sea-leviathan.1-4 sea-serpent.1-4 slender-conifer.1-4 soft-hill.1-4 \
         stone-ring.1-4 stones.1-4 temple.1-4 temple-columns.1-4 tents.10-13 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 13,
        content: "d791beb99c9e8a40774ca685136e612f520e0133751328d9e22fd7e37cfb6888",
        symbols: "arches.1-4 arrow.1-4 bare-tree.1-4 bold-hill.9-12 boulder.5-8 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 \
         close-town.1-4 close-village.1-4 clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass.1-4 \
         compass-lettered.1-4 compass-star.1-2 conifer.1-4 corner.1-4 corner-stepped.1-2 corner-stepped-double.3-4 \
         creature-centaur.1-4 creature-cyclops.1-4 creature-dragon.1-4 creature-golem.1-4 creature-mimic.1-4 creature-warg.1-4 \
         creature-watcher.1-4 dam.1-4 dry-tree.1-4 field.5-8 hamlet.1-4 hill.1-4 keep.1-4 land-bear.1-4 land-camel.1-4 \
         land-elephant.1-4 land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 land-penguin.1-4 land-stag.1-4 \
         lighthouse.1-4 loose-hamlet.7-10 loose-town.1-4 loose-village.4-7 low-mountain.1-4 low-mountain-fine.1-6 \
         low-mountain-hatched.1-6 low-mountain-more.1-6 marsh.1-6 mountain.1-4 open-broadleaf.1-4 pine.1-4 plain.1-6 port.1-4 \
         pyramid.1-4 range-left.1-4 range-middle.1-4 range-right.1-4 ruin.1-4 sea-kraken.1-4 sea-leviathan.1-4 sea-serpent.1-4 \
         slender-conifer.1-4 soft-hill.1-4 stone-ring.1-4 stones.1-4 temple.1-4 temple-columns.1-4 tents.10-13 \
         timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 walled.1-4 windmill.1-4",
        unshown: NONE,
    },
    Carried {
        pack: "world-pencil",
        version: 14,
        content: "d75c202825b5d56096a60a53e9ad13f01fcd119014b0e1125aa9d133e8c78851",
        symbols: "arches.1-4 arrow.1-4 bare-tree.1-4 bold-hill.9-12 boulder.5-8 bridge.1-4 broadleaf.1-4 castle.1-4 cave.1-4 city.1-4 \
         close-town.1-4 close-village.1-4 clustered-hamlet.1-4 clustered-town.1-4 clustered-village.1-4 compass-lettered.1-4 \
         compass-star.1-2 compass.1-4 conifer.1-4 corner-stepped-double.3-4 corner-stepped.1-2 corner.1-4 creature-centaur.1-4 \
         creature-cyclops.1-4 creature-dragon.1-4 creature-golem.1-4 creature-mimic.1-4 creature-warg.1-4 creature-watcher.1-4 \
         dam.1-4 dry-tree.1-4 field.5-8 hamlet.1-4 hill.1-4 keep.1-4 land-bear.1-4 land-camel.1-4 land-elephant.1-4 \
         land-elk.1-4 land-kangaroo.1-4 land-lion.1-4 land-llama.1-4 land-penguin.1-4 land-stag.1-4 lighthouse.1-4 \
         loose-hamlet.7-10 loose-town.1-4 loose-village.4-7 low-mountain-fine.1-6 low-mountain-hatched.1-6 \
         low-mountain-more.1-6 low-mountain-short.1-4 low-mountain-short.6 low-mountain-short.8 low-mountain.1-4 marsh.1-6 \
         mountain.1-4 open-broadleaf.1-4 pine.1-4 plain.1-6 port.1-4 pyramid.1-4 range-left.1-4 range-middle.1-4 \
         range-right.1-4 ruin.1-4 sea-kraken.1-4 sea-leviathan.1-4 sea-serpent.1-4 slender-conifer.1-4 soft-hill.1-4 \
         stone-ring.1-4 stones.1-4 temple-columns.1-4 temple.1-4 tents.10-13 timber-bridge.1-4 tower.1-4 town.1-4 village.1-4 \
         walled.1-4 windmill.1-4",
        unshown: NONE,
    },
];

/// The ids `castle.1-4 rose` names.
fn ids(grouped: &str) -> Vec<ItemId> {
    let one = |s: &str| -> Vec<String> {
        match s.rsplit_once('.').and_then(|(name, range)| Some((name, range.split_once('-')?))) {
            Some((name, (from, to))) => (from.parse::<u32>().unwrap()..=to.parse().unwrap()).map(|n| format!("{name}.{n}")).collect(),
            None => vec![s.to_owned()],
        }
    };
    grouped.split_whitespace().flat_map(one).map(|id| ItemId::new(id).unwrap()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect();
    bytes.try_into().unwrap()
}

#[test]
fn every_symbol_of_every_pack_ever_carried_is_shown_by_the_pack_carried_now() {
    let now: Vec<Arc<Pack>> = host_packs().unwrap().to_vec();
    for row in CARRIED {
        let key = PackKey { id: PackId::new(row.pack).unwrap(), version: row.version, content_hash: unhex(row.content) };
        let at = now.iter().find(|p| p.manifest().id == key.id).unwrap_or_else(|| panic!("{} is carried no more", row.pack)).manifest().version;
        let name = format!("{} {} ({}…)", row.pack, row.version, &row.content[..8]);
        if let Some(only) = row.unshown.while_at {
            assert_eq!(at, only, "{name}: {}. The pack is at {at} now, which has to keep the record: build it with --base, and take this out", row.unshown.why);
        }
        let all = ids(row.symbols);
        let but = if row.unshown.of == ALL { all.clone() } else { ids(row.unshown.of) };
        let missing: Vec<&ItemId> = all.iter().filter(|id| resolve_item(&key, id, now.iter().map(|p| &**p)).is_err()).collect();
        assert_eq!(missing, but.iter().collect::<Vec<_>>(), "{name}: the symbols no drawing of now is shown for");
    }
}

/// What is carried now has its row, for the versions after it.
#[test]
fn every_pack_with_symbols_carried_now_is_recorded() {
    for pack in host_packs().unwrap() {
        let symbols: Vec<ItemId> = pack.symbols().map(|s| s.id().clone()).collect();
        if symbols.is_empty() {
            continue;
        }
        let (id, version, content) = (pack.manifest().id.as_str(), pack.manifest().version, hex(&pack.content_hash()));
        let row = CARRIED.iter().find(|r| (r.pack, r.version, r.content) == (id, version, content.as_str()));
        let row = row.unwrap_or_else(|| panic!("add a row to CARRIED: {id} version {version}, content {content}, symbols {symbols:?}"));
        let mut listed = ids(row.symbols);
        listed.sort();
        assert_eq!(listed, symbols, "{id}");
    }
}
