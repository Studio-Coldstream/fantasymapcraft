# What there is to choose from: `symbol.list`, `brush.list`, `paper.list`

An agent drawing a map through MCP had to guess the names of symbols, brushes and papers (in a rehearsal, D272:
about 375 refused guesses). Three read-only commands list them. `symbol.list` gives every slot a map can be given, with its
name, sizes and number of drawings and a picture of them all, or one slot's drawings, each with a seed that picks it.
`tools` (the symbols), `engine` (brushes and papers), `derive` (`Resolver::variants`), `ui-egui` (its tiles are drawn by
the same code).
