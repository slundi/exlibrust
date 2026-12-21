//! Reader tests with key bindings from the configuration.

use std::sync::Arc;

use exlibrust_core::config::{KeyBinding, KeyChord};

use super::*;
use crate::keymap::Keymap;

fn keymap(bindings: &[(&str, &str, &[&str])]) -> Arc<Keymap> {
    let bindings: Vec<_> = bindings
        .iter()
        .map(|(context, action, keys)| KeyBinding {
            context: (*context).to_owned(),
            action: (*action).to_owned(),
            keys: keys
                .iter()
                .map(|key| KeyChord::parse(key).unwrap())
                .collect(),
            location: "1:1".to_owned(),
        })
        .collect();
    Arc::new(Keymap::from_bindings(&bindings).unwrap())
}

#[test]
fn test_epub_uses_configured_keys() {
    let keys = keymap(&[
        ("epub", "next_page", &["x"]),
        ("epub", "help", &["F1"]),
        ("epub", "bookmark", &[]),
    ]);
    let mut reader = reading().with_keymap(keys);
    press(&mut reader, KeyCode::Char(' '));
    assert_eq!(epub(&reader).page, 0, "Space is no longer bound");
    press(&mut reader, KeyCode::Char('x'));
    assert_eq!(epub(&reader).page, 1);
    assert!(screen(&reader, 100, 10).contains("F1 help"), "status hint");

    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("No bookmarks yet"));

    press(&mut reader, KeyCode::F(1));
    let rendered = screen(&reader, 100, 20);
    assert!(rendered.contains("Reader keys"), "{rendered}");
    let rows: Vec<String> = rendered
        .chars()
        .collect::<Vec<_>>()
        .chunks(100)
        .map(|row| row.iter().collect())
        .collect();
    let next_page = rows
        .iter()
        .find(|row| row.contains("next page"))
        .expect("next page in the help");
    assert!(next_page.contains("│x  "), "{next_page}");
    press(&mut reader, KeyCode::Esc);
    assert_eq!(
        press(&mut reader, KeyCode::Esc),
        Outcome::Close,
        "Esc stays fixed"
    );
}

#[test]
fn test_epub_scroll_keys_are_configurable() {
    let keys = keymap(&[
        ("epub", "scroll_down", &["e"]),
        ("epub", "scroll_up", &["y"]),
    ]);
    let mut reader = reading().with_keymap(keys);
    press(&mut reader, KeyCode::Char('j'));
    assert_eq!(epub(&reader).top, 0, "j is no longer bound");
    press(&mut reader, KeyCode::Char('e'));
    press(&mut reader, KeyCode::Char('e'));
    assert_eq!(epub(&reader).top, 2);
    press(&mut reader, KeyCode::Char('y'));
    assert_eq!(epub(&reader).top, 1);

    press(&mut reader, KeyCode::Char('?'));
    let rendered = screen(&reader, 100, 20);
    let scroll = rendered
        .lines()
        .find(|row| row.contains("one line down / up"))
        .expect("scrolling in the help");
    assert!(scroll.contains("│e  y  "), "{scroll}");
}

#[test]
fn test_comic_rebinding_steals_default_keys() {
    let keys = keymap(&[("comic", "page_right", &["l"]), ("comic", "close", &["x"])]);
    let mut reader =
        Reader::new(opened_comic(5, false), SCREEN, ReaderOptions::default()).with_keymap(keys);
    reader.take_requests();
    press(&mut reader, KeyCode::Char('l'));
    let requests = reader.take_requests();
    let Some(Request::PageView(view)) = requests.last() else {
        panic!("`l` turns the page now: {requests:?}");
    };
    assert_eq!(view.pages, vec![1]);
    press(&mut reader, KeyCode::Right);
    assert!(reader.take_requests().is_empty(), "→ was replaced");
    press(&mut reader, KeyCode::Char('b'));
    assert!(screen(&reader, 100, 10).contains("press m to add one"));
    assert_eq!(press(&mut reader, KeyCode::Char('q')), Outcome::Stay);
    assert_eq!(press(&mut reader, KeyCode::Char('x')), Outcome::Close);
}
