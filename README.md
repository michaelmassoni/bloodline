<div align="center">

<img src="desktop/data/icons/hicolor/scalable/apps/io.github.michaelmassoni.Bloodline.svg" width="96" alt=""/>

Bloodline
===

[![Latest release][release badge]][releases]
[![Linux][linux badge]](#install)
[![Android][android badge]](#android)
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

### Linux

The desktop app is for Linux. A Flatpak is planned. Until then, install it with
[Nix](https://nixos.org/):

```sh
nix run github:michaelmassoni/bloodline#desktop
```

On NixOS, add this repository as a flake input and put
`inputs.bloodline.packages.${system}.desktop` in `environment.systemPackages`. You get the app,
its launcher entry and the `.bloodline` file type, so tree files open with a double-click.

### Android

[<img src="docs/badges/badge_obtainium.png" alt="Get it on Obtainium" height="48">][obtainium]

The Android app is early: for now it opens a tree and shows it (pan, zoom, tap someone to centre
on them). Editing comes next. It needs Android 10 or newer.

**[Obtainium](https://obtainium.imranr.dev/)** installs it straight from this repository's
releases and keeps it up to date: tap the badge above on your phone. Desktop and Android releases
share this repository, so if you add it by hand, set **Filter release titles by regular
expression** to `^Bloodline Android ` and **Filter APKs by regular expression** to
`^bloodline-android-`. You can also download the APK from [Releases][releases].

Releases are signed with this certificate (SHA-256), if you want to check:
`B6:2C:49:65:B8:B6:51:81:D0:0C:84:89:8E:60:89:61:1E:7B:4A:AF:B8:EA:BB:30:10:5A:D7:DC:4E:FF:7A:32`

## Good to know

- **Photos and documents are stored inside the tree file**, so syncing that one file carries
  everything. Photos are shrunk to 1024 px when you add them.
- **The app also keeps some files of its own.** In `~/.local/share/bloodline` it stores earlier
  versions of each tree (used to merge sync conflicts) and backups. Your last open tree is
  reopened on start.
- **Coming from Family Echo?** Download your tree as FamilyScript (with the photos next to the
  file) and choose **Import** in Bloodline.
- **Android** reads the same tree files. Put the file in a folder your sync app (Syncthing,
  Nextcloud, OpenCloud) keeps on your phone and open it from there.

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
[android badge]: https://img.shields.io/badge/Android-10%2B-3DDC84?style=for-the-badge&logo=android&logoColor=white
[rust badge]: https://img.shields.io/badge/Built%20with-Rust-B7410E?style=for-the-badge&logo=rust&logoColor=white
[rust]: https://www.rust-lang.org/
[license badge]: https://img.shields.io/badge/License-GPL--3.0-blue.svg?style=for-the-badge
[license]: LICENSE
[obtainium]: https://apps.obtainium.imranr.dev/redirect?r=obtainium://app/%7B%22id%22%3A%22io.github.michaelmassoni.Bloodline%22%2C%22url%22%3A%22https%3A%2F%2Fgithub.com%2Fmichaelmassoni%2Fbloodline%22%2C%22author%22%3A%22michaelmassoni%22%2C%22name%22%3A%22Bloodline%22%2C%22preferredApkIndex%22%3A0%2C%22additionalSettings%22%3A%22%7B%5C%22includePrereleases%5C%22%3Afalse%2C%5C%22fallbackToOlderReleases%5C%22%3Atrue%2C%5C%22filterReleaseTitlesByRegEx%5C%22%3A%5C%22%5EBloodline%20Android%20%5C%22%2C%5C%22apkFilterRegEx%5C%22%3A%5C%22%5Ebloodline-android-%5C%22%2C%5C%22versionDetection%5C%22%3Atrue%2C%5C%22autoApkFilterByArch%5C%22%3Atrue%2C%5C%22appName%5C%22%3A%5C%22Bloodline%5C%22%7D%22%7D
