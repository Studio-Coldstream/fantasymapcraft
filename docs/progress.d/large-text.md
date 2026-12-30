# The editor works with text at twice its size

View has a Text size from 100 to 200 %. With large text, or in a small window, the map keeps its room: a bar with more rows than fit
shows one and scrolls to the others, the layers' tabs scroll sideways (the last ones could not be clicked at 800 points), the
navigator stays smaller than half the map, and "Edited, not saved" is never cut short. On the start screen the steps scroll and Start
stays in sight; it crashed a development build there before.

Tab never leads to something out of sight: every sheet, bar and list scrolls to the control that takes the keyboard. Scroll bars show
before the pointer is over them.

Crates: `ui-egui`. Roadmap: R8 A1.
