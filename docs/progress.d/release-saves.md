# A release build will save maps the moment the file format is final

A release build refuses a map format that is still a draft, so today it cannot save. Whether it can now hangs on one constant,
`format::bundle::DRAFT`: the editor's words about it, and the tests that assumed a draft, hold either way. Tried with it off in a
release build: the command line's tests and the crash-safety tests pass, and so do the editor's for saving, recovering and
starting, but for five that need a pause only development builds have. It stays a draft until the owner says otherwise.

Ready for that day: `testkit::golden` and its example write a World, a City and a Battle map once, as the final version saves
them, and a test opens them in every version after it. It fails if the version is final and its files are missing.

Crates: `format`, `testkit`, `engine`, `tools`, `ui-egui`. Roadmap: R8 F1.
