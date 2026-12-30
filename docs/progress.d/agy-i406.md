# A refused place name keeps its field and the keyboard; a switch that drops it says so

`ui-egui` (#406, D166 J7b): when `label.add` refuses a typed place name (a locked Names layer, a
look with no text style), the Label tool's field keeps the name and takes egui's keyboard focus
back, with the warning that says why, after Enter, Tab or a click elsewhere; a new click on the map
keeps the refused field instead of opening another. Letting the tool go (another tool, layer or
map) still switches, and now warns that the name was not added and was dropped, with why, beside
what the switch says, also when another map is opened over it.
