use norma_lib::services::auth::{hash_password, verify_password, InMemoryPasswordStore, PasswordStore};

#[test]
fn set_password_stores_hash_not_plaintext() {
    let store = InMemoryPasswordStore::new();
    let hash = hash_password("s3cret").unwrap();
    store.set(&hash).unwrap();

    let stored = store.get().unwrap().unwrap();
    assert_ne!(stored, "s3cret");
    assert!(verify_password("s3cret", &stored).unwrap());
}

#[test]
fn verify_password_true_for_correct_false_for_wrong() {
    let store = InMemoryPasswordStore::new();
    let hash = hash_password("correct").unwrap();
    store.set(&hash).unwrap();

    let stored = store.get().unwrap().unwrap();
    assert!(verify_password("correct", &stored).unwrap());
    assert!(!verify_password("wrong", &stored).unwrap());
}

#[test]
fn remove_password_clears_it() {
    let store = InMemoryPasswordStore::new();
    store.set(&hash_password("pw").unwrap()).unwrap();
    store.delete().unwrap();
    assert!(store.get().unwrap().is_none());
}
