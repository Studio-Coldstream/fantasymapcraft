# A Roughness slider for the shore the Land and Sea brushes leave (R5 CO2 a5, D235)

- `ui-egui`: beside Beach, Ragged and Rocky, a slider (in a narrow window, a number) from 0 % (smooth) over 100 % (the shore as it is) to 400 %. Each stroke keeps its own.
- `region`: past 100 % the bays and headlands keep their width and go deeper and sharper; the limit on how steep the edge may be rises with it. It costs no more points.
- `brush-model`, `format`: a stroke's stored `roughness` goes to 4 (it was 1). A stroke kept for crash recovery carries it; one without is written as before.
- `engine`: `brush.stroke` takes `roughness`, and `stroke.restyle` takes it up to 4. Past 1 it is refused for brushes that don't paint land.
- Roadmap: R5.2 stays `[~]`.
