# The card byte cap is 48 KiB

`cargo xtask cards` now allows a card up to 48 KiB (was 32 KiB); the 150-line cap is unchanged (#388). The editor card had reached the old cap, and three jobs in a row had to cut facts to fit.
