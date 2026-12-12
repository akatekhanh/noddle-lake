//! Envelope encryption for the data plane's secret store (ADR-039).
//!
//! Key hierarchy: the plane key (`LAKE_SECRET_STORE_KEY_FILE`, 32 bytes)
//! is a key-encryption key only. Each owner - an account, or the plane
//! itself for the bootstrap account - has a random 32-byte data key,
//! wrapped by the plane key in `<dir>/keys/<owner>.dek`. Values are sealed
//! with their owner's data key. Destroying a data key (`shred`) makes every
//! value of that owner unreadable, copies in backups included, while the
//! plane key stays in use for everyone else.
//!
//! Formats (JSON, base64 fields, AES-256-GCM, 96-bit random nonces):
//! - data key: `{v: 1, owner, kek, created_at, nonce, wrapped}`, additional
//!   data `lake-dek/v1/<owner>`; `kek` names the plane key that wrapped it
//!   (a 64-bit digest), for a later plane-key rotation.
//! - value v2: `{v: 2, updated_at, owner, nonce, ciphertext}`, additional
//!   data `lake-secret/v2/<owner>/<namespace>/<key>`.
//! - value v1 (before ADR-039): `{v: 1, updated_at, nonce, ciphertext}`
//!   sealed with the plane key itself, additional data `<namespace>/<key>`.
//!   Still opened; `secret_files::SecretFiles::migrate_legacy` rewrites it.
//!
//! A shredded owner leaves `<owner>.shredded`, so no new key is ever made
//! for it. Data keys are not cached: a shred applies at once in every
//! process that reads the store. Nothing here logs or returns a key, a
//! value or a path.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domain::secrets::{KeyOwner, Namespace, Stamp, binding};
use crate::ports::secrets::SecretStoreError;

/// The key ring's directory under the store; never a namespace name.
pub const KEYRING: &str = "keys";
/// Value formats: plane key (legacy) and data key.
pub const LEGACY: u8 = 1;
pub const ENVELOPE: u8 = 2;
const DEK_VERSION: u8 = 1;

/// The data-plane key: 32 bytes. Never printed.
#[derive(Clone)]
pub struct SecretKey([u8; 32]);

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(..)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyFileError {
    #[error("the secret store key file cannot be read")]
    Unreadable,
    #[error("the secret store key must be 32 bytes, as 64 hex digits or base64")]
    BadKey,
}

impl SecretKey {
    /// From text: 64 hex digits or standard base64 of 32 bytes.
    pub fn parse(text: &str) -> Result<Self, KeyFileError> {
        let text = text.trim();
        let bytes = if text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit()) {
            (0..32)
                .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16))
                .collect::<Result<Vec<u8>, _>>()
                .map_err(|_| KeyFileError::BadKey)?
        } else {
            STANDARD.decode(text).map_err(|_| KeyFileError::BadKey)?
        };
        let key: [u8; 32] = bytes.try_into().map_err(|_| KeyFileError::BadKey)?;
        Ok(Self(key))
    }

    pub fn from_file(path: &Path) -> Result<Self, KeyFileError> {
        let text = std::fs::read_to_string(path).map_err(|_| KeyFileError::Unreadable)?;
        Self::parse(&text)
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(&self.0.into())
    }

    /// A 64-bit digest naming this key (not the key: one-way, and 64 of
    /// 256 bits), so a later rotation can tell which keys it wrapped.
    fn id(&self) -> String {
        let digest = Sha256::new()
            .chain_update(b"noddle-lake/secret-store/kek-id/v1")
            .chain_update(self.0)
            .finalize();
        digest[..8].iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// A sealed value as stored.
#[derive(Serialize, Deserialize)]
pub struct Sealed {
    pub v: u8,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    nonce: String,
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct WrappedKey {
    v: u8,
    owner: String,
    kek: String,
    created_at: i64,
    nonce: String,
    wrapped: String,
}

pub fn io(e: &std::io::Error) -> SecretStoreError {
    SecretStoreError::Unavailable(format!("secret store: {}", e.kind()))
}

fn corrupt<T>(_: T) -> SecretStoreError {
    SecretStoreError::Corrupt
}

fn encrypt(
    cipher: &Aes256Gcm,
    msg: &[u8],
    aad: &str,
) -> Result<(String, String), SecretStoreError> {
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let payload = Payload {
        msg,
        aad: aad.as_bytes(),
    };
    let ciphertext = cipher
        .encrypt(&nonce, payload)
        .map_err(|_| SecretStoreError::Unavailable("cannot encrypt the secret".into()))?;
    Ok((STANDARD.encode(nonce), STANDARD.encode(ciphertext)))
}

fn decrypt(
    cipher: &Aes256Gcm,
    nonce: &str,
    ciphertext: &str,
    aad: &str,
) -> Result<Vec<u8>, SecretStoreError> {
    let nonce = STANDARD.decode(nonce).map_err(corrupt)?;
    let ciphertext = STANDARD.decode(ciphertext).map_err(corrupt)?;
    if nonce.len() != 12 {
        return Err(SecretStoreError::Corrupt);
    }
    let payload = Payload {
        msg: &ciphertext,
        aad: aad.as_bytes(),
    };
    cipher
        .decrypt(Nonce::from_slice(&nonce), payload)
        .map_err(corrupt)
}

#[cfg(unix)]
pub fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub fn restrict(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// Write `bytes` to `target` through a 0600 temporary file in its
/// directory (0700). `replace`: rename over `target`; otherwise link,
/// which fails with AlreadyExists when `target` is there (no clobber).
pub fn write_private(target: &Path, bytes: &[u8], replace: bool) -> std::io::Result<()> {
    let Some(dir) = target.parent() else {
        return Err(ErrorKind::NotFound.into());
    };
    std::fs::create_dir_all(dir)?;
    restrict(dir, 0o700)?;
    let tmp = dir.join(format!(".{}.tmp", Uuid::new_v4()));
    let written = std::fs::write(&tmp, bytes).and_then(|()| restrict(&tmp, 0o600));
    let placed = written.and_then(|()| {
        if replace {
            std::fs::rename(&tmp, target)
        } else {
            std::fs::hard_link(&tmp, target)
        }
    });
    let _ = std::fs::remove_file(&tmp);
    placed
}

/// The data keys under `<dir>/keys`, wrapped by the plane key.
pub struct KeyRing {
    dir: PathBuf,
    plane: SecretKey,
}

impl KeyRing {
    pub fn new(store_dir: &Path, plane: &SecretKey) -> Self {
        Self {
            dir: store_dir.join(KEYRING),
            plane: plane.clone(),
        }
    }

    fn path(&self, owner: &KeyOwner, ext: &str) -> PathBuf {
        self.dir.join(format!("{}.{ext}", owner.name()))
    }

    fn dek_aad(owner: &KeyOwner) -> String {
        format!("lake-dek/v{DEK_VERSION}/{}", owner.name())
    }

    /// The owner's data key, if it has one.
    fn read(&self, owner: &KeyOwner) -> Result<Option<Aes256Gcm>, SecretStoreError> {
        let bytes = match std::fs::read(self.path(owner, "dek")) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(&e)),
        };
        let wrapped: WrappedKey = serde_json::from_slice(&bytes).map_err(corrupt)?;
        if wrapped.v != DEK_VERSION || wrapped.owner != owner.name() {
            return Err(SecretStoreError::Corrupt);
        }
        let aad = Self::dek_aad(owner);
        let key = decrypt(&self.plane.cipher(), &wrapped.nonce, &wrapped.wrapped, &aad)?;
        let key: [u8; 32] = key.try_into().map_err(corrupt)?;
        Ok(Some(Aes256Gcm::new(&key.into())))
    }

    fn shredded(&self, owner: &KeyOwner) -> bool {
        self.path(owner, "shredded").exists()
    }

    /// The owner's data key, made on first use. Two writers racing both
    /// end up with the one that was linked first.
    fn for_write(&self, owner: &KeyOwner, now: i64) -> Result<Aes256Gcm, SecretStoreError> {
        let destroyed =
            || SecretStoreError::Unavailable("this account's secret data key was destroyed".into());
        if self.shredded(owner) {
            return Err(destroyed());
        }
        if let Some(key) = self.read(owner)? {
            return Ok(key);
        }
        let key = Aes256Gcm::generate_key(&mut OsRng);
        let (nonce, wrapped) = encrypt(&self.plane.cipher(), &key, &Self::dek_aad(owner))?;
        let record = WrappedKey {
            v: DEK_VERSION,
            owner: owner.name(),
            kek: self.plane.id(),
            created_at: now,
            nonce,
            wrapped,
        };
        let bytes = serde_json::to_vec(&record).map_err(corrupt)?;
        match write_private(&self.path(owner, "dek"), &bytes, false) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(&e)),
        }
        if self.shredded(owner) {
            // A shred ran meanwhile: the key it removed must not come back.
            let _ = std::fs::remove_file(self.path(owner, "dek"));
            return Err(destroyed());
        }
        self.read(owner)?.ok_or(SecretStoreError::Corrupt)
    }

    /// Destroy the owner's data key and mark it so none is made again;
    /// true when a key existed.
    pub fn shred(&self, owner: &KeyOwner, now: i64) -> Result<bool, SecretStoreError> {
        let marker = serde_json::json!({ "v": 1, "shredded_at": now }).to_string();
        write_private(&self.path(owner, "shredded"), marker.as_bytes(), true)
            .map_err(|e| io(&e))?;
        match std::fs::remove_file(self.path(owner, "dek")) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(&e)),
        }
    }

    fn value_aad(owner: &str, namespace: &Namespace, key: &str) -> String {
        format!(
            "lake-secret/v{ENVELOPE}/{owner}/{}",
            binding(namespace, key)
        )
    }

    /// Seal a value under its owner's data key (format v2).
    pub fn seal(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        stamp: Stamp,
    ) -> Result<Vec<u8>, SecretStoreError> {
        let Stamp { owner, updated_at } = stamp;
        let dek = self.for_write(&owner, updated_at)?;
        let aad = Self::value_aad(&owner.name(), namespace, key);
        let (nonce, ciphertext) = encrypt(&dek, value.as_bytes(), &aad)?;
        let sealed = Sealed {
            v: ENVELOPE,
            updated_at,
            owner: Some(owner.name()),
            nonce,
            ciphertext,
        };
        serde_json::to_vec(&sealed).map_err(corrupt)
    }

    /// Open a stored value of either format. A v2 value whose owner's key
    /// was destroyed, or any value under another plane key, is Corrupt.
    pub fn open(
        &self,
        namespace: &Namespace,
        key: &str,
        sealed: &Sealed,
    ) -> Result<String, SecretStoreError> {
        let plain = match (sealed.v, sealed.owner.as_deref()) {
            (LEGACY, None) => decrypt(
                &self.plane.cipher(),
                &sealed.nonce,
                &sealed.ciphertext,
                &binding(namespace, key),
            )?,
            (ENVELOPE, Some(name)) => {
                let owner = KeyOwner::parse(name).ok_or(SecretStoreError::Corrupt)?;
                let dek = self.read(&owner)?.ok_or(SecretStoreError::Corrupt)?;
                let aad = Self::value_aad(name, namespace, key);
                decrypt(&dek, &sealed.nonce, &sealed.ciphertext, &aad)?
            }
            _ => return Err(SecretStoreError::Corrupt),
        };
        String::from_utf8(plain).map_err(corrupt)
    }

    /// A value sealed the legacy way (format v1, the plane key itself);
    /// only for tests of the migration and of older readers.
    #[cfg(test)]
    pub fn seal_legacy(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        updated_at: i64,
    ) -> Vec<u8> {
        let aad = binding(namespace, key);
        let (nonce, ciphertext) = encrypt(&self.plane.cipher(), value.as_bytes(), &aad).unwrap();
        let sealed = Sealed {
            v: LEGACY,
            updated_at,
            owner: None,
            nonce,
            ciphertext,
        };
        serde_json::to_vec(&sealed).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(owner: KeyOwner, updated_at: i64) -> Stamp {
        Stamp { owner, updated_at }
    }

    fn ring() -> (KeyRing, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lake-keyring-{}", Uuid::new_v4()));
        let key = SecretKey::parse(&"ab".repeat(32)).unwrap();
        (KeyRing::new(&dir, &key), dir)
    }

    fn open_bytes(
        r: &KeyRing,
        ns: &Namespace,
        k: &str,
        b: &[u8],
    ) -> Result<String, SecretStoreError> {
        r.open(ns, k, &serde_json::from_slice(b).unwrap())
    }

    #[test]
    fn values_seal_under_their_owner_key_and_round_trip() {
        let (r, dir) = ring();
        let ns = Namespace::Connection(Uuid::new_v4());
        let (a, b) = (KeyOwner::Account(Uuid::new_v4()), KeyOwner::Plane);
        let sealed = r.seal(&ns, "pw", "s3cr3t", st(a, 1)).unwrap();
        assert!(!String::from_utf8_lossy(&sealed).contains("s3cr3t"));
        assert_eq!(open_bytes(&r, &ns, "pw", &sealed).unwrap(), "s3cr3t");
        assert_eq!(
            open_bytes(&r, &ns, "other", &sealed),
            Err(SecretStoreError::Corrupt)
        );
        let plane = r.seal(&ns, "pw", "p", st(b, 1)).unwrap();
        assert_eq!(open_bytes(&r, &ns, "pw", &plane).unwrap(), "p");
        let wrapped = std::fs::read_to_string(r.path(&a, "dek")).unwrap();
        assert!(wrapped.contains(&r.plane.id()), "the wrapping key is named");
        let other = KeyRing::new(&dir, &SecretKey::parse(&"cd".repeat(32)).unwrap());
        assert_eq!(
            open_bytes(&other, &ns, "pw", &sealed),
            Err(SecretStoreError::Corrupt)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_shredded_owner_cannot_be_read_or_rekeyed_and_others_still_open() {
        let (r, dir) = ring();
        let ns = Namespace::Scope(Uuid::new_v4());
        let (gone, kept) = (
            KeyOwner::Account(Uuid::new_v4()),
            KeyOwner::Account(Uuid::new_v4()),
        );
        let lost = r.seal(&ns, "k", "v1", st(gone, 1)).unwrap();
        let safe = r.seal(&ns, "k2", "v2", st(kept, 1)).unwrap();
        let backup = lost.clone();
        assert!(r.shred(&gone, 2).unwrap());
        assert!(!r.shred(&gone, 3).unwrap(), "repeating is harmless");
        assert_eq!(
            open_bytes(&r, &ns, "k", &backup),
            Err(SecretStoreError::Corrupt)
        );
        assert!(matches!(
            r.seal(&ns, "k", "again", st(gone, 4)),
            Err(SecretStoreError::Unavailable(_))
        ));
        assert_eq!(open_bytes(&r, &ns, "k2", &safe).unwrap(), "v2");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_values_still_open_and_formats_do_not_mix() {
        let (r, dir) = ring();
        let ns = Namespace::Scope(Uuid::new_v4());
        let legacy = r.seal_legacy(&ns, "k", "old", 1);
        assert_eq!(open_bytes(&r, &ns, "k", &legacy).unwrap(), "old");
        let mut sealed: Sealed = serde_json::from_slice(&legacy).unwrap();
        sealed.owner = Some("plane".into());
        assert_eq!(r.open(&ns, "k", &sealed), Err(SecretStoreError::Corrupt));
        sealed.v = ENVELOPE;
        sealed.owner = Some("../plane".into());
        assert_eq!(r.open(&ns, "k", &sealed), Err(SecretStoreError::Corrupt));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keys_parse_from_hex_or_base64_and_never_print() {
        let hex = SecretKey::parse(&"0f".repeat(32)).unwrap();
        let b64 = SecretKey::parse(&STANDARD.encode([15u8; 32])).unwrap();
        assert_eq!(hex.0, b64.0);
        assert_eq!(format!("{hex:?}"), "SecretKey(..)");
        assert_eq!(hex.id().len(), 16);
        assert_ne!(hex.id(), SecretKey::parse(&"ab".repeat(32)).unwrap().id());
        assert_eq!(SecretKey::parse("short").unwrap_err(), KeyFileError::BadKey);
        assert_eq!(
            SecretKey::parse(&STANDARD.encode([1u8; 16])).unwrap_err(),
            KeyFileError::BadKey
        );
    }
}
