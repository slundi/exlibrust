//! Command-line options: the same `--config` and `--library` as the TUI.

use std::path::PathBuf;

use bpaf::{OptionParser, Parser, construct, long};

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arguments {
    /// `--config`: configuration file instead of the default one.
    pub config: Option<PathBuf>,
    /// `--library`: library folder instead of the configured one.
    pub library: Option<PathBuf>,
}

/// The parser (`--help` and `--version` included).
pub fn parser() -> OptionParser<Arguments> {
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
}
