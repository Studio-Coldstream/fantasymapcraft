# R5's budgets are measured on a very large map

`crates/testkit/examples/r5_budgets.rs` makes the World map of R5's budgets with the commands an agent has (16,384 × 12,288 map
units, 250,000 coast vertices, 20,000 symbols, 150 rivers and roads, 40 realms, 300 labels), edits it, undoes and redoes it all,
edits it again with little room for history, exports, saves and opens it, and prints a table with a verdict per budget. A program, not a test:
nothing in the gate runs it.

Crates: `testkit` (and `format` gains it as a user). Roadmap: the evidence for R5's exit.
