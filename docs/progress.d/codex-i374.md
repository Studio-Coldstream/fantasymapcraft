# Report clean closes of opened files truthfully

The engine remembers the command watermark loaded from a user file in memory and
uses it when reporting whether close_discard dropped unsaved work. Later edits
still count as discarded; explicit saves keep their existing journal watermark.
The opened-file baseline is never written to checkpoints or save records, so
recovery content, save reports and recovery retention decisions are unchanged.
Regression coverage checks opened-file edit/save/close relations and recovery
before and after rotation. This corrects UT4 explicit-saving close reporting
(#374); no roadmap status flips.
