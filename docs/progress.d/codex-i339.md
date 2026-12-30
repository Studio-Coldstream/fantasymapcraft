# A waiting deep edit no longer walks the memory every frame

`engine` keeps the pending queue's mandatory holdings and their total cached, invalidated on every change to the queue, so
a deep edit waiting for room reads the total in constant time. The deduplicated cache table is shrunk and its capacity
charged as kept scheduler memory; reservations and admission policy are unchanged.
On #338's 250k-coast measurement, 64 waiting calls take about 30 ms instead of about 1.5 s. Fixes #339; no roadmap
checkbox changes.
