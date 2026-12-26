use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::env::Env;
use crate::migrations;

/// Errors produced by the database layer.
#[derive(Debug)]
pub enum DbError {
    Open(rusqlite::Error),
    Migrate(refinery::Error),
    Sql(rusqlite::Error),
    Io(io::Error),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Open(e) => write!(f, "failed to open database: {e}"),
            DbError::Migrate(e) => write!(f, "failed to run migrations: {e}"),
            DbError::Sql(e) => write!(f, "database error: {e}"),
            DbError::Io(e) => write!(f, "database file error: {e}"),
        }
    }
}

impl std::error::Error for DbError {}

/// A SQLCipher-encrypted SQLite database.
///
/// Pure and Tauri-free, mirroring `config.rs`/`auth.rs`. The connection is
/// `Send` but not `Sync`, so callers must guard it (e.g. behind a `Mutex`).
pub struct Database {
    conn: Connection,
    path: PathBuf,
}

impl Database {
    /// Open (creating the file if absent) and migrate the database at `path`.
    ///
    /// When `key` is given, the connection is opened with that raw 32-byte key
    /// via SQLCipher's `PRAGMA key`, gating access to the encrypted file.
    pub fn open(path: &Path, key: Option<&[u8; 32]>) -> Result<Self, DbError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(DbError::Io)?;
        }
        let conn = Connection::open(path).map_err(DbError::Open)?;
        if let Some(key) = key {
            conn.pragma_update(None, "key", hex_key(key)).map_err(DbError::Sql)?;
        }
        // SQLite defaults foreign keys off per-connection; enforce them.
        conn.pragma_update(None, "foreign_keys", true).map_err(DbError::Sql)?;
        let mut db = Self {
            conn,
            path: path.to_path_buf(),
        };
        db.migrate()?;
        Ok(db)
    }

    /// Run the embedded refinery migrations.
    pub fn migrate(&mut self) -> Result<(), DbError> {
        let result = migrations::migrations::runner().run(&mut self.conn);
        if let Err(e) = &result {
            // Surface the full refinery error in dev so a failing migration is visible in `bin/dev`
            // instead of being swallowed by the frontend's welcome-flow fallback.
            if Env::current().is_dev() {
                eprintln!("[db] migration failed: {e}");
            }
        }
        result.map(|_| ()).map_err(DbError::Migrate)
    }

    /// Access to the underlying connection (e.g. for queries).
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Encrypt the plaintext database with `key`.
    ///
    /// SQLCipher cannot `PRAGMA rekey` a plaintext database, so the current contents are exported into a
    /// new encrypted file which then replaces the original. The caller must re-open the database afterwards.
    pub fn set_password(&self, key: &[u8; 32]) -> Result<(), DbError> {
        let tmp = self.path.with_extension("encrypted.tmp");
        let _ = std::fs::remove_file(&tmp);
        self.conn
            .execute_batch(&format!(
                "ATTACH DATABASE '{}' AS encrypted KEY \"{}\";",
                tmp.display(),
                hex_key(key)
            ))
            .map_err(DbError::Sql)?;
        self.conn
            .execute_batch("SELECT sqlcipher_export('encrypted');")
            .map_err(DbError::Sql)?;
        self.conn
            .execute_batch("DETACH DATABASE encrypted;")
            .map_err(DbError::Sql)?;
        self.swap_in(&tmp)
    }

    /// Decrypt the encrypted database.
    ///
    /// SQLCipher cannot `PRAGMA rekey` to an empty key, so the decrypted contents are exported into a new
    /// plaintext file which then replaces the original. The caller must re-open the database afterwards.
    pub fn remove_password(&self) -> Result<(), DbError> {
        let tmp = self.path.with_extension("plaintext.tmp");
        let _ = std::fs::remove_file(&tmp);
        self.conn
            .execute_batch(&format!("ATTACH DATABASE '{}' AS plaintext KEY '';", tmp.display()))
            .map_err(DbError::Sql)?;
        self.conn
            .execute_batch("SELECT sqlcipher_export('plaintext');")
            .map_err(DbError::Sql)?;
        self.conn
            .execute_batch("DETACH DATABASE plaintext;")
            .map_err(DbError::Sql)?;
        self.swap_in(&tmp)
    }

    /// Re-encrypt the already-encrypted database with `new_key` (SQLCipher `PRAGMA rekey`).
    ///
    /// The connection is already open with the current key, so `PRAGMA rekey` re-encrypts in place in a single
    /// operation. The caller must re-open the database afterwards.
    pub fn update_password(&self, new_key: &[u8; 32]) -> Result<(), DbError> {
        self.conn
            .pragma_update(None, "rekey", hex_key(new_key))
            .map_err(DbError::Sql)
    }

    /// Relocate the database file to `new_path`, returning the opened database at the new location.
    ///
    /// The file is copied (never moved in place) so the original stays intact until the copy is verified open. The old
    /// file is removed only after the new database is confirmed working. On any failure the copy is cleaned up and
    /// nothing changes. `key` is the encryption key (if any) needed to reopen the copy for verification.
    pub fn relocate(&self, new_path: &Path, key: Option<&[u8; 32]>) -> Result<Database, DbError> {
        if new_path == self.path {
            return Err(DbError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "new path is the same as the current one",
            )));
        }
        if let Some(parent) = new_path.parent() {
            std::fs::create_dir_all(parent).map_err(DbError::Io)?;
        }
        let tmp = new_path.with_extension("move.tmp");
        let _ = std::fs::remove_file(&tmp);
        std::fs::copy(&self.path, &tmp).map_err(DbError::Io)?;
        std::fs::File::open(&tmp)
            .and_then(|f| f.sync_all())
            .map_err(DbError::Io)?;
        std::fs::rename(&tmp, new_path).map_err(DbError::Io)?;
        // Confirm the copy opens (and migrates) before touching the original.
        let new_db = match Database::open(new_path, key) {
            Ok(db) => db,
            Err(e) => {
                let _ = std::fs::remove_file(new_path);
                return Err(e);
            }
        };
        // The copy is verified; remove the original.
        let _ = std::fs::remove_file(&self.path);
        Ok(new_db)
    }

    /// Durably replace the database file with `tmp` (already fully written).
    ///
    /// The temp file is flushed to disk before the swap. The original is first moved to a `.bak` backup so it survives
    /// a failed swap, and the backup is removed only once the new file is in place.
    fn swap_in(&self, tmp: &Path) -> Result<(), DbError> {
        std::fs::File::open(tmp)
            .and_then(|f| f.sync_all())
            .map_err(DbError::Io)?;
        let bak = self.path.with_extension("bak");
        let _ = std::fs::remove_file(&bak);
        std::fs::rename(&self.path, &bak).map_err(DbError::Io)?;
        if let Err(e) = std::fs::rename(tmp, &self.path) {
            // Restore the original so the database is not left missing.
            let _ = std::fs::rename(&bak, &self.path);
            return Err(DbError::Io(e));
        }
        let _ = std::fs::remove_file(&bak);
        Ok(())
    }
}

/// Format a raw key as SQLCipher's quoted hex literal, e.g. `x'<64 hex>'`.
fn hex_key(key: &[u8; 32]) -> String {
    let mut s = String::with_capacity(66);
    s.push_str("x'");
    for byte in key {
        s.push_str(&format!("{byte:02x}"));
    }
    s.push('\'');
    s
}
