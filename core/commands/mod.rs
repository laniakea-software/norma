pub mod api_keys;
pub mod auth;
pub mod biometrics;
pub mod config;
pub mod db;
pub mod examples;
pub mod mcp;

use std::path::PathBuf;

use serde::Deserialize;
use specta::Type;
use tauri::{AppHandle, Manager};

use crate::constants::CONFIG_FILE_NAME;
use crate::env::Env;
use crate::services::biometrics::BiometricError;
use crate::services::config::ConfigStore;
use crate::services::db::Database;
use crate::services::vault::VaultError;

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

thread_local! {
    /// Whether the current thread is running a command inside an MCP tool dispatch.
    /// Set by the generated `__mcp_dispatch__*` fns via [`McpDispatchGuard`].
    static MCP_DISPATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// Name of the API key behind the current MCP dispatch, when the call came through the MCP
    /// server (set by `call_tool` via [`McpKeyNameGuard`]); direct dispatch calls have none.
    static MCP_KEY_NAME: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// RAII guard marking the current thread as running an MCP tool dispatch, so dev logs can
/// distinguish MCP-originated calls (`[mcp]` prefix) from frontend ones (`[cmd]`).
/// Restores the previous value on drop, so nested guards behave.
#[doc(hidden)]
pub struct McpDispatchGuard {
    previous: bool,
}

impl McpDispatchGuard {
    #[doc(hidden)]
    pub fn new() -> Self {
        Self {
            previous: MCP_DISPATCH.with(|c| c.replace(true)),
        }
    }
}

impl Drop for McpDispatchGuard {
    fn drop(&mut self) {
        MCP_DISPATCH.with(|c| c.set(self.previous));
    }
}

/// Whether the current thread is inside an MCP tool dispatch. Exposed for tests.
#[doc(hidden)]
pub fn mcp_dispatch_active() -> bool {
    MCP_DISPATCH.with(|c| c.get())
}

/// RAII guard attaching an API key name to the current thread's MCP dispatch mark, so dev logs
/// show which key made the call (`[mcp:name]`). Restores the previous value on drop.
#[doc(hidden)]
pub struct McpKeyNameGuard {
    previous: Option<String>,
}

impl McpKeyNameGuard {
    #[doc(hidden)]
    pub fn new(name: String) -> Self {
        Self {
            previous: MCP_KEY_NAME.with(|c| c.replace(Some(name))),
        }
    }
}

impl Drop for McpKeyNameGuard {
    fn drop(&mut self) {
        MCP_KEY_NAME.with(|c| *c.borrow_mut() = self.previous.take());
    }
}

/// Name of the API key behind the current thread's MCP dispatch, if any. Exposed for tests.
#[doc(hidden)]
pub fn mcp_key_name() -> Option<String> {
    MCP_KEY_NAME.with(|c| c.borrow().clone())
}

/// Dev-log line prefix: `[cmd]` for frontend calls, `[mcp]` (magenta) inside an MCP tool
/// dispatch, `[mcp:name]` when the API key behind the call is known.
fn log_prefix() -> String {
    if !mcp_dispatch_active() {
        return "[cmd]".to_string();
    }
    match mcp_key_name() {
        Some(name) => colorize(&format!("[mcp:{name}]"), "1;35"),
        None => colorize("[mcp]", "1;35"),
    }
}

/// A command argument that must never appear in cleartext in logs (passwords, tokens).
///
/// `Debug` redacts the value, so the dev-only call logging below — which formats the argument
/// tuple with `{:?}` — prints `<redacted>` instead of the secret. `Display` is deliberately not
/// implemented, so an accidental `format!("{}", arg)` fails to compile rather than leaking.
/// Dereferences to `str` so command bodies use it like a `String`; deserializes from a plain
/// string and exports to TypeScript as `string`.
#[derive(Deserialize, Type)]
pub struct SecretString(#[specta(type = String)] String);

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl std::ops::Deref for SecretString {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Log the start of a command invocation (dev only). `args` is the tuple of the
/// command's data arguments; `State`/`AppHandle` are excluded by the macro. Secret-bearing
/// arguments use `SecretString`, whose `Debug` redacts the value.
pub(crate) fn log_command_start(name: &str, args: &dyn std::fmt::Debug) {
    if Env::current().is_dev() {
        eprintln!(
            "{} {} args={}",
            log_prefix(),
            colorize(name, "1;36"),
            colorize(&format!("{args:?}"), "2")
        );
    }
}

/// Log a successful `Result` return (dev only).
pub(crate) fn log_command_ok(name: &str, elapsed: std::time::Duration) {
    if Env::current().is_dev() {
        eprintln!(
            "{} {} -> {} in {}",
            log_prefix(),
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
            "{} {} -> {} in {}",
            log_prefix(),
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
            "{} {} -> {} in {}",
            log_prefix(),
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

/// Map a vault error to a command error string; the stable codes are what the
/// frontend maps to localized messages.
pub(crate) fn vault_err(e: VaultError) -> String {
    match e {
        VaultError::WrongPassword => "incorrect_password".to_string(),
        VaultError::PasswordRequired => "password_required".to_string(),
        VaultError::KeyFileMissing => "key_file_missing".to_string(),
        other => other.to_string(),
    }
}

/// Map a biometric error to a command error string; the stable codes are what the
/// frontend maps to localized messages and fallback behavior.
pub(crate) fn biometric_err(e: BiometricError) -> String {
    match e {
        BiometricError::NotEnrolled => "biometric_not_enrolled".to_string(),
        BiometricError::Cancelled => "biometric_cancelled".to_string(),
        BiometricError::Unavailable => "biometric_unavailable".to_string(),
        BiometricError::Unsupported => "biometric_unsupported".to_string(),
        BiometricError::Keychain(_) | BiometricError::Gate(_) => "biometric_error".to_string(),
        BiometricError::Vault(v) => vault_err(v),
    }
}
