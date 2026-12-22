//! Command-line parsing (`bpaf`): global options, then an optional
//! sub-command; without one, the terminal UI starts.

use std::path::PathBuf;

use bpaf::{Args, OptionParser, Parser, ShellComp, construct, long, positional};
use exlibrust_core::{BookId, ImageChoice, SendOptions, SortKey};

/// Text after the option list of `--help`.
const FOOTER: &str = "Without a command, the library opens in the terminal UI. Global options go \
before the command: exlibrust -l ~/Books list. The EXLIBRUST_LOG environment variable sets the \
log level: error, warn, info (default), debug, trace or off.";

/// Parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub struct Arguments {
    /// `--config` file.
    pub config: Option<PathBuf>,
    /// `--library` folder.
    pub library: Option<PathBuf>,
    /// What to do.
    pub command: Command,
}

/// What `main` should do.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Start the terminal UI.
    Run,
    /// Import files and folders.
    Import {
        /// Files and folders.
        paths: Vec<PathBuf>,
        /// Index the files where they are instead of copying them.
        in_place: bool,
        /// JSON report.
        json: bool,
    },
    /// List the books.
    List {
        /// Full-text filter.
        search: Option<String>,
        /// Sort key.
        sort: SortKey,
        /// Reverse order.
        reverse: bool,
        /// JSON output.
        json: bool,
    },
    /// Details of one book.
    Info {
        /// Book identifier.
        id: BookId,
        /// JSON output.
        json: bool,
    },
    /// Connected e-readers.
    Devices {
        /// JSON output.
        json: bool,
    },
    /// Send books to an e-reader.
    Send {
        /// Books to send.
        ids: Vec<BookId>,
        /// Key, profile or label of the e-reader.
        device: Option<String>,
        /// Preparation options.
        options: SendOptions,
    },
    /// Report the duplicates of the library, or check files against it.
    Duplicates {
        /// Files and folders to check before importing them; empty: report
        /// the groups of the library.
        check: Vec<PathBuf>,
        /// JSON output.
        json: bool,
    },
    /// Fetch metadata online and apply the certain matches.
    FetchMetadata {
        /// Books to fetch.
        books: Selection,
        /// Report what would change, change nothing.
        dry_run: bool,
        /// Write the new metadata into the EPUB files too.
        write: bool,
        /// JSON report.
        json: bool,
    },
    /// Print a shell completion script.
    Completions(Shell),
}

/// Books a command works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// These books, in this order.
    Ids(Vec<BookId>),
    /// The books matching a full-text search, as `list --search`.
    Search(String),
    /// Every book of the library.
    All,
}

/// Shells with completion scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// Bash.
    Bash,
    /// Zsh.
    Zsh,
    /// Fish.
    Fish,
    /// Elvish.
    Elvish,
}

const SHELLS: [(&str, Shell); 4] = [
    ("bash", Shell::Bash),
    ("zsh", Shell::Zsh),
    ("fish", Shell::Fish),
    ("elvish", Shell::Elvish),
];

const SORT_KEYS: [(&str, SortKey); 4] = [
    ("title", SortKey::Title),
    ("author", SortKey::Author),
    ("series", SortKey::Series),
    ("added", SortKey::Added),
];

/// The whole parser, with `--help`, `--version` and completion support.
pub fn parser() -> OptionParser<Arguments> {
    let config = long("config")
        .short('c')
        .help("Configuration file [default: ~/.config/exlibrust/config.toml, created if missing]")
        .argument::<PathBuf>("FILE")
        .complete_shell(ShellComp::File { mask: None })
        .optional();
    let library = long("library")
        .short('l')
        .help("Library folder, created if missing (overrides the configuration)")
        .argument::<PathBuf>("DIR")
        .complete_shell(ShellComp::Dir { mask: None })
        .optional();
    let command = construct!([
        import_command(),
        list_command(),
        info_command(),
        devices_command(),
        send_command(),
        duplicates_command(),
        fetch_metadata_command(),
        completions_command(),
    ])
    .optional()
    .map(|command| command.unwrap_or(Command::Run));
    construct!(Arguments {
        config,
        library,
        command
    })
    .to_options()
    .descr("exlibrust — e-book and manga library manager")
    .footer(FOOTER)
    .version(env!("CARGO_PKG_VERSION"))
}

fn json_switch(what: &'static str) -> impl Parser<bool> {
    long("json").help(what).switch()
}

fn import_command() -> impl Parser<Command> {
    let paths = positional::<PathBuf>("PATH")
        .help("Files and folders (scanned recursively)")
        .complete_shell(ShellComp::File { mask: None })
        .some("give at least one file or folder to import");
    let in_place = long("in-place")
        .help("Leave the files where they are: index them instead of copying them into the library")
        .switch();
    let json = json_switch("Print the report as JSON");
    construct!(Command::Import {
        in_place,
        json,
        paths
    })
    .to_options()
    .descr("Import books into the library (duplicates are skipped)")
    .command("import")
}

fn list_command() -> impl Parser<Command> {
    let search = long("search")
        .short('s')
        .help("Only books matching these words (title, authors, series, tags, synopsis)")
        .argument::<String>("TEXT")
        .optional();
    let sort = long("sort")
        .help("Sort by title (default), author, series or added")
        .argument::<String>("KEY")
        .complete(|typed| complete_from(&SORT_KEYS, typed))
        .parse(|name| {
            find(&SORT_KEYS, &name).ok_or_else(|| {
                format!("unknown sort key \"{name}\" (title, author, series, added)")
            })
        })
        .fallback(SortKey::Title);
    let reverse = long("reverse")
        .short('r')
        .help("Reverse the order")
        .switch();
    let json = json_switch("Print the books as JSON");
    construct!(Command::List {
        search,
        sort,
        reverse,
        json
    })
    .to_options()
    .descr("List the books of the library")
    .command("list")
}

fn info_command() -> impl Parser<Command> {
    let json = json_switch("Print the book as JSON");
    let id = book_id();
    construct!(Command::Info { json, id })
        .to_options()
        .descr("Show the details of a book (ID from `exlibrust list`)")
        .command("info")
}

fn devices_command() -> impl Parser<Command> {
    let json = json_switch("Print the e-readers as JSON");
    construct!(Command::Devices { json })
        .to_options()
        .descr("List the connected e-readers")
        .command("devices")
}

fn send_command() -> impl Parser<Command> {
    let device = long("device")
        .short('d')
        .help("E-reader key, profile or label (from `exlibrust devices`); needed when several are connected")
        .argument::<String>("NAME")
        .optional();
    let no_optimise = long("no-optimise")
        .help("Copy images as they are (no grey, resize or re-encoding)")
        .switch();
    let remove_images = long("remove-images")
        .help("Drop every EPUB image but the cover")
        .switch();
    let force = long("force")
        .short('f')
        .help("Send even if the e-reader already has this version")
        .switch();
    let options =
        construct!(no_optimise, remove_images, force).map(|(no_optimise, remove_images, force)| {
            SendOptions {
                optimise: !no_optimise,
                images: if remove_images {
                    ImageChoice::CoverOnly
                } else {
                    ImageChoice::All
                },
                force,
            }
        });
    let ids = positional::<i64>("ID")
        .help("Books to send")
        .map(BookId)
        .some("give at least one book ID");
    construct!(Command::Send {
        device,
        options,
        ids
    })
    .to_options()
    .descr("Send books to an e-reader, converted and optimised for it")
    .command("send")
}

fn duplicates_command() -> impl Parser<Command> {
    let check = long("check")
        .help("Check this file or folder against the library instead: what `import` would add or skip (repeat for several)")
        .argument::<PathBuf>("PATH")
        .complete_shell(ShellComp::File { mask: None })
        .many();
    let json = json_switch("Print the report as JSON");
    construct!(Command::Duplicates { check, json })
        .to_options()
        .descr("Report the groups of duplicates of the library (nothing is changed), or check files before importing them")
        .command("duplicates")
}

fn fetch_metadata_command() -> impl Parser<Command> {
    let dry_run = long("dry-run")
        .short('n')
        .help("Report what would change, change nothing")
        .switch();
    let write = long("write")
        .short('w')
        .help("Also write the new metadata into the EPUB files (in a referenced library, your originals)")
        .switch();
    let json = json_switch("Print the report as JSON");
    let all = long("all")
        .help("Every book of the library")
        .req_flag(Selection::All);
    let search = long("search")
        .short('s')
        .help("The books matching these words, as `list --search`")
        .argument::<String>("TEXT")
        .map(Selection::Search);
    let ids = positional::<i64>("ID")
        .help("Books (IDs from `exlibrust list`)")
        .map(BookId)
        .some("give book IDs, --search TEXT or --all")
        .map(Selection::Ids);
    let books = construct!([all, search, ids]);
    construct!(Command::FetchMetadata {
        dry_run,
        write,
        json,
        books
    })
    .to_options()
    .descr("Fetch metadata from online databases; only certain matches (same ISBN, or title and authors) are applied, the others listed with their best candidates")
    .command("fetch-metadata")
}

fn completions_command() -> impl Parser<Command> {
    let shell = positional::<String>("SHELL")
        .help("bash, zsh, fish or elvish")
        .complete(|typed| complete_from(&SHELLS, typed))
        .parse(|name| {
            find(&SHELLS, &name)
                .ok_or_else(|| format!("unknown shell \"{name}\" (bash, zsh, fish, elvish)"))
        });
    construct!(Command::Completions(shell))
        .to_options()
        .descr("Print a shell completion script, e.g. exlibrust completions bash > ~/.local/share/bash-completion/completions/exlibrust")
        .command("completions")
}

fn book_id() -> impl Parser<BookId> {
    positional::<i64>("ID").help("Book ID").map(BookId)
}

fn find<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
}

fn complete_from<T>(table: &[(&'static str, T)], typed: &str) -> Vec<(String, Option<String>)> {
    table
        .iter()
        .filter(|(name, _)| name.starts_with(typed))
        .map(|(name, _)| ((*name).to_owned(), None))
        .collect()
}

/// Prints the completion script of `shell` and exits (bpaf writes it).
pub fn print_completions(shell: Shell) {
    let flag: &'static [&'static str; 1] = match shell {
        Shell::Bash => &["--bpaf-complete-style-bash"],
        Shell::Zsh => &["--bpaf-complete-style-zsh"],
        Shell::Fish => &["--bpaf-complete-style-fish"],
        Shell::Elvish => &["--bpaf-complete-style-elvish"],
    };
    // Exits the process after printing the script.
    if let Err(failure) = parser().run_inner(Args::from(flag).set_name("exlibrust")) {
        failure.print_message(100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Arguments, String> {
        parser()
            .run_inner(arguments)
            .map_err(|failure| match failure {
                bpaf::ParseFailure::Stderr(_) => failure.unwrap_stderr(),
                other => other.unwrap_stdout(),
            })
    }

    fn command(arguments: &[&str]) -> Command {
        parse(arguments).unwrap().command
    }

    #[test]
    fn test_parse_no_arguments_runs_tui() {
        assert_eq!(
            parse(&[]).unwrap(),
            Arguments {
                config: None,
                library: None,
                command: Command::Run,
            }
        );
    }

    #[test]
    fn test_parse_version_and_help() {
        assert!(
            parse(&["--version"])
                .unwrap_err()
                .contains(env!("CARGO_PKG_VERSION"))
        );
        assert!(
            parse(&["-V"])
                .unwrap_err()
                .contains(env!("CARGO_PKG_VERSION"))
        );
        let help = parse(&["--help"]).unwrap_err();
        for expected in [
            "--config",
            "--library",
            "import",
            "list",
            "send",
            "EXLIBRUST_LOG",
        ] {
            assert!(help.contains(expected), "{expected} in {help}");
        }
        assert!(
            parse(&["send", "--help"])
                .unwrap_err()
                .contains("--remove-images")
        );
    }

    #[test]
    fn test_parse_unknown_argument_returns_error() {
        assert!(
            parse(&["--frobnicate"])
                .unwrap_err()
                .contains("--frobnicate")
        );
        assert!(parse(&["frobnicate"]).is_err());
    }

    #[test]
    fn test_parse_global_options() {
        let parsed = parse(&["-c", "my.toml", "--library=/srv/books", "list"]).unwrap();
        assert_eq!(parsed.config, Some(PathBuf::from("my.toml")));
        assert_eq!(parsed.library, Some(PathBuf::from("/srv/books")));
        assert!(matches!(parsed.command, Command::List { .. }));
        let error = parse(&["--library"]).unwrap_err();
        assert!(error.contains("--library"), "{error}");
    }

    #[test]
    fn test_parse_import() {
        assert_eq!(
            command(&["import", "a.epub", "comics/", "--json"]),
            Command::Import {
                paths: vec![PathBuf::from("a.epub"), PathBuf::from("comics/")],
                in_place: false,
                json: true,
            }
        );
        assert!(
            parse(&["import"])
                .unwrap_err()
                .contains("at least one file")
        );
    }

    #[test]
    fn test_parse_import_in_place() {
        assert_eq!(
            command(&["import", "--in-place", "~/Downloads/Lecture"]),
            Command::Import {
                paths: vec![PathBuf::from("~/Downloads/Lecture")],
                in_place: true,
                json: false,
            }
        );
    }

    #[test]
    fn test_parse_list() {
        assert_eq!(
            command(&["list"]),
            Command::List {
                search: None,
                sort: SortKey::Title,
                reverse: false,
                json: false,
            }
        );
        assert_eq!(
            command(&["list", "-s", "dune", "--sort", "Author", "-r", "--json"]),
            Command::List {
                search: Some("dune".to_owned()),
                sort: SortKey::Author,
                reverse: true,
                json: true,
            }
        );
        assert!(
            parse(&["list", "--sort", "size"])
                .unwrap_err()
                .contains("unknown sort key")
        );
    }

    #[test]
    fn test_parse_info_and_devices() {
        assert_eq!(
            command(&["info", "12"]),
            Command::Info {
                id: BookId(12),
                json: false
            }
        );
        assert!(parse(&["info", "twelve"]).is_err());
        assert_eq!(
            command(&["devices", "--json"]),
            Command::Devices { json: true }
        );
    }

    #[test]
    fn test_parse_send() {
        assert_eq!(
            command(&["send", "3", "4"]),
            Command::Send {
                ids: vec![BookId(3), BookId(4)],
                device: None,
                options: SendOptions::default(),
            }
        );
        assert_eq!(
            command(&[
                "send",
                "-d",
                "kobo",
                "--no-optimise",
                "--remove-images",
                "-f",
                "7"
            ]),
            Command::Send {
                ids: vec![BookId(7)],
                device: Some("kobo".to_owned()),
                options: SendOptions {
                    optimise: false,
                    images: ImageChoice::CoverOnly,
                    force: true,
                },
            }
        );
        assert!(parse(&["send"]).unwrap_err().contains("at least one book"));
    }

    #[test]
    fn test_parse_duplicates() {
        assert_eq!(
            command(&["duplicates"]),
            Command::Duplicates {
                check: Vec::new(),
                json: false,
            }
        );
        assert_eq!(
            command(&["duplicates", "--check", "usb/", "--json", "--check=b.epub"]),
            Command::Duplicates {
                check: vec![PathBuf::from("usb/"), PathBuf::from("b.epub")],
                json: true,
            }
        );
        assert!(parse(&["duplicates", "--check"]).is_err());
        assert!(
            parse(&["duplicates", "--help"])
                .unwrap_err()
                .contains("--check")
        );
    }

    #[test]
    fn test_parse_fetch_metadata() {
        assert_eq!(
            command(&["fetch-metadata", "3", "5"]),
            Command::FetchMetadata {
                books: Selection::Ids(vec![BookId(3), BookId(5)]),
                dry_run: false,
                write: false,
                json: false,
            }
        );
        assert_eq!(
            command(&["fetch-metadata", "-n", "--write", "--json", "--all"]),
            Command::FetchMetadata {
                books: Selection::All,
                dry_run: true,
                write: true,
                json: true,
            }
        );
        assert_eq!(
            command(&["fetch-metadata", "-s", "berserk", "-w"]),
            Command::FetchMetadata {
                books: Selection::Search("berserk".to_owned()),
                dry_run: false,
                write: true,
                json: false,
            }
        );
        let error = parse(&["fetch-metadata"]).unwrap_err();
        assert!(error.contains("--all"), "{error}");
        assert!(parse(&["fetch-metadata", "--all", "3"]).is_err());
        assert!(parse(&["fetch-metadata", "three"]).is_err());
        let help = parse(&["fetch-metadata", "--help"]).unwrap_err();
        assert!(help.contains("--dry-run"), "{help}");
        assert!(parse(&["--help"]).unwrap_err().contains("fetch-metadata"));
    }

    #[test]
    fn test_parse_completions() {
        assert_eq!(
            command(&["completions", "zsh"]),
            Command::Completions(Shell::Zsh)
        );
        assert!(
            parse(&["completions", "tcsh"])
                .unwrap_err()
                .contains("unknown shell")
        );
    }

    #[test]
    fn test_value_completion_candidates() {
        let candidates = complete_from(&SORT_KEYS, "a");
        assert_eq!(
            candidates,
            [("author".to_owned(), None), ("added".to_owned(), None)]
        );
        assert_eq!(complete_from(&SHELLS, "").len(), 4);
    }

    #[test]
    fn test_shell_completion_lists_commands() {
        let output = parser()
            .run_inner(Args::from(&["l"]).set_comp(0))
            .unwrap_err()
            .unwrap_stdout();
        assert!(output.contains("list"), "{output}");
    }
}
