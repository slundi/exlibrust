//! exlibrust-gui: the desktop front-end (Tauri 2) over `exlibrust-core`.
//!
//! Like the TUI, it only turns UI events into core calls and sends the
//! results back; the web side (`ui/`, Svelte) only renders. Commands are
//! declared in `build.rs` and granted by `capabilities/`.

// No console window behind the GUI on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

/// The application set up on `base`: the real webview's builder, or the
/// mock one of the tests (`tauri::test::mock_builder`).
fn app<R: tauri::Runtime>(base: tauri::Builder<R>) -> tauri::Builder<R> {
    base.invoke_handler(tauri::generate_handler![commands::about])
}

fn main() -> tauri::Result<()> {
    app(tauri::Builder::default()).run(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use tauri::{
        ipc::{CallbackFn, InvokeBody},
        test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets},
        webview::InvokeRequest,
    };

    use super::app;

    #[test]
    fn test_about_is_reachable_over_ipc() {
        let app = app(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let response = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "about".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .unwrap();
        let about: serde_json::Value = response.deserialize().unwrap();
        assert_eq!(about["name"], "exlibrust");
        assert_eq!(about["formats"][0], "epub");
    }
}
