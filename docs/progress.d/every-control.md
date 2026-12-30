# Every control is at least 24 points high and wide

Buttons, fields, sliders, check boxes and choices were 20 points high. They are 24 now, the least size the accessibility
standard gives for hitting a control without care, and a field's text is in the middle of its height.

A test goes through the start screen and, in all three modes, every tool and four sheets, and checks that each control has a
name, says whether it is on and is large enough. It found one wrong thing besides the sizes: a screen reader was offered two
edges to resize the side panel by, and one of them did nothing. That one is gone.

A command's form starts with the keyboard on its first field, at its top. It started on Run, below all the fields, and where
the list of commands had been scrolled to, so the form could move under the first click.

Crates: `ui-egui`. Roadmap: R8 A1.
