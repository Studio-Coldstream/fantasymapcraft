# An automation request is one group in History, undone together

R5.6 (AU3a), exit check E6.6. `fantasymapcraft-engine`: an `Authority` may carry the `AgentRequest` its edits are for, which
each history step keeps; `history.undo_to` and `history.redo_to` move over several steps as one saved change, named by a
step's command number. `fantasymapcraft-ui-egui`: the History sheet groups a request's steps under what was asked, with
"Undo this request", or "Undo back to before this request" when something was done after it, saying how many later steps
go too; Undo and Redo take a whole request when it comes next. `Editor::run_for` runs a command for a request. Nothing
calls it yet but tests: connecting an agent to the open editor is AU3b.
