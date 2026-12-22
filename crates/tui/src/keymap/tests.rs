//! Key bindings tests: defaults, configuration overrides, help and labels.

use super::{help::HelpEntry, *};

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn binding(context: &str, action: &str, keys: &[&str]) -> KeyBinding {
    KeyBinding {
        context: context.to_owned(),
        action: action.to_owned(),
        keys: keys
            .iter()
            .map(|key| KeyChord::parse(key).unwrap())
            .collect(),
        location: "7:1".to_owned(),
    }
}

fn all_defaults_parse<A: Action>() {
    for action in A::ALL {
        for key in action.default_keys() {
            assert!(KeyChord::parse(key).is_some(), "{} {key}", action.name());
        }
    }
}

fn no_default_conflicts<A: Action + std::fmt::Debug>() {
    let bindings = Bindings::<A>::default();
    for (index, (key, action)) in bindings.entries.iter().enumerate() {
        assert!(
            bindings.entries[..index]
                .iter()
                .all(|(other, _)| other != key),
            "{key} bound twice ({action:?})"
        );
    }
}

fn help_covers_every_action<A: Action + std::fmt::Debug>(entries: &[HelpEntry<A>]) {
    for action in A::ALL {
        assert!(
            entries.iter().any(|entry| entry.actions.contains(action)),
            "{action:?} missing from the help"
        );
    }
}

#[test]
fn test_defaults_parse_and_do_not_conflict() {
    all_defaults_parse::<LibraryAction>();
    all_defaults_parse::<EpubAction>();
    all_defaults_parse::<ComicAction>();
    no_default_conflicts::<LibraryAction>();
    no_default_conflicts::<EpubAction>();
    no_default_conflicts::<ComicAction>();
}

#[test]
fn test_help_lists_every_action() {
    help_covers_every_action(LIBRARY_HELP);
    help_covers_every_action(EPUB_HELP);
    help_covers_every_action(COMIC_HELP);
}

#[test]
fn test_default_library_keys() {
    let keys = Keymap::default().library;
    assert_eq!(
        keys.action(press(KeyCode::Char('j'))),
        Some(LibraryAction::Down)
    );
    assert_eq!(
        keys.action(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT)),
        Some(LibraryAction::Last)
    );
    assert_eq!(
        keys.action(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
        Some(LibraryAction::PageDown)
    );
    assert_eq!(
        keys.action(press(KeyCode::Char('d'))),
        Some(LibraryAction::Remove)
    );
    assert_eq!(keys.action(press(KeyCode::Char('x'))), None);
    assert_eq!(keys.action(press(KeyCode::Null)), None);
    assert_eq!(keys.label(LibraryAction::PageDown), "PgDn ^d ^f");
    assert_eq!(keys.first(LibraryAction::Import).as_deref(), Some("i"));
}

#[test]
fn test_binding_replaces_defaults_and_steals_keys() {
    let keymap = Keymap::from_bindings(&[binding("library", "edit", &["d", "F2"])]).unwrap();
    let keys = keymap.library;
    assert_eq!(
        keys.action(press(KeyCode::Char('d'))),
        Some(LibraryAction::Edit)
    );
    assert_eq!(keys.action(press(KeyCode::F(2))), Some(LibraryAction::Edit));
    assert_eq!(
        keys.action(press(KeyCode::Char('e'))),
        None,
        "old key freed"
    );
    assert_eq!(keys.label(LibraryAction::Remove), "Del", "lost `d`");
    assert_eq!(keymap.epub, Bindings::default(), "other screens untouched");
}

#[test]
fn test_empty_binding_unbinds() {
    let keymap = Keymap::from_bindings(&[binding("comic", "spread", &[])]).unwrap();
    assert_eq!(keymap.comic.action(press(KeyCode::Char('d'))), None);
    assert_eq!(keymap.comic.first(ComicAction::Spread), None);
    let lines = help_lines(&keymap.comic, COMIC_HELP);
    assert!(lines.iter().all(|(_, text)| *text != "double pages"));
}

#[test]
fn test_binding_errors() {
    let error = Keymap::from_bindings(&[binding("reader", "quit", &["q"])]).unwrap_err();
    assert_eq!(
        error,
        "7:1: keys.reader: unknown screen (expected library, epub or comic)"
    );
    let error = Keymap::from_bindings(&[binding("epub", "fly", &["q"])]).unwrap_err();
    assert!(error.starts_with("7:1: keys.epub.fly: unknown action (expected one of: close,"));
    let error = Keymap::from_bindings(&[
        binding("comic", "fit", &["x"]),
        binding("comic", "zoom_in", &["y", "x"]),
    ])
    .unwrap_err();
    assert_eq!(
        error,
        "7:1: keys.comic.zoom_in: \"x\" is already bound to fit"
    );
}

#[test]
fn test_chord_of_events() {
    let shifted_tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(chord(shifted_tab), KeyChord::parse("BackTab"));
    let shifted_up = KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT);
    assert_eq!(chord(shifted_up), KeyChord::parse("shift-Up"));
    let alt = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT);
    assert_eq!(chord(alt), KeyChord::parse("alt-x"));
    for (code, text) in [
        (KeyCode::Enter, "Enter"),
        (KeyCode::Esc, "Esc"),
        (KeyCode::Tab, "Tab"),
        (KeyCode::Backspace, "Backspace"),
        (KeyCode::Delete, "Delete"),
        (KeyCode::Insert, "Insert"),
        (KeyCode::Left, "Left"),
        (KeyCode::Right, "Right"),
        (KeyCode::Down, "Down"),
        (KeyCode::Home, "Home"),
        (KeyCode::End, "End"),
        (KeyCode::PageUp, "PageUp"),
    ] {
        assert_eq!(chord(press(code)), KeyChord::parse(text), "{text}");
    }
    assert_eq!(chord(press(KeyCode::CapsLock)), None);
}

#[test]
fn test_labels() {
    let labels: Vec<_> = [
        "Space",
        "Enter",
        "Esc",
        "Tab",
        "BackTab",
        "Backspace",
        "Delete",
        "Insert",
        "Up",
        "Down",
        "Left",
        "Right",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "F3",
        "ctrl-alt-x",
        "shift-Up",
    ]
    .iter()
    .map(|text| label(KeyChord::parse(text).unwrap()))
    .collect();
    assert_eq!(
        labels.join(" "),
        "Space Enter Esc Tab S-Tab ⌫ Del Ins ↑ ↓ ← → Home End PgUp PgDn F3 ^M-x S-↑"
    );
}

#[test]
fn test_help_lines_and_hints() {
    let keymap = Keymap::default();
    let lines = help_lines(&keymap.library, LIBRARY_HELP);
    assert_eq!(lines[0], ("Enter".to_owned(), "read the selected book"));
    assert!(lines.contains(&("j ↓  k ↑".to_owned(), "move")));
    assert!(lines.contains(&("Esc".to_owned(), "clear the search, or quit")));
    assert!(lines.contains(&("q  ^c".to_owned(), "quit")));
    let hints = hints(
        &keymap.epub,
        &[(EpubAction::Close, "close"), (EpubAction::Help, "help")],
    );
    assert_eq!(hints, [("q".to_owned(), "close"), ("?".to_owned(), "help")]);
}

fn labels_round_trip<A: Action>() {
    let bindings = Bindings::<A>::default();
    for (chord, action) in &bindings.entries {
        let text = label(*chord);
        let event = key_of_label(&text).unwrap_or_else(|| panic!("{} {text}", action.name()));
        assert_eq!(super::chord(event), Some(*chord), "{text}");
    }
}

#[test]
fn test_key_of_label_reverses_every_default_label() {
    labels_round_trip::<LibraryAction>();
    labels_round_trip::<EpubAction>();
    labels_round_trip::<ComicAction>();
    for text in ["^r", "M-x", "S-↓", "S-Tab", "F5", "^", "⌫", "Ins", "Home"] {
        let event = key_of_label(text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(label(super::chord(event).unwrap()), text);
    }
}

#[test]
fn test_key_of_label_refuses_several_keys() {
    for text in ["j k", "Tab ↑↓", "↑↓", "any key", "", " ", "Fx"] {
        assert_eq!(key_of_label(text), None, "{text}");
    }
    assert_eq!(
        key_of_label("^d"),
        Some(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL))
    );
}
