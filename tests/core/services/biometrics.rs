use std::sync::Mutex;

use norma_lib::services::biometrics::{
    dek_from_vec, deleted, enroll, map_gate_status, map_status, supported, unlock, BiometricError, BiometricStore,
};
use norma_lib::services::vault::{generate_dek, wrap_dek_with_params, KdfParams, VaultError, DEK_LEN};
use zeroize::Zeroizing;

/// Fast params for tests: the default 64 MiB / 3-pass KDF takes ~1 s per derivation.
const FAST_KDF: KdfParams = KdfParams {
    m_cost: 32,
    t_cost: 1,
    p_cost: 1,
};

/// In-memory fake of the keychain store. Never touches the real keychain or LocalAuthentication,
/// so tests cannot trigger system Touch ID prompts.
#[derive(Default)]
struct FakeStore {
    item: Mutex<Option<Vec<u8>>>,
    fail_store: Mutex<bool>,
    fail_gate: Mutex<bool>,
    calls: Mutex<Vec<&'static str>>,
}

impl FakeStore {
    fn failing() -> Self {
        Self {
            item: Mutex::new(None),
            fail_store: Mutex::new(true),
            fail_gate: Mutex::new(false),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn gate_failing() -> Self {
        Self {
            fail_gate: Mutex::new(true),
            ..Self::default()
        }
    }
}

impl BiometricStore for FakeStore {
    fn store_dek(&self, dek: &[u8; DEK_LEN]) -> Result<(), BiometricError> {
        self.calls.lock().unwrap().push("store");
        if *self.fail_store.lock().unwrap() {
            return Err(BiometricError::Unsupported);
        }
        *self.item.lock().unwrap() = Some(dek.to_vec());
        Ok(())
    }

    fn read_dek(&self) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError> {
        self.calls.lock().unwrap().push("read");
        match &*self.item.lock().unwrap() {
            Some(bytes) => dek_from_vec(bytes.clone()),
            None => Err(BiometricError::NotEnrolled),
        }
    }

    fn delete_dek(&self) -> Result<(), BiometricError> {
        self.calls.lock().unwrap().push("delete");
        *self.item.lock().unwrap() = None;
        Ok(())
    }

    fn evaluate_gate(&self, _reason: &str) -> Result<(), BiometricError> {
        self.calls.lock().unwrap().push("gate");
        if *self.fail_gate.lock().unwrap() {
            return Err(BiometricError::Cancelled);
        }
        Ok(())
    }

    fn gate_available(&self) -> bool {
        !*self.fail_gate.lock().unwrap()
    }
}

#[test]
fn supported_matches_the_platform() {
    assert_eq!(supported(), cfg!(target_os = "macos"));
}

#[test]
fn map_status_maps_known_codes() {
    assert!(matches!(map_status(-25300), BiometricError::NotEnrolled));
    assert!(matches!(map_status(-128), BiometricError::Cancelled));
    assert!(matches!(map_status(-25308), BiometricError::Unavailable));
    assert!(matches!(map_status(-25293), BiometricError::Unavailable));
    assert!(matches!(map_status(-999), BiometricError::Keychain(-999)));
}

#[test]
fn map_gate_status_maps_la_error_codes() {
    // Cancel and "use password" fall back to the password screen silently.
    assert!(matches!(map_gate_status(-2), BiometricError::Cancelled));
    assert!(matches!(map_gate_status(-3), BiometricError::Cancelled));
    assert!(matches!(map_gate_status(-4), BiometricError::Cancelled));
    assert!(matches!(map_gate_status(-9), BiometricError::Cancelled));
    // Biometry problems surface as unavailable.
    assert!(matches!(map_gate_status(-1), BiometricError::Unavailable));
    assert!(matches!(map_gate_status(-5), BiometricError::Unavailable));
    assert!(matches!(map_gate_status(-6), BiometricError::Unavailable));
    assert!(matches!(map_gate_status(-7), BiometricError::Unavailable));
    assert!(matches!(map_gate_status(-8), BiometricError::Unavailable));
    assert!(matches!(map_gate_status(-999), BiometricError::Gate(-999)));
}

#[test]
fn deleted_tolerates_a_missing_item() {
    assert!(deleted(Ok(())).is_ok());
    assert!(deleted(Err(-25300)).is_ok());
    assert!(matches!(deleted(Err(-128)), Err(BiometricError::Cancelled)));
}

#[test]
fn dek_from_vec_validates_length() {
    let dek = generate_dek().unwrap();
    let parsed = dek_from_vec(dek.to_vec()).unwrap();
    assert_eq!(*parsed, *dek);
    assert!(matches!(
        dek_from_vec(vec![0u8; 16]),
        Err(BiometricError::Keychain(-50))
    ));
}

#[test]
fn enroll_stores_the_unwrapped_dek() {
    let store = FakeStore::default();
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    enroll(&store, &key_file, "hunter2").unwrap();

    let stored = store.read_dek().unwrap();
    assert_eq!(*stored, *dek);
}

#[test]
fn enroll_with_wrong_password_stores_nothing() {
    let store = FakeStore::default();
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    let result = enroll(&store, &key_file, "wrong");

    assert!(matches!(result, Err(BiometricError::Vault(VaultError::WrongPassword))));
    assert!(matches!(store.read_dek(), Err(BiometricError::NotEnrolled)));
}

#[test]
fn enroll_propagates_store_failures() {
    let store = FakeStore::failing();
    let dek = generate_dek().unwrap();
    let key_file = wrap_dek_with_params(&dek, "hunter2", &FAST_KDF).unwrap();

    let result = enroll(&store, &key_file, "hunter2");

    assert!(matches!(result, Err(BiometricError::Unsupported)));
}

#[test]
fn read_dek_on_empty_store_is_not_enrolled() {
    let store = FakeStore::default();
    assert!(matches!(store.read_dek(), Err(BiometricError::NotEnrolled)));
}

#[test]
fn unlock_runs_the_gate_before_reading() {
    let store = FakeStore::default();
    let dek = generate_dek().unwrap();
    store.store_dek(&dek).unwrap();
    store.calls.lock().unwrap().clear();

    let unlocked = unlock(&store, "unlock your database").unwrap();

    assert_eq!(*unlocked, *dek);
    assert_eq!(*store.calls.lock().unwrap(), vec!["gate", "read"]);
}

#[test]
fn unlock_does_not_read_when_the_gate_fails() {
    let store = FakeStore::gate_failing();
    let dek = generate_dek().unwrap();
    store.store_dek(&dek).unwrap();
    store.calls.lock().unwrap().clear();

    let result = unlock(&store, "unlock your database");

    assert!(matches!(result, Err(BiometricError::Cancelled)));
    assert_eq!(*store.calls.lock().unwrap(), vec!["gate"]);
}
