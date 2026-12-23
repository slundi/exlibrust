//! Tests of the configuration parsing (moved unchanged from mod.rs).

use super::*;

fn error_message(content: &str) -> String {
    match Config::parse(content) {
        Err(Error::Config(message)) => message,
        other => panic!("expected a config error, got {other:?}"),
    }
}

#[test]
fn test_empty_and_template_give_defaults() {
    let defaults = Config::new().unwrap();
    assert_eq!(Config::parse("").unwrap(), defaults);
    assert_eq!(Config::parse(TEMPLATE).unwrap(), defaults);
    assert!(defaults.library_path.ends_with("library"));
    assert_eq!(defaults.library_mode, LibraryMode::Managed);
}

#[test]
fn test_sync_on_start_defaults_to_true_and_can_be_disabled() {
    assert!(Config::new().unwrap().library_sync);
    let config = Config::parse("[library]\nsync_on_start = false\n").unwrap();
    assert!(!config.library_sync);
    let message = error_message("[library]\nsync_on_start = \"yes\"\n");
    assert!(message.contains("sync_on_start"), "{message}");
}

#[test]
fn test_every_key_is_applied() {
    let config = Config::parse(
        r#"
            [library]
            path = "/srv/books"
            mode = "referenced"
            [import]
            skip_duplicates = false
            thumbnail_height = 256
            [limits]
            max_entries = 5
            max_entry_size = 1024
            max_metadata_size = 64
            [reader]
            max_width = 100
            margin = 0
            "#,
    )
    .unwrap();
    assert_eq!(config.library_path, PathBuf::from("/srv/books"));
    assert_eq!(config.library_mode, LibraryMode::Referenced);
    assert!(!config.import.skip_duplicates);
    assert_eq!(config.import.thumbnail_height, 256);
    assert_eq!(
        config.import.limits,
        Limits {
            max_entries: 5,
            max_entry_size: 1024,
            max_metadata_size: 64
        }
    );
    assert_eq!(
        config.reader,
        ReaderOptions {
            max_width: 100,
            margin: 0,
            ..ReaderOptions::default()
        }
    );
}

#[test]
fn test_colours_are_parsed() {
    let config =
        Config::parse("[colours]\naccent = \"magenta\"\nselection = 24\nerror = \"#ff0000\"")
            .unwrap();
    assert_eq!(
        config.colours,
        Colours {
            accent: Some(Colour::Magenta),
            selection: Some(Colour::Indexed(24)),
            error: Some(Colour::Rgb(255, 0, 0)),
            ..Colours::default()
        }
    );
    let message = error_message("[colours]\naccent = \"mauve\"");
    assert!(message.starts_with("2:11: colours.accent"), "{message}");
    assert!(error_message("[colours]\nmuted = 300").contains("0 to 255"));
    assert!(error_message("[colours]\nmuted = true").contains("colours.muted"));
    assert!(error_message("[colours]\nbackground = \"red\"").contains("colours.background"));
}

#[test]
fn test_key_bindings_keep_file_order_and_location() {
    let config = Config::parse(
        "[keys.library]\nquit = \"x\"\ndown = [\"j\", \"ctrl-n\"]\n[keys.epub]\nhelp = []",
    )
    .unwrap();
    let summary: Vec<_> = config
        .keys
        .iter()
        .map(|binding| {
            let keys: Vec<_> = binding.keys.iter().map(ToString::to_string).collect();
            format!(
                "{}.{}={} @{}",
                binding.context,
                binding.action,
                keys.join(","),
                binding.location
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            "library.quit=x @2:1",
            "library.down=j,ctrl-n @3:1",
            "epub.help= @5:1"
        ]
    );
}

#[test]
fn test_key_binding_errors_point_at_the_key() {
    let message = error_message("[keys.library]\nquit = \"ctrl-nope\"");
    assert!(
        message.starts_with("2:9: keys.library.quit: unknown key \"ctrl-nope\""),
        "{message}"
    );
    assert!(error_message("[keys.library]\nquit = [\"q\", 3]").contains("expected a key"));
    assert!(error_message("[keys]\nlibrary = 1").contains("must be a table"));
}

#[test]
fn test_home_is_expanded() {
    let config = Config::parse("[library]\npath = \"~/Books\"").unwrap();
    if let Some(home) = std::env::home_dir() {
        assert_eq!(config.library_path, home.join("Books"));
    }
}

#[test]
fn test_errors_point_at_line_and_column() {
    assert_eq!(
        error_message("[library]\nmode = \"copy\""),
        "2:9: library.mode: \"copy\" is not \"managed\" or \"referenced\""
    );
    assert!(error_message("[import]\nthumbnail_height = 2").starts_with("2:20: "));
    assert!(error_message("[import]\nskip_duplicates = 1").contains("true or false"));
    assert!(error_message("[library]\npath = 3").contains("must be a string"));
    assert!(error_message("library = 1").contains("must be a table"));
    assert!(error_message("[limits]\nmax_entries = \"many\"").contains("must be an integer"));
    assert!(error_message("[import]\nthumbnail_height = 99999999999").contains("too large"));
    assert!(error_message("[library\n").starts_with("1:"));
    assert!(error_message("[reader]\nmax_width = 10").contains("at least 20"));
    assert!(error_message("[reader]\nmargin = 70000").contains("too large"));
}

#[test]
fn test_page_separator_is_parsed() {
    assert!(
        !Config::new().unwrap().reader.page_separator,
        "off by default"
    );
    let config = Config::parse("[reader]\npage_separator = true").unwrap();
    assert!(config.reader.page_separator);
    assert_eq!(config.reader.max_width, 80, "others keep their default");
    let error = Config::parse("[reader]\npage_separator = 1").unwrap_err();
    assert!(error.to_string().contains("page_separator"), "{error}");
}

#[test]
fn test_reader_mouse_is_parsed() {
    assert!(Config::new().unwrap().reader.mouse, "on by default");
    let config = Config::parse("[reader]\nmouse = false").unwrap();
    assert!(!config.reader.mouse);
    let error = Config::parse("[reader]\nmouse = 'no'").unwrap_err();
    assert!(error.to_string().contains("mouse"), "{error}");
}

#[test]
fn test_library_pattern_is_parsed() {
    assert_eq!(Config::new().unwrap().library_pattern, Pattern::default());
    let config = Config::parse("[library]\npattern = '<title> - <author>[ (<isbn>)]'").unwrap();
    assert_eq!(
        config.library_pattern.as_str(),
        "<title> - <author>[ (<isbn>)]"
    );
}

#[test]
fn test_library_pattern_errors_point_at_the_value() {
    assert_eq!(
        error_message("[library]\npattern = \"<title\""),
        "2:12: library.pattern: column 1: unclosed `<`"
    );
    assert!(error_message("[library]\npattern = 3").contains("must be a string"));
}

#[test]
fn test_unknown_keys_are_rejected() {
    assert!(error_message("[books]").contains("unknown key `books`"));
    assert!(error_message("[import]\nskip = true").contains("unknown key `import.skip`"));
}

#[test]
fn test_load_and_write_default() {
    let dir = std::env::temp_dir().join(format!("exlibrust-config-{}", std::process::id()));
    let path = dir.join("nested").join("config.toml");
    assert_eq!(
        Config::load(&path).unwrap(),
        Config::new().unwrap(),
        "missing file = defaults"
    );
    assert!(Config::write_default(&path).unwrap());
    assert!(!Config::write_default(&path).unwrap(), "never overwrites");
    assert_eq!(Config::load(&path).unwrap(), Config::new().unwrap());

    fs::write(&path, "[library]\nmode = 1").unwrap();
    let message = Config::load(&path).unwrap_err().to_string();
    assert!(message.contains("config.toml:2:8:"), "{message}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_default_path_is_config_toml() {
    assert!(Config::default_path().unwrap().ends_with("config.toml"));
}

#[test]
fn test_log_path_is_exlibrust_log() {
    assert!(Config::log_path().unwrap().ends_with("exlibrust.log"));
}

#[test]
fn test_gui_log_path_is_next_to_the_tui_log() {
    let gui = Config::gui_log_path().unwrap();
    assert!(gui.ends_with("exlibrust-gui.log"));
    assert_eq!(gui.parent(), Config::log_path().unwrap().parent());
}

#[test]
fn test_expand_home_handles_bare_tilde_and_other_paths() {
    if let Some(home) = std::env::home_dir() {
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/a/b"), home.join("a/b"));
    }
    assert_eq!(expand_home("~user/x"), PathBuf::from("~user/x"));
    assert_eq!(expand_home("relative"), PathBuf::from("relative"));
}

#[test]
fn test_library_mouse_defaults_to_true_and_can_be_disabled() {
    assert!(Config::new().unwrap().library_mouse);
    let config = Config::parse("[library]\nmouse = false\n").unwrap();
    assert!(!config.library_mouse);
    assert!(config.reader.mouse, "the reader keeps its own setting");
    let message = error_message("[library]\nmouse = 1\n");
    assert!(message.contains("mouse"), "{message}");
}
