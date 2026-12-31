use norma_macros::app_command;

use tauri::{AppHandle, State};

use super::db::DbState;
use super::{config_store, db_path, vault_err, with_db, SecretString};
use crate::services::biometrics;
use crate::services::db::Database;
use crate::services::vault::{delete_key_file, generate_dek, read_key_file, unwrap_dek, wrap_dek, write_key_file};

/// Set the app password: generate a random DEK, wrap it with a key derived from the password,
/// write the sidecar key file, and encrypt the open database with the DEK.
///
/// This is a global action. `Database::set_password` replaces the database file, so the
/// connection is re-opened with the DEK afterwards. The sidecar is written before the database
/// is encrypted and removed again if the encryption fails, so a failure never leaves an
/// encrypted database without its key file. A fresh DEK invalidates any enrolled biometric
/// unlock: the keychain item is deleted and the config flag cleared.
#[app_command]
#[specta::specta]
pub fn set_password(app: AppHandle, state: State<DbState>, password: SecretString) -> Result<(), String> {
    let path = db_path(&app)?;
    let dek = generate_dek().map_err(vault_err)?;
    let key_file = wrap_dek(&dek, &password).map_err(vault_err)?;
    write_key_file(&path, &key_file).map_err(vault_err)?;
    if let Err(e) = with_db(&state, |db| db.set_password(&dek).map_err(|e| e.to_string())) {
        let _ = delete_key_file(&path);
        return Err(e);
    }
    let db = Database::open(&path, Some(&*dek)).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    // The DEK changed: any previously enrolled biometric item holds a stale DEK.
    let _ = biometrics::production_store().delete_dek();
    let store = config_store(&app)?;
    store.set_biometric_enabled(false).map_err(|e| e.to_string())?;
    store.set_password_enabled(true).map_err(|e| e.to_string())
}

/// Change the app password: unwrap the DEK with the current password, then re-wrap it with a
/// key derived from the new password (fresh salt) and rewrite the sidecar key file.
///
/// The database itself is never re-encrypted: the DEK is unchanged, so the open connection
/// stays valid and the database file is not touched.
#[app_command]
#[specta::specta]
pub fn update_password(app: AppHandle, current: SecretString, new_password: SecretString) -> Result<(), String> {
    let path = db_path(&app)?;
    let key_file = read_key_file(&path)
        .map_err(vault_err)?
        .ok_or_else(|| "key_file_missing".to_string())?;
    let dek = unwrap_dek(&key_file, &current).map_err(vault_err)?;
    let new_key_file = wrap_dek(&dek, &new_password).map_err(vault_err)?;
    write_key_file(&path, &new_key_file).map_err(vault_err)
}

/// Remove the app password: verify it by unwrapping the DEK, decrypt the open database,
/// delete the sidecar key file, and clear the config flag.
///
/// This is a global action. `Database::remove_password` replaces the database file, so the
/// connection is re-opened as plaintext afterwards. The sidecar is deleted only after the
/// decryption succeeds. Biometric unlock is dropped too: the plaintext database needs no DEK,
/// so the keychain item is deleted and the config flag cleared.
#[app_command]
#[specta::specta]
pub fn remove_password(app: AppHandle, state: State<DbState>, password: SecretString) -> Result<(), String> {
    let path = db_path(&app)?;
    let key_file = read_key_file(&path)
        .map_err(vault_err)?
        .ok_or_else(|| "key_file_missing".to_string())?;
    unwrap_dek(&key_file, &password).map_err(vault_err)?;
    with_db(&state, |db| db.remove_password().map_err(|e| e.to_string()))?;
    let db = Database::open(&path, None).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    delete_key_file(&path).map_err(vault_err)?;
    let _ = biometrics::production_store().delete_dek();
    let store = config_store(&app)?;
    store.set_biometric_enabled(false).map_err(|e| e.to_string())?;
    store.set_password_enabled(false).map_err(|e| e.to_string())
}
