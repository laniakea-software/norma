use norma_macros::app_command;

use std::sync::Mutex;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, State};

use super::{config_store, db_path, vault_err, with_db, SecretString};
use crate::constants::DB_FILE_NAME;
use crate::services::config::ConfigUpdate;
use crate::services::db::Database;
use crate::services::vault::{delete_key_file, key_file_path, looks_encrypted, unlock_key, write_key_file};

/// Managed state: the open database, or `None` until `open_db` is called.
pub type DbState = Mutex<Option<Database>>;

/// Open and migrate the database at the configured `db_path`, keeping it in state.
///
/// When a sidecar key file exists next to the database, the password unwraps the DEK that
/// unlocks it; without a sidecar the database is plaintext and any password is ignored.
/// A stale sidecar next to a plaintext database (interrupted set/remove password) is healed
/// by `unlock_key`. The config flag is synced best-effort to the sidecar's presence, so a
/// flag drifted by an interrupted operation self-heals on the next launch.
#[app_command]
#[specta::specta]
pub fn open_db(app: AppHandle, state: State<DbState>, password: Option<SecretString>) -> Result<(), String> {
    let path = db_path(&app)?;
    let (key, key_file) = unlock_key(&path, password.as_deref()).map_err(vault_err)?;
    let db = Database::open(&path, key.as_deref()).map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    if let Ok(store) = config_store(&app) {
        let _ = store.set_password_enabled(key_file.is_some());
    }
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

#[derive(Serialize, Type)]
pub struct DbInspect {
    pub exists: bool,
    pub encrypted: bool,
    pub has_key_file: bool,
}

/// Inspect a folder for an existing database without opening it into state.
///
/// `exists` reports whether `path/<DB_FILE_NAME>` is present. `encrypted` is a heuristic: a plaintext
/// SQLite file answers a `sqlite_master` query, while an encrypted (or corrupt) file does not.
/// `has_key_file` reports whether the sidecar key file sits next to the database; it is the
/// authoritative signal that the database is password-protected.
#[app_command]
#[specta::specta]
pub fn inspect_db(path: String) -> DbInspect {
    let db_path = std::path::Path::new(&path).join(DB_FILE_NAME);
    if !db_path.exists() {
        return DbInspect {
            exists: false,
            encrypted: false,
            has_key_file: false,
        };
    }
    DbInspect {
        exists: true,
        encrypted: looks_encrypted(&db_path),
        has_key_file: key_file_path(&db_path).exists(),
    }
}

/// Open an existing database at `path/<DB_FILE_NAME>` and swap it into state.
///
/// Used by the welcome tour to reuse a database the user already has (e.g. copied to a new
/// machine, sidecar key file included). When a sidecar sits next to the database, the password
/// unwraps the DEK; without one the file is opened as plaintext. The existing database is never
/// re-encrypted here. The config flag is synced to the sidecar's presence.
#[app_command]
#[specta::specta]
pub fn open_existing_db(
    app: AppHandle,
    state: State<DbState>,
    path: String,
    password: Option<SecretString>,
) -> Result<(), String> {
    let db_path = std::path::Path::new(&path).join(DB_FILE_NAME);
    if !db_path.exists() {
        return Err("database file not found".to_string());
    }
    let (key, key_file) = unlock_key(&db_path, password.as_deref()).map_err(vault_err)?;
    let db = Database::open(&db_path, key.as_deref()).map_err(|e| e.to_string())?;
    // Confirm the database is readable (migrations already ran; this verifies the key is correct).
    db.conn()
        .query_row("SELECT 1", [], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?;
    config_store(&app)?
        .set_password_enabled(key_file.is_some())
        .map_err(|e| e.to_string())?;
    *state.lock().unwrap() = Some(db);
    let _ = app.emit(crate::constants::DB_OPENED_EVENT, ());
    Ok(())
}

/// Relocate the database file to `new_dir`, keeping the same file name.
///
/// The file is copied (never moved in place) so the original stays intact until the copy is
/// verified open; the old file is removed only after the new database is confirmed working.
/// The sidecar key file travels with the database: it is copied to the new folder first, and
/// the old one is deleted only after the move succeeds.
///
/// When password protection is enabled, the current password is required: it unwraps the DEK
/// needed to reopen the copy for verification.
#[app_command]
#[specta::specta]
pub fn move_db(
    app: AppHandle,
    state: State<DbState>,
    new_dir: String,
    password: Option<SecretString>,
) -> Result<(), String> {
    let new_path = std::path::Path::new(&new_dir).join(DB_FILE_NAME);
    let path = db_path(&app)?;
    let (key, key_file) = unlock_key(&path, password.as_deref()).map_err(vault_err)?;

    // Copy the sidecar first so the new folder is complete even if the move is interrupted.
    if let Some(kf) = &key_file {
        write_key_file(&new_path, kf).map_err(vault_err)?;
    }
    let new_db = match with_db(&state, |db| {
        db.relocate(&new_path, key.as_deref()).map_err(|e| e.to_string())
    }) {
        Ok(db) => db,
        Err(e) => {
            if key_file.is_some() {
                let _ = delete_key_file(&new_path);
            }
            return Err(e);
        }
    };
    *state.lock().unwrap() = Some(new_db);
    if key_file.is_some() {
        delete_key_file(&path).map_err(vault_err)?;
    }

    config_store(&app)?
        .update(ConfigUpdate {
            db_path: Some(new_path),
            language: None,
            theme: None,
            user_name: None,
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}
