# Name selection actions with one map walk

ui-egui fixes #362 by sharing one core-layer lookup per selection action, including
Group and Paste's separate lists. Announcements label only their first three ids
and retain the full count; Copy keeps every name in selection order for clipboard
text. Behaviour and wording stay unchanged. No roadmap status changes.
