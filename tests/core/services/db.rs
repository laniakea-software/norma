use std::path::PathBuf;

use norma_lib::services::auth::derive_db_encryption_key;
use norma_lib::services::db::Database;

use crate::core::fixtures::TestDb;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("norma-db-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn api_keys_count(db: &Database) -> i64 {
    db.conn()
        .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn open_creates_file_and_runs_initial_migration() {
    let fixture = TestDb::new("open");
    assert!(fixture.path().exists());

    // The initial migration (core/migrations/V202601010000__api_keys.sql) creates api_keys.
    let table_count: i64 = fixture
        .db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'api_keys'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 1, "initial migration should create api_keys");
    assert_eq!(api_keys_count(&fixture.db), 0);
}

#[test]
fn set_password_encrypts_database() {
    let dir = temp_dir("setpw");
    let path = dir.join("norma.db");
    let key = derive_db_encryption_key("hunter2").unwrap();

    let db = Database::open(&path, None).unwrap();
    db.set_password(&key).unwrap();
    drop(db);

    // Opening without the key fails; with the key it succeeds.
    assert!(Database::open(&path, None).is_err());
    let db2 = Database::open(&path, Some(&key)).unwrap();
    assert_eq!(api_keys_count(&db2), 0);
}

#[test]
fn remove_password_decrypts_database() {
    let dir = temp_dir("rmpw");
    let path = dir.join("norma.db");
    let key = derive_db_encryption_key("hunter2").unwrap();

    let db = Database::open(&path, None).unwrap();
    db.set_password(&key).unwrap();
    drop(db);

    // Open with the key, then remove the password.
    let db2 = Database::open(&path, Some(&key)).unwrap();
    db2.remove_password().unwrap();
    drop(db2);

    // Now it opens without a key.
    let db3 = Database::open(&path, None).unwrap();
    assert_eq!(api_keys_count(&db3), 0);
}

#[test]
fn derive_db_encryption_key_is_deterministic_and_32_bytes() {
    let a = derive_db_encryption_key("s3cret").unwrap();
    let b = derive_db_encryption_key("s3cret").unwrap();
    assert_eq!(a.len(), 32);
    assert_eq!(a, b);

    let c = derive_db_encryption_key("different").unwrap();
    assert_ne!(a, c);
}

#[test]
fn update_password_re_encrypts_in_place() {
    let dir = temp_dir("updatepw");
    let path = dir.join("norma.db");
    let key1 = derive_db_encryption_key("old-password").unwrap();
    let key2 = derive_db_encryption_key("new-password").unwrap();

    let db = Database::open(&path, None).unwrap();
    db.conn()
        .execute(
            "INSERT INTO api_keys (name, token_hash, scope) VALUES ('test', 'hash', 'read')",
            [],
        )
        .unwrap();
    db.set_password(&key1).unwrap();
    drop(db);

    // Reopen with key1, then re-encrypt with key2.
    let db2 = Database::open(&path, Some(&key1)).unwrap();
    db2.update_password(&key2).unwrap();
    drop(db2);

    // The old key no longer works; the new key does, and data is intact.
    assert!(Database::open(&path, Some(&key1)).is_err());
    let db3 = Database::open(&path, Some(&key2)).unwrap();
    let name: String = db3
        .conn()
        .query_row("SELECT name FROM api_keys WHERE token_hash = 'hash'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "test");
}

#[test]
fn relocate_moves_file_and_preserves_data() {
    let dir = temp_dir("relocate");
    let old_path = dir.join("norma.db");
    let new_dir = dir.join("new-location");
    let new_path = new_dir.join("norma.db");

    let db = Database::open(&old_path, None).unwrap();
    db.conn()
        .execute(
            "INSERT INTO api_keys (name, token_hash, scope) VALUES ('test', 'hash', 'read')",
            [],
        )
        .unwrap();

    let relocated = db.relocate(&new_path, None).unwrap();
    drop(relocated);

    // New file exists, old file removed, data intact after reopen.
    assert!(new_path.exists());
    assert!(!old_path.exists());
    let reopened = Database::open(&new_path, None).unwrap();
    let name: String = reopened
        .conn()
        .query_row("SELECT name FROM api_keys WHERE token_hash = 'hash'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "test");
}

#[test]
fn relocate_rejects_same_path() {
    let dir = temp_dir("relocate-same");
    let path = dir.join("norma.db");
    let db = Database::open(&path, None).unwrap();
    assert!(db.relocate(&path, None).is_err());
}
