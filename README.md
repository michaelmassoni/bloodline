<div align="center">

<img src="desktop/data/icons/hicolor/scalable/apps/io.github.michaelmassoni.Bloodline.svg" width="96" alt=""/>

Bloodline
===

[![Latest release][release badge]][releases]
[![Linux][linux badge]](#install)
[![Built with Rust][rust badge]][rust]
[![License: GPL-3.0][license badge]][license]

A free, open-source family tree app. It is as simple to use as Family Echo, and your family's
data stays in one file that you own, with no server and no account.

</div>

## Why Bloodline?

- **Simple.** The tree sits on one side and the selected person's details on the other. Click
  anyone and the tree redraws around them, with labels for how everyone is related ("your
  great-aunt", "2nd cousin once removed").
- **Quick to edit.** Add a mother, partner, son or sister in one click. You can also link people
  who are already in the tree, set birth order, and undo anything.
- **Your data stays in one file.** Each tree, with its photos and attached documents, is a single
  `.bloodline` file. Bloodline has no server, no account and no telemetry, and it never goes
  online.
- **Syncs the way you already do.** Keep the file in OpenCloud, Nextcloud or Syncthing. Bloodline
  notices changes made on another device and merges them, conflict copies included, and it keeps
  backups.
- **Brings your tree with you.** It imports Family Echo (FamilyScript) and GEDCOM 5.5.1 and 7, and
  exports GEDCOM, GEDZIP, PDF, PNG and SVG. It can also print a tree on one page or as a poster.

## Screenshots

<div align="center">
<img src="docs/screenshots/tree-light.png#gh-light-mode-only" width="800" alt="Bloodline showing an invented family, with Jane Hale selected"/>
<img src="docs/screenshots/tree-dark.png#gh-dark-mode-only" width="800" alt="Bloodline showing an invented family, with Jane Hale selected"/>
</div>

## Install

Bloodline 1.0 is for Linux. A Flatpak is planned. Until then, install it with
[Nix](https://nixos.org/):

```sh
nix run github:michaelmassoni/bloodline#desktop
```

On NixOS, add this repository as a flake input and put
`inputs.bloodline.packages.${system}.desktop` in `environment.systemPackages`. You get the app,
its launcher entry and the `.bloodline` file type, so tree files open with a double-click.

## Good to know

- **Photos and documents are stored inside the tree file**, so syncing that one file carries
  everything. Photos are shrunk to 1024 px when you add them.
- **The app also keeps some files of its own.** In `~/.local/share/bloodline` it stores earlier
  versions of each tree (used to merge sync conflicts) and backups. Your last open tree is
  reopened on start.
- **Coming from Family Echo?** Download your tree as FamilyScript (with the photos next to the
  file) and choose **Import** in Bloodline.
- **Android** is next, with the same features and the same file format.

## Building

`nix develop` gives you the Rust toolchain, GTK 4 and libadwaita.

```sh
nix develop -c cargo run -p bloodline-desktop        # the app
nix develop -c cargo test --workspace                # tests
nix develop -c cargo run -p bloodline-cli -- --help  # the command-line tool
```

A Rust core (`core/`) holds the model, file format, relationships, layout and import/export. The
GTK app (`desktop/`) only draws what the core gives it. Project conventions are in
[CLAUDE.md](CLAUDE.md). The file format, relationship and layout specs are in [docs/](docs), and
decisions and their reasons are in [docs/decisions.md](docs/decisions.md).

## Contributing

Bug reports and ideas are welcome in [Issues](../../issues).

## License

[GNU GPL v3.0 or later](LICENSE).

[release badge]: https://img.shields.io/github/v/release/michaelmassoni/bloodline?style=for-the-badge&color=7A1220
[releases]: https://github.com/michaelmassoni/bloodline/releases
[linux badge]: https://img.shields.io/badge/Linux-GTK%204-4A86CF?style=for-the-badge&logo=linux&logoColor=white
[rust badge]: https://img.shields.io/badge/Built%20with-Rust-B7410E?style=for-the-badge&logo=rust&logoColor=white
[rust]: https://www.rust-lang.org/
[license badge]: https://img.shields.io/badge/License-GPL--3.0-blue.svg?style=for-the-badge
[license]: LICENSE
