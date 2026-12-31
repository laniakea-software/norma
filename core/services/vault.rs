use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use getrandom::SysRng;
use rand_core::TryRng;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Errors produced by the vault (envelope encryption) layer.
#[derive(Debug)]
pub enum VaultError {
    Io(io::Error),
    Json(serde_json::Error),
    Crypto(String),
    WrongPassword,
    PasswordRequired,
    KeyFileMissing,
    UnsupportedVersion(u32),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::Io(e) => write!(f, "key file error: {e}"),
            VaultError::Json(e) => write!(f, "invalid key file: {e}"),
            VaultError::Crypto(e) => write!(f, "crypto error: {e}"),
            VaultError::WrongPassword => write!(f, "incorrect password"),
            VaultError::PasswordRequired => write!(f, "password required"),
            VaultError::KeyFileMissing => write!(f, "key file missing"),
            VaultError::UnsupportedVersion(v) => write!(f, "unsupported key file version: {v}"),
        }
    }
}

impl std::error::Error for VaultError {}

/// Argon2id params for KEK derivation: 64 MiB, 3 passes, 1 lane. Well above the OWASP minimum (19 MiB / 2 passes);
/// stored in the key file so they remain tunable without a format change.
pub const KDF_PARAMS: KdfParams = KdfParams {
    m_cost: 65_536,
    t_cost: 3,
    p_cost: 1,
};

pub const DEK_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24; // XChaCha20 nonce
const KEY_FILE_VERSION: u32 = 1;

/// Argon2id cost parameters, persisted in the key file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

/// Contents of the sidecar key file (`norma.db.key`): the DEK wrapped with a KEK derived from the user password, plus
/// the salt, nonce, and KDF params needed to unwrap it. Binary fields are base64-encoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyFile {
    pub version: u32,
    pub kdf: KdfParams,
    pub salt: String,
    pub nonce: String,
    pub wrapped_dek: String,
}

fn appended(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_os_string();
    p.push(suffix);
    PathBuf::from(p)
}

/// Path of the sidecar key file for a database at `db_path` (`norma.db` → `norma.db.key`).
pub fn key_file_path(db_path: &Path) -> PathBuf {
    appended(db_path, ".key")
}

fn fill_random(buf: &mut [u8]) -> Result<(), VaultError> {
    SysRng
        .try_fill_bytes(buf)
        .map_err(|e| VaultError::Crypto(format!("random generation failed: {e}")))
}

fn b64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn b64_decode(s: &str) -> Result<Vec<u8>, VaultError> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| VaultError::Crypto(format!("invalid base64 in key file: {e}")))
}

/// Generate a fresh random DEK (zeroized on drop).
pub fn generate_dek() -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let mut dek = Zeroizing::new([0u8; DEK_LEN]);
    fill_random(&mut dek[..])?;
    Ok(dek)
}

fn derive_kek(password: &str, salt: &[u8], params: &KdfParams) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let params = Params::new(params.m_cost, params.t_cost, params.p_cost, Some(DEK_LEN))
        .map_err(|e| VaultError::Crypto(e.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut kek = Zeroizing::new([0u8; DEK_LEN]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut kek[..])
        .map_err(|e| VaultError::Crypto(e.to_string()))?;
    Ok(kek)
}

/// Wrap `dek` with a KEK derived from `password` using the default `KDF_PARAMS`,
/// returning the sidecar contents. A fresh salt and nonce are generated each time.
pub fn wrap_dek(dek: &[u8; DEK_LEN], password: &str) -> Result<KeyFile, VaultError> {
    wrap_dek_with_params(dek, password, &KDF_PARAMS)
}

/// Same as `wrap_dek` with explicit KDF params (e.g. fast params in tests).
pub fn wrap_dek_with_params(dek: &[u8; DEK_LEN], password: &str, params: &KdfParams) -> Result<KeyFile, VaultError> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut salt)?;
    fill_random(&mut nonce)?;
    let kek = derive_kek(password, &salt, params)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&kek[..]).map_err(|e| VaultError::Crypto(e.to_string()))?;
    let wrapped = cipher
        .encrypt(XNonce::from_slice(&nonce), dek.as_slice())
        .map_err(|e| VaultError::Crypto(e.to_string()))?;
    Ok(KeyFile {
        version: KEY_FILE_VERSION,
        kdf: *params,
        salt: b64_encode(&salt),
        nonce: b64_encode(&nonce),
        wrapped_dek: b64_encode(&wrapped),
    })
}

/// Unwrap the DEK from a sidecar file. Returns `WrongPassword` on auth-tag
/// failure — indistinguishable from a corrupted sidecar, by design.
pub fn unwrap_dek(key_file: &KeyFile, password: &str) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    if key_file.version != KEY_FILE_VERSION {
        return Err(VaultError::UnsupportedVersion(key_file.version));
    }
    let salt = b64_decode(&key_file.salt)?;
    let nonce = b64_decode(&key_file.nonce)?;
    let wrapped = b64_decode(&key_file.wrapped_dek)?;
    let kek = derive_kek(password, &salt, &key_file.kdf)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&kek[..]).map_err(|e| VaultError::Crypto(e.to_string()))?;
    let dek = Zeroizing::new(
        cipher
            .decrypt(XNonce::from_slice(&nonce), wrapped.as_slice())
            .map_err(|_| VaultError::WrongPassword)?,
    );
    if dek.len() != DEK_LEN {
        return Err(VaultError::Crypto("unexpected DEK length".to_string()));
    }
    let mut out = Zeroizing::new([0u8; DEK_LEN]);
    out.copy_from_slice(&dek);
    Ok(out)
}

/// Read the sidecar key file for `db_path`. `Ok(None)` when absent.
pub fn read_key_file(db_path: &Path) -> Result<Option<KeyFile>, VaultError> {
    let data = match fs::read(key_file_path(db_path)) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(VaultError::Io(e)),
    };
    serde_json::from_slice(&data).map(Some).map_err(VaultError::Json)
}

/// Write the sidecar key file atomically (tmp file synced then renamed over the target), with mode 0600 on Unix.
pub fn write_key_file(db_path: &Path, key_file: &KeyFile) -> Result<(), VaultError> {
    let path = key_file_path(db_path);
    let tmp = appended(&path, ".tmp");
    let data = serde_json::to_vec(key_file).map_err(VaultError::Json)?;
    fs::write(&tmp, &data).map_err(VaultError::Io)?;
    fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(VaultError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(VaultError::Io)?;
    }
    fs::rename(&tmp, &path).map_err(VaultError::Io)
}

/// Delete the sidecar key file for `db_path`. Missing file is not an error.
pub fn delete_key_file(db_path: &Path) -> Result<(), VaultError> {
    match fs::remove_file(key_file_path(db_path)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(VaultError::Io(e)),
    }
}

/// Heuristic: a plaintext SQLite file answers a `sqlite_master` query, a SQLCipher-encrypted file (or corrupt) does not
pub fn looks_encrypted(db_path: &Path) -> bool {
    match rusqlite::Connection::open(db_path) {
        Ok(conn) => conn
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
            .is_err(),
        Err(_) => true,
    }
}

/// Read the sidecar key file for `db_path`, healing stale state: a sidecar next to a plaintext database is left over
/// from an interrupted set/remove password and is deleted (best-effort), so it can never block opening the database.
pub fn effective_key_file(db_path: &Path) -> Result<Option<KeyFile>, VaultError> {
    match read_key_file(db_path)? {
        Some(kf) if looks_encrypted(db_path) => Ok(Some(kf)),
        Some(_) => {
            let _ = delete_key_file(db_path);
            Ok(None)
        }
        None => Ok(None),
    }
}

/// The outcome of `unlock_key`: the unwrapped DEK and the sidecar key file it came from, each `None` for a
/// plaintext database without a sidecar.
pub type UnlockedKey = (Option<Zeroizing<[u8; DEK_LEN]>>, Option<KeyFile>);

/// Resolve the DEK for the database at `db_path` from its sidecar key file.
///
/// Returns the unwrapped DEK and the key file it came from. When a valid sidecar exists, `password` is required and
/// unwraps the DEK. Without one the database is plaintext and `password` is ignored — unless the file looks encrypted,
/// in which case it is unrecoverable without its key file (`KeyFileMissing`).
pub fn unlock_key(db_path: &Path, password: Option<&str>) -> Result<UnlockedKey, VaultError> {
    match effective_key_file(db_path)? {
        Some(kf) => {
            let pw = password.ok_or(VaultError::PasswordRequired)?;
            let dek = unwrap_dek(&kf, pw)?;
            Ok((Some(dek), Some(kf)))
        }
        None => {
            if looks_encrypted(db_path) {
                return Err(VaultError::KeyFileMissing);
            }
            Ok((None, None))
        }
    }
}
