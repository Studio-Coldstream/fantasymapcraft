# The determinism check draws the same gestures on every computer

- `testkit`: the scripted gestures use `base`'s canonical sine and cosine. macOS's own differ from Linux's in the last bits, so 12 of the 61 cases had another input there and could not be compared (their 216 outputs were equal all the same).
- Roadmap: no item flips.
