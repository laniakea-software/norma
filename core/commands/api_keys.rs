use norma_macros::app_command;

use serde::Serialize;
use specta::Type;
use tauri::State;

use super::db::DbState;
use super::with_db;
use crate::models::api_key::{ApiKeyInfo, ApiKeyScope};
use crate::services::api_keys::ApiKeyStore;

/// A freshly created API key: public metadata plus the plaintext token.
/// The token is returned once, at creation only; only its SHA-256 hash is stored.
#[derive(Serialize, Type)]
pub struct CreatedApiKey {
    pub key: ApiKeyInfo,
    pub token: String,
}

/// Validate and normalize a key name: trimmed, non-empty.
pub fn validate_api_key_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("key name cannot be empty".to_string());
    }
    Ok(name.to_string())
}

/// Create an API key. Returns the plaintext token once — it cannot be recovered later.
#[app_command]
#[specta::specta]
pub fn create_api_key(state: State<DbState>, name: String, scope: ApiKeyScope) -> Result<CreatedApiKey, String> {
    let name = validate_api_key_name(&name)?;
    with_db(&state, |db| {
        let store = ApiKeyStore::new();
        let token = ApiKeyStore::generate_token();
        let hash = ApiKeyStore::hash_token(&token);
        let key = store
            .create(db.conn(), &name, scope, &hash)
            .map_err(|e| e.to_string())?;
        Ok(CreatedApiKey {
            key: ApiKeyInfo::from(key),
            token,
        })
    })
}

/// List all API keys (metadata only; token hashes never leave the backend).
#[app_command]
#[specta::specta]
pub fn list_api_keys(state: State<DbState>) -> Result<Vec<ApiKeyInfo>, String> {
    with_db(&state, |db| {
        let keys = ApiKeyStore::new().list(db.conn()).map_err(|e| e.to_string())?;
        Ok(keys.into_iter().map(ApiKeyInfo::from).collect())
    })
}

/// Revoke (delete) an API key. Returns whether the key existed.
#[app_command]
#[specta::specta]
pub fn revoke_api_key(state: State<DbState>, id: i32) -> Result<bool, String> {
    with_db(&state, |db| {
        ApiKeyStore::new().revoke(db.conn(), id).map_err(|e| e.to_string())
    })
}
