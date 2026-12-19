//! Command-line argument parsing.
//!
//! Hand-written while there are only a couple of flags; switch to `bpaf`
//! (already pinned in the workspace) once sub-commands or options appear.

use anyhow::{Result, bail};

/// Usage text printed by `--help`.
pub const HELP: &str = "\
exlibrust — e-book and manga library manager

Usage: exlibrust [OPTIONS]

Options:
  -h, --help     Print help
  -V, --version  Print version
";

/// What `main` should do.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Start the terminal UI.
    Run,
    /// Print the version and exit.
    Version,
    /// Print the usage and exit.
    Help,
}

/// Parses the arguments (program name excluded).
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Command> {
    let mut command = Command::Run;
    for argument in arguments {
        command = match argument.as_str() {
            "-V" | "--version" => Command::Version,
            "-h" | "--help" => Command::Help,
            other => bail!("unexpected argument {other:?}, see `exlibrust --help`"),
        };
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(arguments: &[&str]) -> Result<Command> {
        parse(arguments.iter().map(ToString::to_string))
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
}
