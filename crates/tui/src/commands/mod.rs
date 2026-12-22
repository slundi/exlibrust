//! Headless sub-commands (`import`, `list`, `info`, `devices`, `send`,
//! `duplicates`, `fetch-metadata`): results as plain text or JSON on standard output,
//! problems on standard error, no terminal UI.

mod duplicates;
mod fetch;
mod json;
mod output;

use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, bail};
use exlibrust_core::{
    BookId, BookQuery, Config, Device, ImportOptions, ImportProgress, ImportStage, Library, Limits,
    SendOptions, SendOutcome, SendProgress, SendStage, device::detect,
};

use self::output::{book_json, book_text, device_json, import_json, summary_json, summary_table};
use crate::{
    app::view::human_size,
    cli::{Command, Selection},
};

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Everything worked.
    Success,
    /// Some items failed (reported on standard error); exit status 1.
    PartialFailure,
}

/// Where a command writes.
pub struct Output<'streams> {
    /// Results.
    pub out: &'streams mut dyn Write,
    /// Per-item failures and progress.
    pub err: &'streams mut dyn Write,
    /// Show progress on `err` (it is a terminal).
    pub progress: bool,
}

impl Output<'_> {
    /// Clears the progress line.
    fn end_progress(&mut self) -> io::Result<()> {
        if self.progress {
            write!(self.err, "\r\x1b[K")?;
        }
        Ok(())
    }
}

/// Runs a headless command with the configuration.
///
/// # Errors
///
/// Library, device or output errors that stop the whole command.
pub fn run(command: Command, config: &Config, output: &mut Output<'_>) -> Result<Status> {
    match command {
        Command::Import {
            paths,
            in_place,
            json,
        } => {
            let mut library = Library::open_or_create(&config.library_path, config.library_mode)
                .with_context(|| {
                    format!("cannot open the library {}", config.library_path.display())
                })?;
            library.set_pattern(config.library_pattern.clone())?;
            let options = ImportOptions {
                in_place,
                ..config.import
            };
            import(&mut library, &options, &paths, json, output)
        }
        Command::List {
            search,
            sort,
            reverse,
            json,
        } => {
            let query = BookQuery {
                search,
                sort,
                descending: reverse,
            };
            list(&open(config)?, &query, json, output.out)
        }
        Command::Info { id, json } => info(&open(config)?, id, json, output.out),
        Command::Devices { json } => devices(&detect(&config.devices), json, output.out),
        Command::Send {
            ids,
            device,
            options,
        } => {
            let library = open(config)?;
            let devices = detect(&config.devices);
            let device = choose_device(&devices, device.as_deref())?;
            let request = SendRequest {
                ids: &ids,
                device,
                options,
                limits: config.import.limits,
            };
            send(&library, &request, output)
        }
        Command::Duplicates { check, json } if check.is_empty() => {
            duplicates::report(&mut open(config)?, config.import.limits, json, output)
        }
        Command::Duplicates { check, json } => {
            duplicates::check(&open(config)?, &config.import, &check, json, output)
        }
        Command::FetchMetadata {
            books,
            dry_run,
            write,
            json,
        } => {
            let mut library = open(config)?;
            let ids = select(&library, books)?;
            let options = fetch::FetchOptions {
                dry_run,
                write,
                json,
                limits: config.import.limits,
                thumbnail_height: config.import.thumbnail_height,
            };
            fetch::online(&mut library, &ids, config, options, output)
        }
        Command::Run | Command::Completions(_) => bail!("not a headless command"),
    }
}

/// The books of `selection`.
fn select(library: &Library, selection: Selection) -> Result<Vec<BookId>> {
    let search = match selection {
        Selection::Ids(ids) => return Ok(ids),
        Selection::Search(text) => Some(text),
        Selection::All => None,
    };
    let query = BookQuery {
        search,
        ..BookQuery::default()
    };
    Ok(library.books(&query)?.iter().map(|book| book.id).collect())
}

/// Opens the existing library of the configuration.
fn open(config: &Config) -> Result<Library> {
    let path = &config.library_path;
    if !path.join(".exlibrust").exists() {
        bail!(
            "no library in {}: import books first (exlibrust import PATH) or start exlibrust",
            path.display()
        );
    }
    Library::open(path).with_context(|| format!("cannot open the library {}", path.display()))
}

/// Imports `paths`; a failed file makes the status a partial failure.
///
/// # Errors
///
/// Output errors.
pub fn import(
    library: &mut Library,
    options: &ImportOptions,
    paths: &[PathBuf],
    json: bool,
    output: &mut Output<'_>,
) -> Result<Status> {
    let show = output.progress;
    let progress = |progress: ImportProgress| {
        if show && progress.stage == ImportStage::Reading {
            show_progress(&format!("Reading {}/{}", progress.done, progress.total));
        }
    };
    let report = library.import(paths, options, &progress)?;
    output.end_progress()?;
    if json {
        writeln!(output.out, "{}", import_json(&report))?;
    } else {
        let added = report.added.len();
        match added {
            0 => writeln!(output.out, "No new book.")?,
            1 => writeln!(output.out, "Added 1 book (ID {}).", report.added[0])?,
            _ => writeln!(output.out, "Added {added} books.")?,
        }
        for duplicate in &report.duplicates {
            writeln!(
                output.out,
                "Skipped {}: {} book {}",
                duplicate.path.display(),
                output::duplicate_text(duplicate.reason),
                duplicate.existing
            )?;
        }
    }
    for failure in &report.failures {
        writeln!(
            output.err,
            "Failed {}: {}",
            failure.path.display(),
            failure.error
        )?;
    }
    Ok(if report.failures.is_empty() {
        Status::Success
    } else {
        Status::PartialFailure
    })
}

/// Prints the books matching `query`.
///
/// # Errors
///
/// Database or output errors.
pub fn list(
    library: &Library,
    query: &BookQuery,
    json: bool,
    out: &mut dyn Write,
) -> Result<Status> {
    let books = library.books(query)?;
    if json {
        writeln!(out, "{}", summary_json(&books))?;
    } else if books.is_empty() {
        writeln!(out, "No book.")?;
    } else {
        write!(out, "{}", summary_table(&books))?;
    }
    Ok(Status::Success)
}

/// Prints one book.
///
/// # Errors
///
/// Unknown book, database or output errors.
pub fn info(library: &Library, id: BookId, json: bool, out: &mut dyn Write) -> Result<Status> {
    let book = library.book(id)?;
    let progress = library.progress(id)?;
    if json {
        writeln!(out, "{}", book_json(&book, progress.as_ref()))?;
    } else {
        write!(out, "{}", book_text(&book, progress.as_ref()))?;
    }
    Ok(Status::Success)
}

/// Prints the connected e-readers.
///
/// # Errors
///
/// Output errors.
pub fn devices(devices: &[Device], json: bool, out: &mut dyn Write) -> Result<Status> {
    if json {
        let list = json::Json::Array(devices.iter().map(device_json).collect());
        writeln!(out, "{list}")?;
    } else if devices.is_empty() {
        writeln!(
            out,
            "No e-reader found. Plug one in (USB storage) or set a `path` in [devices.<name>]."
        )?;
    } else {
        for device in devices {
            writeln!(
                out,
                "{}\t{} ({})\t{}\t{}",
                device.key,
                device.label,
                device.profile.name,
                device.free_space().map_or_else(
                    || "free space unknown".to_owned(),
                    |free| format!("{} free", human_size(free))
                ),
                device.books_folder().display()
            )?;
        }
    }
    Ok(Status::Success)
}

/// The e-reader named `wanted` (key, profile or label, case ignored), or
/// the only one connected.
///
/// # Errors
///
/// No reader, no match, or an ambiguous choice.
pub fn choose_device<'devices>(
    devices: &'devices [Device],
    wanted: Option<&str>,
) -> Result<&'devices Device> {
    let names = || {
        devices
            .iter()
            .map(|device| device.key.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if devices.is_empty() {
        bail!("no e-reader found: plug one in (USB storage) or set a `path` in [devices.<name>]");
    }
    let Some(wanted) = wanted else {
        return match devices {
            [only] => Ok(only),
            _ => bail!(
                "several e-readers are connected ({}): choose one with --device",
                names()
            ),
        };
    };
    let matches: Vec<_> = devices
        .iter()
        .filter(|device| {
            [&device.key, &device.label, &device.profile.name]
                .iter()
                .any(|name| name.eq_ignore_ascii_case(wanted))
        })
        .collect();
    match matches.as_slice() {
        [only] => Ok(only),
        [] => bail!(
            "no connected e-reader matches \"{wanted}\" (connected: {})",
            names()
        ),
        _ => bail!(
            "\"{wanted}\" matches several e-readers ({}): use the key",
            names()
        ),
    }
}

/// Books to send and how.
pub struct SendRequest<'request> {
    /// Books, in order.
    pub ids: &'request [BookId],
    /// Destination.
    pub device: &'request Device,
    /// Preparation options.
    pub options: SendOptions,
    /// Archive limits.
    pub limits: Limits,
}

/// Sends each book; failed books are reported and the others still sent.
///
/// # Errors
///
/// Output errors.
pub fn send(
    library: &Library,
    request: &SendRequest<'_>,
    output: &mut Output<'_>,
) -> Result<Status> {
    let device = request.device;
    let mut status = Status::Success;
    for &id in request.ids {
        let title = match library.book(id) {
            Ok(book) => book.metadata.title.unwrap_or_else(|| "Untitled".to_owned()),
            Err(error) => {
                writeln!(output.err, "Failed book {id}: {error}")?;
                status = Status::PartialFailure;
                continue;
            }
        };
        let show = output.progress;
        let progress = |progress: SendProgress| {
            if show {
                let stage = match progress.stage {
                    SendStage::Preparing => "Preparing",
                    SendStage::Copying => "Copying",
                };
                let percent = progress.done * 100 / progress.total.max(1);
                show_progress(&format!("{stage} “{title}” {percent}%"));
            }
        };
        let outcome =
            library.send_to_device(id, device, &request.options, request.limits, &progress);
        output.end_progress()?;
        match outcome {
            Ok(SendOutcome::Sent { path, size }) => writeln!(
                output.out,
                "Sent “{title}” to {}: {} ({})",
                device.label,
                path.display(),
                human_size(size)
            )?,
            Ok(SendOutcome::Unchanged { path }) => writeln!(
                output.out,
                "“{title}” is already on {}: {} (--force sends it again)",
                device.label,
                path.display()
            )?,
            Err(error) => {
                writeln!(output.err, "Failed “{title}”: {error}")?;
                status = Status::PartialFailure;
            }
        }
    }
    Ok(status)
}

/// Replaces the progress line on standard error. Best effort: a closed
/// standard error must not stop the work.
fn show_progress(text: &str) {
    let mut err = io::stderr().lock();
    if write!(err, "\r\x1b[K{text}")
        .and_then(|()| err.flush())
        .is_err()
    {
        log::debug!("cannot show progress");
    }
}

/// Whether standard error is a terminal (progress is shown there).
pub fn stderr_is_terminal() -> bool {
    io::stderr().is_terminal()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod fetch_tests;

#[cfg(test)]
mod fetch_cover_tests;
