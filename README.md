# Bloodline

A free, open-source family tree app for Linux and Android. It is simple to use, and your
family's data stays in a file you own.

- **Simple:** the tree on one side, the selected person's details on the other. Click anyone
  and the tree redraws from their point of view, with relationship labels ("your great-aunt").
- **Local:** a single `.bloodline` file holds everything, including photos. There is no server
  and no account. Sync it with OpenCloud, Nextcloud or Syncthing if you like, and Bloodline
  merges conflict copies for you.
- **Open:** it imports Family Echo (FamilyScript) and GEDCOM files, and exports GEDCOM, SVG, PNG
  and PDF.

**Status:** version 1.0 of the Linux desktop app. It opens, edits and saves trees, with photos
and attached files; imports from Family Echo or GEDCOM; exports GEDCOM, PDF, PNG and SVG; and
prints. It keeps your tree safe when a sync service also changes the file, and has a birthday
and anniversary calendar. Android comes next. See `docs/decisions.md`.

## Building

```sh
nix run .#desktop                          # the Linux app
nix develop -c cargo test --workspace      # tests
nix develop -c cargo run -p bloodline-cli -- --help
```

## Licence

GPL-3.0-or-later. See `LICENSE`.
