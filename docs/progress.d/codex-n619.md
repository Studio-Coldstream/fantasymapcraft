# Keep near-limit land drawable without unusable given treatments (#619)

Crates: region, derive, ui-egui. Confirmed OutsideExtent through work_out_flat; retain bounds for the existing CoastNearLimits omission and window fallback. Regression checks land still draws and safe treatments remain unchanged; no roadmap item changed.
ui-egui: a wet stroke on such land starts no live coast, which could only fail.
