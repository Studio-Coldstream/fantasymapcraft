# ui-egui: Your maps lists maps by file name, and New map is always there (#656, #657)

- Your maps rows are labelled by the file's name without `.fmap`, not by the title recorded in
  `recent.json` (#656: `UT5.fmap` was listed as "Untitled"). The recorded title still shows,
  dimmed in the selected row's detail when it differs from the file name and is not the default
  title; the detail and the row's hover still name the file's path, so two files with the same
  name in different folders stay distinguishable. The `recent.json` format is unchanged.
- A New map row pinned at the top of Your maps, styled and selected as its rows are, returns to
  the new-map choices as they were (kind, settings and typed seed kept) by click, Enter or the
  arrow keys, including after Open was cancelled or failed (#657).
- Crates: `ui-egui`. Roadmap: none moved.
