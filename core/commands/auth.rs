use norma_macros::app_command;

use tauri::{AppHandle, State};

use super::db::DbState;
use super::with_db;
use super::{config_store, db_path};
use crate::services::auth::{
    derive_db_encryption_key, hash_password, verify_password as verify_hash, KeychainPasswordStore, PasswordStore,
};
use crate::services::db::Database;

/// Set the app password: store its hash in the keychain and encrypt the open database with a key derived from it.
///
/// This is a global action. `set_password` replaces the database file, so the connection is re-opened with the new key
/// afterwards.
#[app_command]
#[specta::specta]
pub fn set_password(app: AppHandle, state: State<DbState>, password: String) -> Result<(), String> {
    let hash = hash_password(&password).map_err(|e| e.to_string())?;
    KeychainPasswordStore::new().set(&hash).map_err(|e| e.to_string())?;
    let key = derive_db_encryption_key(&password).map_err(|e| e.to_string())?;
    let path = db_path(&app)?;
    with_db(&state, |db| db.set_password(&key).map_err(|e| e.to_string()))?;
    let db = Database::open(&path, Some(&key)).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    config_store(&app)?
        .set_password_enabled(true)
        .map_err(|e| e.to_string())
}

/// Change the app password: verify the current one, re-encrypt the open database with a key derived from the new one,
/// and store the new hash in the keychain.
///
/// This is a global action. `update_password` re-encrypts the database in place (`PRAGMA rekey`), so the connection is
/// re-opened with the new key afterwards.
#[app_command]
#[specta::specta]
pub fn update_password(
    app: AppHandle,
    state: State<DbState>,
    current: String,
    new_password: String,
) -> Result<(), String> {
    let store = KeychainPasswordStore::new();
    let hash = store.get().map_err(|e| e.to_string())?;
    match hash {
        Some(h) if verify_hash(&current, &h).map_err(|e| e.to_string())? => {}
        _ => return Err("incorrect_password".to_string()),
    }
    let new_hash = hash_password(&new_password).map_err(|e| e.to_string())?;
    let new_key = derive_db_encryption_key(&new_password).map_err(|e| e.to_string())?;
    let path = db_path(&app)?;
    with_db(&state, |db| db.update_password(&new_key).map_err(|e| e.to_string()))?;
    // `update_password` re-encrypts in place, so re-open with the new key.
    let db = Database::open(&path, Some(&new_key)).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    store.set(&new_hash).map_err(|e| e.to_string())
}

/// Compare a plaintext password against the stored hash.
#[app_command]
#[specta::specta]
pub fn verify_password(password: String) -> Result<bool, String> {
    let store = KeychainPasswordStore::new();
    match store.get().map_err(|e| e.to_string())? {
        Some(hash) => verify_hash(&password, &hash).map_err(|e| e.to_string()),
        None => Ok(false),
    }
}

/// Remove the app password: verify it, decrypt the open database, and clear the keychain hash.
///
/// This is a global action. `remove_password` replaces the database file, so the connection is re-opened as plaintext
/// afterwards.
#[app_command]
#[specta::specta]
pub fn remove_password(app: AppHandle, state: State<DbState>, password: String) -> Result<(), String> {
    let store = KeychainPasswordStore::new();
    let hash = store.get().map_err(|e| e.to_string())?;
    match hash {
        Some(h) if verify_hash(&password, &h).map_err(|e| e.to_string())? => {}
        _ => return Err("incorrect_password".to_string()),
    }
    let path = db_path(&app)?;
    with_db(&state, |db| db.remove_password().map_err(|e| e.to_string()))?;
    // `remove_password` replaces the file, so re-open the plaintext database.
    let db = Database::open(&path, None).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    store.delete().map_err(|e| e.to_string())?;
    config_store(&app)?
        .set_password_enabled(false)
        .map_err(|e| e.to_string())
}
