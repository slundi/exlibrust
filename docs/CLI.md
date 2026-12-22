# Command Line Interface (CLI)

```text
exlibrust [-c FILE] [-l DIR] [COMMAND ...]

Options:
  -c, --config=FILE  Configuration file [default: ~/.config/exlibrust/config.toml, created if missing]
  -l, --library=DIR  Library folder, created if missing (overrides the configuration)
  -h, --help         Prints help information
  -V, --version      Prints version information

Commands:
  import             Import books into the library (duplicates are skipped)
  list               List the books of the library
  info               Show the details of a book
  devices            List the connected e-readers
  send               Send books to an e-reader, converted and optimised for it
  duplicates         Report the groups of duplicates, or check files before importing them
  fetch-metadata     Fetch metadata online; certain matches are applied
  completions        Print a shell completion script

Environment:
  EXLIBRUST_LOG      Log level: error, warn, info (default), debug, trace, off
```

Without a command, `exlibrust` opens the library from the configuration file (by default
`~/.local/share/exlibrust/library` on Linux) in the terminal UI, creating both on first run. Global
options go before the command (`exlibrust -l ~/Books list`); values can also be given as
`--library=DIR`. `exlibrust COMMAND --help` describes each command.

## Commands

Commands print their results on standard output (plain text, or JSON with `--json`) and problems on
standard error; progress is shown on standard error when it is a terminal. The exit status is 1 when
the command fails, or when some files or books of an `import`, `send` or `fetch-metadata` failed (the others are still
processed).

| Command                                                       | What it does                                                                                                                                                                                     |
| ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `import [--in-place] [--json] PATH…`                          | Imports files and folders (scanned recursively), creating the library if needed; reports added books, skipped duplicates and failures; `--in-place` indexes them where they are                  |
| `list [-s TEXT] [--sort KEY] [-r] [--json]`                   | Lists `ID`, title (`!` when a file is missing), authors, series and format; `--search` filters like `/` in the UI, `--sort` is `title` (default), `author`, `series` or `added`                  |
| `info [--json] ID`                                            | Metadata, locked fields, dates (UTC), reading progress, files and synopsis of a book                                                                                                             |
| `devices [--json]`                                            | Connected e-readers: key, volume name, profile, free space (JSON `free`, bytes) and books folder                                                                                                 |
| `send [-d NAME] [--no-optimise] [--remove-images] [-f] ID…`   | Sends books to the e-reader named by its key, profile or volume name (`--device` can be left out when one is connected); `-f` sends unchanged books again                                        |
| `duplicates [--json] [--check PATH]…`                         | Groups of duplicates of the library, strongest first, each copy with its quality reasons (`*` the one to keep; no changes); `--check` tells what `import` would add or skip                      |
| `fetch-metadata [-n] [-w] [--json] (ID… \| -s TEXT \| --all)` | Fetches metadata online for the books (IDs, a search as `list -s`, or all), applies the certain matches and lists the others with their best candidates; `-n` dry run, `-w` writes the EPUBs too |
| `completions SHELL`                                           | Prints the completion script for `bash`, `zsh`, `fish` or `elvish`                                                                                                                               |

```sh
exlibrust import ~/Downloads/manga
exlibrust import --in-place ~/Downloads/Lecture   # no copy, even in a managed library
exlibrust list --search dune --sort added --reverse
exlibrust list --json | jq '.[] | select(.missing) | .id'
exlibrust send --device kobo 12 15
exlibrust duplicates
exlibrust duplicates --check /media/usb/books --json | jq '.new[]'
exlibrust fetch-metadata --dry-run --search berserk
exlibrust fetch-metadata --all --write --json | jq '.[] | select(.outcome == "unsure") | .id'
```

`duplicates` finds the same groups as the duplicates panel (`D`); it only computes the content
signatures of books imported before they existed (stored as a cache). Its JSON is an array of groups
(`confidence`: `exact_copy`, `same_content`, `same_isbn`, `same_metadata` or `doubtful`; `similarity`;
`recommended`; `copies` with `id`, `title`, `authors`, `series`, `series_index`, `pages`, `score`,
`files` and `reasons`, each with a `reason` slug, its values and its `points`). `duplicates --check`
reads the files without importing them and matches them as `import` would (same file, then same ISBN
or title and first author unless `[import] skip_duplicates` is off), also against each other; its JSON has `new`
(paths), `duplicates` (`path`, `existing`, `title`, `reason`), `repeated` (`path`, `first`, `reason`)
and `failures`. Unreadable files make the exit status 1.

`list` and `info` need an existing library; JSON field names are stable (`id`, `title`, `authors`,
`series`, `series_index`, `language`, `kind`, `format`, `missing`; `info` adds `publisher`, `year`, `isbn`,
`tags`, `synopsis`, `locked`, `has_cover`, `added_at`, `updated_at`, `progress` and `files`).

`fetch-metadata` asks the online databases suited to each book (as `f` in the application, with the
`[online]` settings, cache and keys) and applies only the certain matches: same ISBN, or the same
title and authors with no rival. Locked fields are kept, and a book without a cover gets the match's
(`cover` among the changed fields; a cover that cannot be downloaded is a warning). `--dry-run` shows what would change, and
`--write` also writes the new metadata into the EPUB files (comics are left alone; the cover is the library's thumbnail, the file keeps its own). Each book gets
one line, ending with a summary. A book without a certain match is listed with its three best
candidates; choose among them with `f` in the application. Providers that failed while others
answered show up as warnings on standard error, once per message. The JSON is an array with one object per
book: `id`, `title`, `outcome` (`updated`, `would_update`, `unchanged`, `unsure`, `not_found`,
`nothing_to_search` or `failed`), `provider`, `changed` (field names, and `cover`), `written` (path), `error`,
`candidates` (`provider`, `provider_id`, `title`, `series`, `authors`, `year`, `score` from 0 to 1)
and `warnings`. Failed books (no book with that ID, every provider failed, a file that cannot be
written) make the exit status 1. Answers are cached for `cache_days`, so running it again is cheap.

### Shell completions

Completions cover commands, options, file paths and option values (sort keys, shells):

```sh
exlibrust completions bash > ~/.local/share/bash-completion/completions/exlibrust
exlibrust completions zsh > ~/.zfunc/_exlibrust     # a folder listed in $fpath
exlibrust completions fish > ~/.config/fish/completions/exlibrust.fish
exlibrust completions elvish >> ~/.config/elvish/rc.elv
```

The scripts call `exlibrust` for each completion, so they stay correct after upgrades.

## Files

| What          | Linux default                            | Notes                                           |
| ------------- | ---------------------------------------- | ----------------------------------------------- |
| Configuration | `~/.config/exlibrust/config.toml`        | commented template written on first run         |
| Library       | `~/.local/share/exlibrust/library`       | `[library] path` in the configuration           |
| Log           | `~/.local/state/exlibrust/exlibrust.log` | the cache folder on macOS / Windows             |
| Catalogue     | `<library>/.exlibrust/library.db`        | SQLite; cover thumbnails in `.exlibrust/covers` |
| Online cache  | `~/.cache/exlibrust/http`                | metadata provider answers, one folder each      |

`[library] mode` is read only when the library is created: `"managed"` (default) copies imported
books into the library folder, `"referenced"` indexes them where they are. A referenced library
placed in your books folder (`path = "~/Books"`, `mode = "referenced"`) stays in step with it: each
time the UI starts, new books of the folder are imported in the background (files already in the
library are not read again), removed files are flagged missing and moved ones re-linked. Hidden
files and folders are skipped. `sync_on_start = false` turns this off; `import` still works.
`[library] mouse = false` leaves the mouse to the terminal on the library screen (see
[Mouse](#mouse)).

Reading positions and bookmarks are stored in the catalogue. The `[reader]` section of the
configuration sets the EPUB text column: `max_width` (cells, default 80) and `margin` (cells on each
side, default 2). `page_separator = true` draws a line (`─────`) where a page ends, seen when
scrolling line by line. `mouse = false` leaves the mouse to the terminal (see [Links](#links)).

The `[online]` section sets how metadata is downloaded: `timeout` (seconds per request, default 30),
`retries` (further attempts after a rate limit or a server error, default 3, waiting 1 s, 2 s, 4 s…
or what the provider asks, up to a minute) and `cache_days` (days an answer is reused before the
provider is asked again, default 30). When a provider cannot be reached, an older cached answer is
used; `offline = true` never goes online. Each provider is also asked at its own pace, whatever the
settings. The cache files are named by a hash of the request, so API keys never reach the disk;
deleting the folder is safe.

Metadata comes from OpenLibrary and Google Books for every kind of book (by ISBN, or by title and
author), Comic Vine for comics, and AniList, MangaDex and Jikan (MyAnimeList) for manga, asked in
that order of preference: the specialists first. Two of them take an API key in `[online]`:
`google_books_key` is optional, but the keyless quota is shared by every user and often used up;
`comic_vine_key` is required, Comic Vine is left out without one (free account at
comicvine.gamespot.com/api). Keys never appear in logs or error messages.

### File names

In a managed library, imported books are copied into the library folder and named after
`[library] pattern` (the extension is added):

```toml
[library]
pattern = "<author>/[<saga>/][<number> - ]<title>[ (<year>)]" # the default
```

| Placeholder   | Value                                                    |
| ------------- | -------------------------------------------------------- |
| `<author>`    | first author                                             |
| `<title>`     | title                                                    |
| `<saga>`      | series                                                   |
| `<number>`    | position in the series (`2`, `1.5`)                      |
| `<year>`      | publication year                                         |
| `<language>`  | language tag (`en`, `fr`…)                               |
| `<publisher>` | publisher                                                |
| `<isbn>`      | ISBN-10 when the book has one (978 prefix), else ISBN-13 |
| `<ean>`       | 13-digit EAN (the ISBN-13 under the barcode)             |

`/` starts a folder. A `[…]` group is left out when a placeholder directly inside it is empty;
outside a group an empty field is written `Unknown`. `\` makes the next character literal (`\[`).
Names are made safe for Windows and FAT (`?`, `:`… become `_`, at most 80 characters per part), and a
`/` inside a field never creates a folder. When a path is already used, a number is added:
`Dune (2).epub`. With the default pattern:

```text
Frank Herbert/Dune.epub
Frank Herbert/Dune Chronicles/2 - Dune Messiah (1969).epub
Kentaro Miura/Berserk/1 - Berserk #1.cbz
```

A library copy is renamed when its metadata changes. Changing the pattern moves nothing by itself:
books already in the library keep their names until their metadata is next edited, or until `R`
renames them (mark them all with `*` first). Books without a title keep their names.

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
(`x`, `--remove-images`) drops every EPUB image but the cover. `i` opens the list of the EPUB's images
(cover first, with sizes and a thumbnail of the highlighted one) to choose which ones to send: `Space`
keeps or drops one, `a` / `n` / `c` keep all, none or the cover only, `Enter` or `Esc` goes back; the
size estimate follows the choice. Comic pages are always sent. The book is copied to `<folder>/<Author>/<Title>.<ext>` through a
temporary file; the catalogue remembers the copy, so sending an unchanged book again is skipped
unless "send anyway" (`f`) is on. A book that does not fit (its size plus 1 MiB for the reader's own
files) is refused before anything is written; the dialog shows the reader's free space after the
estimate and warns when the book will not fit. `P` lists the books sent to each reader, with its free
space, and deletes them (`d`).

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
| `Esc`                           | Clear the search, then the marks, then quit                                              |
| `s` / `S`                       | Next sort key (title, author, series, date added) / reverse the order                    |
| `Space`                         | Mark or unmark the selected book (marked `●`), then move down                            |
| `*`                             | Mark every book shown (all those matching the search), or unmark them                    |
| `i`                             | Import a file or folder (`Tab` completes the path, `Ctrl-r` leaves the files in place)   |
| `e`                             | Edit metadata, of all the marked books if any; edited fields are locked                  |
| `d` `Del`                       | Remove the selected book (`y` keep its files, `D` delete them too)                       |
| `c`                             | Check for missing files (marked `!` in the table)                                        |
| `w`                             | Write the metadata into the EPUB files of the marked books, else the selected one (asks) |
| `R`                             | Rename the files of the marked books, else the selected one, after the pattern (preview) |
| `p`                             | Send to an e-reader: `j` `k` choose it, `o` optimise, `x` / `i` images, `f` send anyway  |
| `P`                             | E-readers: books sent (`Tab` next reader, `d` delete from it)                            |
| `D`                             | Duplicates: merge, keep both or mark as not duplicates (the scan runs in the background) |
| `f`                             | Fetch metadata online: choose among the candidates, or fill the marked books (certain)   |
| `r` `Ctrl-l`                    | Reload                                                                                   |
| `q` `Ctrl-c`                    | Quit                                                                                     |

In the edit form, `Tab` / `↓` and `Shift-Tab` / `↑` move between fields, `Enter` saves and `Esc`
cancels; authors and tags are separated by `;`. After saving an EPUB, a popup offers to write the
metadata into the file too (`y` writes, `n` keeps the file as it is); in a referenced library this
changes your original file. Other identifiers, contributors and the cover are kept. Text inputs
support the usual readline shortcuts (`Ctrl-a`, `Ctrl-e`, `Ctrl-u`, `Ctrl-k`, `Ctrl-w`).

With books marked, `e` opens one form for all of them: authors, series, language, publisher, year and
tags start with the value the books share (empty when they differ). A field left untouched is kept on
every book, a new value is set on all of them, and an emptied field is cleared; `Ctrl-d` clears a
field whose values differ. "Number from" renumbers the books in the series from that value, in table
order; "Add tags" and "Remove tags" change the tags without replacing them. After saving, a popup
offers to write the new metadata into the EPUB files of the books that changed, as for a single
book (comics are left out). Marks survive a new search, so search, mark with `*`, search again and
mark more.

`R` previews the moves (old path, then `→` new path; `↑` `↓` `PgUp` `PgDn` scroll) before `Enter`
renames. Files outside the library (referenced) stay where they are unless a folder is typed in
the dialog: `Enter` then previews the moves under that folder (`Tab` completes), and `Enter` again
renames.

`D` looks for duplicates in the background (browsing goes on; progress in the status bar): the same
file, the same text or scanned pages, the same ISBN, or the same title, author, volume and language.
Books imported before content signatures existed get theirs first. The panel lists the groups,
strongest first (`j` `k`); on the right, each copy with its score and the reasons for it (cover,
format, table of contents, broken chapters, metadata, reading progress…). The best copy is kept by
default: `Tab` moves to another copy and `Space` keeps it instead. `m` shows what a merge would do
(fields filled from the others, reading position, bookmarks, cover, e-reader copies), then `y` merges
and removes the others keeping their files, `D` deletes their files, `a` attaches them to the kept
book as other formats (one file per format), `n` cancels. `s` keeps both for now (the group comes
back at the next scan), `x` marks them as not duplicates for good. Closing the panel keeps the groups
until `r` scans again.

`f` asks the online databases suited to the book (AniList, MangaDex and MyAnimeList for manga, Comic
Vine for comics, then OpenLibrary and Google Books) by ISBN, else by title and author. The candidates
are listed best first with their score (`✓` marks a certain match: same ISBN, or same title and
authors); on the right, the highlighted one's cover, what the score rests on, and the book's fields
after applying it (`•` those that change; locked fields are kept; a book without a cover gets the
match's, shown as "Cover from …"). `j` `k` choose, `Enter` applies, `c` makes the highlighted cover
the book's (replacing the one it has; the files keep their own),
`r` searches again, `Esc` closes. With books marked, `f` asks for confirmation, then fills them in
the background, applying certain matches only (with their cover for books that have none); the others are counted, to be chosen one by one with
`f`. Answers are cached (`[online] cache_days`), so asking again is free.

### Mouse

The library screen and its dialogs take the mouse (`[library] mouse = false` leaves it to the
terminal; most terminals still select text with `Shift` held):

| Where                                        | Click                                       | Double click         |
| -------------------------------------------- | ------------------------------------------- | -------------------- |
| A book                                       | selects it                                  | reads it             |
| A column heading (title, author, series)     | sorts by it, again reverses the order       |                      |
| A key in the hints (bottom line, popups)     | presses it (`Enter save`, `y remove`…)      |                      |
| A text input (search, import, folder)        | moves the cursor there                      |                      |
| A field of an edit form                      | focuses it (on its text: moves the cursor)  |                      |
| A path completion of the import dialog       | puts it in the input                        |                      |
| A candidate of the metadata picker           | highlights it                               | applies it           |
| A group / a copy in the duplicates panel     | shows the group / moves to the copy         | keeps the copy       |
| A reader / an option line of the send dialog | chooses it / toggles it (`o` `x` `i` `f`)   | sends to that reader |
| An image of the checklist                    | highlights it (on its checkbox: toggles it) | keeps or drops it    |
| A book of the device panel                   | selects it                                  |                      |

The wheel moves through the books, the candidates, the duplicate groups, the books of an e-reader,
the rename preview and the images. A click anywhere closes the key help.

### Reader

`q` or `Esc` goes back to the library; the position is saved (also on `Ctrl-c`) and restored the
next time the book is opened. `?` shows the keys.

| EPUB key               | Action                                                                  |
| ---------------------- | ----------------------------------------------------------------------- |
| `Space` `l` `→` `PgDn` | Next page (continues into the next chapter)                             |
| `h` `←` `PgUp` `⌫`     | Previous page, or the start of the current one after scrolling          |
| `j` `k` `↓` `↑`        | Scroll one line down / up (into the next / previous chapter at the end) |
| `]` `[`                | Next / previous chapter                                                 |
| `g` `G` `Home` `End`   | Start / end of the book                                                 |
| `t`                    | Table of contents (`Enter` jumps)                                       |
| `/` `n` `N`            | Search the book (accents and case ignored), next / previous match       |
| `m` `b`                | Add a bookmark / list bookmarks (`Enter` jumps, `d` removes)            |
| `f`                    | Links on screen (`Enter` picks one); a click on a link does the same    |
| `Ctrl-o` `Alt-←`       | Back to where the last followed link was                                |
| `+` `-`                | Wider / narrower text column                                            |

Page turns always land on a page start; scrolling shows any line at the top. An image that does not
fit on the screen while scrolling shows `[image: scroll to see it whole]` until it does.

#### Links

Links are underlined. A click on one (or `f`, then `Enter` when the screen holds several) shows its
text, where it leads, and what can be done with it:

| Link                               | `o`                            | `c` (or `y`)     |
| ---------------------------------- | ------------------------------ | ---------------- |
| Inside the book (notes, contents…) | Go there (`Ctrl-o` comes back) | Copy its text    |
| Web page or e-mail address         | Open with the default program  | Copy the address |
| Anything else                      | —                              | Copy the address |

Only `http`, `https` and `mailto` addresses are opened (with `xdg-open`, `open` on macOS,
`explorer` on Windows): a book is untrusted, so `file:`, `javascript:` and other schemes are never
handed to the desktop. A copy goes to the clipboard through `wl-copy`, `xclip` or `xsel` (`pbcopy`
on macOS, `clip` on Windows) when one is installed, and through the terminal (OSC 52) in every
case, which also reaches the local clipboard over SSH when the terminal allows it.

While an EPUB is open the terminal reports the mouse to exlibrust (clicks and the wheel, which
scrolls); most terminals still select text with `Shift` held. The comic reader leaves the mouse to
the terminal; `[reader] mouse = false` does so in the EPUB reader too (the library screen has its
own setting, see [Mouse](#mouse)).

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

### Changing keys

The keys above are defaults. Each screen has a table in the configuration, `[keys.library]`,
`[keys.epub]` and `[keys.comic]`, mapping an action to a key or a list of keys:

```toml
[keys.library]
down = ["j", "Down", "ctrl-n"]
up = ["k", "Up", "ctrl-p"]
send = "F5"
devices = [] # no key

[keys.epub]
next_page = ["Space", "PageDown", "l"]
```

The keys given replace all the default keys of the action, and are taken away from any other action
of the same screen; giving the same key to two actions of one screen is an error. Key names: a
single character (`j`, `G`, `?`, case matters), `Space`, `Enter`, `Esc`, `Tab`, `BackTab`,
`Backspace`, `Delete`, `Insert`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`,
`F1`…`F24`, with `ctrl-`, `alt-` or `shift-` in front (`ctrl-d`, `alt+Enter`; `shift-g` is `G`).
The status line and the `?` help show the keys in use.

| Screen    | Actions                                                                                                                                                                                                                                                                                          |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `library` | `quit`, `down`, `up`, `page_down`, `page_up`, `first`, `last`, `open`, `search`, `mark`, `mark_all`, `sort`, `reverse`, `import`, `edit`, `remove`, `check_files`, `write_metadata`, `rename`, `send`, `devices`, `duplicates`, `fetch_metadata`, `reload`, `help`                               |
| `epub`    | `close`, `next_page`, `previous_page`, `scroll_down`, `scroll_up`, `next_chapter`, `previous_chapter`, `start`, `end`, `contents`, `search`, `next_match`, `previous_match`, `bookmark`, `bookmarks`, `links`, `back`, `wider`, `narrower`, `help`                                               |
| `comic`   | `close`, `next_page`, `previous_page`, `page_right`, `page_left` (swapped in manga order), `scroll_down`, `scroll_up`, `scroll_right`, `scroll_left`, `first`, `last`, `go_to`, `fit`, `zoom_in`, `zoom_out`, `zoom_reset`, `spread`, `direction`, `thumbnails`, `bookmark`, `bookmarks`, `help` |

Some keys stay fixed: `Ctrl-c` quits, `Esc` goes back (clears the search or quits in the library,
closes the book in the reader), and dialogs, lists and text fields keep their keys (`Enter`, `Esc`,
`Tab`, arrows, `j` `k`).

## Colours

`[colours]` sets the colour of each role of the interface: a name (`black`, `red`, `green`,
`yellow`, `blue`, `magenta`, `cyan`, `gray`, `dark-gray`, `light-red`, `light-green`,
`light-yellow`, `light-blue`, `light-magenta`, `light-cyan`, `white`, or `default` for the terminal's
colour), `"#rrggbb"`, or an index from 0 to 255.

```toml
[colours]
accent = "magenta" # titles, keys, headings, progress (default cyan)
success = "green" # confirmations
warning = "#ffaf00" # warnings (default yellow)
error = "light-red" # errors, missing files (default red)
muted = "dark-gray" # secondary text (default: dimmed)
selection = 24 # background of the selected row (default: reversed video)
```
