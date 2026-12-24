//! Command-line options: the same `--config` and `--library` as the TUI,
//! then the book files to open (what the file associations pass).

use std::path::PathBuf;

use bpaf::{OptionParser, Parser, construct, long, positional};
use exlibrust_core::BookFormat;

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arguments {
    /// `--config`: configuration file instead of the default one.
    pub config: Option<PathBuf>,
    /// `--library`: library folder instead of the configured one.
    pub library: Option<PathBuf>,
}

/// What the application is launched with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The options.
    pub arguments: Arguments,
    /// Book files to open.
    pub files: Vec<PathBuf>,
}

/// The options, without the files.
fn options() -> impl Parser<Arguments> {
    let config = long("config")
        .short('c')
        .help("Configuration file [default: ~/.config/exlibrust/config.toml, created if missing]")
        .argument::<PathBuf>("FILE")
        .optional();
    let library = long("library")
        .short('l')
        .help("Library folder, created if missing (overrides the configuration)")
        .argument::<PathBuf>("DIR")
        .optional();
    construct!(Arguments { config, library })
}

/// The options alone (`--help` and `--version` included).
#[cfg(test)]
pub fn parser() -> OptionParser<Arguments> {
    options().to_options().version(env!("CARGO_PKG_VERSION"))
}

/// The parser of a launch: the options, then book files (`--help` and
/// `--version` included).
pub fn launch_parser() -> OptionParser<Launch> {
    let arguments = options();
    let files = positional::<PathBuf>("FILE")
        .help("Book files to open (.epub, .cbz, .cbr, .cb7): read when in the library, else offered for import")
        .guard(
            |path| BookFormat::from_path(path).is_ok(),
            "not a book file (.epub, .cbz, .cbr, .cb7)",
        )
        .many();
    construct!(Launch { arguments, files })
        .to_options()
        .descr("exlibrust-gui — e-book and manga library manager (desktop)")
        .version(env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use bpaf::Args;

    use super::*;

    #[test]
    fn test_parser_reads_config_and_library() {
        let parsed = parser()
            .run_inner(Args::from(&["-c", "/tmp/c.toml", "--library", "/books"]))
            .unwrap();
        assert_eq!(
            parsed,
            Arguments {
                config: Some("/tmp/c.toml".into()),
                library: Some("/books".into()),
            }
        );
        let empty = parser().run_inner(Args::from(&[])).unwrap();
        assert_eq!(empty.config, None);
        assert!(parser().run_inner(Args::from(&["import"])).is_err());
    }

    #[test]
    fn test_launch_takes_book_files_after_the_options() {
        let launch = launch_parser()
            .run_inner(Args::from(&["-l", "/books", "a.epub", "/b/c.CBZ"]))
            .unwrap();
        assert_eq!(launch.arguments.library, Some("/books".into()));
        assert_eq!(launch.files, [PathBuf::from("a.epub"), "/b/c.CBZ".into()]);
        assert!(
            launch_parser()
                .run_inner(Args::from(&[]))
                .unwrap()
                .files
                .is_empty()
        );
        assert!(
            launch_parser()
                .run_inner(Args::from(&["notes.txt"]))
                .is_err()
        );
        assert!(launch_parser().run_inner(Args::from(&["import"])).is_err());
    }
}
