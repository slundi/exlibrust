# Command Line Interface (CLI)

```text
exlibrust [OPTIONS]

Options:
  -c, --config <FILE>   Configuration file
                        [default: ~/.config/exlibrust/config.toml, created if missing]
  -l, --library <DIR>   Library folder, created if missing (overrides the configuration)
  -h, --help            Print help
  -V, --version         Print version

Environment:
  EXLIBRUST_LOG         Log level: error, warn, info (default), debug, trace, off
```

Without arguments, `exlibrust` opens the library from the configuration file (by default
`~/.local/share/exlibrust/library` on Linux) in the terminal UI, creating both on first run. Option
values can also be given as `--library=DIR`.

## Files

| What          | Linux default                            | Notes                                           |
| ------------- | ---------------------------------------- | ----------------------------------------------- |
| Configuration | `~/.config/exlibrust/config.toml`        | commented template written on first run         |
| Library       | `~/.local/share/exlibrust/library`       | `[library] path` in the configuration           |
| Log           | `~/.local/state/exlibrust/exlibrust.log` | the cache folder on macOS / Windows             |
| Catalogue     | `<library>/.exlibrust/library.db`        | SQLite; cover thumbnails in `.exlibrust/covers` |

Reading positions and bookmarks are stored in the catalogue. The `[reader]` section of the
configuration sets the EPUB text column: `max_width` (cells, default 80) and `margin` (cells on each
side, default 2).

### E-readers

Readers connected as USB mass storage are recognised by their marker folders (Kobo `.kobo`, Kindle
`documents` + `system`, PocketBook `system/config`). Built-in profiles: `kobo`, `kindle`, `pocketbook`,
`boox` and `generic`. Add or adjust profiles in `[devices.<name>]`; a profile named like a preset
starts from it, others from `generic` (or from `preset = "…"`):

```toml
[devices.kobo]
jpeg_quality = 70 # 1–100
grey_levels = 16 # PNG grey levels (0: keep all)

[devices.tablet]
preset = "boox"
path = "~/mnt/tablet" # always "connected" at this path (no detection)
colour = true
width = 1404
height = 1872
formats = ["epub", "cbz"] # epub, cbz, cbr, cb7
folder = "Books" # relative to the device root
markers = [] # files or folders that identify the device
image_format = "jpeg" # comic pages: "jpeg" or "png"
```

Sending (`p`) converts CBR/CB7 to CBZ when the reader needs it and, with "optimise", turns images grey
(unless `colour`), shrinks them to the screen (never enlarges) and re-encodes them; "remove images"
drops every EPUB image but the cover. The book is copied to `<folder>/<Author>/<Title>.<ext>` through a
temporary file; the catalogue remembers the copy, so sending an unchanged book again is skipped
unless "send anyway" (`f`) is on. `P` lists the books sent to each reader and deletes them (`d`).

macOS and Windows use their native folders (`~/Library/…`, `%APPDATA%\…`).

## Keys

Press `?` in the application for the same list.

| Key                             | Action                                                                                   |
| ------------------------------- | ---------------------------------------------------------------------------------------- |
| `Enter`                         | Read the selected book                                                                   |
| `j` `k` `↓` `↑`                 | Move                                                                                     |
| `g` `G` `Home` `End`            | First / last book                                                                        |
| `PgDn` `PgUp` `Ctrl-d` `Ctrl-u` | Page down / up                                                                           |
| `/`                             | Search title, authors, series, tags and synopsis as you type; `Enter` keeps the filter   |
| `Esc`                           | Clear the search, or quit                                                                |
| `s` / `S`                       | Next sort key (title, author, series, date added) / reverse the order                    |
| `i`                             | Import a file or folder (`Tab` completes the path)                                       |
| `e`                             | Edit metadata; edited fields are locked against automatic updates                        |
| `d` `Del`                       | Remove the selected book (`y` keep its files, `D` delete them too)                       |
| `c`                             | Check for missing files (marked `!` in the table)                                        |
| `w`                             | Write the metadata into the EPUB file (asks first; also offered after an edit)           |
| `p`                             | Send to an e-reader: `j` `k` choose it, `o` optimise, `x` remove images, `f` send anyway |
| `P`                             | E-readers: books sent (`Tab` next reader, `d` delete from it)                            |
| `r` `Ctrl-l`                    | Reload                                                                                   |
| `q` `Ctrl-c`                    | Quit                                                                                     |

In the edit form, `Tab` / `↓` and `Shift-Tab` / `↑` move between fields, `Enter` saves and `Esc`
cancels; authors and tags are separated by `;`. After saving an EPUB, a popup offers to write the
metadata into the file too (`y` writes, `n` keeps the file as it is); in a referenced library this
changes your original file. Other identifiers, contributors and the cover are kept. Text inputs
support the usual readline shortcuts (`Ctrl-a`, `Ctrl-e`, `Ctrl-u`, `Ctrl-k`, `Ctrl-w`).

### Reader

`q` or `Esc` goes back to the library; the position is saved (also on `Ctrl-c`) and restored the
next time the book is opened. `?` shows the keys.

| EPUB key                       | Action                                                            |
| ------------------------------ | ----------------------------------------------------------------- |
| `Space` `l` `j` `→` `↓` `PgDn` | Next page (continues into the next chapter)                       |
| `h` `k` `←` `↑` `PgUp` `⌫`     | Previous page                                                     |
| `]` `[`                        | Next / previous chapter                                           |
| `g` `G` `Home` `End`           | Start / end of the book                                           |
| `t`                            | Table of contents (`Enter` jumps)                                 |
| `/` `n` `N`                    | Search the book (accents and case ignored), next / previous match |
| `m` `b`                        | Add a bookmark / list bookmarks (`Enter` jumps, `d` removes)      |
| `+` `-`                        | Wider / narrower text column                                      |

| Comic key          | Action                                                          |
| ------------------ | --------------------------------------------------------------- |
| `Space` `PgDn` `→` | Next page (`←` in manga order)                                  |
| `PgUp` `⌫` `←`     | Previous page (`→` in manga order)                              |
| `j` `k` `↓` `↑`    | Scroll the zoomed page, or turn the page at the edge            |
| `h` `l`            | Scroll sideways                                                 |
| `f`                | Fit page / width / height                                       |
| `+` `-` `0`        | Zoom in / out / reset                                           |
| `d`                | Double pages (the cover and landscape pages stay alone)         |
| `r`                | Toggle manga order (right to left), detected from ComicInfo.xml |
| `t`                | Thumbnail strip                                                 |
| `g` `Home` `End`   | Go to a page number / first / last page                         |
| `m` `b`            | Add a bookmark / list bookmarks                                 |

Headless sub-commands (`import`, `list`, `info`, `fetch-metadata`, `send`) are planned for phase 7
of the [roadmap](Roadmap.md).
