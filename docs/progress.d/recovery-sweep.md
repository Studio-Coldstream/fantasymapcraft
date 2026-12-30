# Recovery folders of closed maps are removed once they keep nothing

- A closed map left its recovery folder behind for good, with the 24-hour list of requests already answered. The editor, the command line (when it
  edits) and the MCP server remove such folders now, at most 256 at a time (#958). A folder that is open, holds a map, has a commit still to report,
  or was changed within the day stays. A page in a browser does not do this yet.

Crates: platform, engine, ui-egui, the command-line app. Roadmap: R8.
