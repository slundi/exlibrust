//! `exlibrust` terminal front-end: entry point and event loop.

mod app;
mod bulk_form;
mod cli;
mod commands;
mod completion;
mod desktop;
mod fields;
mod form;
mod input;
mod keymap;
mod mouse;
mod reader;
mod theme;
mod worker;

use std::{
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use exlibrust_core::{Config, HttpClient, Library, http::ResponseCache, log_file};
use ratatui::{DefaultTerminal, crossterm::event};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{
    app::App,
    cli::{Arguments, Command},
    commands::{Output, Status},
    keymap::Keymap,
    theme::Theme,
    worker::{Message, Request, Worker},
};

/// How long quitting waits for background work (an import) to stop.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

fn main() -> Result<ExitCode> {
    // `--help`, `--version`, usage errors and completion requests exit here.
    let Arguments {
        config,
        library,
        command,
    } = cli::parser().run();
    let paths = (config.as_deref(), library.as_deref());
    match command {
        Command::Completions(shell) => {
            cli::print_completions(shell);
            Ok(ExitCode::SUCCESS)
        }
        Command::Run => {
            let (config, config_path) = load_config(paths)?;
            let keymap = Keymap::from_bindings(&config.keys)
                .map_err(|message| anyhow!("{}:{message}", config_path.display()))?;
            start(config, &config_path, keymap)?;
            Ok(ExitCode::SUCCESS)
        }
        command => {
            let (config, config_path) = load_config(paths)?;
            log::info!(
                "exlibrust {}: {command:?}, configuration {}",
                env!("CARGO_PKG_VERSION"),
                config_path.display()
            );
            let mut out = io::stdout().lock();
            let mut err = io::stderr();
            let mut output = Output {
                out: &mut out,
                err: &mut err,
                progress: commands::stderr_is_terminal(),
            };
            Ok(match commands::run(command, &config, &mut output)? {
                Status::Success => ExitCode::SUCCESS,
                Status::PartialFailure => ExitCode::FAILURE,
            })
        }
    }
}

/// Loads the configuration (the default file is created with a commented
/// template when missing), applies `--library` and starts the log.
fn load_config((config, library): (Option<&Path>, Option<&Path>)) -> Result<(Config, PathBuf)> {
    let config_path = match config {
        Some(path) => path.to_path_buf(),
        None => {
            let path = Config::default_path()?;
            Config::write_default(&path)
                .with_context(|| format!("cannot write {}", path.display()))?;
            path
        }
    };
    let mut config = Config::load(&config_path)?;
    if let Some(library) = library {
        config.library_path = library.to_path_buf();
    }
    let log_path = Config::log_path()?;
    log_file::init(&log_path)
        .with_context(|| format!("cannot open the log file {}", log_path.display()))?;
    Ok((config, config_path))
}

/// Opens the library, then runs the UI.
fn start(config: Config, config_path: &Path, keymap: Keymap) -> Result<()> {
    log::info!(
        "exlibrust {} starting, configuration {}",
        env!("CARGO_PKG_VERSION"),
        config_path.display()
    );
    theme::install(Theme::from_colours(config.colours));
    let mut library = Library::open_or_create(&config.library_path, config.library_mode)
        .with_context(|| format!("cannot open the library {}", config.library_path.display()))?;
    // Stored in the library, so the import connection uses it too.
    library.set_pattern(config.library_pattern.clone())?;
    let mut app = App::new(library.root().display().to_string());
    app.set_library_mode(library.mode());
    app.set_reader_options(config.reader);
    app.set_mouse(config.library_mouse);
    app.set_keymap(keymap);
    if config.library_sync {
        app.start_sync();
    }

    let runtime = tokio::runtime::Runtime::new()?;
    // `ratatui::run` restores the terminal on exit and on panic.
    let result = ratatui::run(|terminal| {
        // Runs before ratatui's own hook, which restores the terminal.
        let restore = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            desktop::release_mouse();
            restore(info);
        }));
        // Query the graphics protocol before anything else reads stdin.
        let picker = Picker::from_query_stdio().unwrap_or_else(|error| {
            log::warn!("terminal graphics detection failed ({error}), using half blocks");
            Picker::halfblocks()
        });
        log::info!("image protocol: {:?}", picker.protocol_type());
        let size = terminal.size()?;
        app.resize(size.width, size.height);
        let result = runtime.block_on(event_loop(terminal, app, library, config, picker));
        desktop::set_mouse(terminal.backend_mut(), false)?;
        result
    });
    runtime.shutdown_timeout(SHUTDOWN_GRACE);
    log::info!("exlibrust stopped");
    result
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    mut app: App,
    library: Library,
    config: Config,
    picker: Picker,
) -> Result<()> {
    let (sender, mut receiver) = unbounded_channel();
    spawn_input_reader(sender.clone());
    let mut worker =
        Worker::new(library, config.import, picker, sender).with_devices(config.devices);
    let cache = Config::http_cache_path()
        .map(ResponseCache::new)
        .inspect_err(|error| log::warn!("no response cache: {error}"))
        .ok();
    match HttpClient::new(config.online, cache) {
        Ok(client) => worker = worker.with_online(client, config.api_keys),
        Err(error) => log::error!("online metadata unavailable: {error}"),
    }
    let mut mouse = false;
    loop {
        for request in app.take_requests() {
            if let Request::Copy(text) = &request {
                // The terminal is written here only, between two draws.
                desktop::write_osc52(terminal.backend_mut(), text)?;
            }
            worker.dispatch(request);
        }
        if app.should_quit() {
            return Ok(());
        }
        if app.wants_mouse() != mouse {
            mouse = !mouse;
            desktop::set_mouse(terminal.backend_mut(), mouse)?;
        }
        terminal.draw(|frame| app.view(frame))?;
        let Some(message) = receiver.recv().await else {
            return Ok(());
        };
        app.on_message(message);
        // Apply everything already queued (e.g. a burst of import progress)
        // before drawing again.
        while let Ok(message) = receiver.try_recv() {
            app.on_message(message);
        }
    }
}

/// Reads terminal events on a dedicated thread (crossterm's reader blocks).
fn spawn_input_reader(sender: UnboundedSender<Message>) {
    thread::spawn(move || {
        loop {
            match event::read() {
                Ok(event) => {
                    if sender.send(Message::Terminal(event)).is_err() {
                        return;
                    }
                }
                Err(error) => {
                    log::error!("cannot read terminal input: {error}");
                    if sender.send(Message::InputClosed).is_err() {
                        log::debug!("the UI had already quit");
                    }
                    return;
                }
            }
        }
    });
}
