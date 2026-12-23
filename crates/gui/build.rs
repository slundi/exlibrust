//! Tauri build step: embeds the configuration (`tauri.conf.json`) and
//! declares the app's own commands, so capabilities grant them by name
//! (`allow-<command>`) instead of every command being callable by default.

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["about"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .unwrap_or_else(|error| panic!("tauri build step failed: {error:#}"));
}
