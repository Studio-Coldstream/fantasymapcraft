# Typed symbol rule refusals retain their location

`pack` reports anchor-outside-footprint and outside-box validation failures from symbol reads and pack loading as `PackError::Symbol { entry, rule }`, retaining the typed cause and existing diagnostic text. `packtool` classifies both relations by type instead of comparing diagnostic strings. Pack tests guard the typed causes, entry and unchanged messages; existing packtool relation fixtures reject an unrelated parse-error fallback.

Advances R4.1 pack/pipeline error contracts (#141); no roadmap checkbox changes or pack format changes.
