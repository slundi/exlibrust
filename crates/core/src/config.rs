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
use toml_span::{
    Span,
    value::{Table, ValueInner},
};

#[cfg(test)]
use crate::Limits;
use crate::{Error, ImportOptions, LibraryMode, Result};

/// Commented default configuration, written by [`Config::write_default`].
pub const TEMPLATE: &str = r#"# exlibrust configuration. Every key is optional; defaults are shown.

[library]
# Folder holding the catalogue (and the books in managed mode).
# Default: the platform data folder, e.g. ~/.local/share/exlibrust/library
# path = "~/Books"
# Used only when the library is created:
#   "managed"    copy imported books into the library folder (originals untouched)
#   "referenced" index books where they are
# mode = "managed"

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
"#;

/// Parsed configuration with defaults applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Library folder.
    pub library_path: PathBuf,
    /// Mode used when creating the library.
    pub library_mode: LibraryMode,
    /// Import settings (includes the [`Limits`](crate::Limits)).
    pub import: ImportOptions,
    /// Reader settings.
    pub reader: ReaderOptions,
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
            import: ImportOptions::default(),
            reader: ReaderOptions::default(),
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
        let strategy = strategy()?;
        let folder = strategy.state_dir().unwrap_or_else(|| strategy.cache_dir());
        Ok(folder.join("exlibrust.log"))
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
        reader.only_keys(root, "", &["library", "import", "limits", "reader"])?;

        if let Some(library) = reader.table(root, "library")? {
            reader.only_keys(library, "library.", &["path", "mode"])?;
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
            reader.only_keys(reader_table, "reader.", &["max_width", "margin"])?;
            if let Some(width) = reader.integer::<u16>(reader_table, "max_width", 20)? {
                config.reader.max_width = width;
            }
            if let Some(margin) = reader.integer::<u16>(reader_table, "margin", 0)? {
                config.reader.margin = margin;
            }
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
}

impl Default for ReaderOptions {
    fn default() -> Self {
        Self {
            max_width: 80,
            margin: 2,
        }
    }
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

/// 1-based line and column of a byte offset.
fn position(content: &str, span: Span) -> (usize, usize) {
    let before = &content[..span.start.min(content.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        + 1;
    (line, column)
}

/// Typed accessors producing span-located errors.
struct Reader<'content> {
    content: &'content str,
}

impl Reader<'_> {
    fn error(&self, span: Span, message: &str) -> Error {
        let (line, column) = position(self.content, span);
        Error::Config(format!("{line}:{column}: {message}"))
    }

    fn only_keys(&self, table: &Table<'_>, prefix: &str, allowed: &[&str]) -> Result<()> {
        match table
            .keys()
            .find(|key| !allowed.contains(&key.name.as_ref()))
        {
            Some(key) => Err(self.error(
                key.span,
                &format!(
                    "unknown key `{prefix}{}` (expected one of: {})",
                    key.name,
                    allowed.join(", ")
                ),
            )),
            None => Ok(()),
        }
    }

    fn table<'table>(
        &self,
        table: &'table Table<'table>,
        key: &str,
    ) -> Result<Option<&'table Table<'table>>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::Table(inner) => Ok(Some(inner)),
                _ => Err(self.error(value.span, &format!("`{key}` must be a table"))),
            },
        }
    }

    fn string<'table>(
        &self,
        table: &'table Table<'table>,
        key: &str,
    ) -> Result<Option<(&'table str, Span)>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::String(text) => Ok(Some((text.as_ref(), value.span))),
                _ => Err(self.error(value.span, &format!("`{key}` must be a string"))),
            },
        }
    }

    fn boolean(&self, table: &Table<'_>, key: &str) -> Result<Option<bool>> {
        match table.get(key) {
            None => Ok(None),
            Some(value) => match value.as_ref() {
                ValueInner::Boolean(flag) => Ok(Some(*flag)),
                _ => Err(self.error(value.span, &format!("`{key}` must be true or false"))),
            },
        }
    }

    /// An integer converted to `T`, at least `minimum`.
    fn integer<T: TryFrom<i64>>(
        &self,
        table: &Table<'_>,
        key: &str,
        minimum: i64,
    ) -> Result<Option<T>> {
        let Some(value) = table.get(key) else {
            return Ok(None);
        };
        let ValueInner::Integer(number) = value.as_ref() else {
            return Err(self.error(value.span, &format!("`{key}` must be an integer")));
        };
        if *number < minimum {
            return Err(self.error(value.span, &format!("`{key}` must be at least {minimum}")));
        }
        T::try_from(*number)
            .map(Some)
            .map_err(|_| self.error(value.span, &format!("`{key}` is too large")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error_message(content: &str) -> String {
        match Config::parse(content) {
            Err(Error::Config(message)) => message,
            other => panic!("expected a config error, got {other:?}"),
        }
    }

    #[test]
    fn test_empty_and_template_give_defaults() {
        let defaults = Config::new().unwrap();
        assert_eq!(Config::parse("").unwrap(), defaults);
        assert_eq!(Config::parse(TEMPLATE).unwrap(), defaults);
        assert!(defaults.library_path.ends_with("library"));
        assert_eq!(defaults.library_mode, LibraryMode::Managed);
    }

    #[test]
    fn test_every_key_is_applied() {
        let config = Config::parse(
            r#"
            [library]
            path = "/srv/books"
            mode = "referenced"
            [import]
            skip_duplicates = false
            thumbnail_height = 256
            [limits]
            max_entries = 5
            max_entry_size = 1024
            max_metadata_size = 64
            [reader]
            max_width = 100
            margin = 0
            "#,
        )
        .unwrap();
        assert_eq!(config.library_path, PathBuf::from("/srv/books"));
        assert_eq!(config.library_mode, LibraryMode::Referenced);
        assert!(!config.import.skip_duplicates);
        assert_eq!(config.import.thumbnail_height, 256);
        assert_eq!(
            config.import.limits,
            Limits {
                max_entries: 5,
                max_entry_size: 1024,
                max_metadata_size: 64
            }
        );
        assert_eq!(
            config.reader,
            ReaderOptions {
                max_width: 100,
                margin: 0
            }
        );
    }

    #[test]
    fn test_home_is_expanded() {
        let config = Config::parse("[library]\npath = \"~/Books\"").unwrap();
        if let Some(home) = std::env::home_dir() {
            assert_eq!(config.library_path, home.join("Books"));
        }
    }

    #[test]
    fn test_errors_point_at_line_and_column() {
        assert_eq!(
            error_message("[library]\nmode = \"copy\""),
            "2:9: library.mode: \"copy\" is not \"managed\" or \"referenced\""
        );
        assert!(error_message("[import]\nthumbnail_height = 2").starts_with("2:20: "));
        assert!(error_message("[import]\nskip_duplicates = 1").contains("true or false"));
        assert!(error_message("[library]\npath = 3").contains("must be a string"));
        assert!(error_message("library = 1").contains("must be a table"));
        assert!(error_message("[limits]\nmax_entries = \"many\"").contains("must be an integer"));
        assert!(error_message("[import]\nthumbnail_height = 99999999999").contains("too large"));
        assert!(error_message("[library\n").starts_with("1:"));
        assert!(error_message("[reader]\nmax_width = 10").contains("at least 20"));
        assert!(error_message("[reader]\nmargin = 70000").contains("too large"));
    }

    #[test]
    fn test_unknown_keys_are_rejected() {
        assert!(error_message("[books]").contains("unknown key `books`"));
        assert!(error_message("[import]\nskip = true").contains("unknown key `import.skip`"));
    }

    #[test]
    fn test_load_and_write_default() {
        let dir = std::env::temp_dir().join(format!("exlibrust-config-{}", std::process::id()));
        let path = dir.join("nested").join("config.toml");
        assert_eq!(
            Config::load(&path).unwrap(),
            Config::new().unwrap(),
            "missing file = defaults"
        );
        assert!(Config::write_default(&path).unwrap());
        assert!(!Config::write_default(&path).unwrap(), "never overwrites");
        assert_eq!(Config::load(&path).unwrap(), Config::new().unwrap());

        fs::write(&path, "[library]\nmode = 1").unwrap();
        let message = Config::load(&path).unwrap_err().to_string();
        assert!(message.contains("config.toml:2:8:"), "{message}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_default_path_is_config_toml() {
        assert!(Config::default_path().unwrap().ends_with("config.toml"));
    }

    #[test]
    fn test_log_path_is_exlibrust_log() {
        assert!(Config::log_path().unwrap().ends_with("exlibrust.log"));
    }

    #[test]
    fn test_expand_home_handles_bare_tilde_and_other_paths() {
        if let Some(home) = std::env::home_dir() {
            assert_eq!(expand_home("~"), home);
            assert_eq!(expand_home("~/a/b"), home.join("a/b"));
        }
        assert_eq!(expand_home("~user/x"), PathBuf::from("~user/x"));
        assert_eq!(expand_home("relative"), PathBuf::from("relative"));
    }
}
