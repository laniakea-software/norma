use norma_macros::app_command;

use std::path::PathBuf;

use tauri::{AppHandle, Manager};

use super::config_store;
use crate::constants::DB_FILE_NAME;
use crate::env::Env;
use crate::services::config::{Config, ConfigInput, ConfigUpdate};

/// Current config. Errors if none has been created yet (first run).
#[app_command]
#[specta::specta]
pub fn get_config(app: AppHandle) -> Result<Config, String> {
    let store = config_store(&app)?;
    store
        .load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "config not created yet".to_string())
}

/// First-run creation. `db_path` defaults to the OS app-data dir when omitted.
#[app_command]
#[specta::specta]
pub fn create_config(app: AppHandle, input: ConfigInput) -> Result<Config, String> {
    let store = config_store(&app)?;
    let default_db_path: PathBuf = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join(Env::current().name())
        .join(DB_FILE_NAME);
    let input = ConfigInput {
        db_path: input.db_path.map(|p| p.join(DB_FILE_NAME)),
        ..input
    };
    store.create(input, default_db_path).map_err(|e| e.to_string())
}

/// Apply a partial update to the existing config.
#[app_command]
#[specta::specta]
pub fn update_config(app: AppHandle, partial: ConfigUpdate) -> Result<Config, String> {
    let store = config_store(&app)?;
    let partial = ConfigUpdate {
        db_path: partial.db_path.map(|p| p.join(DB_FILE_NAME)),
        ..partial
    };
    store.update(partial).map_err(|e| e.to_string())
}
