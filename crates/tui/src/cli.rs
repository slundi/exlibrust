//! Command-line argument parsing.
//!
//! Hand-written while there are only a couple of flags; switch to `bpaf`
//! (already pinned in the workspace) once sub-commands appear.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};

/// Usage text printed by `--help`.
pub const HELP: &str = "\
exlibrust — e-book and manga library manager

Usage: exlibrust [OPTIONS]

Options:
  -c, --config <FILE>   Configuration file
                        [default: ~/.config/exlibrust/config.toml, created if missing]
  -l, --library <DIR>   Library folder, created if missing (overrides the configuration)
  -h, --help            Print help
  -V, --version         Print version

Environment:
  EXLIBRUST_LOG         Log level: error, warn, info (default), debug, trace, off
";

/// What `main` should do.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Command {
    /// Start the terminal UI.
    #[default]
    Run,
    /// Print the version and exit.
    Version,
    /// Print the usage and exit.
    Help,
}

/// Parsed command line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// What to do.
    pub command: Command,
    /// `--config` file.
    pub config: Option<PathBuf>,
    /// `--library` folder.
    pub library: Option<PathBuf>,
}

/// Parses the arguments (program name excluded) and keeps the command only.
#[cfg(test)]
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Command> {
    parse_arguments(arguments).map(|parsed| parsed.command)
}

/// Parses the arguments (program name excluded). Options take their value
/// as the next argument or after `=` (`--library=~/Books`).
pub fn parse_arguments(arguments: impl IntoIterator<Item = String>) -> Result<Arguments> {
    let mut parsed = Arguments::default();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
            _ => (argument.as_str(), None),
        };
        let mut value = || -> Result<PathBuf> {
            let value = match inline.clone() {
                Some(value) => value,
                None => arguments
                    .next()
                    .with_context(|| format!("{name} needs a value, see `exlibrust --help`"))?,
            };
            Ok(PathBuf::from(value))
        };
        match name {
            "-V" | "--version" => parsed.command = Command::Version,
            "-h" | "--help" => parsed.command = Command::Help,
            "-c" | "--config" => parsed.config = Some(value()?),
            "-l" | "--library" => parsed.library = Some(value()?),
            other => bail!("unexpected argument {other:?}, see `exlibrust --help`"),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(arguments: &[&str]) -> Result<Command> {
        parse(arguments.iter().map(ToString::to_string))
    }

    fn parse_all(arguments: &[&str]) -> Result<Arguments> {
        parse_arguments(arguments.iter().map(ToString::to_string))
    }

    #[test]
    fn test_parse_no_arguments_runs_tui() {
        assert_eq!(parse_strs(&[]).unwrap(), Command::Run);
    }

    #[test]
    fn test_parse_version_and_help_flags() {
        assert_eq!(parse_strs(&["--version"]).unwrap(), Command::Version);
        assert_eq!(parse_strs(&["-V"]).unwrap(), Command::Version);
        assert_eq!(parse_strs(&["--help"]).unwrap(), Command::Help);
        assert_eq!(parse_strs(&["-h"]).unwrap(), Command::Help);
    }

    #[test]
    fn test_parse_unknown_argument_returns_error() {
        let error = parse_strs(&["--frobnicate"]).unwrap_err();
        assert!(error.to_string().contains("--frobnicate"));
    }

    #[test]
    fn test_parse_options_with_separate_or_inline_values() {
        let parsed = parse_all(&["-c", "my.toml", "--library=/srv/books"]).unwrap();
        assert_eq!(
            parsed,
            Arguments {
                command: Command::Run,
                config: Some(PathBuf::from("my.toml")),
                library: Some(PathBuf::from("/srv/books")),
            }
        );
        let parsed = parse_all(&["--config=a=b.toml", "-l", "lib"]).unwrap();
        assert_eq!(parsed.config, Some(PathBuf::from("a=b.toml")));
        assert_eq!(parsed.library, Some(PathBuf::from("lib")));
    }

    #[test]
    fn test_parse_option_without_value_returns_error() {
        let error = parse_all(&["--library"]).unwrap_err();
        assert!(error.to_string().contains("--library needs a value"));
        assert!(
            parse_all(&["-x=1"])
                .unwrap_err()
                .to_string()
                .contains("-x=1")
        );
    }
}
