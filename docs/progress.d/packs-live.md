# The packs a map is drawn with may change while it is open

- `engine`: `Session::set_packs`, between edits, with nothing of the map touched; `committed_revision` beside `committed_view`, so another drawing of the
  same map is no edit; `Accounts::packs` in the memory account; `ToolError::EditsPending`. What dependents bind for a preview holds the packs.
- `tools`: a generator's stamp binds the loaded packs where a fill adapts, so what was shown with others is not kept. Stamps made before are refused once.
- `pack`: `Pack::bytes`, what a pack holds in memory.
- `ui-egui`: `Editor::set_packs`; a file's state goes by the revision. No command for people yet.
