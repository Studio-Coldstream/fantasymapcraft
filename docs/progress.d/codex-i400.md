# Group accepts selections with legacy object names

The ui-egui Group action falls back to its existing plain default when a derived name fails the shared command name check (#400). Existing objects keep their stored names. Regression coverage loads legacy names containing a control, bidi control, line separator or paragraph separator and checks grouping, valid group names and one-step undo.

Duplicate and paste preserve stored names without submitting a new name parameter; Rename prefills the stored name and submits only a changed name. They need no corresponding derived-default change. The tools validation policy is unchanged. This repairs R5 V3f; no roadmap checkbox changes.
