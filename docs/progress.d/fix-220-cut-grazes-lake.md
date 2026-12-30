# realm.split names the corner, not the hole, when rounding makes the cut run into itself

- `tools` (`realm/cut.rs`): before the hole-crossing message, the noded cut's inside sub-edges are checked for meeting other than at their shared vertices. A cut grazing a lake's vertex within a quantum could be rounded into crossing itself with no vertex there; its faces said "crosses a hole" although the cut divides the realm exactly and a move of a quantum divides it. It now gets the corner message (#220). Which cuts are accepted is unchanged.
- The check compares only sub-edges of different drawn segments (and consecutive ones for folding back), so thousands of crossings on one drawn segment do not reach its cap and turn a true hole crossing into the corner message.
