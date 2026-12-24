//! exlibrust-gui: the desktop front-end (Tauri 2) over `exlibrust-core`.
//!
//! Like the TUI, it only turns UI events into core calls and sends the
//! results back; the web side (`ui/`, Svelte) only renders. Commands are
//! declared in `build.rs` and granted by `capabilities/`; binary content
//! (covers, pages, chapter images) goes through the `exlibrust:` URI scheme
//! ([`protocol`]).

// No console window behind the GUI on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod commands;
mod error;
mod pages;
mod protocol;
mod state;
#[cfg(test)]
mod test_support;
mod theme;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use exlibrust_core::{Config, log_file};
use tauri::Manager;

use crate::{
    cli::Arguments,
    commands::{devices, duplicates, edit, import, library, metadata, reader},
    state::AppState,
};

/// The application set up on `base`: the real webview's builder, or the
/// mock one of the tests (`tauri::test::mock_builder`). The plugins are
/// only called from Rust commands: the webview gets no plugin permission.
fn app<R: tauri::Runtime>(base: tauri::Builder<R>) -> tauri::Builder<R> {
    protocol::register(base)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::DragDrop(drop) = event
                && let Some(state) = window.try_state::<AppState>()
            {
                import::forward_drop(&state, drop);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::about,
            library::library_info,
            library::books,
            library::book,
            library::save_metadata,
            library::set_locked,
            library::bulk_edit,
            library::remove_book,
            library::check_files,
            library::rename_preview,
            library::rename_files,
            library::write_metadata,
            library::write_metadata_many,
            edit::book_detail,
            edit::check_edit,
            edit::save_edit,
            edit::bulk_shared,
            edit::check_bulk,
            edit::save_bulk,
            edit::remove_books,
            import::import_books,
            import::sync_folder,
            import::pick_import_paths,
            import::pick_folder,
            import::watch_drops,
            reader::open_book,
            reader::read_chapter,
            reader::search_book,
            reader::chapter_matches,
            reader::comic_spread,
            reader::follow_link,
            reader::open_url,
            reader::save_progress,
            reader::add_bookmark,
            reader::remove_bookmark,
            reader::close_book,
            metadata::fetch_candidates,
            metadata::preview_match,
            metadata::apply_match,
            metadata::apply_candidate_cover,
            metadata::fetch_metadata_many,
            devices::devices,
            devices::estimate_send,
            devices::book_images,
            devices::send_book,
            devices::device_books,
            devices::remove_from_device,
            duplicates::scan_duplicates,
            duplicates::plan_merge,
            duplicates::merge_books,
            duplicates::dismiss_duplicates,
        ])
}

fn main() -> Result<()> {
    // `--help`, `--version` and usage errors exit here.
    let Arguments { config, library } = cli::parser().run();
    let (config, config_path) = load_config(config.as_deref(), library)?;
    let log_path = Config::gui_log_path()?;
    log_file::init(&log_path)
        .with_context(|| format!("cannot open the log file {}", log_path.display()))?;
    log::info!(
        "exlibrust-gui {} starting, configuration {}",
        env!("CARGO_PKG_VERSION"),
        config_path.display()
    );
    let state = AppState::open(config)?;
    let result = app(tauri::Builder::default())
        .manage(state)
        .run(tauri::generate_context!())
        .context("the window failed");
    log::info!("exlibrust-gui stopped");
    result
}

/// Loads the configuration like the TUI (the default file is created with
/// a commented template when missing) and applies `--library`.
fn load_config(config: Option<&Path>, library: Option<PathBuf>) -> Result<(Config, PathBuf)> {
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
        config.library_path = library;
    }
    Ok((config, config_path))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tauri::{
        ipc::{CallbackFn, InvokeBody},
        test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets},
        webview::InvokeRequest,
    };

    use super::*;
    use crate::test_support::Fixture;

    /// The commands declared in `build.rs`.
    fn declared() -> Vec<&'static str> {
        let build = include_str!("../build.rs");
        let list = build
            .split_once(".commands(&[")
            .and_then(|(_, rest)| rest.split_once("])"))
            .map(|(list, _)| list)
            .unwrap();
        list.split(',')
            .map(|name| name.trim().trim_matches('"'))
            .filter(|name| !name.is_empty())
            .collect()
    }

    fn invoke(
        webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
        command: &str,
        body: serde_json::Value,
    ) -> Result<tauri::ipc::InvokeResponseBody, serde_json::Value> {
        get_ipc_response(
            webview,
            InvokeRequest {
                cmd: command.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
    }

    #[test]
    fn test_every_declared_command_is_granted() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let granted: Vec<&str> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|permission| permission.as_str().unwrap())
            .collect();
        let declared = declared();
        assert_eq!(declared.len(), 51);
        let expected: Vec<String> = declared
            .iter()
            .map(|name| format!("allow-{}", name.replace('_', "-")))
            .collect();
        assert_eq!(granted, expected);
    }

    #[test]
    fn test_every_declared_command_has_a_typed_wrapper() {
        let api = include_str!("../ui/src/lib/api.ts");
        for command in declared() {
            assert!(
                api.contains(&format!("invoke(\"{command}\""))
                    || api.contains(&format!("invoke<About>(\"{command}\""))
                    || api.contains(&format!("invoke(\n    \"{command}\"")),
                "no wrapper for {command} in ui/src/lib/api.ts"
            );
        }
    }

    #[test]
    fn test_commands_are_reachable_over_ipc() {
        let fixture = Fixture::new("ipc");
        let app = app(mock_builder())
            .manage(fixture.state.clone())
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let about: serde_json::Value = invoke(&webview, "about", serde_json::json!({}))
            .unwrap()
            .deserialize()
            .unwrap();
        assert_eq!(about["name"], "exlibrust");

        let books: serde_json::Value = invoke(
            &webview,
            "books",
            serde_json::json!({ "query": { "search": null, "sort": "title", "descending": false }, "generation": 1 }),
        )
        .unwrap()
        .deserialize()
        .unwrap();
        assert_eq!(books["generation"], 1);
        assert_eq!(books["value"].as_array().unwrap().len(), 2);

        let error = invoke(&webview, "book", serde_json::json!({ "id": 999 })).unwrap_err();
        assert_eq!(error["kind"], "not_found");

        // Every declared command is registered: calling it without its
        // arguments fails on them, never as an unknown command.
        for command in declared() {
            if let Err(error) = invoke(&webview, command, serde_json::json!({})) {
                let message = error.to_string();
                assert!(
                    !message.contains("not found") || message.contains("kind"),
                    "{command}: {message}"
                );
            }
        }
        let unknown = invoke(&webview, "launch_rockets", serde_json::json!({})).unwrap_err();
        assert!(unknown.to_string().contains("not found"), "{unknown}");
    }

    #[test]
    fn test_load_config_applies_the_library_option() {
        let dir = std::env::temp_dir().join(format!("exlibrust-gui-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "[library]\npath = \"/somewhere\"\n").unwrap();
        let (config, config_path) = load_config(Some(&path), Some(dir.join("books"))).unwrap();
        assert_eq!(config.library_path, dir.join("books"));
        assert_eq!(config_path, path);
        let config = Config::load(&path).unwrap();
        assert_eq!(config.library_path, PathBuf::from("/somewhere"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
