# Names find room for themselves

- `label.arrange` (D203, after R5) moves names that cover another name or a symbol to the nearest clear place, as one undo step: all of them, or those asked for. A name that covers nothing much stays, so does a locked one (lock a name to pin it) and one along a curve; a town's name stays beside its town. Names that find no room are reported.
- The same map always gives the same names, and running it again where all found room changes nothing.
- The reference World map runs it. Crates: `tools`; `testkit` (the reference session); `ui-egui` (not in the tray yet). Roadmap: R5.5's automatic label placement, the command part.
