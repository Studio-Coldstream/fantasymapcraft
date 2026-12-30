# The program is light or dark as the system is

- View has "Same as the system", which is what a new user gets: Paper on a light system and Studio on a dark one, also when the system changes while the program runs. A look chosen before stays. On a system that does not say, it is the light one, and choosing "Same as the system" says so.
- On Linux the desktop is asked through its settings portal (`craft-platform`), as the window library does not know there.
- `settings.set` takes `appearance.theme` `"system"`.
- Fixed: on a system that changed between light and dark while the program ran, the controls lost the theme's colours.

Crates: `engine`, `ui-egui`, `fantasymapcraft`.
