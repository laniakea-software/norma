pub mod auth;
pub mod config;
pub mod db;

use std::path::PathBuf;

use tauri::{AppHandle, Manager};

use crate::constants::CONFIG_FILE_NAME;
use crate::env::Env;
use crate::services::config::ConfigStore;
use crate::services::db::Database;

use db::DbState;

/// Wrap `s` in an ANSI color unless `NO_COLOR` is set (see no-color.org).
///
/// TTY detection is deliberately avoided: `tauri dev` pipes the app's stderr
/// through the CLI, so `is_terminal()` is false there and would strip colors.
fn colorize(s: &str, code: &str) -> String {
    let no_color = std::env::var("NO_COLOR").map(|v| !v.is_empty()).unwrap_or(false);
    if no_color {
        s.to_string()
    } else {
        format!("\x1b[{code}m{s}\x1b[0m")
    }
}

/// Log the start of a command invocation (dev only). `args` is the tuple of the
/// command's data arguments; `State`/`AppHandle` are excluded by the macro.
pub(crate) fn log_command_start(name: &str, args: &dyn std::fmt::Debug) {
    if Env::current().is_dev() {
        eprintln!(
            "[cmd] {} args={}",
            colorize(name, "1;36"),
            colorize(&format!("{args:?}"), "2")
        );
    }
}

/// Log a successful `Result` return (dev only).
pub(crate) fn log_command_ok(name: &str, elapsed: std::time::Duration) {
    if Env::current().is_dev() {
        eprintln!(
            "[cmd] {} -> {} in {}",
            colorize(name, "1;36"),
            colorize("Ok", "32"),
            colorize(&format!("{elapsed:?}"), "2")
        );
    }
}

/// Log an `Err` return (dev only).
pub(crate) fn log_command_err(name: &str, err: &dyn std::fmt::Debug, elapsed: std::time::Duration) {
    if Env::current().is_dev() {
        eprintln!(
            "[cmd] {} -> {} in {}",
            colorize(name, "1;36"),
            colorize(&format!("Err({err:?})"), "31"),
            colorize(&format!("{elapsed:?}"), "2")
        );
    }
}

/// Log a non-`Result` return (dev only).
pub(crate) fn log_command_returned(name: &str, elapsed: std::time::Duration) {
    if Env::current().is_dev() {
        eprintln!(
            "[cmd] {} -> {} in {}",
            colorize(name, "1;36"),
            colorize("returned", "2"),
            colorize(&format!("{elapsed:?}"), "2")
        );
    }
}

/// Run `f` with the open database, or return an error if the database is not open.
///
/// The lock guard lives for the duration of the call, so `f` can borrow the database freely.
pub(crate) fn with_db<T>(state: &DbState, f: impl FnOnce(&Database) -> Result<T, String>) -> Result<T, String> {
    let guard = state.lock().unwrap();
    let db = guard.as_ref().ok_or_else(|| "database not open".to_string())?;
    f(db)
}

/// Build a `ConfigStore` for the app's config directory.
pub(crate) fn config_store(app: &AppHandle) -> Result<ConfigStore, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join(Env::current().name());
    Ok(ConfigStore::new(dir.join(CONFIG_FILE_NAME)))
}

/// Resolve the configured database path.
pub(crate) fn db_path(app: &AppHandle) -> Result<PathBuf, String> {
    let store = config_store(app)?;
    let config = store
        .load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "config not created yet".to_string())?;
    Ok(config.db_path)
}
