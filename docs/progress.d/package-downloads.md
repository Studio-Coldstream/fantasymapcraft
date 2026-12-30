# Asset packages: "To download"

- `pack`: a list of packages (`packages.toml`, docs/pack-format.md §11) and the addresses a person gives; our own is `community/packages.toml`, empty so far.
- The desktop app looks at our list, signed by the keys of the updates (`packaging/sign.sh packages`), and at a person's own folders and `https` addresses, and fetches a package into memory. There is no key yet, so our list is not asked for.
- `ui-egui`: the "To download" part of Asset packages, "Get it" for a map that lacks a package, and what is fetched asked about before it is added.
- `engine`: `settings.set` refuses the addresses (`packages.addresses`): a person alone changes them.
