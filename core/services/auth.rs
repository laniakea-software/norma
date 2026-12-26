use std::error::Error;
use std::sync::Mutex;

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

use crate::constants::{DB_KEY_SALT, KEYCHAIN_APP_PASSWORD, KEYCHAIN_SERVICE};

/// Abstraction over the OS keychain so tests can use an in-memory fake.
pub trait PasswordStore {
    fn set(&self, hash: &str) -> Result<(), Box<dyn Error>>;
    fn get(&self) -> Result<Option<String>, Box<dyn Error>>;
    fn delete(&self) -> Result<(), Box<dyn Error>>;
}

/// Backed by OS keychain (macOS Keychain / Windows Credential Manager / Linux Secret Service) via the `keyring` crate
pub struct KeychainPasswordStore {
    entry: keyring::Entry,
}

impl KeychainPasswordStore {
    pub fn new() -> Self {
        Self {
            entry: keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_APP_PASSWORD)
                .expect("failed to create keychain entry"),
        }
    }
}

impl Default for KeychainPasswordStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PasswordStore for KeychainPasswordStore {
    fn set(&self, hash: &str) -> Result<(), Box<dyn Error>> {
        self.entry.set_password(hash)?;
        Ok(())
    }

    fn get(&self) -> Result<Option<String>, Box<dyn Error>> {
        match self.entry.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Box::new(e)),
        }
    }

    fn delete(&self) -> Result<(), Box<dyn Error>> {
        self.entry.delete_credential()?;
        Ok(())
    }
}

/// In-memory fake for tests.
#[derive(Default)]
pub struct InMemoryPasswordStore {
    hash: Mutex<Option<String>>,
}

impl InMemoryPasswordStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PasswordStore for InMemoryPasswordStore {
    fn set(&self, hash: &str) -> Result<(), Box<dyn Error>> {
        *self.hash.lock().unwrap() = Some(hash.to_string());
        Ok(())
    }

    fn get(&self) -> Result<Option<String>, Box<dyn Error>> {
        Ok(self.hash.lock().unwrap().clone())
    }

    fn delete(&self) -> Result<(), Box<dyn Error>> {
        *self.hash.lock().unwrap() = None;
        Ok(())
    }
}

/// Hash a plaintext password into a PHC string (argon2id).
pub fn hash_password(password: &str) -> Result<String, Box<dyn Error>> {
    let hash = Argon2::default().hash_password(password.as_bytes())?;
    Ok(hash.to_string())
}

/// Constant-time comparison of a plaintext password against a stored PHC hash.
pub fn verify_password(password: &str, hash: &str) -> Result<bool, Box<dyn Error>> {
    Ok(Argon2::default().verify_password(password.as_bytes(), hash).is_ok())
}

/// Derive the 32-byte SQLCipher raw key from a password (argon2id).
///
/// The key is never stored — it is re-derived on demand each time the password is supplied.
/// This is separate from the verification hash in the keychain.
pub fn derive_db_encryption_key(password: &str) -> Result<[u8; 32], Box<dyn Error>> {
    let params = Params::new(19_456, 2, 1, Some(32))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon2.hash_password_into(password.as_bytes(), DB_KEY_SALT, &mut key)?;
    Ok(key)
}
