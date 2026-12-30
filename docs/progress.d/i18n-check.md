# `cargo xtask i18n`: text that no translation could reach fails the checks

It reads the source of everything that ships. Words given straight to a button, a label or the status line without a lookup fail, and so
does a text with a place for a value that it is never given. Part of `cargo xtask ci`, and so of the gate. It also lists the texts for
the translators, in `target/i18n/en.txt`: about 3,500 today, without pack names and the descriptions of command fields.

It found nothing wrong in the editor: the test of the `language` change had found the one text before it.

Crates: none (`xtask`). Roadmap: R8 T1 done, but for the translations, which belong in craft-i18n.
