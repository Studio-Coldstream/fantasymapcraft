# Rolled maps are exported in about a quarter of the time

- `render`: a rolled sheet's light is worked out only where raised paper can darken it, its shadow test stops early where nothing hides a point, and an export's view is shaded on several threads. The pictures are the same to the byte: the reference World map's SVG took 119 s and takes 32 s in a test build.
- `base`: `parallel::Threads`, moved here from the editor's roll preview; `engine` exports on at most eight.
- Roadmap: no item flips.
