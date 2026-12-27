use base64::Engine;
use getrandom::SysRng;
use rand_core::TryRng;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::models::api_key::{ApiKey, ApiKeyScope};

/// Pure, Tauri-free store for API keys, operating on a `&Connection`.
///
/// Only the SHA-256 hash of each token is persisted; the plaintext token is
/// generated here and shown once by the caller at creation time.
pub struct ApiKeyStore;

impl Default for ApiKeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiKeyStore {
    pub fn new() -> Self {
        Self
    }

    /// Generate a new random token: 32 bytes, base64url-encoded without padding (43 chars).
    pub fn generate_token() -> String {
        let mut bytes = [0u8; 32];
        SysRng.try_fill_bytes(&mut bytes).expect("failed to fill random bytes");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    }

    /// The SHA-256 hash of a token, hex-encoded. A fast hash is sufficient: tokens are
    /// high-entropy random values, and the hash lookup doubles as the revocation check.
    pub fn hash_token(token: &str) -> String {
        let digest = Sha256::digest(token.as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Insert a key row. `token_hash` is the hash of the plaintext token (see `hash_token`).
    pub fn create(
        &self,
        conn: &Connection,
        name: &str,
        scope: ApiKeyScope,
        token_hash: &str,
    ) -> Result<ApiKey, rusqlite::Error> {
        conn.execute(
            "INSERT INTO api_keys (name, token_hash, scope) VALUES (?1, ?2, ?3)",
            params![name, token_hash, scope],
        )?;
        self.get(conn, conn.last_insert_rowid() as i32)
    }

    /// The key row with the given id.
    fn get(&self, conn: &Connection, id: i32) -> Result<ApiKey, rusqlite::Error> {
        conn.query_row(
            "SELECT id, name, token_hash, scope, created_at, last_used_at FROM api_keys WHERE id = ?1",
            [id],
            Self::row_to_key,
        )
    }

    /// List all keys, oldest first.
    pub fn list(&self, conn: &Connection) -> Result<Vec<ApiKey>, rusqlite::Error> {
        let mut stmt =
            conn.prepare("SELECT id, name, token_hash, scope, created_at, last_used_at FROM api_keys ORDER BY id")?;
        let keys = stmt.query_map([], Self::row_to_key)?.collect::<Result<Vec<_>, _>>()?;
        Ok(keys)
    }

    /// Find a key by token hash (the auth lookup). `None` when the token is unknown or revoked.
    pub fn find_by_hash(&self, conn: &Connection, token_hash: &str) -> Result<Option<ApiKey>, rusqlite::Error> {
        conn.query_row(
            "SELECT id, name, token_hash, scope, created_at, last_used_at FROM api_keys WHERE token_hash = ?1",
            [token_hash],
            Self::row_to_key,
        )
        .optional()
    }

    /// Record a successful use of the key (last_used_at = now).
    pub fn touch(&self, conn: &Connection, id: i32) -> Result<(), rusqlite::Error> {
        conn.execute(
            "UPDATE api_keys SET last_used_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// Revoke (delete) a key. Returns whether the key existed.
    pub fn revoke(&self, conn: &Connection, id: i32) -> Result<bool, rusqlite::Error> {
        let n = conn.execute("DELETE FROM api_keys WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    fn row_to_key(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApiKey> {
        Ok(ApiKey {
            id: row.get(0)?,
            name: row.get(1)?,
            token_hash: row.get(2)?,
            scope: row.get(3)?,
            created_at: row.get(4)?,
            last_used_at: row.get(5)?,
        })
    }
}
