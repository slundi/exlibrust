//! Application state, key handling and rendering (Elm architecture:
//! `on_key` updates the state, `view` renders it).

use exlibrust_core::BookFormat;
use ratatui::{
    Frame,
    crossterm::event::KeyCode,
    layout::{Constraint, Layout},
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph},
};

/// Whole TUI state.
#[derive(Debug, Default)]
pub struct App {
    should_quit: bool,
}

impl App {
    /// `true` once the user asked to leave.
    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// Updates the state for a pressed key.
    pub fn on_key(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::Char('q') | KeyCode::Esc) {
            self.should_quit = true;
        }
    }

    /// Renders the current state.
    pub fn view(&self, frame: &mut Frame) {
        let [main_area, help_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(frame.area());

        let formats: Vec<_> = BookFormat::ALL
            .into_iter()
            .map(BookFormat::extension)
            .collect();
        let body = vec![
            Line::from("Your library is empty.".bold()),
            Line::from(format!("Supported formats: {}", formats.join(", ")).dim()),
        ];
        let library = Paragraph::new(body)
            .centered()
            .block(Block::bordered().title(" exlibrust ".bold().cyan()));
        frame.render_widget(library, main_area);

        let help = Line::from(vec![" q ".bold().cyan(), "quit".dim()]);
        frame.render_widget(Paragraph::new(help), help_area);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        terminal.draw(|frame| app.view(frame)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn test_quit_keys_set_should_quit() {
        for code in [KeyCode::Char('q'), KeyCode::Esc] {
            let mut app = App::default();
            app.on_key(code);
            assert!(app.should_quit(), "{code:?}");
        }
    }

    #[test]
    fn test_other_keys_are_ignored() {
        let mut app = App::default();
        app.on_key(KeyCode::Char('x'));
        app.on_key(KeyCode::Enter);
        assert!(!app.should_quit());
    }

    #[test]
    fn test_view_shows_title_formats_and_help() {
        let screen = render(&App::default());
        assert!(screen.contains("exlibrust"));
        assert!(screen.contains("Your library is empty."));
        assert!(screen.contains("epub, cbz, cbr, cb7"));
        assert!(screen.contains("quit"));
    }
}
