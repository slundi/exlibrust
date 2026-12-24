//! Settings: the configuration file, shown and opened in the default editor
//! (the GUI does not edit it: a writer would lose the template's comments),
//! and its reload. `[reader]`, `[colours]`, `[devices]` and the rename
//! pattern apply at once; the library folder, `[import]` and `[online]`
//! need a restart.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use exlibrust_core::Config;
use serde::Serialize;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use crate::{
    commands::library::{LibraryInfo, info},
    error::{CommandError, ErrorKind, reject},
    state::{AppState, ConfigSource, Live, blocking, lock},
};

/// Loads the configuration like the TUI (the default file is created with
/// a commented template when missing) and applies `--library`.
pub fn load_config(config: Option<&Path>, library: Option<PathBuf>) -> Result<(Config, PathBuf)> {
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

/// The configuration file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsFile {
    /// Its path.
    pub path: PathBuf,
    /// It exists (it may have been deleted since the start).
    pub exists: bool,
}

/// What a reload did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reloaded {
    /// The settings the front-end applies again.
    pub info: LibraryInfo,
    /// Sections changed in the file that apply at the next start only
    /// (`library`, `import`, `online`).
    pub restart: Vec<&'static str>,
}

/// Where the configuration comes from.
fn source(state: &AppState) -> Result<ConfigSource> {
    lock(&state.source)?
        .clone()
        .ok_or_else(|| reject(ErrorKind::Unavailable, "the configuration file is unknown"))
}

/// The configuration file and whether it exists.
pub fn file(state: &AppState) -> Result<SettingsFile> {
    let path = source(state)?.path;
    Ok(SettingsFile {
        exists: path.is_file(),
        path,
    })
}

/// Sections of `new` that differ from `old` and only apply at the start.
fn restart_needed(old: &Config, new: &Config) -> Vec<&'static str> {
    let mut sections = Vec::new();
    if old.library_path != new.library_path || old.library_mode != new.library_mode {
        sections.push("library");
    }
    if old.import != new.import {
        sections.push("import");
    }
    if old.online != new.online || old.api_keys != new.api_keys {
        sections.push("online");
    }
    sections
}

/// Reads the configuration file again and applies what can be applied at
/// once; an invalid file changes nothing (its error says where).
pub fn reload(state: &AppState) -> Result<Reloaded> {
    let mut source = source(state)?;
    let (config, _) = load_config(Some(&source.path), source.library.clone())?;
    let restart = restart_needed(&source.loaded, &config);
    state
        .library()?
        .set_pattern(config.library_pattern.clone())?;
    *state.live.write().map_err(|_| {
        anyhow::anyhow!("the settings are unusable after a crash in another task")
    })? = Live {
        reader: config.reader,
        colours: config.colours,
        profiles: config.devices.clone(),
    };
    log::info!(
        "configuration reloaded from {}{}",
        source.path.display(),
        if restart.is_empty() {
            String::new()
        } else {
            format!(", restart to apply [{}]", restart.join("], ["))
        }
    );
    source.loaded = config;
    *lock(&state.source)? = Some(source);
    Ok(Reloaded {
        info: info(state),
        restart,
    })
}

/// The configuration file.
#[tauri::command]
pub async fn settings_file(state: State<'_, AppState>) -> Result<SettingsFile, CommandError> {
    let state = state.inner().clone();
    blocking(move || file(&state)).await
}

/// Opens the configuration file in the default editor (written with the
/// commented template first if it was deleted).
#[tauri::command]
pub async fn open_settings<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let state = state.inner().clone();
    blocking(move || {
        let path = source(&state)?.path;
        Config::write_default(&path).with_context(|| format!("cannot write {}", path.display()))?;
        app.opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .with_context(|| format!("cannot open {}", path.display()))?;
        Ok(())
    })
    .await
}

/// Reads the configuration file again (see [`reload`]).
#[tauri::command]
pub async fn reload_settings(state: State<'_, AppState>) -> Result<Reloaded, CommandError> {
    let state = state.inner().clone();
    blocking(move || reload(&state)).await
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::Fixture;

    /// The fixture's state reading `file`, written with `text`.
    fn configured(fixture: &Fixture, text: &str) -> PathBuf {
        let path = fixture.dir.join("config.toml");
        fs::write(&path, text).unwrap();
        let (loaded, _) = load_config(Some(&path), Some(fixture.state.root.clone())).unwrap();
        *fixture.state.source.lock().unwrap() = Some(ConfigSource {
            path: path.clone(),
            library: Some(fixture.state.root.clone()),
            loaded,
        });
        path
    }

    #[test]
    fn test_file_needs_a_known_source() {
        let fixture = Fixture::new("settings-file");
        assert_eq!(
            CommandError::from(file(&fixture.state).unwrap_err()).kind,
            ErrorKind::Unavailable
        );
        let path = configured(&fixture, "");
        assert_eq!(
            file(&fixture.state).unwrap(),
            SettingsFile { path, exists: true }
        );
    }

    #[test]
    fn test_reload_applies_reader_and_colours_and_names_restart_sections() {
        let fixture = Fixture::new("settings-reload");
        let path = configured(&fixture, "[reader]\nmax_width = 60\n");
        let unchanged = reload(&fixture.state).unwrap();
        assert!(unchanged.restart.is_empty());
        assert_eq!(unchanged.info.reader.max_width, 60);

        fs::write(
            &path,
            "[reader]\nmax_width = 72\n[colours]\naccent = \"#112233\"\n[online]\ntimeout = 3\n[import]\nthumbnail_height = 100\n",
        )
        .unwrap();
        let reloaded = reload(&fixture.state).unwrap();
        assert_eq!(reloaded.info.reader.max_width, 72);
        assert_eq!(reloaded.info.colours.accent.as_deref(), Some("#112233"));
        assert_eq!(reloaded.restart, ["import", "online"]);
        assert_eq!(fixture.state.live().unwrap().reader.max_width, 72);
        // The `--library` option still wins over the file.
        assert_eq!(reloaded.info.root, fixture.state.root);
    }

    #[test]
    fn test_an_invalid_file_changes_nothing_and_says_where() {
        let fixture = Fixture::new("settings-invalid");
        let path = configured(&fixture, "[reader]\nmax_width = 60\n");
        reload(&fixture.state).unwrap();
        fs::write(&path, "[reader]\nmax_width = \"wide\"\n").unwrap();
        let error = format!("{:#}", reload(&fixture.state).unwrap_err());
        assert!(error.contains("config.toml:2:"), "{error}");
        assert_eq!(fixture.state.live().unwrap().reader.max_width, 60);
    }

    #[test]
    fn test_restart_needed_compares_the_start_only_sections() {
        let old = Config::new().unwrap();
        let mut new = old.clone();
        assert!(restart_needed(&old, &new).is_empty());
        new.library_path = "/elsewhere".into();
        new.api_keys.comic_vine = Some("key".into());
        assert_eq!(restart_needed(&old, &new), ["library", "online"]);
    }
}
