# Every edit of the reference map is checked to undo and redo exactly

`fantasymapcraft-cli` tests, R5's exit check E1.5: the reference map's session is run once more without its server, and
after each edit an undo must give back the map as it was, to its semantic hash, and a redo the map the edit made. Since
the session holds every World command that edits, a new one is checked as it joins. No product change.
