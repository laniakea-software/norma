use std::fmt;

use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
use crate::constants::KEYCHAIN_SERVICE;
use crate::services::vault::{unwrap_dek, KeyFile, VaultError, DEK_LEN};

/// Keychain account of the DEK item (the service is `KEYCHAIN_SERVICE`). The item identity is
/// deliberately not tied to the database path: a moved database keeps the same DEK.
#[cfg(target_os = "macos")]
const KEYCHAIN_ACCOUNT: &str = "db_dek";

// Security.framework status codes (SecBase.h). Stable ABI constants, defined here because
// security-framework-sys does not expose all of them.
const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_PARAM: i32 = -50;

// LocalAuthentication LAError codes (LAError.h). Stable ABI constants, defined here because
// the objc2 bindings are macOS-only while the mapping is unit-tested on every platform.
const LA_ERROR_AUTHENTICATION_FAILED: i32 = -1;
const LA_ERROR_USER_CANCEL: i32 = -2;
const LA_ERROR_USER_FALLBACK: i32 = -3;
const LA_ERROR_SYSTEM_CANCEL: i32 = -4;
const LA_ERROR_PASSCODE_NOT_SET: i32 = -5;
const LA_ERROR_BIOMETRY_NOT_AVAILABLE: i32 = -6;
const LA_ERROR_BIOMETRY_NOT_ENROLLED: i32 = -7;
const LA_ERROR_BIOMETRY_LOCKOUT: i32 = -8;
const LA_ERROR_APP_CANCEL: i32 = -9;

/// Errors produced by the biometric store and the enrollment flow.
#[derive(Debug)]
pub enum BiometricError {
    /// No keychain item exists (never enrolled, or the item was deleted).
    NotEnrolled,
    /// The user dismissed the system Touch ID prompt (or chose the password fallback).
    Cancelled,
    /// The item exists but biometry cannot unlock it right now (not enrolled, locked out,
    /// too many failed attempts, or the stored DEK no longer opens the database).
    Unavailable,
    /// Biometric unlock is not supported on this platform or machine.
    Unsupported,
    /// A keychain failure, with the raw Security.framework status code.
    Keychain(i32),
    /// A LocalAuthentication gate failure, with the raw LAError code.
    Gate(i32),
    /// The password did not unwrap the DEK during enrollment.
    Vault(VaultError),
}

impl fmt::Display for BiometricError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BiometricError::NotEnrolled => write!(f, "biometric unlock not enrolled"),
            BiometricError::Cancelled => write!(f, "biometric prompt cancelled"),
            BiometricError::Unavailable => write!(f, "biometric unlock unavailable"),
            BiometricError::Unsupported => write!(f, "biometric unlock not supported"),
            BiometricError::Keychain(code) => write!(f, "keychain error: {code}"),
            BiometricError::Gate(code) => write!(f, "biometric gate error: {code}"),
            BiometricError::Vault(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BiometricError {}

/// Map a raw Security.framework status code to a `BiometricError`. Exposed for tests.
#[doc(hidden)]
pub fn map_status(code: i32) -> BiometricError {
    match code {
        ERR_SEC_ITEM_NOT_FOUND => BiometricError::NotEnrolled,
        ERR_SEC_USER_CANCELED => BiometricError::Cancelled,
        ERR_SEC_INTERACTION_NOT_ALLOWED | ERR_SEC_AUTH_FAILED => BiometricError::Unavailable,
        other => BiometricError::Keychain(other),
    }
}

/// Map a raw LocalAuthentication LAError code to a `BiometricError`. Exposed for tests.
#[doc(hidden)]
pub fn map_gate_status(code: i32) -> BiometricError {
    match code {
        // Cancel and "use password" both mean: fall back to the password screen silently.
        LA_ERROR_USER_CANCEL | LA_ERROR_USER_FALLBACK | LA_ERROR_SYSTEM_CANCEL | LA_ERROR_APP_CANCEL => {
            BiometricError::Cancelled
        }
        LA_ERROR_AUTHENTICATION_FAILED
        | LA_ERROR_PASSCODE_NOT_SET
        | LA_ERROR_BIOMETRY_NOT_AVAILABLE
        | LA_ERROR_BIOMETRY_NOT_ENROLLED
        | LA_ERROR_BIOMETRY_LOCKOUT => BiometricError::Unavailable,
        other => BiometricError::Gate(other),
    }
}

/// Map a keychain delete result: a missing item is already the desired state. Exposed for tests.
#[doc(hidden)]
pub fn deleted(result: Result<(), i32>) -> Result<(), BiometricError> {
    match result {
        Ok(()) => Ok(()),
        Err(code) => match map_status(code) {
            BiometricError::NotEnrolled => Ok(()),
            e => Err(e),
        },
    }
}

/// Validate raw keychain bytes as a DEK. Exposed for tests.
#[doc(hidden)]
pub fn dek_from_vec(bytes: Vec<u8>) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError> {
    if bytes.len() != DEK_LEN {
        return Err(BiometricError::Keychain(ERR_SEC_PARAM));
    }
    let mut dek = Zeroizing::new([0u8; DEK_LEN]);
    dek.copy_from_slice(&bytes);
    Ok(dek)
}

/// Store for the DEK plus the biometric gate that protects reading it.
///
/// Current implementation (option B): the DEK lives in a plain login-keychain item and
/// `evaluate_gate` runs a system Touch ID prompt (LocalAuthentication) before `read_dek`
/// is allowed to return it. Known limitation vs the hardware-backed design: the item is
/// not cryptographically bound to biometry, so a fingerprint change does not invalidate
/// it automatically.
///
/// OPTION A MIGRATION (hardware-backed, requires signing with the keychain-access-groups
/// entitlement + an embedded provisioning profile, i.e. an Apple Developer Program
/// membership — plain `tauri dev` ad-hoc signing cannot use it):
/// - `store_dek`: store into the data protection keychain (`use_protected_keychain()`)
///   with a `SecAccessControl` (biometryCurrentSet) attached.
/// - `evaluate_gate`: becomes a no-op `Ok(())` — the item's ACL prompts on read.
/// - `read_dek`: unchanged; the ACL triggers the system prompt and invalidates the item
///   when the enrolled fingerprints change.
/// - `gate_available`: keep the LAContext preflight (it does not prompt).
///
/// Only this file (and its fake in tests) should need to change.
pub trait BiometricStore {
    fn store_dek(&self, dek: &[u8; DEK_LEN]) -> Result<(), BiometricError>;
    fn read_dek(&self) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError>;
    fn delete_dek(&self) -> Result<(), BiometricError>;
    /// Run the system biometric prompt. Must be called (and succeed) before `read_dek`.
    /// `reason` is the localized string shown in the system prompt.
    fn evaluate_gate(&self, reason: &str) -> Result<(), BiometricError>;
    /// Whether biometry can be evaluated right now (hardware present, fingerprints
    /// enrolled, not locked out). Never prompts.
    fn gate_available(&self) -> bool;
}

/// Authenticate through the gate, then read the DEK. Extracted so the call order is
/// unit-testable; commands call this rather than the trait methods directly.
pub fn unlock(store: &dyn BiometricStore, reason: &str) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError> {
    store.evaluate_gate(reason)?;
    store.read_dek()
}

/// Verify `password` by unwrapping the DEK from `key_file`, then store the DEK in the
/// keychain item. The password is the re-authentication that authorizes enrollment.
pub fn enroll(store: &dyn BiometricStore, key_file: &KeyFile, password: &str) -> Result<(), BiometricError> {
    let dek = unwrap_dek(key_file, password).map_err(BiometricError::Vault)?;
    store.store_dek(&dek)
}

/// Whether biometric unlock is supported on this platform. Hardware-level availability
/// (e.g. a Mac without Touch ID, or no fingerprint enrolled) is reported by
/// `BiometricStore::gate_available` and discovered when unlocking is attempted.
pub fn supported() -> bool {
    cfg!(target_os = "macos")
}

/// The production store for this platform.
pub fn production_store() -> &'static dyn BiometricStore {
    #[cfg(target_os = "macos")]
    {
        &KeychainStore
    }
    #[cfg(not(target_os = "macos"))]
    {
        &UnsupportedStore
    }
}

/// macOS store: a plain generic-password item holding the raw DEK in the login keychain,
/// plus a LocalAuthentication gate that shows the system Touch ID prompt before reads.
#[cfg(target_os = "macos")]
struct KeychainStore;

#[cfg(target_os = "macos")]
impl BiometricStore for KeychainStore {
    fn store_dek(&self, dek: &[u8; DEK_LEN]) -> Result<(), BiometricError> {
        use security_framework::passwords::{delete_generic_password, set_generic_password};

        // Delete first: SecItemAdd on an existing item fails with errSecDuplicateItem.
        let delete = delete_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).map_err(|e| e.code());
        deleted(delete)?;
        // OPTION A MIGRATION: use set_generic_password_options with
        // PasswordOptions::use_protected_keychain() + set_access_control(biometryCurrentSet)
        // instead of the plain item stored here.
        set_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, dek).map_err(|e| map_status(e.code()))
    }

    fn read_dek(&self) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError> {
        use security_framework::passwords::{generic_password, PasswordOptions};

        // No access control in the read query: callers must have passed the gate first
        // (OPTION A MIGRATION: the item's own ACL makes the system prompt here instead).
        let options = PasswordOptions::new_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT);
        let bytes = generic_password(options).map_err(|e| map_status(e.code()))?;
        dek_from_vec(bytes)
    }

    fn delete_dek(&self) -> Result<(), BiometricError> {
        use security_framework::passwords::delete_generic_password;

        let delete = delete_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).map_err(|e| e.code());
        deleted(delete)
    }

    fn evaluate_gate(&self, reason: &str) -> Result<(), BiometricError> {
        use std::sync::{Arc, Mutex};

        use block2::RcBlock;
        use objc2::runtime::Bool;
        use objc2_foundation::{NSError, NSString};
        use objc2_local_authentication::{LAContext, LAPolicy};

        // Safety: LAContext may be used from any thread. The reply block runs on a private
        // framework queue, so this blocking thread parks on a channel until the reply
        // arrives; `context` stays alive in this scope for the whole evaluation.
        let context = unsafe { LAContext::new() };
        let reason = NSString::from_str(reason);
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), i32>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let reply = RcBlock::new(move |success: Bool, error: *mut NSError| {
            let result = if success.as_bool() {
                Ok(())
            } else if error.is_null() {
                Err(LA_ERROR_AUTHENTICATION_FAILED)
            } else {
                // Safety: the framework passes a valid NSError for the duration of the call.
                Err(unsafe { &*error }.code() as i32)
            };
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(result);
            }
        });
        // Safety: the reply block is Send + Sync (it only touches the channel sender).
        unsafe {
            context.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthenticationWithBiometrics,
                &reason,
                &reply,
            );
        }
        match rx.recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(code)) => Err(map_gate_status(code)),
            Err(_) => Err(BiometricError::Gate(LA_ERROR_APP_CANCEL)),
        }
    }

    fn gate_available(&self) -> bool {
        use objc2_local_authentication::{LAContext, LAPolicy};

        // Preflight only: canEvaluatePolicy never shows a prompt.
        let context = unsafe { LAContext::new() };
        unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometrics) }.is_ok()
    }
}

/// Stub for platforms without biometric unlock.
#[cfg(not(target_os = "macos"))]
struct UnsupportedStore;

#[cfg(not(target_os = "macos"))]
impl BiometricStore for UnsupportedStore {
    fn store_dek(&self, _dek: &[u8; DEK_LEN]) -> Result<(), BiometricError> {
        Err(BiometricError::Unsupported)
    }

    fn read_dek(&self) -> Result<Zeroizing<[u8; DEK_LEN]>, BiometricError> {
        Err(BiometricError::Unsupported)
    }

    fn delete_dek(&self) -> Result<(), BiometricError> {
        Err(BiometricError::Unsupported)
    }

    fn evaluate_gate(&self, _reason: &str) -> Result<(), BiometricError> {
        Err(BiometricError::Unsupported)
    }

    fn gate_available(&self) -> bool {
        false
    }
}
