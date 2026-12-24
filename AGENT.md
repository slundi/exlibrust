# Agent Context: exlibrust

## Project Identity

**exlibrust** is a small, fast e-book and manga library manager (a narrow-scope calibre
alternative) written in Rust: local library, EPUB reader, comic/manga reader (CBZ/CBR/CB7),
metadata matching against online databases, and sending books to e-readers with image optimisation.

- **Primary target**: Linux (x86_64, aarch64); Windows and macOS supported via CI
- **Type**: Cargo workspace — library (`exlibrust-core`) + TUI binary (`exlibrust`), GUI binary (`exlibrust-gui`, Tauri 2 + Svelte: library screen, readers, online metadata, devices, duplicates, settings; `.deb`, AppImage, `.msi`, `.dmg`, Nix `packages.gui`)
- **Crates.io**: `exlibrust-core` is publishable from 1.0 (`publish = true`, own README); `exlibrust-tui`
  is not (workspace `publish = false`), it ships as release binaries, `.deb` and Nix
- **Licence**: MIT OR Apache-2.0 — every new dependency must be compatible (no GPL: e.g. use
  `quantette`/`color_quant`, never `imagequant`)
- **Roadmap**: `docs/Roadmap.md` (phases, open decisions)

---

## Project Structure

```
.
├── crates/
│   ├── core/                # exlibrust-core — all logic, no UI code
│   │   ├── src/
│   │   │   ├── lib.rs       # module declarations + re-exports only
│   │   │   ├── error.rs     # Error enum (thiserror) + Result alias
│   │   │   ├── format.rs    # BookFormat (epub/cbz/cbr/cb7): extension + magic-byte detection
│   │   │   ├── limits.rs    # Limits: entry count / size caps for untrusted archives
│   │   │   ├── archive.rs   # (internal) zip / 7z / RAR read access enforcing Limits
│   │   │   ├── epub.rs      # EpubRecord (rbook): OPF metadata, cover
│   │   │   ├── epub_content.rs # chapters (spine), toc (nav/NCX), read_chapter, search, reading_fraction
│   │   │   ├── epub_write/  # write_epub_metadata: OPF rewrite (opf.rs), raw copy of other entries
│   │   │   ├── document/    # Document model: blocks of styled inlines, images, tables; find(), from_synopsis, to_text;
│   │   │   │                # highlight.rs: match_ranges (search matches as character ranges, for highlighting)
│   │   │   ├── xhtml/       # (internal) tolerant XHTML → Document parser (quick-xml); tests.rs
│   │   │   ├── comic.rs     # ComicRecord: pages (natural order), cover, ComicInfo
│   │   │   ├── comic_info.rs # (internal) ComicInfo.xml parsing, ReadingDirection
│   │   │   ├── sort.rs      # natural_cmp ("page2" < "page10")
│   │   │   ├── spread.rs    # Spreads: double-page pairs, page turns, landscape pages alone (shown_count), is_right_to_left
│   │   │   ├── isbn.rs      # Isbn: ISBN-10/13 parsing, check digits, conversion
│   │   │   ├── link.rs      # resolve_link: chapter + fragment, safe web schemes, or nowhere
│   │   │   ├── log_file.rs  # FileLogger for the front-ends (EXLIBRUST_LOG level), utc_timestamp
│   │   │   ├── metadata.rs  # BookMetadata, Cover, MediaKind
│   │   │   ├── record.rs    # BookRecord trait, AnyRecord, open() / open_with_limits()
│   │   │   ├── matching/    # candidates against a book (pure, except lookup)
│   │   │   │   ├── mod.rs   # MatchTarget (volume from series index / file name / title), search_query
│   │   │   │   ├── normalise.rs # normalise_title (articles), normalise_author, Dice similarity
│   │   │   │   ├── volume.rs # volume_number (v01, Vol. 1, T01, #001), strip_volume
│   │   │   │   ├── score.rs # Score, rank, auto_pick (AUTO_APPLY), agree; score_tests.rs
│   │   │   │   ├── merge.rs # combine: chosen + agreeing candidates in priority order
│   │   │   │   ├── lookup.rs # lookup: providers asked concurrently (JoinSet), ranked, failures kept
│   │   │   │   ├── fetch.rs # BookFetch: certain-match decision (apply / unsure / not found / failed), cover only when missing
│   │   │   │   └── synopsis.rs # plain_synopsis: HTML / markdown synopses → plain text
│   │   │   ├── provider/    # online metadata sources (async, through http::HttpClient)
│   │   │   │   ├── mod.rs   # SearchQuery, Candidate, Search/Comment/CoverProvider traits, ApiKeys
│   │   │   │   ├── dispatch.rs # Provider enum (dispatch macro), all / for_kind (specialists first), missing_key
│   │   │   │   ├── common.rs # JSON decoding, error details, text clean-up, cover download
│   │   │   │   ├── openlibrary.rs, google_books.rs, comic_vine.rs, anilist.rs, mangadex.rs, jikan.rs
│   │   │   │   ├── fixtures/ # provider JSON answers for the parsing tests (text, not binaries)
│   │   │   │   ├── server_tests.rs # requests against http::tests::Server (scripted, local)
│   │   │   │   └── live_tests.rs # real services, #[ignore]d
│   │   │   ├── http/        # shared HTTP client of the providers (reqwest; needs a tokio runtime)
│   │   │   │   ├── mod.rs   # HttpClient (send: cache → rate limit → retries/backoff), HttpOptions, USER_AGENT
│   │   │   │   ├── request.rs # Service (name + interval), HttpRequest (keys hidden in Debug), HttpResponse, Origin
│   │   │   │   ├── limit.rs # per-provider RateLimiter (spacing, hold on 429 / Retry-After)
│   │   │   │   ├── cache.rs # ResponseCache: <provider>/<hash> files, TTL, stale fallback, prune
│   │   │   │   └── tests.rs # client tests against a scripted local HTTP server (std TcpListener)
│   │   │   ├── config/      # Config: TOML file (toml-span), default dirs (etcetera)
│   │   │   │   ├── mod.rs   # sections, template, load / write_default, expand_home, http_cache_path
│   │   │   │   ├── keys.rs  # [keys.<screen>]: KeyChord syntax, KeyBinding with its line:column
│   │   │   │   ├── colours.rs # [colours]: Colour (names, #rrggbb, index), Colours roles
│   │   │   │   ├── online.rs # [online]: timeout, retries, cache_days, offline → HttpOptions
│   │   │   │   └── fields.rs # span-located typed accessors (line:column errors)
│   │   │   ├── device/      # e-readers: profiles, detection, preparation, copy
│   │   │   │   ├── mod.rs   # SendProgress, free_space (fs4), fits (SPACE_MARGIN), copy_to_device (space check, temp file + rename, DeviceFull)
│   │   │   │   ├── profile.rs # DeviceProfile, presets, `[devices]` parsing
│   │   │   │   ├── detect.rs # Device, mount points (mountinfo / Volumes / drives), markers
│   │   │   │   └── optimise/ # Preparation, estimate; epub.rs (image list, strip images, rebuild), comic.rs
│   │   │   │                 # (→ CBZ), image.rs (grey, resize, JPEG/PNG, 16-level dithering),
│   │   │   │                 # choice.rs (ImageChoice: all / cover only / hand-picked, BookImage)
│   │   │   └── library/     # Library: SQLite catalogue (rusqlite), import, search, edits
│   │   │       ├── mod.rs   # Library (create/open/books/book/remove), Book, BookQuery, modes
│   │   │       ├── schema.rs # migrations (PRAGMA user_version), NATSORT collation, FTS5
│   │   │       ├── signature.rs # content signatures: text MinHash + LSH, comic page dHash, update_signatures
│   │   │       ├── store.rs # row ↔ Book mapping, metadata writes, FTS sync
│   │   │       ├── import.rs # scan (walkdir) → parallel extract (rayon) → save, duplicates
│   │   │       ├── import_check.rs # check_import: dry run of an import (new, in the library, repeated)
│   │   │       ├── edit.rs  # set_metadata / merge_metadata / apply_match (+ cover) / set_locked (FieldSet locks)
│   │   │       ├── form.rs  # edit form text: MetadataText / BulkText → metadata / BulkEdit, FieldError (TUI + GUI)
│   │   │       ├── bulk.rs  # bulk_edit: BulkEdit (Edit keep/set/clear, tags, renumbering) on many books
│   │   │       ├── duplicates/ # find_duplicates (hash / ISBN / metadata keys, union-find), dismissed pairs,
│   │   │       │             # existing_copies; quality.rs (Quality, reasons), merge.rs (plan_merge / merge_books),
│   │   │       │             # scan.rs (scan_duplicates: signatures, then groups; ScanStage)
│   │   │       ├── files.rs # renames on metadata edits, undo, pruning, check_files, relocate_missing
│   │   │       ├── pattern.rs # rename Pattern (`<field>`, `[…]` optional groups, `/`), Placeholder
│   │   │       ├── rename.rs # plan_renames (dry run) / rename_files, numbered suffixes, set_pattern
│   │   │       ├── layout.rs # sanitising of file and folder names (Windows / FAT safe)
│   │   │       ├── fields.rs # FieldSet bit set, field names (NAMED)
│   │   │       ├── reading.rs # reading progress (Position, Progress) and bookmarks
│   │   │       ├── devices.rs # send_to_device, estimate_send, device_copies (migration 3)
│   │   │       ├── write_back.rs # write_metadata_to_file (EPUB OPF, new size + hash)
│   │   │       ├── text.rs  # FTS query building, title/author normalisation
│   │   │       └── thumbnail.rs # cover thumbnails (image crate, JPEG), Library::set_cover, thumbnail_jpeg
│   │   ├── tests/           # Integration tests (public API only); tests/common builds fixtures
│   │   ├── benches/         # Criterion: scan, import, 1,000-book listing/search, chapter, duplicates, send, ranking
│   │   ├── examples/        # inspect (a file), catalogue (import + search), lookup (online metadata)
│   │   └── README.md        # crates.io page (LICENSE-* are symlinks to the root ones)
│   ├── gui/                 # exlibrust-gui — binary `exlibrust-gui` (Tauri 2), not in default-members (WebKitGTK)
│   │   ├── build.rs         # tauri-build: app commands declared (AppManifest), so capabilities grant them by name
│   │   ├── tauri.conf.json  # window, CSP (+ devCsp for Vite), devUrl / frontendDist, bundle (deb, appimage,
│   │   │                    # msi, dmg; productName exlibrust-gui), file associations (epub, cbz, cbr, cb7)
│   │   ├── capabilities/    # default.json: the main window may call `allow-<command>` only
│   │   ├── icons/           # icon.svg (source); icon.png (window), 32x32 / 128x128(@2x).png, icon.icns / .ico
│   │   │                    # (packages), all rendered by `just gui-icons`
│   │   ├── packaging/       # exlibrust-gui.desktop: desktop entry template (Exec … %F, MimeType) of the deb / AppImage
│   │   ├── tests/e2e.rs     # #[ignore]d WebDriver smoke test (WebKitWebDriver, reqwest): library, search, reader
│   │   ├── src/
│   │   │   ├── main.rs      # startup (config, log, AppState, files of the launch), single instance (hand_over),
│   │   │   │                # app(builder): plugins, scheme, commands; macOS Opened event; IPC tests
│   │   │   ├── cli.rs       # bpaf: --config, --library (as the TUI), then book FILEs (launch_parser)
│   │   │   ├── state.rs     # AppState (library mutex, own connections, online, reader session, candidates,
│   │   │   │                # Live settings (reader, colours, profiles) behind a RwLock, ConfigSource, Opening),
│   │   │   │                # Generations / Generated (stale answers), blocking, reporter (Channel progress)
│   │   │   ├── error.rs     # CommandError { kind, message }: anyhow chain logged, kind from the core error
│   │   │   ├── protocol.rs  # `exlibrust:` URI scheme: cover, page (+ thumbnail), epub resource, candidate cover, book image thumbnail
│   │   │   ├── pages.rs     # comic pages: typed by their bytes, PNG when no webview shows them, thumbnails
│   │   │   ├── theme.rs     # [colours] roles → CSS colours (ANSI names / indexes → #rrggbb)
│   │   │   ├── commands/    # #[tauri::command]s per area (as the TUI worker/), each over plain testable
│   │   │   │                # functions: mod.rs (about), library, edit (detail pane, edit / bulk forms,
│   │   │   │                # remove), import (+ pickers, drops), reader (+ open_url), metadata, devices,
│   │   │   │                # duplicates, settings (load_config, file, open in the editor, reload), files
│   │   │   │                # (files given to the app: queued until the front-end watches, file_book)
│   │   │   └── test_support.rs # temporary library with an EPUB and a CBZ built in code, offline client
│   │   └── ui/              # Svelte 5 + TypeScript front-end (Vite), npm lockfile
│   │       ├── src/
│   │       │   ├── main.ts, App.svelte (theme on :root, library screen, reader over it), app.css (light / dark)
│   │       │   ├── lib/     # pure TS, Vitest tests in *.test.ts: api.ts (typed invoke wrappers, channels,
│   │       │   │            # scheme URLs), selection, virtual (grid window), keys (desktop keys), latest
│   │       │   │            # (generations, debounce), forms, format, theme, document, style (CSSOM vars),
│   │       │   │            # reader (settings, turns, history, labels), pages (geometry), highlight,
│   │       │   │            # comic (settings, spread size, prefetch, zoom), fetch (score reasons, result
│   │       │   │            # fields, notes, summaries), devices (image choice, estimate, send progress),
│   │       │   │            # duplicates (reasons, confidence, merge facts), opening (files given: read
│   │       │   │            # or import, reload message)
│   │       │   ├── common/  # Cover (placeholder on 404), Modal (<dialog>), DocumentView (Document as text)
│   │       │   ├── library/ # Library (toolbar, keys, drops, status), CoverGrid, BookTable, DetailPane,
│   │       │   │            # ImportDialog, EditForm, BulkForm, RenameDialog, WriteDialog, RemoveDialog,
│   │       │   │            # FetchDialog (candidates of one book), FetchManyDialog (certain matches, summary),
│   │       │   │            # SendDialog (+ image checklist), DevicePanel, DuplicatesDialog, SettingsDialog
│   │       │   └── reader/  # Reader (EPUB: toolbar, keys, links + back, progress), ChapterView (pages /
│   │       │                # scrolling, measuring), Contents, Search, Bookmarks and Display panels;
│   │       │                # ComicReader (spreads, fit, zoom, pan, go to page), PageStrip (thumbnails)
│   │       └── scripts/check-licences.js # npm licences: permissive, MPL-2.0 for build tools only
│   └── tui/                 # exlibrust-tui — binary `exlibrust` (ratatui)
│       └── src/
│           ├── main.rs      # entry point: arguments, config, log, headless command or UI event loop
│           ├── cli.rs       # bpaf parser: global options, sub-commands, shell completions
│           ├── commands/    # headless sub-commands: import, list, info, devices, send, duplicates, fetch-metadata
│           │   ├── mod.rs   # run, Output (stdout / stderr / progress), Status (exit code)
│           │   ├── output.rs # text tables and JSON of books, devices, import reports
│           │   ├── duplicates.rs # duplicate groups report, --check (import dry run), text and JSON
│           │   ├── fetch.rs  # fetch-metadata: certain matches applied (--dry-run, --write), unsure listed, missing covers added; fetch_tests.rs, fetch_cover_tests.rs
│           │   ├── json.rs  # minimal JSON writer (no serde)
│           │   └── tests.rs # commands on temporary libraries and e-readers
│           ├── keymap/      # configurable keys (Elm-friendly: App and readers look actions up)
│           │   ├── mod.rs   # Bindings (overrides, conflicts), Keymap, KeyEvent → chord, labels
│           │   ├── actions.rs # LibraryAction, EpubAction, ComicAction with default keys
│           │   └── help.rs  # help popup entries and status-line hints from the keys in use
│           ├── theme.rs     # [colours] → Theme (global, set once), Themed span roles
│           ├── worker/      # Request/Response/Message; Worker runs requests on tokio's blocking pool
│           │   ├── mod.rs   # dispatch, library requests, import, cover resizing
│           │   ├── bulk.rs  # rename plans (with files outside the library), metadata written into many EPUBs
│           │   ├── messages.rs # Message, Request, Response and their payloads
│           │   ├── devices.rs # detection, estimate, send (own connection), device books
│           │   ├── metadata.rs # online metadata (async tasks): candidates, covers, fetch on many, cache prune
│           │   ├── duplicates.rs # duplicate scan (own connection, signatures first), merge, dismiss
│           │   ├── session.rs # open book (EPUB/comic record): chapters, images, search, pages, progress
│           │   ├── pages.rs # comic page cache, spreads, fit / zoom / pan composition
│           │   └── *tests.rs # worker and reader-session tests (fixtures built in code)
│           ├── reader/      # readers, pure state like App: keys and answers → requests
│           │   ├── mod.rs   # Reader (Epub/Comic), overlays, bookmarks list, Outcome
│           │   ├── epub.rs, epub_keys.rs # EPUB page turns + line scrolling, ToC, search, bookmarks, width
│           │   ├── comic.rs # page turns (manga order), spreads, fit, zoom, pan, thumbnails
│           │   ├── layout.rs # Document → rows → pages (images unsplit, headings kept with text), link cells
│           │   ├── links.rs # link clicks, links on screen (f), popup: follow / open / copy, back
│           │   ├── wrap.rs  # word wrap of styled inlines (with link cells), preformatted text, tables
│           │   ├── view.rs  # reader rendering and popups
│           │   └── tests/   # reader state and TestBackend rendering tests
│           ├── desktop.rs   # open URLs (xdg-open…), clipboard programs + OSC 52, mouse reporting
│           ├── input.rs     # single-line text input (readline keys, horizontal scroll, click to place the cursor)
│           ├── completion.rs # path Tab completion for the import dialog (and a clicked candidate)
│           ├── bulk_form.rs # bulk edit form: shared values pre-filled, keep / set / clear (Ctrl-d), renumbering
│           ├── form.rs      # metadata edit form (validation, locks)
│           ├── fields.rs    # field rows of both forms: layout, click targets, focus + cursor on click
│           ├── mouse.rs     # Hits (targets recorded while rendering), Target, Click, double clicks, hint buttons
│           └── app/         # App state (Elm architecture), pure: no I/O, no library access
│               ├── mod.rs   # state, on_message/on_response, selection, request queue
│               ├── keys.rs  # key handling per mode (browse, search, import, edit, confirm)
│               ├── view.rs  # rendering: table (+ click targets of headings and rows), status and help lines
│               ├── detail_view.rs # detail pane: cover, metadata, files, synopsis
│               ├── mouse.rs # clicks (by target and mode, double clicks) and the wheel; tests in mouse_tests.rs
│               ├── popup.rs # import dialog, remove confirmation, key help
│               ├── bulk.rs  # marks (Space, *), bulk form opening, write into many files (w)
│               ├── rename.rs # rename preview (R): moves, folder for referenced files, rendering
│               ├── devices.rs # send dialog (p) and device panel (P): state, keys, answers (free space)
│               ├── devices_view.rs # send dialog and device panel rendering (estimate, free space, copies)
│               ├── duplicates.rs # duplicates panel (D): scan state, copy to keep, merge / keep both / dismiss
│               ├── duplicates_view.rs # panel rendering: groups, copies with quality reasons, merge confirmation
│               ├── fetch.rs # fetch metadata (f): candidate picker state, keys, answers; fetch on marked books
│               ├── fetch_view.rs # picker rendering: candidates, cover, score reasons, changed fields
│               ├── send_images.rs # image checklist of the send dialog (i): sizes, thumbnail, all / none / cover
│               ├── synopsis.rs # detail pane synopsis: HTML or plain text → styled, trimmed lines
│               └── *_tests.rs # update and TestBackend rendering tests (+ reader open/close)
├── docs/                    # Roadmap.md, CLI.md, GUI.md, Nix.md
├── .cargo/config.toml       # Cargo aliases
├── .forgejo/                # Issue/PR templates for Codeberg
├── .github/workflows/       # Forgejo Actions: CI (rust.yaml), audit; manual macOS + Windows release, GUI packages (release.yaml)
├── .woodpecker.yml          # Woodpecker CI (mirrors Forgejo Actions CI jobs)
├── Cargo.toml               # Workspace: members, [workspace.dependencies], lints, profiles
├── deny.toml                # cargo-deny: licence, advisory, and ban rules
├── cliff.toml               # git-cliff: changelog generation from conventional commits
├── bacon.toml               # bacon: background check/clippy/test jobs
├── justfile                 # Task runner — always use `just <recipe>` over raw cargo
├── release.just             # Release recipes imported by the justfile (same file in every project)
├── flake.nix                # Nix devShell (all tools) + packages.default (nix build/run)
└── shell.nix                # Thin shim delegating to flake.nix (for nix-shell users)
```

### Architecture rules

- **All logic lives in `exlibrust-core`.** Front-ends (TUI, GUI) only translate user
  input into core calls and render results. If the GUI would need to duplicate it, it belongs in core.
- Core never prints, never touches the terminal, and logs through the `log` facade only.
- Format readers implement `BookRecord`; online sources implement `SearchProvider` (+ optionally
  `CommentProvider` / `CoverProvider`). The provider traits use native `async fn` in traits and are
  not object-safe: built-in providers are dispatched with an enum, not `Box<dyn …>`.
- Merge metadata with `BookMetadata::fill_missing_from`, highest-priority source first.
- Public data types derive `Serialize` / `Deserialize` behind core's `serde` feature
  (`#[cfg_attr(feature = "serde", derive(…))]`, enums `snake_case`), for the GUI's IPC; a new
  public data type does too. `serde` itself is always linked: the feature adds no dependency.
- Files are untrusted input: bound archive entry counts/sizes, never use archive entry names as
  filesystem paths. All archive access goes through `archive::Archive`, which enforces `Limits`.
- Test fixtures are generated in code (`crates/core/tests/common`), never committed as binaries.
  CBR fixtures are hand-built RAR 4 "stored" archives (no RAR encoder exists in Rust).
- TUI follows the Elm architecture: `App::on_message` mutates state and queues `Request`s
  (`App::take_requests`), `App::view` renders. `App` never touches the library or the disk: the
  `Worker` owns the `Library`, runs requests on tokio's blocking pool and answers with `Response`s
  through the same channel as terminal events, so the UI loop never blocks. Imports use their own
  connection (SQLite WAL) so browsing continues meanwhile. The reader keeps the open book in a
  worker session; its answers carry the book id (and a generation for comic pages) so stale ones
  are dropped.
- GUI (Tauri 2): a new `#[tauri::command]` is added to `generate_handler!` in `main.rs`, declared
  in `build.rs` (`AppManifest::commands`) and granted in `capabilities/default.json`
  (`allow-<command>`, `_` written `-`), with a typed wrapper in `ui/src/lib/api.ts` (tests check
  all four). Commands are thin: they clone `AppState` into a blocking task and call a plain
  function the tests call directly; long jobs report over a `Channel`, binary content goes through
  the `exlibrust:` scheme, never base64 over IPC. No core or plugin permission is granted without
  need: books are untrusted content (the dialog and opener plugins are called from Rust only). npm packages are pinned exactly
  (`--save-exact`) and checked by `npm run licences`; ask before adding one, as for crates.
- GUI front-end: logic in pure modules of `ui/src/lib` with Vitest tests, components only wire
  them; no `style="…"` or `style:` (the production CSP has no `'unsafe-inline'`): dynamic values
  are CSS variables set by `{@attach properties(…)}` (`lib/style.ts`); book text is rendered from
  core `Document`s, never with `{@html}`.
- Mouse: `App::view` records what it draws where in `App::hits` (`mouse::Hits`); a click looks
  its target up there and is handled per mode, like a key. A new clickable thing is drawn and
  recorded in the same place (`hits.rows`, `hits.hints`, `hits.add`), never located by
  recomputing the layout elsewhere.

---

## Available Commands

Always use `just` recipes rather than raw `cargo` commands.

### Daily development

| Command           | Description                                                |
| ----------------- | ---------------------------------------------------------- |
| `just build`      | Debug build                                                |
| `just run [ARGS]` | Run the binary                                             |
| `just test`       | Run tests with cargo-nextest                               |
| `just lint`       | `cargo clippy --all-targets --all-features -- -D warnings` |
| `just fmt`        | `cargo fmt --all`                                          |
| `just watch`      | Rebuild on file changes                                    |

### GUI

The GUI (`crates/gui`) is a workspace member outside `default-members`: the recipes above never
build it, so they need no WebKitGTK. The `gui*` recipes enter `nix develop .#gui` (WebKitGTK,
node, cargo-tauri) on their own.

| Command                 | Description                                                   |
| ----------------------- | ------------------------------------------------------------- |
| `just gui`              | `cargo tauri dev`: Vite dev server + debug build, live reload |
| `just gui-build`        | Release binary with the front-end embedded (no packages)      |
| `just gui-lint`         | Clippy on `exlibrust-gui` + `svelte-check`                    |
| `just gui-test`         | GUI tests (mock runtime), front-end Vitest + build            |
| `just gui-health-check` | npm licences (`scripts/check-licences.js`) + `npm audit`      |
| `just gui-ci`           | All of the above checks (what CI runs)                        |
| `just gui-icons`        | Render the window and package icons from `icons/icon.svg`     |
| `just gui-e2e`          | WebDriver smoke test under `xvfb-run` (not in CI)             |

### Quality

| Command               | Description                                                    |
| --------------------- | -------------------------------------------------------------- |
| `just ci`             | Quick pipeline: fmt + lint + test                              |
| `just ci-all`         | Full pipeline: fmt + lint + test + health-check + scan-secrets |
| `just ci-local`       | Full pipeline via `nix develop` (no prior shell entry needed)  |
| `just health-check`   | `cargo deny check` + `cargo machete`                           |
| `just outdated`       | List direct dependencies with newer releases (never fails)     |
| `just coverage-check` | Run llvm-cov and fail if line coverage < 85%                   |
| `just scan-secrets`   | gitleaks secret scan                                           |

### Release

Recipes that cross-compile enter the release shell (`nix develop .#release`) on their own.

| Command                           | Description                                                    |
| --------------------------------- | -------------------------------------------------------------- |
| `just changelog`                  | Regenerate `CHANGELOG.md` from conventional commits            |
| `just changelog-unreleased`       | Preview unreleased entries                                     |
| `just build-release`              | Native release binary                                          |
| `just build-release-cross TARGET` | Cross-compile via `cargo zigbuild`                             |
| `just package-all v1.2.3`         | Build all release targets + .debs into `dist/` with SHA256SUMS |
| `just release v1.2.3`             | Build, tag, publish to Codeberg + GitHub                       |
| `just tag v1.2.3`                 | Tag HEAD and push to every release remote (no build)           |

---

## Technical Standards

### Language and edition

- Rust edition **2024** (requires ≥ 1.85)
- Stable toolchain only — no nightly features

### Safety

- **No `unsafe` code** without explicit written justification in a comment
- **No `unwrap()` or `expect()`** in library code — propagate errors with `?`
- `unwrap()` is acceptable only in tests and in `main()` for unrecoverable setup errors

### Error handling

- **`thiserror`** in `exlibrust-core`: one typed `Error` enum (`#[non_exhaustive]`) in `error.rs`
- **`anyhow`** in front-ends (`exlibrust-tui`, `exlibrust-gui`) only
- Always use `?` to propagate; never silently discard errors with `let _ =`

### Dependencies

- Versions live in the root `[workspace.dependencies]`; members use `<crate>.workspace = true`
- Planned crates are already pinned there (see comments) — enable them in the member that needs them
- Check licence compatibility against `deny.toml` before adding; update `[licenses] allow` if needed
- Prefer crates with: recent activity, `no_std` support where relevant, minimal transitive deps
- **Ask before adding** any new dependency — prefer solving with `std` first

### Performance

- Avoid unnecessary allocations in hot paths
- Prefer iterators over index loops
- Profile before optimising — do not guess

---

## Code Organisation

### File size

- If a file exceeds **~500 lines**, split it:
  - Move related functions into a new `mod` (e.g. `src/parser.rs` or `src/parser/mod.rs`)
  - If tests make up > 70% of the file, move them to `tests/<module>_test.rs`

### Module structure

```
src/
├── lib.rs           # module declarations + re-exports only; no logic here
├── config.rs        # configuration types and parsing
├── error.rs         # custom error types (thiserror)
└── <feature>/
    ├── mod.rs       # public API for the feature
    └── ...
```

### Tests

- **Unit tests**: `#[cfg(test)]` module at the bottom of the file they test
- **Integration tests**: `tests/<name>.rs` — test the public API only, no `use crate::internal`
- **Benchmarks**: `benches/bench.rs` using criterion
- Every public function should have at least one unit test
- Test names: `test_<what>_<expected_outcome>` (e.g. `test_parse_empty_input_returns_error`)

### Documentation

- Every public item (`pub fn`, `pub struct`, etc.) must have a `///` doc comment
- Include an `# Examples` section for non-trivial public functions
- At the top of each file, add a one-line `//!` module doc describing its purpose

---

## Development Workflow

After every change:

1. **Write or update tests** for any new or modified behaviour
2. **Format and lint**: `just fmt && just lint` — fix all warnings before proceeding
3. **Run tests**: `just test`
4. **Full pipeline** (before opening a MR): `just ci-all`
5. **Suggest a commit message** following [Conventional Commits](https://www.conventionalcommits.org/):
   - `feat(scope): add X` — new feature
   - `fix(scope): correct Y` — bug fix
   - `refactor(scope): simplify Z` — no behaviour change
   - `test(scope): add tests for W` — tests only
   - `docs(scope): update readme` — documentation only
   - `chore(scope): bump deps` — maintenance
6. **Update `docs/Roadmap.md`**: mark completed items with `[x]`

---

## Do Not

- **Do not** add dependencies without being asked
- **Do not** use `unsafe`
- **Do not** commit directly — suggest commit messages; the human commits
- **Do not** modify CI configuration (`.woodpecker.yml`, `.github/workflows/`) unless explicitly asked
- **Do not** modify `flake.nix` or `Cargo.toml` profiles without being asked
- **Do not** create files outside the established structure without asking
- **Do not** remove or alter existing tests — add new ones instead
- **Do not** use `eprintln!` or `println!` for logging in library code — use the `log` crate facade
- **Do not** leave `TODO` or `FIXME` comments in committed code — resolve them or open an issue

---

## CI and Release

### CI (runs on every push and pull request)

- **Woodpecker** (`.woodpecker.yml`): lint → test → security → coverage
- **Forgejo Actions** (`.github/workflows/rust.yaml`): mirrors the same jobs

Both call `just` recipes, so local and CI behaviour are identical.

### Release process

```sh
just changelog            # update CHANGELOG.md
git add CHANGELOG.md
git commit -m "chore(release): prepare for vX.Y.Z"
just release vX.Y.Z       # build, tag, publish (Codeberg, GitHub)
```

`just release` cross-compiles Linux (static musl) locally with `cargo zigbuild`. macOS and
Windows (MSVC) binaries are added afterwards by running the manual `Release (macOS, Windows, GUI)`
workflow (`.github/workflows/release.yaml`) on the GitHub mirror: Windows cannot be
cross-built with CBR (`unrar_sys`'s build script tests the host OS, not the target). The same
workflow builds the GUI's packages: `.dmg`, `.msi`, and the `.deb` and AppImage on Ubuntu 22.04
(WebKitGTK is linked dynamically: a Linux GUI package built in the Nix shell would load the Nix
store's glibc and libraries).

---

## Knowledge Base

- **Roadmap and open decisions**: `docs/Roadmap.md`
- **EPUB**: https://www.w3.org/TR/epub-33/ — OPF metadata, `nav.xhtml`; EPUB 2 NCX still common
- **ComicInfo.xml**: https://anansi-project.github.io/docs/comicinfo/intro
- **Metadata APIs** (respect rate limits, send the `exlibrust/<version>` user agent):
  - OpenLibrary https://openlibrary.org/developers/api (no key)
  - Google Books https://developers.google.com/books (key optional)
  - Comic Vine https://comicvine.gamespot.com/api/ (key required)
  - AniList https://docs.anilist.co (GraphQL, no key)
  - MangaDex https://api.mangadex.org/docs/ (no key)
  - Jikan https://docs.api.jikan.moe (unofficial MyAnimeList, no key)
- **Licensing traps**: `imagequant` is GPL-3.0 (do not use); the `unrar` crate bundles UnRAR
  source under the non-free unRAR licence (keep it behind the `cbr` feature)
