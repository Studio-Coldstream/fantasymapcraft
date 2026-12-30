# object.delete works in release builds: its codec check no longer applies the format-0 write policy

- `format`: `Patch::check_records` runs `encode_records`' size and shape checks without the build's format-0 policy, and keeps nothing.
- `tools`: `object.delete` checks each restore with it instead of `encode_records(Build::CURRENT, …)`, so a release build deletes in an unattached, in-memory session (#203). Writing format 0 is still refused in release builds.
