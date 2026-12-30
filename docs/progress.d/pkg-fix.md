# Packages: versions that match and order rightly, a README in each, web files that are found again

`packaging/`: a version from outside that is not the workspace's is refused, and both programs' `--version` is compared before a package is
made; a trial says so everywhere (`platform`'s About, the command line, the browser). In a `.deb` a trial and a candidate are older than the
version itself. The Windows installer has numbers of its own that grow with every package given out, and one that is not newer than what is
installed says so and stops; it asks for 64-bit Windows 10 or later, read off the programs' imports. Every package has a README.txt in plain words for its own system.
The web files have names made from their content. An AppImage makes a menu entry only when asked. Programs no longer name the home folder of who built them.

Tests: `packaging/tests.sh` and `python3 -m unittest discover -s packaging/macos`, which nothing runs by itself. No roadmap item moves: still to
be tried are a real Windows (docs/releasing.md) and an update of the page in a real browser.
