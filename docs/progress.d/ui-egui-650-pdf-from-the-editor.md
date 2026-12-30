# The editor exports a PDF of a map with many symbols, and a failed export stays in sight (#650)

- Cause: a job off the editor's frame had at most 256 MiB to draw with, whatever was free, and the PDF writer's
  estimate charged every point at the rate of the costliest one. A map with about 500,000 points, symbols counted
  wherever they stand, was refused as soon as it was opened; SVG has no such estimate.
- `render`: the estimate charges points, paths, pattern uses and opacity groups apart, from counted heap. It is about a
  quarter of what it was for maps of detailed symbols, and more than it was for nested opacity groups, which the old one
  fell short of.
- `engine`: `Session::widen_job` gives a job refused for memory what it needs from the session's budget, the caches and
  the looks giving way, never history; the budget itself is unchanged. A cancel while the list is built is a cancel.
- `ui-egui`: the job runs again in that room, the canvas's tiles given up for it and drawn again after. A failed export
  says what failed and what to do at the top of the Export sheet and in the live region, and stays until the next
  export or until the sheet is closed; with the sheet closed, a status-line button shows why.
- Roadmap: R5.6 (stays `[~]`).
