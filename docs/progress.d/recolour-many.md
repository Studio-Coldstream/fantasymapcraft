# Several symbols are recoloured together

- `ui-egui`: with several placed symbols selected, Properties' Colours section changes a colour role for all of them that paint it: one `object.restyle`, one undo step (#786, from the owner's test UT6). A role says how many of the symbols have it, and "Mixed" when their colours differ; Reset to look works for all of them too. Up to 7 symbols show the colour on the map as it changes; more show it once it is kept.
- No command changed: `object.restyle` already took many symbols.
