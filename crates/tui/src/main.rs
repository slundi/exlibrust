//! `exlibrust` terminal front-end: entry point and event loop.

mod app;
mod cli;

use std::time::Duration;

use anyhow::Result;
use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyEventKind},
};

use crate::{app::App, cli::Command};

fn main() -> Result<()> {
    match cli::parse(std::env::args().skip(1))? {
        Command::Version => println!("exlibrust {}", env!("CARGO_PKG_VERSION")),
        Command::Help => print!("{}", cli::HELP),
        // `ratatui::run` restores the terminal on exit and on panic.
        Command::Run => ratatui::run(|terminal| run(terminal, App::default()))?,
    }
    Ok(())
}

fn run(terminal: &mut DefaultTerminal, mut app: App) -> Result<()> {
    while !app.should_quit() {
        terminal.draw(|frame| app.view(frame))?;
        if event::poll(Duration::from_millis(250))?
            && let Event::Key(key) = event::read()?
            // Windows also reports key releases.
            && key.kind == KeyEventKind::Press
        {
            app.on_key(key.code);
        }
    }
    Ok(())
}
