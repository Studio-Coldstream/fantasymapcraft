# The canvas makes the paper sheet once for all its tiles

- `derive`: a host may give its builds a `Sheets` (`GivenCoasts::with_sheets`) where they keep the paper sheets they make and find them again. A build given none makes its own, as before.
- `ui-egui`: the canvas gives its tiles and its live coast one `Sheets`.
  - 24 tile builds of an aged (recipe 6) sheet took 1151 ms in a debug build; they now take 58 ms.
  - The tiles that show an edit were held back by this: the one-click fill that blinks (#784), and moves that lag (#782, #783).
