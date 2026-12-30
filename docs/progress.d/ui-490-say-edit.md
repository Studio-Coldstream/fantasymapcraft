# An edit's announcement is no longer replaced by its commit's notices (#490)

- Every edit the editor says when it is admitted (renames, moves, deletes, layer changes, labels, colours, fills,
  placing, rivers and more) now keeps that text when its commit brings notices; they are said after it, in one
  live-region message. An edit that changed nothing is said by its commit's notice alone ("already has that name;
  nothing changed."), and only when its commit brings one: with no notice its admission text stands.
- What one settlement brings is said in one message, so a later commit or a failure no longer replaces an earlier
  one. Only the desktop's "not saved to disk" notice (a map without a recovery folder), which describes the session,
  is said once, last; equal notices about objects (two held fills) are each said.
- Crates: `ui-egui`. Roadmap: none moved (a follow-up of #454).
