# exlibrust

[![CI](https://ci.codeberg.org/api/badges/slundi/exlibrust/status.svg)](https://ci.codeberg.org/slundi/exlibrust)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

<!-- [![crates.io](https://img.shields.io/crates/v/exlibrust-core.svg)](https://crates.io/crates/exlibrust-core) -->
<!-- [![docs.rs](https://docs.rs/exlibrust-core/badge.svg)](https://docs.rs/exlibrust-core) -->

A small, fast e-book and manga library manager for the terminal — the parts of calibre you use
every day, without the rest.

> **Status:** early development. See the [roadmap](docs/Roadmap.md).

## Table of Contents

- [Features](#features)
- [Installation](#installation)
- [Usage](#usage)
- [Project layout](#project-layout)
- [Contributing](#contributing)
- [License](#license)

## Features

Planned for 1.0:

- **Local library** — import, search, edit and deduplicate EPUB, CBZ, CBR and CB7 files
- **EPUB reader** in the terminal, with table of contents, inline images and saved progress
- **Comic / manga reader** with right-to-left mode, using terminal graphics (kitty, sixel, iTerm2)
- **Book info** — title, authors, cover, synopsis, ISBN, language, series — from embedded OPF /
  `ComicInfo.xml` and matched against OpenLibrary, Google Books, Comic Vine, AniList, MangaDex and
  Jikan (MyAnimeList)
- **Send to e-reader** with optional optimisation: greyscale for e-ink, resize to the screen,
  compression / quantisation, image stripping (cover kept)
- **Desktop GUI** (Tauri 2 + Svelte) on the same core library: library screen, both readers, online
  metadata, e-readers and duplicates; opens `.epub`, `.cbz`, `.cbr` and `.cb7` files from the
  desktop

## Installation

### Pre-built binaries

Download the latest binary for your platform from the
[releases page](https://codeberg.org/slundi/exlibrust/releases). The desktop GUI comes as a `.deb`
and an AppImage for Linux, a `.dmg` for macOS and an `.msi` for Windows, on the
[GitHub releases](https://github.com/slundi/exlibrust/releases) (see [docs/GUI.md](docs/GUI.md)).

### With Nix

```sh
nix run git+https://codeberg.org/slundi/exlibrust.git        # terminal UI
nix run git+https://codeberg.org/slundi/exlibrust.git#gui    # desktop GUI
```

### From source

```sh
git clone https://codeberg.org/slundi/exlibrust.git
cd exlibrust
cargo install --path crates/tui
```

## Usage

```sh
exlibrust                       # open the library (created on first run)
exlibrust --library ~/Books     # use another library folder
exlibrust import ~/Downloads    # headless commands: import, list, info, devices, send
exlibrust list --json
exlibrust --help
```

Press `i` to import a file or folder, `/` to search, `e` to edit metadata, `Enter` to read the
selected book, `p` to send it to a connected e-reader and `?` for every key. The reader remembers
where you stopped. Covers and comic pages are drawn with kitty, sixel or iTerm2 graphics when the
terminal supports them, half blocks otherwise. Keys and colours can be changed in the configuration
file. See [docs/CLI.md](docs/CLI.md) for commands, options, shell completions, files and keys.

The desktop GUI, `exlibrust-gui`, opens the same library and configuration: search, sort, edit,
read, fetch metadata and send from its toolbar or with the usual desktop keys. See
[docs/GUI.md](docs/GUI.md).

## Project layout

| Crate                            | Role                                                                    |
| -------------------------------- | ----------------------------------------------------------------------- |
| `crates/core` (`exlibrust-core`) | Formats, metadata, library, online providers, e-reader transfer. No UI. |
| `crates/tui` (`exlibrust-tui`)   | Terminal front-end, binary `exlibrust` (ratatui).                       |
| `crates/gui` (`exlibrust-gui`)   | Desktop front-end, binary `exlibrust-gui` (Tauri 2 + Svelte).           |

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines on
submitting issues, feature requests, and merge requests.

```sh
nix develop        # enter the dev shell (all tools included)
just ci-all        # run the full pipeline before opening a MR
```

No Nix? You need Rust (via [rustup](https://rustup.rs/)) and the tools listed in `flake.nix`, then
`just ci-all` works the same way.

## License

Licensed under either of:

- [Apache License, Version 2.0](LICENSE-Apache-2.0)
- [MIT License](LICENSE-MIT)

at your option.

The `cbr` cargo feature (on by default) compiles the UnRAR library, distributed under the
[unRAR licence](https://www.rarlab.com/license.htm): free to use, but it forbids using the code to
re-create the RAR compression algorithm. Build with `--no-default-features` for a binary without it.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
