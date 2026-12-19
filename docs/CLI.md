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

macOS and Windows use their native folders (`~/Library/…`, `%APPDATA%\…`).

## Keys

Press `?` in the application for the same list.

| Key                             | Action                                                                                 |
| ------------------------------- | -------------------------------------------------------------------------------------- |
| `j` `k` `↓` `↑`                 | Move                                                                                   |
| `g` `G` `Home` `End`            | First / last book                                                                      |
| `PgDn` `PgUp` `Ctrl-d` `Ctrl-u` | Page down / up                                                                         |
| `/`                             | Search title, authors, series, tags and synopsis as you type; `Enter` keeps the filter |
| `Esc`                           | Clear the search, or quit                                                              |
| `s` / `S`                       | Next sort key (title, author, series, date added) / reverse the order                  |
| `i`                             | Import a file or folder (`Tab` completes the path)                                     |
| `e`                             | Edit metadata; edited fields are locked against automatic updates                      |
| `d` `Del`                       | Remove the selected book (`y` keep its files, `D` delete them too)                     |
| `c`                             | Check for missing files (marked `!` in the table)                                      |
| `r` `Ctrl-l`                    | Reload                                                                                 |
| `q` `Ctrl-c`                    | Quit                                                                                   |

In the edit form, `Tab` / `↓` and `Shift-Tab` / `↑` move between fields, `Enter` saves and `Esc`
cancels; authors and tags are separated by `;`. Text inputs support the usual readline shortcuts
(`Ctrl-a`, `Ctrl-e`, `Ctrl-u`, `Ctrl-k`, `Ctrl-w`).

Headless sub-commands (`import`, `list`, `info`, `fetch-metadata`, `send`) are planned for phase 7
of the [roadmap](Roadmap.md).
