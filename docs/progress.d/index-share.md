# Selecting no longer takes the canvas's last memory

- `ui-egui`: the hit index, which finds what the pointer is over, may no longer fill the canvas's whole memory allowance. It leaves the navigator's picture and one tile their room, and the picture is asked for only where it fits beside what the canvas cannot let go (#804). Past that, selecting by pointer pauses and says so, as before, and the map is still drawn; until now the canvas could go over its allowance and draw nothing.
- Roadmap: no item moves.
