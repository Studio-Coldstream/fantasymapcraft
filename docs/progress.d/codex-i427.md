# Independent symbol fill rows

D179 (#427): tools and ui-egui show each symbol fill as one named object with expandable symbols and independent visibility, locking and deletion. Derived fill names use the label cut, symbol counts use singular/plural forms, and deletion refusals identify a locked child or a lower session history limit.
Doc adds backward-compatible fill visibility; derive honors it, with format payload compatibility retained and constructor updates in scatter, engine and packtool.
Advances the R5 layer-list and scatter behavior; no roadmap checkbox changes.
