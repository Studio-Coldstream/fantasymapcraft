# A Linux system without a file chooser is told what to install

- Open, Save as and Export did nothing, and said nothing, where the desktop has no file chooser. The app says what to install now, and the `.deb`
  recommends a chooser, not only the service that calls one; it also asks for the library the app talks to that service with.
- Tried in a clean Debian 13: with no chooser, with zenity, and with the desktop's portal. Neither program opened an internet connection while a map
  was made, painted and saved.

Crates: the desktop app. Packaging: Linux. Roadmap: R8 (P1).
