# ui-egui: tests wait on committed, written and drawn state instead of fixed frames (#577, #537)
`fantasymapcraft-ui-egui` tests only: the high-risk fixed-frame waits now use `until_committed`, `written` and `until_drawn`, and the in-doubt fault sweep polls until the commit is decided (part of #576); no assertion changed and no production code changed.
