# Contributing

Thank you for wanting to help. This page is mostly about **asset packages**: symbols, papers, looks and title borders for everybody to download from inside the program. The rest is [at the end](#other-ways-to-help).

You do not have to offer a package here to share it. A link to the file is enough: [Give it to others](docs/manual/Make-a-package.md#give-it-to-others).

## Offer an asset package

You need an account on GitHub, and nothing to install but FantasyMapCraft.

1. **Make it.** [Make a package](docs/manual/Make-a-package.md) goes through it step by step, by hand or with a language model.
2. **Try it.** Add your `.fmpack` in **File → Asset packages…** and draw with everything in it, in small and large sizes.
3. **Name the file** after its id and version: `robin.studs-1.fmpack`.
4. **Send it**, all in your browser:
   1. On the project's page on GitHub press **Fork**, then **Create fork**. That makes a copy of the project under your name.
   2. In your copy, open the folder `community`, then `files`. Choose **Add file → Upload files**, drop your `.fmpack` there and press **Commit changes**.
   3. Back on the first page of your copy, press **Contribute → Open pull request**.

   GitHub takes files up to 25 MB this way. Packages are seldom anywhere near that; for a larger one, open an [issue](../../issues) first.
5. **Fill in the form** that stands in the pull request, and add a picture of a map that uses the package.

Send one package in each pull request, and the `.fmpack` file only. Leave `community/packages.toml` alone: we write your package's entry in it.

### What we accept

- **It is 100 % your own original work**, whichever way you made it. Everything in the package was made by you, who open the pull request. Nothing in it comes from somebody else, not even something that is free to use, and nothing is copied, traced, redrawn or recoloured from another artist, map maker, game, book or website.
- **It is drawn by hand or generated with AI, and you say which.** Both are welcome. Say it in the form, and set `made` in `pack.toml` to match:

  | In the form | `made` | When |
  |---|---|---|
  | Drawn by hand | `hand` | You drew it |
  | Generated with AI | `llm` | A language model wrote the drawing, or the program that drew it |
  | | `image-model` | An image model made it, or it was traced from a picture you had one make |
  | | `mixed` | Partly by hand, partly with AI |

  Work made with AI has to be original too: do not ask a model for the drawings of a named artist or product, and do not give it somebody else's pictures to work from.
- **It is released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).** Write `licence = "CC0-1.0"` in `pack.toml`. Everybody may then use your drawings for anything, without asking or naming you. This can't be taken back. No other licence is accepted here. If you want another one, share the package [from a place of your own](docs/manual/Make-a-package.md#give-it-to-others).

### What happens then

1. We open the package, look at every drawing in it, and read the form. If something has to change, we say what in the pull request.
2. When it is accepted, we merge it, write its entry in the list, and sign the list.
3. It then stands under **To download → From FantasyMapCraft** for everybody, the next time their program looks at the list. No new version of the program is needed.

This is done by few people in their free time, so it can take a while.

### A new version, or taking one back

- **To change a package**, raise `version` in `pack.toml` and send the new file beside the old one. Never change a file that is there: maps name that very version.
- **To take one back**, open an [issue](../../issues) and say why. It is offered to nobody after that. People who have it keep it, and it stays under CC0.

## Other ways to help

- **Tell us what is wrong or missing** in [Issues](../../issues). For a fault, **Help → Report a problem…** in the program writes down the version and your system for you; add what you did and what you saw.
- **Something that puts people at risk**, such as a file that makes the program do harm: do not write it in an issue. Use **Report a vulnerability** on the repository's **Security** page.
- **Code**: say what you want to do in an issue first, so that nobody does it twice. [AGENTS.md](AGENTS.md) tells how the code is laid out and what a change must pass.
- **Translations** begin after the first release: [docs/translating.md](docs/translating.md).
