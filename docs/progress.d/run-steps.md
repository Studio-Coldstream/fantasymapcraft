# Many commands in one call for an agent (D272)

An agent connected over MCP makes many edits at once with `run-steps`: up to 256 other tools in order, each its own undo step, until one is
refused. It works on a map of its own and on the one open in the editor. Crate: `mcp`.
