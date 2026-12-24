# Desktop GUI

`exlibrust-gui` is the desktop front-end (Tauri 2 + Svelte) of the same library as the terminal
UI: both open the same library folder and configuration file, and a book's reading position,
bookmarks and edits are shared between them.

```text
exlibrust-gui [-c FILE] [-l DIR] [FILE ...]

Options:
  -c, --config=FILE  Configuration file [default: ~/.config/exlibrust/config.toml, created if missing]
  -l, --library=DIR  Library folder, created if missing (overrides the configuration)
  FILE               Book files to open (.epub, .cbz, .cbr, .cb7): read when in the library,
                     else offered for import
  -h, --help         Prints help information
  -V, --version      Prints version information

Environment:
  EXLIBRUST_LOG      Log level: error, warn, info (default), debug, trace, off
```

## Installing

| Platform | Package                                                                                    |
| -------- | ------------------------------------------------------------------------------------------ |
| Debian   | `exlibrust-gui_<version>_amd64.deb` (package `exlibrust-gui`, installs beside `exlibrust`) |
| Linux    | `exlibrust-<version>-gui-x86_64.AppImage` (make it executable, then run it)                |
| macOS    | `exlibrust-<version>-gui-<target>.dmg` (not signed: right-click → Open the first time)     |
| Windows  | `exlibrust-<version>-gui-x86_64-pc-windows-msvc.msi` (not signed: SmartScreen warns)       |
| Nix      | `nix run git+https://codeberg.org/slundi/exlibrust.git#gui`                                |

The Linux packages need WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian and Ubuntu, pulled in by
the `.deb`). Windows uses WebView2, present on Windows 10 and 11.

From source, with Nix (the recipes enter `nix develop .#gui`, which has WebKitGTK, node and the
Tauri CLI):

```sh
just gui          # development build with live reload
just gui-build    # release binary, front-end embedded
```

## Opening files

The packages register `.epub`, `.cbz`, `.cbr` and `.cb7` files with the desktop: "Open with
exlibrust" passes them to the application. Only one window runs: a second launch hands its files
to the running one and quits.

- A file whose content is already in the library (same file, wherever it lies) opens in the
  reader, at the place last read.
- Any other file opens the import dialog, filled in, so it is never added without asking.

## Library

Search as you type, sort, cover grid or table, and a detail pane with the cover, metadata, files
and synopsis. The toolbar opens the import dialog (also accepts files dropped on the window),
metadata edits (one book, or a bulk edit of the selected ones), renames, writing metadata into the
EPUB files, removal, online metadata, sending to an e-reader, the connected e-readers, duplicates
and the settings.

| Keys                                | Action                    |
| ----------------------------------- | ------------------------- |
| Arrows, Home, End, PageUp, PageDown | Move (Shift extends)      |
| Space, Ctrl+A                       | Toggle the selection, all |
| Enter, double click                 | Read the book             |
| F2                                  | Edit metadata             |
| Delete                              | Remove from the library   |
| Ctrl+F, `/`                         | Search                    |
| Ctrl+I                              | Import                    |
| Ctrl+M                              | Fetch metadata online     |

## Readers

The EPUB reader shows chapters by pages or scrolling, with the table of contents (`t`), search
(`/`, Ctrl+F), bookmarks (Ctrl+D adds one, Ctrl+B lists them), links (Backspace or Alt+Left goes
back), font size (Ctrl+`+`, Ctrl+`-`, Ctrl+`0`) and display settings. Book text is rebuilt from
the parsed document, never rendered as the book's own HTML.

The comic reader shows single pages or spreads, in manga order when the book says so, with fit to
page / width / height, zoom (`+`, `-`, `0`, Ctrl+wheel, pinch), pan (drag, arrows), go to page
(Ctrl+G), a page strip and bookmarks. Both readers save the place read; Escape returns to the
library.

## Settings

The GUI reads the same configuration file as the terminal UI (`exlibrust --help` and
[CLI.md](CLI.md) describe it). Settings → "Open in the editor" opens it in the desktop's editor
for TOML files (created with its commented defaults if missing), and "Reload" applies the changes
without restarting:

- reader settings, colours and the rename pattern at once;
- e-reader profiles (`[devices.*]`) at the next detection;
- the library folder and mode, import options and the online section (`[online]`, API keys
  included) when exlibrust restarts: the dialog says which of them changed.

A file with an error changes nothing: the dialog shows the line and column. Keys (`[keys.*]`) are
the terminal UI's only; the GUI uses the usual desktop keys above.

## Files

| File          | Linux default                                |
| ------------- | -------------------------------------------- |
| Configuration | `~/.config/exlibrust/config.toml`            |
| Library       | `~/.local/share/exlibrust/library`           |
| Log           | `~/.local/state/exlibrust/exlibrust-gui.log` |
| Online cache  | `~/.cache/exlibrust/http`                    |

## Development

| Command           | Description                                                         |
| ----------------- | ------------------------------------------------------------------- |
| `just gui-ci`     | Clippy, svelte-check, Rust and Vitest tests, npm licences and audit |
| `just gui-e2e`    | End-to-end smoke test (Linux), on a virtual display                 |
| `just gui-icons`  | Window and package icons from `crates/gui/icons/icon.svg`           |
| `nix build .#gui` | Nix package (binary, desktop entry, icons)                          |

`just gui-e2e` builds the GUI with its front-end embedded and runs `crates/gui/tests/e2e.rs`:
WebKitWebDriver (WebKitGTK's WebDriver server, the one `tauri-driver` uses on Linux) starts the
application on a library of two books, the test searches it and opens a book in the reader. It
runs under `xvfb-run`, with its own home folder, never on your desktop session.

The packages (`.deb` and AppImage on Ubuntu 22.04, `.dmg`, `.msi`) are built by the manual release
workflow (`.github/workflows/release.yaml`) on the GitHub mirror, with the macOS and Windows
archives, and added to the GitHub release. WebKitGTK is linked dynamically: a Linux package built
in the Nix shell would load the Nix store's glibc and libraries, so `nix build .#gui` is the local
route on Linux.
