use norma_macros::app_command;

use std::sync::Mutex;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, State};

use super::{config_store, db_path};
use crate::services::auth::{
    derive_db_encryption_key, verify_password as verify_hash, KeychainPasswordStore, PasswordStore,
};
use crate::services::db::Database;

/// Managed state: the open database, or `None` until `open_db` is called.
pub type DbState = Mutex<Option<Database>>;

/// Open and migrate the database at the configured `db_path`, keeping it in state.
///
/// When a password is given, it is verified against the keychain hash and used to
/// derive the key that unlocks the encrypted database.
#[app_command]
#[specta::specta]
pub fn open_db(app: AppHandle, state: State<DbState>, password: Option<String>) -> Result<(), String> {
    let path = db_path(&app)?;
    let key = match password {
        Some(pw) => {
            let store = KeychainPasswordStore::new();
            let hash = store.get().map_err(|e| e.to_string())?;
            match hash {
                Some(h) if verify_hash(&pw, &h).map_err(|e| e.to_string())? => {
                    Some(derive_db_encryption_key(&pw).map_err(|e| e.to_string())?)
                }
                _ => return Err("incorrect_password".to_string()),
            }
        }
        None => None,
    };
    let db = Database::open(&path, key.as_ref()).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    let _ = app.emit(crate::constants::DB_OPENED_EVENT, ());
    Ok(())
}

#[derive(Serialize, Type)]
pub struct DbStatus {
    pub open: bool,
    pub encrypted: bool,
}

/// Report whether the database is open and whether it is password-encrypted.
#[app_command]
#[specta::specta]
pub fn get_db_status(app: AppHandle, state: State<DbState>) -> DbStatus {
    let open = state.lock().unwrap().is_some();
    let encrypted = config_store(&app)
        .ok()
        .and_then(|s| s.load().ok().flatten())
        .map(|c| c.password_enabled)
        .unwrap_or(false);
    DbStatus { open, encrypted }
}
