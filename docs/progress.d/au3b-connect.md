# An agent works on the map open in the editor

R5.6 (AU3b). `fantasymapcraft-mcp`: `window`, both ends of a token-checked connection on this computer (`craft-control`):
the editor confines each client to that client's own folders, and the client names each thing it was asked to do.
`fantasymapcraft-ui-egui`: File ▸ Let automation connect, off at every launch; the title bar says who is connected, what
files they reach, and stops them; a client's edits are answered once kept, and it cannot undo what the person did.
`fantasymapcraft-cli mcp --connect`; the desktop app brings the two together. `fantasymapcraft-engine`: `AgentCall` carries a
command to the editor, and `prepare_job` takes a preview too, so one does not hold the window.
