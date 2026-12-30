# Save as takes a name without its ending

- `fantasymapcraft` (the desktop app): the Save as and export dialogs set no filter. The system's dialog no longer refuses a name without `.fmap` ("selection does not match filter"), and the editor adds the ending as before (#667). Opening a map keeps its filter. Fixes #785 (owner's test UT6, D243).
