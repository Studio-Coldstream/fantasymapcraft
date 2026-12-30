# pack, ui-egui: area slots say what is wrong with them, by the map's mode (#440)

- `pack`: an unsorted `area_slots` list is refused as `PackError::Unsorted` ("The list area_slots is not
  sorted.") and a repeated entry as `PackError::Duplicate` ("names the same thing twice"); both were one
  conflated refusal whose field text read into the sentence.
- `ui-egui`: the Fill with symbols summary says "No loaded pack declares symbols for filling areas." when no
  slot can fill an area in the map's mode, by the Symbols library's own offering rule
  (`library::has_area_slot`, over `collect_slots`), not when no pack lists any area slot.
- The rule with several packs is now written in the `pack` and `tools` cards: one pack must both list the
  slot and hold a symbol for it in the map's mode. The Symbols library offered a slot when one pack listed it
  and another held its symbol, which `scatter.fill` then refused; it now follows the same rule.
- Crates: `pack`, `ui-egui` (the rule sentence also in `tools`' card). Roadmap: no roadmap item changed.
