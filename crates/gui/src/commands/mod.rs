//! Commands the web front-end invokes, one module per area (as the TUI's
//! `worker/`). Each one is listed in `main.rs` (`generate_handler!`),
//! declared in `build.rs` and granted in `capabilities/`
//! (`allow-<command>`, `_` written `-`), with a typed wrapper in
//! `ui/src/lib/api.ts`.

pub mod devices;
pub mod duplicates;
pub mod edit;
pub mod files;
pub mod import;
pub mod library;
pub mod metadata;
pub mod reader;
pub mod settings;

use exlibrust_core::BookFormat;
use serde::Serialize;

/// What the front-end shows about the application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct About {
    /// Application name.
    pub name: &'static str,
    /// Version of this build.
    pub version: &'static str,
    /// Formats the library opens (`epub`, `cbz`…).
    pub formats: Vec<BookFormat>,
}

/// Name, version and supported formats of this build.
#[tauri::command]
pub fn about() -> About {
    About {
        name: "exlibrust",
        version: env!("CARGO_PKG_VERSION"),
        formats: BookFormat::ALL.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_about_names_the_build_and_its_formats() {
        let about = about();
        assert_eq!(about.name, "exlibrust");
        assert_eq!(about.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(about.formats, BookFormat::ALL);
        let json = serde_json::to_value(&about).unwrap();
        assert_eq!(
            json["formats"],
            serde_json::json!(["epub", "cbz", "cbr", "cb7"])
        );
    }
}
