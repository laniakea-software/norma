use norma_lib::commands::api_keys::validate_api_key_name;
use norma_lib::models::api_key::ApiKeyScope;
use norma_lib::services::api_keys::ApiKeyStore;

use crate::core::fixtures::TestDb;

#[test]
fn validate_api_key_name_trims_and_accepts() {
    assert_eq!(validate_api_key_name("  my key  ").unwrap(), "my key");
}

#[test]
fn validate_api_key_name_rejects_empty() {
    assert!(validate_api_key_name("").is_err());
    assert!(validate_api_key_name("   ").is_err());
}

#[test]
fn hash_token_matches_sha256_test_vector() {
    // Classic SHA-256("abc") vector — verifies the hash is real SHA-256, hex-encoded.
    assert_eq!(
        ApiKeyStore::hash_token("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn generate_token_is_url_safe_and_unique() {
    let a = ApiKeyStore::generate_token();
    let b = ApiKeyStore::generate_token();
    assert_eq!(a.len(), 43);
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    assert_ne!(a, b);
}

#[test]
fn create_list_find_touch_revoke_round_trip() {
    let db = TestDb::new("api-keys");
    let conn = db.db.conn();
    let store = ApiKeyStore::new();

    let token = ApiKeyStore::generate_token();
    let hash = ApiKeyStore::hash_token(&token);
    let key = store.create(conn, "my key", ApiKeyScope::Read, &hash).unwrap();
    assert_eq!(key.name, "my key");
    assert_eq!(key.scope, ApiKeyScope::Read);
    assert!(key.last_used_at.is_none());

    // list returns the key
    let keys = store.list(conn).unwrap();
    assert_eq!(keys.len(), 1);

    // find_by_hash finds it; an unknown hash returns None
    let found = store.find_by_hash(conn, &hash).unwrap().unwrap();
    assert_eq!(found.id, key.id);
    assert!(store
        .find_by_hash(conn, &ApiKeyStore::hash_token("nope"))
        .unwrap()
        .is_none());

    // touch sets last_used_at
    store.touch(conn, key.id).unwrap();
    let found = store.find_by_hash(conn, &hash).unwrap().unwrap();
    assert!(found.last_used_at.is_some());

    // revoke deletes; revoking again reports false; the hash lookup then fails
    assert!(store.revoke(conn, key.id).unwrap());
    assert!(!store.revoke(conn, key.id).unwrap());
    assert!(store.find_by_hash(conn, &hash).unwrap().is_none());
    assert!(store.list(conn).unwrap().is_empty());
}

#[test]
fn scope_round_trips_as_snake_case_discriminant() {
    let db = TestDb::new("api-key-scope");
    let conn = db.db.conn();
    let store = ApiKeyStore::new();

    let hash = ApiKeyStore::hash_token(&ApiKeyStore::generate_token());
    let key = store.create(conn, "writer", ApiKeyScope::Write, &hash).unwrap();
    let raw: String = conn
        .query_row("SELECT scope FROM api_keys WHERE id = ?1", [key.id], |r| r.get(0))
        .unwrap();
    assert_eq!(raw, "write");
    assert_eq!(store.list(conn).unwrap()[0].scope, ApiKeyScope::Write);
}

#[test]
fn token_hash_is_unique() {
    let db = TestDb::new("api-key-unique");
    let conn = db.db.conn();
    let store = ApiKeyStore::new();

    let hash = ApiKeyStore::hash_token(&ApiKeyStore::generate_token());
    store.create(conn, "a", ApiKeyScope::Read, &hash).unwrap();
    assert!(store.create(conn, "b", ApiKeyScope::Read, &hash).is_err());
}
