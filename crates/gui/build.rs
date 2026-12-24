//! Tauri build step: embeds the configuration (`tauri.conf.json`) and
//! declares the app's own commands, so capabilities grant them by name
//! (`allow-<command>`, `_` written `-`) instead of every command being
//! callable by default. Keep the list in step with `generate_handler!` in
//! `src/main.rs` and `capabilities/default.json` (a test checks both).

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "about",
        "library_info",
        "books",
        "book",
        "save_metadata",
        "set_locked",
        "bulk_edit",
        "remove_book",
        "check_files",
        "rename_preview",
        "rename_files",
        "write_metadata",
        "write_metadata_many",
        "book_detail",
        "check_edit",
        "save_edit",
        "bulk_shared",
        "check_bulk",
        "save_bulk",
        "remove_books",
        "import_books",
        "sync_folder",
        "pick_import_paths",
        "pick_folder",
        "watch_drops",
        "open_book",
        "read_chapter",
        "search_book",
        "chapter_matches",
        "comic_spread",
        "follow_link",
        "open_url",
        "save_progress",
        "add_bookmark",
        "remove_bookmark",
        "close_book",
        "fetch_candidates",
        "preview_match",
        "apply_match",
        "apply_candidate_cover",
        "fetch_metadata_many",
        "devices",
        "estimate_send",
        "book_images",
        "send_book",
        "device_books",
        "remove_from_device",
        "scan_duplicates",
        "plan_merge",
        "merge_books",
        "dismiss_duplicates",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .unwrap_or_else(|error| panic!("tauri build step failed: {error:#}"));
}
