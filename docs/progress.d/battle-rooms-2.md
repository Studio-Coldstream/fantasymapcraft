# Rooms on a Battle map are things of their own

With **Select** a click takes one room, not all rooms and walls at once (D334). It is dragged, or moved with Alt and the arrows, on the grid and with what
stands in it, and is seen whole where it goes; handles move the walls on a side; Ctrl D, or Ctrl C and Ctrl V, make another near by, where it lies on nothing, and Ctrl V in another Battle map too; Delete takes it away. A click on a wall of the room takes that wall. Where a
room cannot go is shown as it is dragged. A door two rooms shared becomes two when they are pulled apart, and that is said.

A room's **Properties** has its size in cells, its floor, its walls, and Join, Cut and Split; so has a right-click. These, Restyle and Delete leave the tray.

A Battle map has five tabs: doors and windows are on **Walls** (D338), and the grid is a switch beside Snap to grid. The tabs and All layers count the same things, and
what a person counts on the map: 2 on Walls for two rooms, "2 rooms, with 5 doors and windows" in the help. A prop always goes to Props.

New commands: `battle.move_rooms`, `battle.copy_rooms`, `battle.resize_room`, `battle.take_rooms`, `battle.paste_rooms`; `battle.delete` and `battle.restyle` take several rooms.

Crates: battle, tools, ui-egui, testkit. Roadmap: none moved.
