//! User configuration (`config.toml`) and default locations.
//!
//! Read with `toml-span` so errors point at `line:column`. The file is never
//! rewritten by the program: [`Config::write_default`] only creates a
//! commented template when none exists.

use std::{
    fs,
    path::{Path, PathBuf},
};

use etcetera::{AppStrategy, AppStrategyArgs, app_strategy::choose_app_strategy};
use toml_span::value::ValueInner;

#[cfg(test)]
use crate::Limits;
use crate::{
    ApiKeys, DeviceProfile, Error, HttpOptions, ImportOptions, LibraryMode, Pattern, Result,
    device::parse_devices,
};

mod colours;
mod fields;
mod keys;
mod online;

pub use self::{
    colours::{Colour, Colours},
    keys::{Key, KeyBinding, KeyChord},
};
pub(crate) use fields::Reader;
use fields::position;

/// Commented default configuration, written by [`Config::write_default`].
pub const TEMPLATE: &str = r##"# exlibrust configuration. Every key is optional; defaults are shown.

[library]
# Folder holding the catalogue (and the books in managed mode).
# Default: the platform data folder, e.g. ~/.local/share/exlibrust/library
# path = "~/Books"
# Used only when the library is created:
#   "managed"    copy imported books into the library folder (originals untouched)
#   "referenced" index books where they are
# mode = "managed"
# In a referenced library, look for changes in the library folder at start:
# import the new books (files already known are not read again), flag the
# removed ones and re-link the moved ones. Hidden files and folders are skipped.
# sync_on_start = true
# How book files are named, relative to the library folder (the extension is
# added). Placeholders: <author> (first author), <title>, <saga> (series),
# <number> (position in the series), <year>, <language>, <publisher>,
# <isbn> (ISBN-10 when there is one, else ISBN-13), <ean> (13 digits).
# "/" starts a folder; […] is left out when a placeholder inside is empty;
# "\" makes the next character literal. Copies are renamed when their metadata
# changes; changing the pattern does not move existing copies.
# pattern = "<author>/[<saga>/][<number> - ]<title>[ (<year>)]"
# Mouse on the library screen and in its dialogs: a click selects a book or a
# row, focuses a field or presses a key shown in the hints, a double click
# opens (reads, applies), the wheel scrolls. Hold Shift to select text with the
# mouse meanwhile. The EPUB reader has its own setting ([reader] mouse).
# mouse = true

[import]
# Also skip books with the same ISBN, or the same title and first author.
# Identical files are always skipped.
# skip_duplicates = true
# Height of cover thumbnails, in pixels.
# thumbnail_height = 400

[limits]
# Protection against hostile archives (zip bombs).
# max_entries = 10000
# max_entry_size = 268435456      # 256 MiB per page / image
# max_metadata_size = 1048576     # 1 MiB per ComicInfo.xml

[reader]
# EPUB text column: maximum width and side margins, in terminal cells.
# max_width = 80
# margin = 2
# A line where each page ends, seen when scrolling line by line (j k ↑ ↓).
# page_separator = false
# Mouse in the EPUB reader: a click on a link offers to open or copy it, the
# wheel scrolls. Hold Shift to select text with the mouse meanwhile.
# mouse = true

[online]
# Metadata downloads: seconds before a request is given up, further attempts
# after a rate limit or a server error, and days an answer is reused from the
# cache (e.g. ~/.cache/exlibrust/http) before the provider is asked again.
# timeout = 30
# retries = 3
# cache_days = 30
# Never go online: answers come from the cache only, however old.
# offline = false
# API keys. Google Books works without one, but its keyless quota is shared by
# everyone and often used up. Comic Vine is only asked with a key (free account
# at comicvine.gamespot.com/api).
# google_books_key = ""
# comic_vine_key = ""

# E-reader profiles, one table per device. Presets (detected automatically when
# mounted over USB): kobo, kindle, pocketbook, boox, generic. A table named like a
# preset changes it; other names start from `preset` (default "generic").
# [devices.kobo]
# width = 1264                 # screen in pixels (portrait)
# height = 1680
# colour = false               # greyscale images when false
# formats = ["epub", "cbz", "cbr"]
# folder = "Books"             # relative to the device root
# image_format = "jpeg"        # comic pages: "jpeg" or "png"
# jpeg_quality = 80
# grey_levels = 16             # PNG on greyscale screens (0: keep all)
# [devices.tablet]
# preset = "boox"
# path = "/run/media/me/BOOX" # readers without marker folders need a path
# markers = []                 # folders identifying the device when mounted

[colours]
# A name (black, red, green, yellow, blue, magenta, cyan, gray, dark-gray,
# light-red… white, default), "#rrggbb" or an index from 0 to 255.
# accent = "cyan"              # titles, keys, headings
# success = "green"
# warning = "yellow"
# error = "red"
# muted = "dark-gray"          # secondary text (dimmed by default)
# selection = "blue"           # selected row background (reversed by default)

# Key bindings, one table per screen (library, epub, comic): `action = "key"`
# or `action = ["key", …]`, replacing the action's default keys. Keys: "j",
# "G", "Space", "Enter", "PageDown", "F5", "ctrl-d", "alt-x"… Actions are
# listed in the documentation (docs/CLI.md).
# [keys.library]
# down = ["j", "Down", "ctrl-n"]
# [keys.epub]
# next_page = ["Space", "PageDown", "l"]
"##;

/// Parsed configuration with defaults applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Library folder.
    pub library_path: PathBuf,
    /// Mode used when creating the library.
    pub library_mode: LibraryMode,
    /// At start, a referenced library imports the new books of its folder
    /// and flags the removed ones (`[library] sync_on_start`).
    pub library_sync: bool,
    /// How book files are named (`[library] pattern`).
    pub library_pattern: Pattern,
    /// Mouse on the library screen and its dialogs (`[library] mouse`).
    pub library_mouse: bool,
    /// Import settings (includes the [`Limits`](crate::Limits)).
    pub import: ImportOptions,
    /// Reader settings.
    pub reader: ReaderOptions,
    /// Network settings of the metadata providers (`[online]`).
    pub online: HttpOptions,
    /// API keys of the metadata providers (`[online]`); `Debug` hides them.
    pub api_keys: ApiKeys,
    /// E-reader profiles (`[devices.<name>]`), presets not included.
    pub devices: Vec<DeviceProfile>,
    /// Interface colours (`[colours]`).
    pub colours: Colours,
    /// Key bindings (`[keys.<context>]`) in file order; the front-end checks
    /// the context and action names.
    pub keys: Vec<KeyBinding>,
}

impl Config {
    /// Defaults: library in the platform data folder, managed mode.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the home folder cannot be determined.
    pub fn new() -> Result<Self> {
        Ok(Self {
            library_path: strategy()?.data_dir().join("library"),
            library_mode: LibraryMode::default(),
            library_sync: true,
            library_pattern: Pattern::default(),
            library_mouse: true,
            import: ImportOptions::default(),
            reader: ReaderOptions::default(),
            online: HttpOptions::default(),
            api_keys: ApiKeys::default(),
            devices: Vec::new(),
            colours: Colours::default(),
            keys: Vec::new(),
        })
    }

    /// Default location of the configuration file
    /// (e.g. `~/.config/exlibrust/config.toml`).
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the home folder cannot be determined.
    pub fn default_path() -> Result<PathBuf> {
        Ok(strategy()?.config_dir().join("config.toml"))
    }

    /// Default location of the log file written by the front-ends: the state
    /// folder where the platform has one (e.g. `~/.local/state/exlibrust/`),
    /// the cache folder otherwise.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the home folder cannot be determined.
    pub fn log_path() -> Result<PathBuf> {
        Ok(state_dir()?.join("exlibrust.log"))
    }

    /// Default location of the GUI's log file, next to the TUI's
    /// ([`Config::log_path`]): `exlibrust-gui.log`.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the home folder cannot be determined.
    pub fn gui_log_path() -> Result<PathBuf> {
        Ok(state_dir()?.join("exlibrust-gui.log"))
    }

    /// Default folder of the metadata providers' answers
    /// ([`ResponseCache`](crate::http::ResponseCache)), e.g.
    /// `~/.cache/exlibrust/http`.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when the home folder cannot be determined.
    pub fn http_cache_path() -> Result<PathBuf> {
        Ok(strategy()?.cache_dir().join("http"))
    }

    /// Loads `path`, or returns the defaults when the file does not exist.
    ///
    /// # Errors
    ///
    /// I/O errors other than "not found", [`Error::Config`] for invalid
    /// content (message prefixed with `path:line:column`).
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(content) => Self::parse(&content).map_err(|error| match error {
                Error::Config(message) => Error::Config(format!("{}:{message}", path.display())),
                other => other,
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::new(),
            Err(error) => Err(error.into()),
        }
    }

    /// Writes [`TEMPLATE`] to `path` unless a file already exists there.
    /// Returns whether a file was written.
    ///
    /// # Errors
    ///
    /// I/O errors.
    pub fn write_default(path: &Path) -> Result<bool> {
        if path.exists() {
            return Ok(false);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, TEMPLATE)?;
        Ok(true)
    }

    /// Parses configuration text. Unknown sections and keys are rejected so
    /// typos do not go unnoticed.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] with a `line:column: message` description.
    pub fn parse(content: &str) -> Result<Self> {
        let mut config = Self::new()?;
        let value = toml_span::parse(content).map_err(|error| {
            let (line, column) = position(content, error.span);
            Error::Config(format!("{line}:{column}: {}", error.kind))
        })?;
        let reader = Reader { content };
        let ValueInner::Table(root) = value.as_ref() else {
            return Err(reader.error(value.span, "expected a table"));
        };
        reader.only_keys(
            root,
            "",
            &[
                "library", "import", "limits", "reader", "online", "devices", "colours", "keys",
            ],
        )?;

        if let Some(library) = reader.table(root, "library")? {
            reader.only_keys(
                library,
                "library.",
                &["path", "mode", "sync_on_start", "pattern", "mouse"],
            )?;
            if let Some((path, _)) = reader.string(library, "path")? {
                config.library_path = expand_home(path);
            }
            if let Some((mode, span)) = reader.string(library, "mode")? {
                config.library_mode = LibraryMode::parse(mode).ok_or_else(|| {
                    reader.error(
                        span,
                        &format!("library.mode: \"{mode}\" is not \"managed\" or \"referenced\""),
                    )
                })?;
            }
            if let Some(sync) = reader.boolean(library, "sync_on_start")? {
                config.library_sync = sync;
            }
            if let Some(mouse) = reader.boolean(library, "mouse")? {
                config.library_mouse = mouse;
            }
            if let Some((pattern, span)) = reader.string(library, "pattern")? {
                config.library_pattern = Pattern::parse(pattern).map_err(|error| {
                    let message = match error {
                        Error::InvalidPattern(message) => message,
                        other => other.to_string(),
                    };
                    reader.error(span, &format!("library.pattern: {message}"))
                })?;
            }
        }
        if let Some(import) = reader.table(root, "import")? {
            reader.only_keys(import, "import.", &["skip_duplicates", "thumbnail_height"])?;
            if let Some(skip) = reader.boolean(import, "skip_duplicates")? {
                config.import.skip_duplicates = skip;
            }
            if let Some(height) = reader.integer::<u32>(import, "thumbnail_height", 16)? {
                config.import.thumbnail_height = height;
            }
        }
        if let Some(limits) = reader.table(root, "limits")? {
            reader.only_keys(
                limits,
                "limits.",
                &["max_entries", "max_entry_size", "max_metadata_size"],
            )?;
            let current = &mut config.import.limits;
            if let Some(value) = reader.integer::<u64>(limits, "max_entries", 1)? {
                current.max_entries = value;
            }
            if let Some(value) = reader.integer::<u64>(limits, "max_entry_size", 1)? {
                current.max_entry_size = value;
            }
            if let Some(value) = reader.integer::<u64>(limits, "max_metadata_size", 1)? {
                current.max_metadata_size = value;
            }
        }
        if let Some(reader_table) = reader.table(root, "reader")? {
            reader.only_keys(
                reader_table,
                "reader.",
                &["max_width", "margin", "page_separator", "mouse"],
            )?;
            if let Some(width) = reader.integer::<u16>(reader_table, "max_width", 20)? {
                config.reader.max_width = width;
            }
            if let Some(separator) = reader.boolean(reader_table, "page_separator")? {
                config.reader.page_separator = separator;
            }
            if let Some(mouse) = reader.boolean(reader_table, "mouse")? {
                config.reader.mouse = mouse;
            }
            if let Some(margin) = reader.integer::<u16>(reader_table, "margin", 0)? {
                config.reader.margin = margin;
            }
        }
        if let Some(online) = reader.table(root, "online")? {
            (config.online, config.api_keys) = online::parse_online(&reader, online)?;
        }
        if let Some(devices) = reader.table(root, "devices")? {
            config.devices = parse_devices(&reader, devices)?;
        }
        if let Some(colours) = reader.table(root, "colours")? {
            config.colours = colours::parse_colours(&reader, colours)?;
        }
        if let Some(keys) = reader.table(root, "keys")? {
            config.keys = keys::parse_keys(&reader, keys)?;
        }
        Ok(config)
    }
}

/// Reader layout settings (`[reader]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReaderOptions {
    /// Maximum width of the EPUB text column, in cells (at least 20).
    pub max_width: u16,
    /// Blank cells on each side of the text column.
    pub margin: u16,
    /// Draws a line where a page ends, so the page breaks show while
    /// scrolling line by line.
    pub page_separator: bool,
    /// Mouse in the EPUB reader: clicks on links, wheel scrolling.
    pub mouse: bool,
}

impl Default for ReaderOptions {
    fn default() -> Self {
        Self {
            max_width: 80,
            margin: 2,
            page_separator: false,
            mouse: true,
        }
    }
}

/// The state folder where the platform has one, the cache folder otherwise
/// (log files).
fn state_dir() -> Result<PathBuf> {
    let strategy = strategy()?;
    Ok(strategy.state_dir().unwrap_or_else(|| strategy.cache_dir()))
}

fn strategy() -> Result<impl AppStrategy> {
    choose_app_strategy(AppStrategyArgs {
        top_level_domain: "org".into(),
        author: "exlibrust".into(),
        app_name: "exlibrust".into(),
    })
    .map_err(|error| Error::Config(format!("cannot locate the home folder: {error}")))
}

/// Expands a leading `~` (alone or followed by `/`) to the home folder;
/// other paths are returned unchanged.
///
/// # Examples
///
/// ```
/// use exlibrust_core::config::expand_home;
///
/// assert_eq!(expand_home("/srv/books"), std::path::PathBuf::from("/srv/books"));
/// assert!(expand_home("~/Books").ends_with("Books"));
/// ```
pub fn expand_home(path: &str) -> PathBuf {
    let rest = if path == "~" {
        Some("")
    } else {
        path.strip_prefix("~/")
    };
    match (rest, std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests;
