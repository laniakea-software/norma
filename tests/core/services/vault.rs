use std::path::PathBuf;

use norma_lib::services::db::Database;
use norma_lib::services::vault::{
    delete_key_file, generate_dek, key_file_path, read_key_file, unlock_key, unwrap_dek, wrap_dek,
    wrap_dek_with_params, write_key_file, KdfParams, VaultError, KDF_PARAMS,
};

/// Fast params for tests: the default 64 MiB / 3-pass KDF takes ~1 s per derivation.
const FAST_KDF: KdfParams = KdfParams {
    m_cost: 32,
    t_cost: 1,
    p_cost: 1,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("norma-vault-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn default_kdf_params_are_the_hardened_ones() {
    assert_eq!(
        KDF_PARAMS,
        KdfParams {
            m_cost: 65_536,
            t_cost: 3,
            p_cost: 1
        }
    );
}

#[test]
fn generated_deks_are_random() {
    let a = generate_dek().unwrap();
    let b = generate_dek().unwrap();
    assert_ne!(*a, *b);
}

#[test]
fn wrap_then_unwrap_roundtrip() {
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    let unwrapped = unwrap_dek(&key_file, "hunter2").unwrap();
    assert_eq!(*unwrapped, *dek);
}

#[test]
fn wrap_then_unwrap_roundtrip_with_default_params() {
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek(&dek, "hunter2").unwrap();
    let unwrapped = unwrap_dek(&key_file, "hunter2").unwrap();
    assert_eq!(*unwrapped, *dek);
}

#[test]
fn unwrap_with_wrong_password_fails() {
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    assert!(matches!(unwrap_dek(&key_file, "wrong"), Err(VaultError::WrongPassword)));
}

#[test]
fn unwrap_with_tampered_ciphertext_fails() {
    let dek = generate_dek().unwrap();
    let mut key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    // Replace the first base64 char so the decoded ciphertext changes.
    let first = key_file.wrapped_dek.chars().next().unwrap();
    let replacement = if first == 'A' { 'B' } else { 'A' };
    key_file.wrapped_dek = format!("{replacement}{}", &key_file.wrapped_dek[1..]);
    assert!(unwrap_dek(&key_file, "hunter2").is_err());
}

#[test]
fn unwrap_rejects_unsupported_version() {
    let dek = generate_dek().unwrap();
    let mut key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    key_file.version = 99;
    assert!(matches!(
        unwrap_dek(&key_file, "hunter2"),
        Err(VaultError::UnsupportedVersion(99))
    ));
}

#[test]
fn key_file_path_appends_key_suffix() {
    let dir = temp_dir("path");
    let db_path = dir.join("norma.db");
    assert_eq!(key_file_path(&db_path), dir.join("norma.db.key"));
}

#[test]
fn read_key_file_returns_none_when_absent() {
    let dir = temp_dir("absent");
    assert!(read_key_file(&dir.join("norma.db")).unwrap().is_none());
}

#[test]
fn key_file_write_read_roundtrip_on_disk() {
    let dir = temp_dir("roundtrip");
    let db_path = dir.join("norma.db");
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    write_key_file(&db_path, &key_file).unwrap();
    let read = read_key_file(&db_path).unwrap().unwrap();
    assert_eq!(read, key_file);

    // The file on disk unwraps to the same DEK.
    let unwrapped = unwrap_dek(&read, "hunter2").unwrap();
    assert_eq!(*unwrapped, *dek);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(key_file_path(&db_path)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn delete_key_file_removes_it_and_ignores_absent() {
    let dir = temp_dir("delete");
    let db_path = dir.join("norma.db");
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    write_key_file(&db_path, &key_file).unwrap();
    delete_key_file(&db_path).unwrap();
    assert!(read_key_file(&db_path).unwrap().is_none());
    // Deleting again is not an error.
    delete_key_file(&db_path).unwrap();
}

#[test]
fn write_key_file_is_atomic_no_tmp_left_behind() {
    let dir = temp_dir("atomic");
    let db_path = dir.join("norma.db");
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    write_key_file(&db_path, &key_file).unwrap();
    assert!(!dir.join("norma.db.key.tmp").exists());
}

/// End-to-end envelope flow at service level, mirroring the command sequences:
/// set_password (DEK + sidecar, then encrypt), open_db (unwrap, then open),
/// update_password (re-wrap only), remove_password (decrypt, delete sidecar).
#[test]
fn envelope_flow_roundtrip_with_database() {
    let dir = temp_dir("envelope-db");
    let path = dir.join("norma.db");
    let count = |db: &Database| -> i64 {
        db.conn()
            .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
            .unwrap()
    };

    // set_password flow.
    let db = Database::open(&path, None).unwrap();
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    write_key_file(&path, &key_file).unwrap();
    db.set_password(&dek).unwrap();
    drop(db);
    assert!(Database::open(&path, None).is_err());

    // open_db flow: the sidecar unwraps the DEK that opens the database.
    let read = read_key_file(&path).unwrap().unwrap();
    let unwrapped = unwrap_dek(&read, "hunter2").unwrap();
    let db = Database::open(&path, Some(&*unwrapped)).unwrap();
    assert_eq!(count(&db), 0);

    // update_password flow: re-wrap only; the DEK (and thus the database) is unchanged.
    let new_key_file = wrap_dek_with_params(&unwrapped, "newpass", &FAST_KDF).unwrap();
    write_key_file(&path, &new_key_file).unwrap();
    let read = read_key_file(&path).unwrap().unwrap();
    assert!(unwrap_dek(&read, "hunter2").is_err());
    let unwrapped2 = unwrap_dek(&read, "newpass").unwrap();
    assert_eq!(*unwrapped2, *unwrapped);

    // remove_password flow: decrypt, delete the sidecar, open plaintext.
    db.remove_password().unwrap();
    drop(db);
    delete_key_file(&path).unwrap();
    let db = Database::open(&path, None).unwrap();
    assert_eq!(count(&db), 0);
}

#[test]
fn unlock_key_plaintext_without_sidecar() {
    let dir = temp_dir("unlock-plain");
    let path = dir.join("norma.db");
    let _db = Database::open(&path, None).unwrap();

    let (key, kf) = unlock_key(&path, None).unwrap();
    assert!(key.is_none() && kf.is_none());
}

#[test]
fn unlock_key_heals_stale_sidecar_on_plaintext_db() {
    let dir = temp_dir("unlock-stale");
    let path = dir.join("norma.db");
    let db = Database::open(&path, None).unwrap();
    // Stale sidecar: written by an interrupted set_password, database never encrypted.
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    write_key_file(&path, &key_file).unwrap();
    drop(db);

    // Even with a password supplied, the stale sidecar is deleted and the
    // plaintext database resolves to no key.
    let (key, kf) = unlock_key(&path, Some("hunter2")).unwrap();
    assert!(key.is_none() && kf.is_none());
    assert!(!key_file_path(&path).exists());
    assert!(Database::open(&path, None).is_ok());
}

#[test]
fn unlock_key_encrypted_db_paths() {
    let dir = temp_dir("unlock-enc");
    let path = dir.join("norma.db");
    let db = Database::open(&path, None).unwrap();
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();
    write_key_file(&path, &key_file).unwrap();
    db.set_password(&dek).unwrap();
    drop(db);

    assert!(matches!(unlock_key(&path, None), Err(VaultError::PasswordRequired)));
    assert!(matches!(
        unlock_key(&path, Some("wrong")),
        Err(VaultError::WrongPassword)
    ));
    let (key, kf) = unlock_key(&path, Some("hunter2")).unwrap();
    assert_eq!(*key.unwrap(), *dek);
    assert!(kf.is_some());
}

#[test]
fn unlock_key_encrypted_db_without_sidecar_is_key_file_missing() {
    let dir = temp_dir("unlock-nokey");
    let path = dir.join("norma.db");
    let db = Database::open(&path, None).unwrap();
    let dek = generate_dek().unwrap();
    db.set_password(&dek).unwrap();
    drop(db);
    // Encrypted file, no sidecar on disk: unrecoverable without the key file.
    assert!(matches!(
        unlock_key(&path, Some("hunter2")),
        Err(VaultError::KeyFileMissing)
    ));
}
