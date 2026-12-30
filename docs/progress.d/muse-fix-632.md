# ui-egui tests: an announcement is counted even when its text reuses an address (#632)

The `ui-egui` integration tests' `Announcements` helper counted announcements by the address of the said text, so a repeated announcement could be missed when its new string landed where an earlier one had been freed. The editor now keeps a sequence number that rises on every announcement (through the new `Editor::said_seq` accessor), and the helper counts by that sequence. No roadmap item changed.
