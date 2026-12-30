# Number field ranges remain accessible while editing

`ui-egui` keeps numeric schema ranges in each field's AccessKit description as well as its placeholder, and shows and enforces exclusive bounds before sending a command. Regression tests cover populated fields and exclusive edges. This refines the existing R5 LO1 command sheets; no roadmap checkbox changes.
