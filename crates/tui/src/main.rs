//! `exlibrust` terminal front-end: entry point and event loop.

mod app;
mod cli;
mod completion;
mod form;
mod input;
mod logger;
mod reader;
mod worker;

use std::{thread, time::Duration};

use anyhow::{Context, Result};
use exlibrust_core::{Config, Library};
use ratatui::{DefaultTerminal, crossterm::event};
use ratatui_image::picker::Picker;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{
    app::App,
    cli::{Arguments, Command},
    worker::{Message, Worker},
};

/// How long quitting waits for background work (an import) to stop.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

fn main() -> Result<()> {
    let arguments = cli::parse_arguments(std::env::args().skip(1))?;
    match arguments.command {
        Command::Version => println!("exlibrust {}", env!("CARGO_PKG_VERSION")),
        Command::Help => print!("{}", cli::HELP),
        Command::Run => start(arguments)?,
    }
    Ok(())
}

/// Loads the configuration, opens the library, then runs the UI.
fn start(arguments: Arguments) -> Result<()> {
    let config_path = match arguments.config {
        Some(path) => path,
        None => {
            let path = Config::default_path()?;
            Config::write_default(&path)
                .with_context(|| format!("cannot write {}", path.display()))?;
            path
        }
    };
    let mut config = Config::load(&config_path)?;
    if let Some(library) = arguments.library {
        config.library_path = library;
    }
    let log_path = Config::log_path()?;
    logger::init(&log_path)?;
    log::info!(
        "exlibrust {} starting, configuration {}",
        env!("CARGO_PKG_VERSION"),
        config_path.display()
    );
    let library = Library::open_or_create(&config.library_path, config.library_mode)
        .with_context(|| format!("cannot open the library {}", config.library_path.display()))?;
    let mut app = App::new(library.root().display().to_string());
    app.set_reader_options(config.reader);

    let runtime = tokio::runtime::Runtime::new()?;
    // `ratatui::run` restores the terminal on exit and on panic.
    let result = ratatui::run(|terminal| {
        // Query the graphics protocol before anything else reads stdin.
        let picker = Picker::from_query_stdio().unwrap_or_else(|error| {
            log::warn!("terminal graphics detection failed ({error}), using half blocks");
            Picker::halfblocks()
        });
        log::info!("image protocol: {:?}", picker.protocol_type());
        let size = terminal.size()?;
        app.resize(size.width, size.height);
        runtime.block_on(event_loop(terminal, app, library, config, picker))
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
    let worker = Worker::new(library, config.import, picker, sender).with_devices(config.devices);
    loop {
        for request in app.take_requests() {
            worker.dispatch(request);
        }
        if app.should_quit() {
            return Ok(());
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
