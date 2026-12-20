//! Library screen tests with key bindings from the configuration.

use exlibrust_core::config::{KeyBinding, KeyChord};

use super::{
    update_tests::{loaded, press, screen},
    *,
};

fn keymap(bindings: &[(&str, &[&str])]) -> Keymap {
    let bindings: Vec<_> = bindings
        .iter()
        .map(|(action, keys)| KeyBinding {
            context: "library".to_owned(),
            action: (*action).to_owned(),
            keys: keys
                .iter()
                .map(|key| KeyChord::parse(key).unwrap())
                .collect(),
            location: "1:1".to_owned(),
        })
        .collect();
    Keymap::from_bindings(&bindings).unwrap()
}

#[test]
fn test_configured_keys_replace_the_defaults() {
    let mut app = loaded();
    app.set_keymap(keymap(&[("quit", &["x"]), ("down", &["ctrl-n"])]));
    press(&mut app, KeyCode::Char('q'));
    assert!(!app.should_quit(), "q is no longer bound");
    let selected = app.selected;
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.selected, selected, "j is no longer bound");
    app.on_key_event(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL));
    assert_eq!(app.selected, Some(1));
    press(&mut app, KeyCode::Char('x'));
    assert!(app.should_quit());
}

#[test]
fn test_hints_and_help_show_the_configured_keys() {
    let mut app = loaded();
    app.set_keymap(keymap(&[
        ("import", &["F2"]),
        ("help", &["h"]),
        ("send", &[]),
    ]));
    let rendered = screen(&app, 120, 24);
    assert!(rendered.contains("F2 import"), "{rendered}");
    assert!(!rendered.contains("send"), "unbound actions have no hint");
    press(&mut app, KeyCode::Char('h'));
    let rendered = screen(&app, 120, 24);
    assert!(rendered.contains("F2"), "{rendered}");
    assert!(!rendered.contains("send to an e-reader"), "{rendered}");
}

#[test]
fn test_empty_library_names_the_import_key() {
    let mut app = App::default();
    app.set_keymap(keymap(&[("import", &["a"])]));
    assert!(screen(&app, 60, 10).contains("Press a to import books."));
    app.set_keymap(keymap(&[("import", &[])]));
    assert!(screen(&app, 60, 10).contains("exlibrust import"));
}

#[test]
fn test_escape_still_clears_the_search_then_quits() {
    let mut app = loaded();
    app.set_keymap(keymap(&[("search", &["f"])]));
    press(&mut app, KeyCode::Char('f'));
    assert!(matches!(app.mode, Mode::Search(_)));
    app.mode = Mode::Browse;
    app.query.search = Some("dune".to_owned());
    press(&mut app, KeyCode::Esc);
    assert!(app.query.search.is_none() && !app.should_quit());
    press(&mut app, KeyCode::Esc);
    assert!(app.should_quit());
}
