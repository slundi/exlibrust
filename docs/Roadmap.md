# Roadmap

exlibrust is a small, fast alternative to calibre with a narrow scope: a local library, an EPUB
reader, a comic/manga reader, metadata matching, and sending books to e-readers. No format
conversion zoo, no content server, no plugin system.

**Milestones**

| Version | Content                                         | Phases |
| ------- | ----------------------------------------------- | ------ |
| v0.1    | Read formats, manage a library, browse it (TUI) | 1–3    |
| v0.2    | Read books and comics in the terminal           | 4      |
| v0.3    | Match metadata from online databases            | 5      |
| v0.4    | Send to e-readers with image optimisation       | 6      |
| v1.0    | Headless CLI, polish, packaging                 | 7–8    |
| v1.x    | Desktop GUI (Tauri 2)                           | 9      |

**Open decisions** (resolve before starting the phase that needs them)

| Phase | Decision                 | Options                                                                                                                    | Leaning                                                                                                                                              |
| ----- | ------------------------ | -------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| later | NFO generation           | for sharing (scene-style text, as on torrent sites) rather than library use; one per book or per folder                    | deferred (not in phase 3)                                                                                                                            |
| later | Format conversion        | general converter (EPUB 2 ↔ 3, MOBI / AZW3, CB* → CBZ…) / only conversions serving the library and sends                   | targeted only: CB* → CBZ, KEPUB when sending to Kobo; no EPUB 2 ↔ 3 (every reader opens both), no native MOBI / AZW3 writer                          |
| later | CB* → CBZ in the library | replace the original / add the CBZ as a second file of the book; either way asks first in a referenced library (originals) | — (reuses `device/optimise/comic.rs`; CBZ drops the non-free `unrar` dependency and can hold a ComicInfo.xml)                                        |
| later | Kindle formats           | Send-to-Kindle by e-mail (EPUB accepted) / external `ebook-convert` subprocess for USB Kindles (AZW3) / native writer      | e-mail first, then the optional external tool (a subprocess keeps calibre's GPL out); no native writer (complex format, no known MIT / Apache crate) |
| later | MOBI import              | read old MOBI collections (parser + reader view) / not supported                                                           | deferred                                                                                                                                             |

Decided: providers use native `async fn` in traits with enum dispatch (no `async-trait`); errors use
`thiserror` in `exlibrust-core` and `anyhow` in front-ends; library code logs through `log`. CBR uses the
`unrar` crate behind the default-on `cbr` feature (phase 1). The library supports both managed and
referenced layouts, chosen at creation, managed by default; config and data directories come from
`etcetera` (`directories` pulls in the MPL-2.0 `option-ext`); file names follow a pattern of `<field>`
placeholders and `[…]` optional groups, default `<author>/[<saga>/][<number> - ]<title>[ (<year>)]`,
`<isbn>` being the ISBN-10 when there is one and `<ean>` the 13 digits (phase 2). EPUB chapters are parsed with `quick-xml`
in tolerant mode (unclosed and mismatched tags accepted, HTML entities resolved, a broken chapter keeps
what was read) into a neutral `Document` model in core; the TUI lays it out itself (word wrap,
pagination) rather than using a crate, so the GUI can reuse the model (phase 4). Sends use std I/O on
the blocking pool rather than `tokio::fs` (core has no runtime); EPUB images keep their format and
name (no reference rewriting), comic pages become `0001.jpg`… in a CBZ; a device is identified by
`profile:volume name` (phase 6). Core parses `[keys]` and `[colours]` into neutral types (`KeyChord`,
`Colour`) and keeps each binding's position; the front-end owns the action names and reports unknown
ones; global options go before the sub-command (phase 7). Provider answers are read with `serde`
(derive) and `serde_json`, already in the tree through reqwest (phase 5). The GUI front-end is Svelte 5 + TypeScript
built with Vite (node in the `.#gui` shell; npm packages pinned and licence-checked); the GUI crate is
outside the workspace default members, so only `just gui-*` needs WebKitGTK; MPL-2.0 is allowed per
crate for Tauri's dependencies only; the GUI reader renders core `Document`s, not the book's XHTML and CSS,
so positions, bookmarks and search stay the TUI's block indexes; pages and scrolling are both offered; the
configuration file stays edited by hand (the GUI opens it and reloads it), and the Linux GUI packages are
built on Ubuntu by the manual release workflow, not in the Nix shell (phase 9).

---

## 0 Project setup

- [x] Choose licence: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-Apache-2.0`)
- [x] Cargo workspace: `crates/core` (`exlibrust-core`), `crates/tui` (`exlibrust-tui`, binary
      `exlibrust`); GUI reserved for phase 9
- [x] Central dependency versions in `[workspace.dependencies]`, workspace lints (`unsafe_code` forbidden)
- [x] Core skeleton: `Error`, `BookFormat`, `Isbn` (ISBN-10/13 parsing + check digits), `BookMetadata`,
      `Cover`, `MediaKind`, traits `BookRecord`, `SearchProvider`, `CommentProvider`, `CoverProvider`
- [x] TUI skeleton (ratatui, `--version` / `--help`, quit with `q`)
- [x] Update `justfile`, `flake.nix`, release workflow, README, `AGENT.md` for the workspace
- [x] Coverage gate raised to 85 %
- [x] Fill in the contact e-mail in `SECURITY.md`
- [x] Create the Codeberg repository (+ GitHub mirror), set description and topics
- [ ] Enable Woodpecker CI and Renovate Bot on Codeberg

## 1 Formats (`exlibrust-core`)

- [x] Content sniffing by magic bytes (`PK\x03\x04`, `Rar!\x1a\x07`, `7z\xbc\xaf\x27\x1c`): many
      `.cbr` files are really zips and vice versa — `BookFormat::sniff` / `BookFormat::detect`
      (an EPUB is a zip whose first entry is the stored `mimetype`)
- [x] `open(path)` / `open_with_limits` returning `AnyRecord` (enum over the readers)
- [x] EPUB reader with `rbook` (`EpubRecord`)
  - [x] OPF metadata: title, creators (role `aut`, else all), description, language, publisher, subjects
  - [x] ISBN from every `dc:identifier` (`Isbn::parse` handles `urn:isbn:`, `ISBN-13:`…)
  - [x] Series from EPUB 3 `belongs-to-collection` (+ `group-position`), then `calibre:series` /
        `calibre:series_index`
  - [x] Cover: EPUB 3 `properties="cover-image"`, EPUB 2 `<meta name="cover">`, first image fallback
- [x] Comic archive abstraction shared by CBZ/CBR/CB7 (`ComicRecord`, internal `archive` module)
  - [x] List image entries (jpg, png, webp, gif, avif, bmp), skip `__MACOSX/`, dotfiles and `..`
  - [x] Natural sort of page names (`page2` before `page10`) — public `natural_cmp`
  - [x] `ComicInfo.xml` (`quick-xml`): Series, Number/Volume, Title, Writer/Penciller, Summary,
        LanguageISO, Publisher, Genre/Tags, GTIN (ISBN), `Manga` → `ReadingDirection` + `MediaKind`;
        malformed or oversized files are logged and ignored
  - [x] Cover = first page
- [x] CBZ with `zip`
- [x] CB7 with `sevenz-rust2`
- [x] CBR with `unrar`, behind the default-on `cbr` cargo feature (`Error::FeatureDisabled` without it)
- [x] Hardening against hostile files (`Limits`): max entry count, max entry size checked on the
      declared size _and_ while decompressing (zip), metadata size cap, entry names only used as lookup
      keys, no DTD/entity expansion (quick-xml, also used by rbook)
- [x] Test fixtures generated in tests (`tests/common`: EPUB/CBZ via `zip`, CB7 via `sevenz-rust2`,
      CBR as hand-built RAR 4 "stored" archives) instead of committed binaries
- [x] Benchmark: open + metadata + cover per format (`scan_*` in `benches/bench.rs`)
- [ ] Regression corpus of real-world files (smoke-tested by hand: 38/38 local EPUBs open, 37 with a
      cover)
- [ ] Known gaps, revisit when the reader needs them: 7z solid archives decode every preceding page
      (cache decoded pages in phase 4); UnRAR and the EPUB reader (`rbook`) only bound reads by the
      declared size; ZIP entries are re-opened per page

## 2 Local library (`exlibrust-core`)

- [x] SQLite storage with `rusqlite` (`bundled`, WAL): books (series as columns), authors, tags (ordered
      links), files (path, format, size, hash, missing); catalogue in `<library>/.exlibrust/library.db`
- [x] Schema migrations with `PRAGMA user_version`; newer schemas are refused
      (`Error::UnsupportedSchema`). Identifiers beyond ISBN, reading progress (phase 4) and device copies
      (phase 6) come as later migrations
- [x] Full-text search with FTS5 (title, authors, series, tags, synopsis): prefix match on every word,
      case- and accent-insensitive, FTS syntax neutralised; sort by title / author / series / date
      added with a natural-order collation
- [x] Import: recursive scan (`walkdir`, hidden entries skipped, no symlink following), parallel
      extraction (`rayon`), progress reporting by stage; per-file failures do not stop the import
- [x] Duplicate detection: content hash (`twox-hash` XXH3-128), then ISBN, then normalised title + author
- [x] Managed mode: copy into `<library>/<Author>/<Title> (<id>)/<Title> - <Author>.<ext>` (temp file +
      rename), rename when metadata changes (undone if the commit fails), prune empty folders,
      sanitise names (Windows-safe); referenced mode: index files in place, `check_files` flags
      missing/restored files, `relocate_missing` re-links moved ones by size + hash
- [x] In-place import into a managed library (`ImportOptions::in_place`, `import --in-place`, `Ctrl-r`
      in the import dialog): files stay where they are and are never renamed
- [x] Referenced library folder sync at start (`Library::sync_folder`, `[library] sync_on_start`,
      default on): new books imported (known paths not read again), removed files flagged, moved ones
      re-linked
- [x] Cover thumbnail cache on disk (`.exlibrust/covers/<id>.jpg`, JPEG, never upscaled)
- [x] Edit metadata (`set_metadata` locks the edited fields), automatic merge respecting locks
      (`merge_metadata`), `set_locked`, delete books with or without their files
- [x] Configuration file (TOML read with `toml-span`, `line:col` errors, unknown keys rejected; default
      file written from a commented template, so `toml` is not needed)
- [x] Write edited metadata back into the EPUB OPF (`Library::write_metadata_to_file`): managed
      elements replaced (title, authors, language, publisher, ISBN, synopsis, tags, series as EPUB 3
      collection + calibre metas), everything else kept (other identifiers, contributors, cover,
      unknown metas), other entries copied byte for byte, temp file + rename, new size and hash recorded;
      the TUI asks before writing (`w`, and after saving an edit)
- [x] Publication year (`BookMetadata::year`): read from the OPF publication `dc:date` and ComicInfo
      `Year` (calibre's `0101` and ComicInfo's `-1` mean unknown), stored in the `books` table (no
      migration: unreleased schema), lockable, edited in the form, shown in the detail pane and `info`,
      written back as `dc:date` (a full date of the same year is kept)
- [x] File renamer from a configured pattern (`[library] pattern`, `Pattern`): placeholders `<author>`,
      `<title>`, `<saga>` (series), `<number>`, `<year>`, `<language>`, `<publisher>`, `<isbn>`
      (ISBN-10, else ISBN-13), `<ean>`, `/` for folders, `\` escapes; optional `[…]` groups (nested)
      vanish when one of their fields is empty; every part sanitised, `/` in a field never makes a
      folder; collisions resolved with a numbered suffix (`Dune (2).epub`), never taking a path held by
      another catalogued file or present on disk; `Library::plan_renames` (dry run, old → new paths)
      and `Library::rename_files` (undo on failure, empty folders pruned); replaces the fixed managed
      layout for imports and edits; the pattern is stored in the library so every connection uses it;
      referenced files move under a chosen folder on request (`RenameOptions::referenced_root`)
- [x] Bulk edit in core (`Library::bulk_edit`, `BulkEdit`): the same partial edit applied to many
      books in one transaction, locking the edited fields on every book; authors, series, language,
      publisher and year are kept, set or cleared (`Edit`); tags replaced, removed or added (case
      ignored); series renumbered from a start value in the order the books are given; only books
      whose values change are written; managed copies renamed after the pattern in the same
      transaction (moved back on failure)
- [x] Duplicate finder over the whole library (import only checks each new file): books grouped
      without comparing every pair (`Library::find_duplicates`: keys from SQL, joined with union-find)
  - [x] Exact copies: same stored XXH3-128 hash (`GROUP BY hash`); for a folder that is not imported,
        compare sizes with the library first and hash only the files whose size matches
        (`Library::existing_copies`: copies, new files, failures)
  - [x] Likely duplicates: same ISBN, or same normalized title + first author + volume number +
        language (comic volumes and translations are not duplicates); an ISBN shared by books with
        different volume numbers or page counts lowers the confidence (reused or wrong GITNs)
        (`Confidence::Doubtful`); languages compared by primary subtag (`en-GB` = `en`)
  - [x] Confidence score per group (exact copy > same content > same metadata) kept separate from a
        quality score per copy, shown with its reasons: metadata completeness (locked / edited fields
        weigh more), cover present and its resolution, median comic page resolution (not file size),
        format (EPUB 3 over EPUB 2, CBZ over CBR), table of contents, chapters that fail to parse,
        missing file, reading progress or bookmarks (`Confidence`: exact copy > same ISBN > same metadata >
        doubtful, the strongest link level that still connects the whole group; `Quality` = sum of
        `QualityReason::points`; comic resolution from 5 sampled pages; best copy first, oldest on a tie)
  - [x] Merge a group: keep the chosen copy, fill its missing metadata from the others
        (`fill_missing_from`), move reading progress, bookmarks and device copies, then remove the
        others (keeping or deleting their files) or attach them as another format of the same book;
        dry run first, never automatic (`Library::plan_merge` runs the merge in a rolled-back transaction;
        `Library::merge_books`: locks of filled fields come along, the most recent reading position
        when the kept book has none, cover thumbnail moved, managed copies renamed after the pattern,
        attaching a format the book already has is refused with `Error::FormatConflict`)
  - [x] "Not duplicates" list: dismissed pairs are stored (table in the initial schema while it is
        unreleased) and never shown again (`not_duplicates`; `Library::dismiss_duplicates` /
        `undismiss_duplicates`; a third book linked to both still shows them in one group)
- [x] Content signatures for the duplicate finder, computed at import off the UI thread and stored in
      the catalogue (`signatures` table, migration 4, with an algorithm version; computed in the
      parallel reading stage of the import, ~40 ms for a 100k-word novel; `Library::update_signatures`
      fills in books imported before, or with an older version); new `Confidence::SameContent`
      between exact copy and same ISBN, `DuplicateGroup::similarity` = lowest content similarity
  - [x] Text: whole book through the `Document` model (independent of how chapters are split),
        normalized (case, accents, punctuation, whitespace), overlapping ~8-word windows hashed with
        XXH3, MinHash signature of 64–128 values; the estimated share of common text is the
        confidence; locality-sensitive hashing buckets avoid comparing every pair (std + existing
        crates only) (128 values, 32 bands of 4, linked from 50 % estimated similarity; image
        blocks skipped; under 50 words no signature)
  - [x] Comics: page count as a cheap filter, then 64-bit perceptual hashes (dHash with `image`) of the
        cover, a middle page and the last page, compared by the number of differing bits, so
        re-encoded or resized scans still match (page counts within 2 pages or 5 %, sorted so only neighbours are
        compared; at most 10 differing bits; 2 of the 3 pages must match; flat pages hash to 0 and never
        match)
- [ ] Known gaps: comics (`ComicInfo.xml`) are not written; an ISBN used as the package's
      unique identifier cannot be removed, only replaced; a rename never takes a path another file
      leaves in the same run (swaps and chains get a numbered suffix, fixed by the next rename);
      `<number>` is not zero-padded; a merge renames the kept copy before
      the other files are deleted, so it may keep a numbered suffix (fixed by the next rename); a
      removed book's device copy on a device that already holds the kept book is forgotten, its file
      stays on the device; MinHash estimates the Jaccard similarity, so a single volume is
      not linked to an omnibus that contains it; text without spaces (Chinese, Japanese) is shingled
      by paragraph, so small edits weigh more; a comic with extra pages in the middle shifts its
      middle page and may need cover + last page to match

## 3 TUI: library browser (`exlibrust-tui`)

- [x] Book table (title, author, series #, format, language) with sort (title / author / series / date
      added, reversible) and vim-style navigation; missing files flagged with `!`
- [x] Detail pane: cover (`ratatui-image` without chafa; protocol detected once at startup, half
      blocks as fallback; resize + encode off the UI thread with `ThreadProtocol`), synopsis, ISBN,
      tags, locked fields, files
- [x] Incremental search / filter (FTS), stale answers dropped by generation number
- [x] Import dialog (path input with Tab completion), progress in the status bar
- [x] Metadata edit form (validation of number and ISBN, edited fields locked)
- [x] Remove with confirmation (keep or delete files), missing-file check
- [x] Background work on `tokio` with a channel back to the UI loop; UI never blocks
- [x] Log to a file (stdout belongs to the UI): `~/.local/state/exlibrust/exlibrust.log`, level from
      `EXLIBRUST_LOG`
- [x] Rendering tests with `TestBackend`
- [x] `--config` / `--library` options; default configuration written on first run
- [x] Multi-selection (mark / unmark, mark all matching the filter) and bulk actions on the marked
      books: edit common fields (author, series, language, publisher, tags), rename from the configured
      pattern with a preview of old → new paths, write metadata back (`Space` marks and moves
      down, `*` marks every book shown or unmarks them, `Esc` clears the search, then the marks; marks
      survive searches and are dropped with their books; `e` `w` `R` act on the marked books, else
      on the selected one). Matching from ISBN moved to the phase 5 TUI action; NFO files deferred
      (see open decisions)
  - [x] Bulk edit form (`Library::bulk_edit`): fields start with the value every marked book
        shares; untouched kept, new value set, emptied cleared, `Ctrl-d` clears a field whose values
        differ; "Number from" renumbers the series in table order; add / remove tags
  - [x] Rename preview (`Library::plan_renames`, then `rename_files`): old path, then the new one,
        relative to the library, scrollable; files outside the library move only under a folder
        typed in the dialog (Tab completes, Enter previews again)
  - [x] Write back into many EPUB files: confirmation, progress in the status bar, the library
        locked one book at a time; books without an EPUB file on disk skipped, failures counted
        and logged
- [x] Duplicates panel: groups with their confidence, each copy's quality reasons, the recommended
      copy preselected; merge, keep both or dismiss as "not duplicates"; scan runs in the worker
      (`D`; the scan runs on its own connection like imports, signatures of older books first
      (`Library::update_signatures`), progress of both stages in the status bar; a result that
      arrives with the panel closed waits for `D`; groups listed strongest first with the content
      similarity, each copy with its score, file and the points of each reason; `Tab` / `Space`
      choose the copy to keep; `m` shows the `plan_merge` dry run (fields filled, reading position,
      bookmarks, cover, e-reader copies, renames), then `y` keeps the others' files, `D` deletes
      them, `a` attaches them as formats; `s` keeps both until the next scan, `x` dismisses for
      good; closing keeps the groups until `r` rescans)
- [ ] Known gaps: the detail pane does not scroll (long synopses are cut); characters are assumed one
      column wide in text inputs (CJK input scrolls imprecisely); path completion reads the folder on
      the UI thread; remove (`d`) and send (`p`) still act on the selected book only, not the marked
      ones; the rename is planned again when applied, so files changed after the preview may get
      other names than shown; a search does not drop marks of books removed by another program
      (the next full listing does); the duplicate groups kept after closing the panel are not
      updated by later edits or imports (`r` rescans; a merge of a book removed meanwhile fails with
      its error); a merge takes every other copy of the group (three copies cannot be merged two
      by two, `x` then dismisses them all)

## 4 Readers (`exlibrust-tui`)

- [x] Comic/manga reader
  - [x] Page rendering with `ratatui-image` (kitty, sixel, iTerm2, half-blocks fallback)
  - [x] Prefetch and decode neighbouring pages in the background (8-page decoded cache)
  - [x] Fit width / fit height / fit page, zoom and pan (only the visible window is scaled)
  - [x] Right-to-left navigation for manga (ComicInfo or media kind), double-page spreads (landscape
        pages shown alone)
  - [x] Go to page, thumbnails strip
- [x] EPUB reader
  - [x] XHTML → styled text: headings, paragraphs, emphasis, lists, blockquotes, links, tables (basic)
  - [x] Pagination for the terminal size, re-flow on resize (position kept by block)
  - [x] Table of contents (EPUB 3 `nav.xhtml`, EPUB 2 NCX), including in-chapter anchors
  - [x] Inline images
  - [x] Search inside the book (accent- and case-insensitive), bookmarks
  - [x] Theme (margins, width cap for readability): `[reader]` in the configuration, `+`/`-` keys
- [x] Reading progress saved in the library and restored on open (schema migration 2)
- [x] EPUB scrolling: `Up`/`Down` and `j`/`k` scroll by line, `Left`/`Right` and `h`/`l` turn pages
      (today all of them turn pages); optional page separator line (`─────`) where a page would end,
      `[reader] page_separator` in the configuration
  - [x] The top row is the position: page turns snap to page starts, scrolling crosses chapters at
        the edges, jumps (progress, contents, bookmarks, search) open on the page holding the target
  - [x] Configurable `scroll_down` / `scroll_up` actions; images cut by the screen show a placeholder
- [x] Links: a click on a link (or `f`, the links on screen) opens a popup to follow or open it, or
      copy it
  - [x] `resolve_link` in core: chapter + fragment (percent-encoding ignored), web (`http`, `https`,
        `mailto` only: a book is untrusted), or nowhere
  - [x] Follow inside the book, back with `Ctrl-o` / `Alt-←` (32 places); web links opened with
        `xdg-open` / `open` / `explorer`; copies through `wl-copy` / `xclip` / `xsel` / `pbcopy` /
        `clip` and OSC 52
  - [x] Mouse reported only while an EPUB is open (clicks, wheel scrolls), `[reader] mouse`
- [ ] Known gaps: search matches are not highlighted inside the line (the block is marked); SVG
      images show their alt text; CSS is ignored; the reader width set with `+`/`-` is not saved;
      links on images (`<a><img></a>`) cannot be clicked; OSC 52 is not passed through tmux; the
      list of links (`f`) does not take clicks

## 5 Online metadata (`exlibrust-core`)

- [x] Shared `reqwest` client: `exlibrust/<version>` user agent, timeouts, retry with backoff on 429/5xx,
      per-provider rate limiting
  - [x] `http::HttpClient` (cheap clone, one connection pool); `HttpRequest` GET / POST, query
        encoding, only `http` / `https`; the query string and header values never appear in errors,
        logs or `Debug` (API keys)
  - [x] Retries on 429, 5xx and network failures: backoff doubling from 1 s up to 1 min, or the
        `Retry-After` seconds (not retried beyond the minute); other statuses (404…) returned as is
  - [x] `Service { name, interval }` per provider; a 429 holds back every queued request to it
  - [x] Answers capped at 16 MiB (untrusted input); `[online]` timeout, retries, cache_days, offline
- [x] On-disk response cache with TTL (stay within quotas, work offline)
  - [x] `http::ResponseCache` in `~/.cache/exlibrust/http/<provider>/<hash>`, the hash of method,
        address, headers and body; atomic writes; corrupt entries are misses; 2xx answers only
  - [x] Fresh for 30 days (`cache_days`); older answers used when the provider fails or offline
  - [x] `ResponseCache::prune` (old, corrupt and abandoned files), run once a session by the first
        "fetch metadata": answers older than 4 cache lifetimes (stale answers still serve when a
        provider is down); never offline, the cache is all there is then
- [x] Providers (enum dispatch, selected by `MediaKind`)
  - [x] `Provider` enum over the three traits; `Provider::for_kind`: the specialists of the kind
        first, then OpenLibrary and Google Books (ISBNs of every kind); `[online]`
        `google_books_key` / `comic_vine_key` → `ApiKeys` (hidden in `Debug`)
  - [x] Shared: answers read with `serde` / `serde_json`, provider error messages kept ("Invalid
        API Key"), covers checked to be images (`image::guess_format`), at most 10 tags
  - [x] OpenLibrary — books; ISBN (`/api/books?jscmd=data`, the edition) + search (works: series
        and position, first year; no publisher / language / ISBN, they span every edition) +
        covers; synopsis from the edition, else its work; machine subjects (`nyt:…`) dropped; no key
  - [x] Google Books — books; key optional (the keyless quota is often used up: 429); ISBN-13,
        language, categories; https thumbnails without the page curl
  - [x] Comic Vine — comics; API key required (from config); volumes (series) by title, no ISBN
        lookup; issue-level matching left to "Matching"
  - [x] AniList — manga; GraphQL; no key; series; authors from the staff roles Story / Art /
        Original Story (translators and letterers left out); English title first
  - [x] MangaDex — manga; REST; no key; authors and artists deduplicated, genre tags, cover file
  - [x] Jikan — MyAnimeList data without the official API's client ID; `Last, First` names turned
        around, "[Written by MAL Rewrite]" dropped
- [x] Matching (`matching`: `MatchTarget` → `search_query` → `rank` → `auto_pick` / user → `combine`
      → `Library::merge_metadata`)
  - [x] Normalise titles (case, punctuation, diacritics, leading articles) and author names
        (`Last, First`); `normalise_title` drops en / fr / de / es / it articles; names compared
        word by word in any order (MangaDex's `Miura Kentarou`), initials (`J R R`) and close
        spellings (`Kentaro` / `Kentarou`) matching
  - [x] Volume numbers from file names (`v01`, `Vol. 1`, `#001`, `T01`); also `v.01`, `Volume 1`,
        `Tome 1`, `v12.5`; volume markers before `#`; the series position first, then the file
        name, then the title; stripped from the searched title (comics and manga search the series)
  - [x] Score candidates; auto-apply above a threshold, otherwise let the user choose
    - [x] Same ISBN: 1; otherwise title (0.6, best of whole / without subtitle / without volume,
          Dice of character pairs), authors (0.3) and year (0.1) when known, halved for another
          volume; series candidates (Comic Vine, AniList, MangaDex, Jikan) compared with the series
          name, without year or volume
    - [x] `auto_pick`: score ≥ 0.85 (`AUTO_APPLY`), certain evidence (same ISBN, or title ≥ 0.9
          with authors ≥ 0.75, no conflicting ISBN or volume), and no different book within 0.1
          (the same book from other providers, or other editions, is no rival)
  - [x] Merge with `BookMetadata::fill_missing_from` in source priority order, respecting locked
        fields: `combine` fills the chosen candidate from the agreeing ones (same ISBN, or same
        title, authors and volume); a series brings no title or year and numbers the series with
        the target's volume; the file's ISBN is kept; locks applied by `Library::merge_metadata`
- [x] Sanitise HTML synopses (Google Books, AniList) to plain text
  - [x] `matching::plain_synopsis` (`Document::from_synopsis` → text; markdown links, bold and rules
        of AniList / MangaDex dropped; blank lines collapsed), applied by `combine`
  - [x] Display: `Document::from_synopsis` parses HTML synopses (EPUB, ComicInfo, calibre) and trims
        every block; styled in the detail pane, plain text in `info`
- [x] Tests on recorded JSON fixtures; live tests `#[ignore]`d
  - [x] `provider/fixtures/` (OpenLibrary, AniList, MangaDex recorded and trimmed; Google Books,
        Comic Vine, Jikan written from their documented answers), requests checked against the
        scripted local server, `provider::live_tests` (`-- --ignored`; `COMIC_VINE_KEY`,
        `GOOGLE_BOOKS_KEY`)
- [x] TUI: "fetch metadata" action with a candidate picker showing covers; on the marked books
      (phase 3 multi-selection), match and fill from ISBN
  - [x] `matching::lookup`: the providers of the kind asked at once (tokio `JoinSet`), answers in
        provider priority order, ranked; failed providers reported, not fatal
  - [x] `f`: picker of the ranked candidates (`✓` the certain one), the highlighted one's cover
        (asked once, drawn off the UI loop) and score reasons, the resulting fields (changed ones
        `•`, locked ones kept, from `library::merge_incoming`); `Enter` applies, `r` searches again
  - [x] On marked books: confirmation, then in the background (progress in the status bar) only
        certain matches applied; summary (updated, up to date, unsure, failed), then the offer to
        write the updated EPUBs
  - [x] Apply the candidate's cover: core `Library::set_cover` (thumbnail like at import, written
        aside then renamed; the files keep their own cover), `Provider::cover_of`, `cover_source`
        (the chosen candidate's cover, else an agreeing one's, in priority order); `c` in the picker
        replaces the cover; `Enter`, the background fetch and `fetch-metadata` add one only to books
        without (a comic's first page is its real cover)

## 6 Send to e-reader (`exlibrust-core` + TUI)

- [x] Device profiles (TOML, built-in presets): resolution, colour or greyscale, supported formats,
      target folder; Kobo, Kindle, PocketBook, Boox, generic (`[devices.<name>]` in the configuration)
- [x] Detect mounted USB mass-storage readers (`.kobo/`, Kindle `documents/` + `system/`…), plus
      profiles with a fixed `path`
- [x] Optimisation pipeline (`image`, run off the UI thread, pages and images in parallel)
  - [x] Greyscale for e-ink screens without colour
  - [x] Resize to the device resolution (keep aspect ratio, never upscale)
  - [x] Re-encode / compress (JPEG quality), quantise PNG images to 16 grey levels (`image`'s dithering
        with a grey palette, no extra crate) — **not** `imagequant` (GPL-3.0)
  - [x] Remove images except the cover (EPUB: manifest items + `<img>` / SVG `<image>` references)
  - [x] Rebuild the container (EPUB: `mimetype` first and stored; CBR/CB7 → CBZ for readers that only
        support zip)
  - [x] Size estimate before / after (sampled images)
- [x] Copy with progress, temp file + rename, FAT/exFAT-safe names; a full device is reported and no
      partial file is left (std I/O on the blocking pool: core stays runtime-free)
- [x] Remember which books are on which device; skip unchanged ones (schema migration 3)
- [x] TUI: device panel (`P`), send action with per-send options (`p`)
- [x] Choose which images to keep when sending: checklist of the book's images (cover and the others,
      with thumbnails and sizes), all / none / cover only shortcuts; the size estimate follows the
      selection (core: `Preparation` takes the set of kept images instead of a cover-only flag)
  - [x] Core: `SendOptions::images` is an `ImageChoice` (`All`, `CoverOnly`, `Only(set)`;
        `ImageChoice::from_kept` simplifies a checklist); `Library::book_images` / `book_image` list
        the EPUB's images (cover first) and read one; a removed cover also loses its EPUB 2
        `<meta name="cover">`; the send fingerprint is unchanged for all / cover only (no re-sends)
  - [x] TUI: `i` in the send dialog opens the checklist (listed on first use, thumbnail of the
        highlighted image, Space / `a` / `n` / `c`); `x` still toggles cover only; CLI
        `--remove-images` is cover only; comic pages are always sent
- [x] Free-space check before copying: `device::free_space` (`fs4::available_space` of the nearest
      existing folder), `Device::free_space`; `copy_to_device` refuses a book larger than the free
      space less `SPACE_MARGIN` (1 MiB) with `Error::DeviceFull` before writing anything (an unknown
      free space lets the copy try); the send dialog shows the free space after the estimate and warns
      "does not fit" (a warning only: the estimate is approximate), the device panel header shows it,
      CLI `devices` has a free-space column and JSON `free`
- [ ] Known gaps: the Kindle preset accepts no format until MOBI/AZW3 conversion or Send-to-Kindle exists; a processed
      image that is neither smaller nor resized keeps the original
- [ ] Later: MTP (recent Kindles and Android readers), Send-to-Kindle by e-mail, Kobo KEPUB

## 7 Headless CLI and polish

- [x] Argument parsing with `bpaf`; sub-commands `import`, `list [--json]`, `info`, `devices`, `send`
      (text or JSON on stdout, failures on stderr, exit status 1 on partial failure; JSON written
      without an extra crate)
- [x] `fetch-metadata` sub-command (needs the phase 5 providers)
  - [x] Books by ID, `--search TEXT` (as `list`) or `--all`; certain matches only (core
        `Lookup::certain`: `auto_pick` + `combine`), locked fields kept; `--dry-run` (via
        `merge_incoming`), `--write` rewrites the EPUBs
  - [x] A line per book (updated with the changed fields, up to date, unsure with its 3 best
        candidates, not found, failed), a summary, distinct provider warnings once; JSON with an
        `outcome` slug per book; exit status 1 when a book fails
  - [x] Response cache pruned first (core `HttpClient::prune_cache`, shared with the TUI)
- [x] `duplicates [--json]` sub-command: report the groups of the library (no changes), or check a
      folder against the library before importing it (`duplicates --check <path>`)
  - [x] Report: the groups of the duplicates panel (missing content signatures computed first),
        each copy with its files, score and quality reasons, `*` on the copy to keep; JSON with
        stable slugs for confidences and reasons
  - [x] `--check PATH` (repeatable): core `Library::check_import`, a dry run of `import` sharing
        its lookups (same file, ISBN, title + first author per `skip_duplicates`), also matching the
        checked files against each other (`repeated`); covers and signatures not read; unreadable
        files give exit status 1
- [x] Shell completions (`exlibrust completions bash|zsh|fish|elvish`, bpaf dynamic completion of
      commands, options, paths and values)
- [x] Configurable key bindings (`[keys.library]`, `[keys.epub]`, `[keys.comic]`: actions of the main
      screens; dialogs, lists, `Esc` and `Ctrl-c` stay fixed) and colours (`[colours]`: accent, success,
      warning, error, muted, selection); help popups and hints show the keys in use
- [ ] Extend key bindings to dialogs and lists (import, edit form, send dialog, ToC, bookmarks), which
      still use fixed keys
- [x] Mouse on the library screen and its dialogs (`[library] mouse`, on by default)
  - [x] Rendering records what it draws where (`mouse::Hits`: books, headings, list rows, form
        fields, inputs, key hints), so clicks follow the layout drawn; `App` stays pure
  - [x] Click selects a book (double click reads it), a heading sorts (again: reverses), a hint
        presses its key (bottom line and popups), a click places the cursor in the search, import and
        rename inputs and focuses a form field; path completions, candidates (double: apply),
        duplicate groups and copies (double: keep), readers and option lines of the send dialog
        (double: send), images (checkbox toggles), books of an e-reader; a click closes the help
  - [x] Wheel moves through the books, candidates, groups, e-reader books, rename preview, images
- [ ] Known gaps: the comic reader and the reader's lists (ToC, bookmarks, links) do not take clicks;
      no drag (scroll bars, selections); a click uses the layout of the last frame drawn
- [x] User documentation (`docs/CLI.md`: commands, completions, reader keys, device profiles, key
      bindings, colours)

## 8 Release 1.0

- [x] Check cross builds with C/C++ code (`rusqlite` bundled SQLite, UnRAR) under `cargo zigbuild`
  - [x] Linux musl (x86_64, aarch64, i686, armv7, armv6): build, fully static, x86_64 / i686 run
  - [x] Windows moved to the manual GitHub release workflow (`x86_64-pc-windows-msvc`, native,
        with macOS): `unrar_sys`'s build script tests `cfg!(windows)` (the host), so a cross build
        leaves out UnRAR's Windows source and libraries; zig 0.16 also lacks the `synchronization`
        import library Rust's std needs on `windows-gnu`
  - [ ] Report the `unrar_sys` host / target confusion upstream (`CARGO_CFG_TARGET_OS`); the
        workflow's Windows job runs for the first time at the next release
- [x] `.deb` metadata (`[package.metadata.deb]` in `crates/tui`): package `exlibrust`, section
      `text`, no dependencies (static musl binary), recommends `xdg-utils`, suggests a clipboard
      program; README, `docs/CLI.md`, changelog and both licences in `/usr/share/doc/exlibrust`; the
      description mentions the bundled UnRAR source and its licence
- [x] Verify `nix build`: the check phase needs `cacert` (reqwest + rustls loads the system CA
      certificates when the client is built, even for the tests against a local server)
- [ ] Publish `exlibrust-core` on crates.io + docs.rs
  - [x] Ready: `publish = true` (the TUI stays unpublished), own README (its example is a doctest),
        licences symlinked into the crate, docs.rs target, `cargo publish --dry-run` and
        `RUSTDOCFLAGS=-D warnings cargo doc` clean
  - [ ] `cargo publish -p exlibrust-core`, then uncomment the crates.io / docs.rs badges of the README
- [x] Real-world examples and benchmarks
  - [x] Examples: `inspect` (metadata, cover, ToC or pages of files), `catalogue` (open or create a
        library, import, list by series, `--search`), `lookup` (online candidates with scores, the
        certain match)
  - [x] Benchmarks: scan per format, import of 100 books (managed), listing and full-text search in
        1,000 books, opening an EPUB, reading a 25,000-word chapter, searching a 500,000-word book,
        duplicates among 300 books, estimate and send of a scanned comic to a Kobo, ranking 50
        candidates

## 9 GUI (`crates/gui`, Tauri 2)

The GUI is a second front-end over `exlibrust-core`, built like the TUI: the Rust side only turns
UI events into core calls (on the blocking pool, own connections for long jobs) and sends the results
back; the web side only renders. Steps 9.1–9.3 need no front-end decision; 9.4 onwards need the
front-end and EPUB rendering decisions (see open decisions).

### 9.1 Groundwork in core (before any GUI code)

- [x] Optional `serde` feature on `exlibrust-core`: `Serialize` on what the GUI displays (`Book`,
      `BookMetadata`, `FieldSet`, `Candidate` + score reasons, `DuplicateGroup` + `QualityReason`,
      `Device`, `DeviceProfile`, `Progress` / `Position`, bookmarks, ToC entries, `Document`),
      `Deserialize` on what it sends back (`BookQuery`, `BulkEdit`, `SendOptions` / `ImageChoice`,
      edited `BookMetadata`); enums as the stable slugs the CLI JSON already uses (`cfg_attr`
      derives, no new dependency: `serde` was linked already; plain data types get both traits,
      `Candidate` / `Scored` / `Score` only `Serialize` (`&'static str` provider names); enums
      `snake_case` (formats `epub`, `cb7`), quality reasons tagged `reason` like the CLI; `Isbn`
      as its 13 digits, read with `Isbn::parse`; `FieldSet` as a list of names
      (`FieldSet::NAMED`: `isbn` lower case, unlike the CLI's `locked` display names);
      `just test` and coverage run with `--all-features`)
- [x] Move into core the logic the TUI worker holds and the GUI would duplicate
  - [x] Fetch one book: search → certain match → `merge_metadata` → cover only when the book has
        none (TUI `worker::metadata::fetch_one` and `commands::fetch` do the same steps)
        (`matching::BookFetch`: `can_search`, `decide` → `FetchDecision` apply / unsure / not
        found / failed, the cover dropped when the book has one; `Library::apply_match`: merge,
        then the downloaded cover, a bad cover reported in `AppliedMatch` without undoing the
        metadata; each front-end keeps its threading: the CLI is sync, the worker async)
  - [x] Comic spreads: which pages make the next / previous spread, a landscape page shown alone
        (`shown_pages`), right-to-left order; fit, zoom and pan stay in each front-end (the webview
        scales with CSS) (`spread` module: `Spreads` `pages` / `align` / `next` / `previous`,
        `spread_start`, `shown_count` from page sizes, `is_right_to_left`)
  - [x] Duplicate scan: missing signatures first (`update_signatures`), then `find_duplicates`, one
        call reporting the progress of both stages (`Library::scan_duplicates`, `ScanStage` moved
        to core)
- [x] Every long job reports progress through a callback the front-end forwards: import, folder sync,
      signatures and send already do; check fetch on many books and write-back into many EPUBs
      (both are front-end loops over one-book core calls, the library locked one book at a time so
      browsing goes on: the loop reports the progress, no core callback needed)
- [x] TUI and CLI switched to the moved code, behaviour unchanged (existing tests stay green)

### 9.2 Crate skeleton and build

- [x] Resolve the front-end decision (TypeScript with Svelte or vanilla, or Leptos in WASM): it decides
      the web tool chain (node + bundler, or `trunk` + `wasm32-unknown-unknown`) (Svelte 5 +
      TypeScript, Vite; TypeScript 6, the last JavaScript-based one: svelte-check only has
      experimental support for TypeScript 7)
- [x] `crates/gui` (`exlibrust-gui`, binary `exlibrust-gui`, `publish = false`): Rust in `src/`, web
      sources in a folder of the crate; `tauri` + `tauri-build` (and the plugins used) pinned in
      `[workspace.dependencies]` (Tauri 2.13; `ui/` with a first screen showing the `about`
      command's answer; commands declared in `build.rs` and granted one by one in
      `capabilities/default.json`, no core permission; strict CSP, a looser `devCsp` for Vite;
      window icon rendered from `icons/icon.svg`; tests over Tauri's mock runtime)
- [x] `cargo deny check` and `cargo machete` with Tauri's dependency tree: licences (MPL-2.0 crates
      such as `cssparser` / `selectors` may come in through `tauri-utils`), duplicate versions,
      advisories; update `deny.toml` or drop the feature that pulls them in (no feature drops
      them: `cssparser`, `cssparser-macros`, `dtoa-short`, `selectors` only run in tauri-codegen
      at build time, `option-ext` is linked through `dirs`, a required dependency of tauri and
      wry; all five allowed by name in `deny.toml`; duplicate versions are warnings, no
      advisory. npm side: `npm run licences` (permissive for what ships, MPL-2.0 for build
      tools: Vite's `lightningcss`) and `npm audit`)
- [x] Keep `just build` / `just test` / `just lint` working without WebKitGTK (workspace
      `default-members` without the GUI, separate `just gui-*` recipes), or require it in every shell:
      decide (`default-members`; the recipes dropped `--workspace`, which overrides it; `nix
      build` and the release builds leave the GUI out too)
- [x] Flake dev shell: WebKitGTK 4.1, libsoup 3, GTK 3, librsvg, `pkg-config`, the web tool chain;
      `just gui` (dev run with reload) and `just gui-build` (a `.#gui` shell on top of the default
      one, with node, cargo-tauri, libxdo and the GSettings schemas file dialogs need; the `gui*`
      recipes enter it on their own; also `gui-lint`, `gui-test`, `gui-health-check`, `gui-ci`,
      `gui-icons`)
- [x] CI: build, clippy and tests of the GUI crate on Linux (Forgejo Actions + Woodpecker)
      (Woodpecker: `just gui-ci` in `.#gui`; Forgejo Actions: WebKitGTK from apt, node from
      `setup-node`, then the same checks)
- [ ] Known gaps: no formatter or linter for the TypeScript / Svelte sources yet (dprint formats
      the JSON); the GUI is outside the coverage gate (`just coverage-check` runs the default
      members); front-end unit tests: Vitest since 9.4

### 9.3 Rust back-end: state, commands, events

- [x] Startup like the TUI: same `--config` / `--library` options, same configuration and data
      directories, default configuration written on first run, folder sync at start
      (`[library] sync_on_start`), log file next to the TUI's (`exlibrust-gui.log`, `EXLIBRUST_LOG`)
      (the TUI's file logger moved to core: `log_file`, `Config::gui_log_path`; the front-end starts
      the sync when `library_info` says so, with its progress over a channel)
- [x] State: `Library` behind a `Mutex` in Tauri's managed state, catalogue calls on
      `spawn_blocking`; imports, sync, duplicate scans and sends on their own connection (WAL), like the
      TUI worker; one `HttpClient` + `ApiKeys` for the providers (Tauri's tokio runtime runs them)
      (`AppState`, one `Arc`; also the reader session and the last metadata candidates)
- [x] Command errors: `anyhow` turned into a serialisable `{ kind, message }` (full chain logged, short
      message shown) (kinds `not_found`, `invalid`, `online`, `device_full`, `unavailable`,
      `internal`, from the core error in the chain)
- [x] Commands, one module per area (mirroring the TUI `worker/`): library (list, search, sort, book,
      edit, bulk edit, lock, remove, plan / apply renames, write-back), import, reader session, online
      metadata, devices, duplicates (41 commands; reader requests carry the book id and are refused
      for a book that is not open; spreads from core with page sizes read from the image headers;
      links through `resolve_link`)
- [x] Progress and long jobs over Tauri `Channel`s (import, sync, fetch on many, write-back, scans,
      sends); stale answers dropped by generation number (search as you type, comic pages)
      (`Generated { generation, value }`: a request overtaken before it runs is skipped, one
      overtaken while running answers `value: null`; also searches in a book)
- [x] Binary content through a custom URI scheme instead of base64 over IPC: `…/cover/<id>`
      (thumbnail cache), `…/page/<book>/<n>` (comic pages), `…/epub/<book>/<path>` (chapter
      resources), `…/candidate-cover/<n>`; only catalogued books served, entry names only used as
      lookup keys (as everywhere in core) (`exlibrust:`, asynchronous handler; pages and
      resources of the open book only; `epub/<book>` followed by the root-relative href of the
      chapters; every response with a `sandbox` CSP and `nosniff`; `coverUrl`… in `api.ts`)
- [x] Security: capabilities granting only the app's own commands; no `fs` / `shell` plugins;
      `dialog` for file and folder pickers, `opener` for web links (`http`, `https`, `mailto` only, as
      `resolve_link`); strict CSP, no remote content (book content is untrusted) (both plugins
      called from Rust commands only, `pick_import_paths` and `open_url`: no plugin permission and
      no npm package; the scheme added to `img-src`; zbus 5's unmaintained crates, required by the
      opener, ignored by name in `deny.toml` until it moves to zbus 6)
- [x] Tests: commands as plain functions over temporary libraries (fixtures built in code, as in the
      TUI worker tests); IPC wiring with Tauri's mock runtime (plus checks that every command of
      `build.rs` is granted, registered and wrapped in `api.ts`)

### 9.4 Library screen

- [x] Cover grid (virtualised: 10,000 books scroll smoothly; thumbnails from the cache, a placeholder
      for books without), table view with the TUI columns as an alternative; missing files flagged
      (`lib/virtual.ts`: only the rows in view plus a margin are rendered; the cover `<img>` falls
      back to the title on a 404; `coverUrl` carries a version bumped after imports; the view
      choice is kept in `localStorage`)
- [x] Sort (title / author / series / date added, reversible) and search as you type (FTS)
      (debounced, stale listings dropped by generation on both sides; table headings sort too)
- [x] Detail pane: cover, metadata, locked fields, files, synopsis (from `Document::from_synopsis`,
      never raw HTML) (`book_detail`; `DocumentView` renders blocks as text, web links through
      `open_url`, no `{@html}`)
- [x] Selection: click, `Ctrl` / `Shift` click, select all shown; actions act on the selection
      (`lib/selection.ts`, by book id: kept across reloads and searches for the books still
      shown; bulk edits and renumbering follow the order shown)
- [x] Import: file and folder pickers, drag and drop onto the window, in-place option, progress, report
      (imported, duplicates, failures) (drops reach the page through the Rust window event and a
      channel, `watch_drops`: no core event permission)
- [x] Metadata edit form (validation of number, year and ISBN, locks) and bulk edit form (keep / set /
      clear, tags added / removed, series renumbering) (the form logic moved from the TUI to core,
      `library::form`: `MetadataText`, `BulkText`, field errors; checked by core as you type;
      changed fields are locked on save, the number shares the series lock)
- [x] Rename preview (old → new paths, folder for files outside the library), write back into EPUBs,
      remove with confirmation (keep or delete files) (`pick_folder`; write-back and imports report
      progress in their dialogs, file checks in the status line)
- [x] Theme: `[colours]` roles as CSS variables, light / dark from the system; keyboard navigation of
      the grid (whether `[keys.library]` applies to the GUI: decide) (decided: fixed desktop keys,
      `[keys.*]` stays TUI-only: arrows / Home / End / PageUp / PageDown, Shift extends, Space
      toggles, Ctrl+A, F2 edits, Delete removes, Ctrl+F or `/` searches, Ctrl+I imports, Enter
      reserved for the reader; colours converted in Rust, `theme.rs`, ANSI names and indexes to
      `#rrggbb`; CSS variables set through the CSSOM, never `style="…"`, as the CSP has no
      `'unsafe-inline'`)
- [x] Front-end unit tests: Vitest (exact version, licence-checked) on the pure modules of `ui/src/lib`
      (selection, virtual window, keys, generations, forms, formatting, theme, documents), run by
      `just gui-test`

### 9.5 EPUB reader

- [x] Resolve the EPUB rendering decision (book XHTML + CSS in the webview, or `Document` → HTML)
      (decided: core `Document` → HTML, rendered by `DocumentView`; positions, bookmarks, search
      hits and anchors are block indexes, as in the TUI; the book's own CSS is not used)
- [x] Chapters in a sandboxed frame without scripts: `<script>`, event handlers, forms, frames and
      remote URLs removed or blocked by the CSP; resources only from the book, through the URI scheme
      (no frame needed: no book markup reaches the webview, only text and styles from the
      `Document`; links are buttons resolved by `follow_link`; images only through
      `…/epub/<book>/<href>` for root-relative hrefs, others shown as their alternative text)
- [x] Pagination (CSS columns) or scrolling; font size, width and margins from `[reader]`, changed in
      the reader (both, switched in the display panel: pages are CSS columns one screen wide moved by
      a transform, turned by keys, clicks on the page sides and the wheel; changes kept in
      `localStorage`, the configuration is the reset value; relayouts keep the block at the top;
      `page_separator` has no GUI equivalent)
- [x] Reading progress in the library's `Position` (chapter + block), so the TUI and the GUI resume
      at the same place; bookmarks (add, list, remove, jump) (first block in view, saved a second
      after moving and on close; the book fraction worked out in Rust with `reading_fraction`
      from the part of the chapter read; bookmark labels from the block's text)
- [x] Table of contents (with in-chapter anchors), search in the book (core search, matches
      highlighted), links (inside the book through `resolve_link` with back history, web links through
      `opener`) (highlights from core, `Document::match_ranges`: the search's folding of case,
      accents and ligatures, as character ranges; `chapter_matches` command; desktop keys:
      arrows / PageUp / PageDown / Space, Ctrl+PageUp / PageDown chapters, Home / End, Alt+Left
      or Backspace back, Ctrl+F or `/` search, Ctrl+B bookmarks, Ctrl+D adds one, T contents,
      Ctrl + / - / 0 text size, Escape; Enter or a double click opens an EPUB from the library)

### 9.6 Comic/manga reader

- [x] Pages through the URI scheme; formats the webview cannot show re-encoded on the Rust side;
      neighbouring pages prefetched (pages are typed by their bytes, not their entry names;
      formats outside JPEG / PNG / GIF / WebP / BMP become PNG when the `image` crate decodes
      them; AVIF is sent as it is: WebKitGTK shows it when built with libavif, and decoding it
      would need dav1d (C), left out until users ask for it; a page that cannot be shown says
      so; the next and previous spreads stay loaded in the page, hidden, so a turn shows them at
      once; a page whose size cannot be read counts as portrait instead of failing the spread)
- [x] Spreads and manga order from core (9.1); fit page / width / height, zoom (wheel, pinch, keys),
      pan (drag) (`comic_spread`; pages of a spread drawn right to left in manga order, the
      direction switched in the reader as in the TUI; zoom 100–400 % around the centre of the view
      with + / - / 0, Ctrl+wheel, two-finger pinch; pan by dragging and Down / Up, turning at the
      edges; clicks on the left or right third turn by that side; double pages, fit and the strip
      kept in `localStorage`)
- [x] Go to page, thumbnail strip, reading progress saved and restored (Ctrl+G or the toolbar field;
      the strip is virtualised, its thumbnails made by core's `thumbnail_jpeg` and kept in the
      session, `…/page-thumbnail/<book>/<n>`; progress as the TUI's `Position` (offset = first page
      shown), bookmarks labelled "Page N"; Enter or a double click opens a comic from the library;
      keys as the TUI's comic keys: arrows by side, Space / PageDown / PageUp / Backspace, Home /
      End, F, D, R, T, Ctrl+D, Ctrl+B, Escape)

### 9.7 Online metadata

- [x] Fetch for one book: ranked candidates (certain one marked), cover of the highlighted one, score
      reasons, resulting fields (changed and locked ones shown); apply, apply cover, search again
      (the Fetch button or Ctrl+M on one selected book; what was searched shown as in the TUI;
      arrows pick, Enter or a double click applies; "Use cover" only for candidates with a cover
      URL; the candidate cover URL carries the search number so a new search never shows a
      cached image; "Search again" asks the providers again, as the TUI's `r`)
- [x] Fetch for the selection: confirmation, progress, summary (updated, up to date, unsure, failed),
      offer to write the updated EPUBs (several selected books: certain matches only, missing
      covers added; "Write into the files…" opens the write dialog on the updated books)
- [x] Provider failures shown (missing API key, quota used up), offline mode respected (each
      failure listed under the query; core's `Provider::missing_key` names providers left out for
      want of a key (Comic Vine for comics); a Google Books refusal (403 / 429) of a keyless request
      says the shared quota is likely used up and names `google_books_key`, in the TUI too;
      `LibraryInfo.offline` adds a note to both dialogs; without online access the Fetch button
      is disabled)

### 9.8 Devices and duplicates

- [x] Device panel: detected readers and fixed-path profiles (refreshed on demand), free space, books
      on the device (the E-readers button: one tab per reader with its profile, the copies sent
      from this library, each deleted from the reader after a confirmation)
- [x] Send dialog: per-send options, image checklist with thumbnails (all / none / cover only), size
      estimate following the choice, "does not fit" warning, progress (the Send button on one
      selected book; thumbnails are JPEGs made by core's `thumbnail_jpeg`,
      `…/book-image/<book>/<entry name>`, "no preview" for SVG or undecodable images; a
      hand-picked choice is simplified by `ImageChoice::from_kept` before estimating or sending,
      so keeping every image is the same send as "all"; core's `device::fits` decides "does not
      fit" with the margin the copy keeps, and Send is disabled then)
- [x] Duplicates screen: scan with progress, groups with confidence and similarity, copies with quality
      reasons, copy to keep chosen; merge after the dry run (keep / delete files / attach as formats),
      keep both, dismiss (the Duplicates button; each reason with its points from core's
      `QualityReason::points`, the recommended copy first; "Merge…" shows the dry run of the
      chosen action, "Merge" applies it; the groups stay for the next opening, as in the TUI)

### 9.9 Settings, packaging, documentation

- [x] Settings: show the configuration file and open it in the editor, reload after a change (decided:
      no editing in the GUI, so no TOML writer; the Settings button shows the path, "Open in the
      editor" creates the commented file if missing and opens it with the opener plugin, "Reload"
      re-reads it: reader settings, colours, rename pattern and e-reader profiles apply at once,
      the library folder / mode, `[import]` and `[online]` are named as needing a restart; an
      invalid file changes nothing and its error says where)
- [x] Packages: Tauri bundler `.deb` and AppImage on Linux (WebKitGTK is linked dynamically: no static
      musl build), `.msi` and `.dmg` in the manual release workflow; Nix package (`packages.gui`,
      wrapped for GTK) (productName `exlibrust-gui`, so the `.deb` installs beside the TUI's
      `exlibrust`; not added to `just package-all` after all: a Linux GUI package built in the
      Nix shell loads the Nix store's glibc and libraries, so the `.deb` and AppImage are built
      by the manual release workflow on Ubuntu 22.04 (x86_64, aarch64), as the `.dmg` and
      `.msi`; `nix build .#gui` / `nix run .#gui` with cargo-tauri's hook and wrapGAppsHook3)
- [x] Desktop entry, icons, file associations (`.epub`, `.cbz`, `.cbr`, `.cb7` open in the reader)
      (own desktop template: `Exec=exlibrust-gui %F`, Office / Viewer, MIME types; icons from
      `icons/icon.svg` by `just gui-icons`; one instance (tauri-plugin-single-instance): a second
      launch hands its files over; macOS's open event too; a file already in the library (same
      content) opens in the reader, any other one fills the import dialog)
- [x] End-to-end smoke test (WebDriver with `tauri-driver` on Linux): open a library, search, open a
      book (`just gui-e2e`, not in CI: `crates/gui/tests/e2e.rs`, `#[ignore]`d, a small WebDriver
      client over reqwest; it talks to WebKitWebDriver directly, the server `tauri-driver`
      forwards to on Linux (not packaged in nixpkgs), under `xvfb-run` with its own home folder)
- [x] Documentation: `docs/GUI.md`, README, `AGENT.md` project structure
