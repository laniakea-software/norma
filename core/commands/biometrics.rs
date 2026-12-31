use std::sync::Mutex;

use norma_macros::app_command;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};

use super::db::DbState;
use super::{biometric_err, config_store, db_path, vault_err, SecretString};
use crate::services::biometrics;
use crate::services::db::Database;
use crate::services::vault::read_key_file;

#[derive(Serialize, Type)]
pub struct BiometricStatus {
    pub supported: bool,
    pub enabled: bool,
    pub available: bool,
}

/// Report whether biometric unlock is supported on this platform, enabled in the config,
/// and usable right now (fingerprint enrolled, not locked out).
///
/// Deliberately does not read the keychain item or run the gate: both would trigger a
/// system Touch ID prompt just from opening the settings page. `available` uses the
/// LocalAuthentication preflight (canEvaluatePolicy), which never prompts. A needed
/// re-enrollment is otherwise discovered through `open_db_biometric` errors.
#[app_command]
#[specta::specta]
pub fn get_biometric_status(app: AppHandle) -> BiometricStatus {
    let enabled = config_store(&app)
        .ok()
        .and_then(|s| s.load().ok().flatten())
        .map(|c| c.biometric_enabled)
        .unwrap_or(false);
    BiometricStatus {
        supported: biometrics::supported(),
        enabled,
        available: biometrics::production_store().gate_available(),
    }
}

/// Enable biometric unlock: the password re-authenticates (it unwraps the DEK from the
/// sidecar key file), then the DEK is stored in a keychain item. Later unlocks show the
/// system Touch ID prompt (LocalAuthentication gate) before the item is read.
///
/// Requires password protection to be enabled.
#[app_command]
#[specta::specta]
pub fn enable_biometric_unlock(app: AppHandle, password: SecretString) -> Result<(), String> {
    let path = db_path(&app)?;
    let key_file = read_key_file(&path)
        .map_err(vault_err)?
        .ok_or_else(|| "key_file_missing".to_string())?;
    biometrics::enroll(biometrics::production_store(), &key_file, &password).map_err(biometric_err)?;
    config_store(&app)?
        .set_biometric_enabled(true)
        .map_err(|e| e.to_string())
}

/// Disable biometric unlock: delete the keychain item and clear the config flag.
///
/// No password required: this only removes a convenience factor, the password still
/// protects the database.
#[app_command]
#[specta::specta]
pub fn disable_biometric_unlock(app: AppHandle) -> Result<(), String> {
    biometrics::production_store().delete_dek().map_err(biometric_err)?;
    config_store(&app)?
        .set_biometric_enabled(false)
        .map_err(|e| e.to_string())
}

/// Serializes concurrent biometric unlocks: a duplicate caller (e.g. a StrictMode
/// double-effect in dev) waits for the first unlock, then sees the open database and
/// returns without showing a second system Touch ID prompt.
static BIOMETRIC_UNLOCK_SERIAL: Mutex<()> = Mutex::new(());

/// Open the database with the DEK read from the keychain item, after the system
/// Touch ID prompt (`reason` is the localized string shown in that prompt).
///
/// The prompt blocks on user interaction, so the work runs on a blocking thread.
/// Distinct error codes (`biometric_cancelled`, `biometric_not_enrolled`,
/// `biometric_unavailable`) let the frontend fall back to the password screen.
/// Calling it while the database is already open succeeds without prompting.
#[app_command]
#[specta::specta]
pub async fn open_db_biometric(app: AppHandle, reason: String) -> Result<(), String> {
    let path = db_path(&app)?;
    let config = config_store(&app)?
        .load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "config not created yet".to_string())?;
    if !config.biometric_enabled {
        return Err("biometric_not_enabled".to_string());
    }
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let _serial = BIOMETRIC_UNLOCK_SERIAL.lock().unwrap();
        let state = app_handle.state::<DbState>();
        if state.lock().unwrap().is_some() {
            // Already unlocked by a concurrent or earlier call: no second prompt.
            return Ok(());
        }
        let dek = biometrics::unlock(biometrics::production_store(), &reason).map_err(biometric_err)?;
        // A stale or wrong DEK fails here (migrations cannot run); surface it as unavailable
        // so the frontend falls back to the password screen.
        let db = Database::open(&path, Some(&*dek)).map_err(|_| "biometric_unavailable".to_string())?;
        *state.lock().unwrap() = Some(db);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(store) = config_store(&app) {
        let _ = store.set_password_enabled(true);
    }
    let _ = app.emit(crate::constants::DB_OPENED_EVENT, ());
    Ok(())
}
