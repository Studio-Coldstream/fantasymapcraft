# Roads, rivers and realms by points (D166 J5, R5 V6a)

- `ui-egui`: generalised `land.fill_polygon`'s point gesture into a shared steps tool (`src/canvas/steps.rs`: `Steps`,
  `StepsKind`, `RoadClass`, `StepsView`, `SNAP_PT`, `snap_reach_mu`): click places a point, `Space` places one at the
  keyboard cursor, `Backspace` removes the last point, double-click or `Enter` finishes (one registered command, one
  undo step; AGENTS.md rule 14; triple-click leaves no stray point), and `Escape` or a tab, tool or map switch cancels
  with no change; a live line overlay shows placed points and rubber-band preview without editing the document.
- `ui-egui`: added **Road** (`route.draw`) to Places (beside Symbols) with a context-bar class radio group (`Road`,
  `Trail`, `Sea route`) and zoom-scaled `{"snap": {"reach": …}}` ends so roads ending on another join in a T junction;
  added **River** (`river.draw`) to Water (beside Symbols); added **Realm** (`realm.draw`) to Realms with a context-bar
  palette colour radio group (`1`–`8`, resolved from the active look's palette — World Parchment on World maps — with
  numbered swatches so colour is never the only signal). Kept typed forms for all three in All commands.
- `ui-egui`: wired F6 access to the steps context bar, arrow-key roving focus (`request_focus`) inside radio groups
  with Tab leaving (no trap), assertive refusal messages for too-few points and engine refusals (rule 15), polite
  live-region announcements for points placed/removed, shapes drawn and cancellations (rule 21), English-keyed
  translations (rule 16) and theme tokens.
- Guarded by `ui-egui/it::steps::*`.
- Roadmap: advances R5.4 (rivers, roads, regions and borders in the editor, V6a); R5.4 stays `[~]` until V6b (point
  editing) and LI4 (river brush).
