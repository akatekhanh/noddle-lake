//! SecretStore over a directory of the data plane, encrypted at rest with
//! AES-256-GCM under one data-plane key (`LAKE_SECRET_STORE_KEY_FILE`):
//! `<dir>/<namespace>/<key>.secret`, each a JSON document
//! `{v, updated_at, nonce, ciphertext}`. The ciphertext is bound to its
//! namespace and key (additional data), so a file moved elsewhere does not
//! open. Writes go to a temporary file then rename (mode 0600, directories
//! 0700). Neither a value nor the key nor a path is ever logged or put in
//! an error.
//!
//! The same files serve every reader in the data plane (the query gateway
//! writes; the AI gateway and jobs read), so `read_now` is offered as a
//! blocking call for synchronous consumers.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::secrets::{Namespace, binding};
use crate::ports::secrets::{SecretStore, SecretStoreError};

const SUFFIX: &str = ".secret";
const VERSION: u8 = 1;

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
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    v: u8,
    updated_at: i64,
    nonce: String,
    ciphertext: String,
}

/// Encrypted secret files under one directory.
pub struct SecretFiles {
    dir: PathBuf,
    cipher: Aes256Gcm,
}

fn io(e: &std::io::Error) -> SecretStoreError {
    SecretStoreError::Unavailable(format!("secret store: {}", e.kind()))
}

/// 96 random bits: the fully random first six bytes of two v4 UUIDs.
fn nonce() -> [u8; 12] {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let mut n = [0u8; 12];
    n[..6].copy_from_slice(&a.as_bytes()[..6]);
    n[6..].copy_from_slice(&b.as_bytes()[..6]);
    n
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

impl SecretFiles {
    pub fn new(dir: PathBuf, key: &SecretKey) -> Self {
        Self {
            dir,
            cipher: Aes256Gcm::new(&key.0.into()),
        }
    }

    fn file(&self, namespace: &Namespace, key: &str) -> PathBuf {
        self.dir
            .join(namespace.name())
            .join(format!("{key}{SUFFIX}"))
    }

    fn seal(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        updated_at: i64,
    ) -> Result<Vec<u8>, SecretStoreError> {
        let nonce = nonce();
        let aad = binding(namespace, key);
        let ciphertext = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: value.as_bytes(),
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| SecretStoreError::Unavailable("cannot encrypt the secret".into()))?;
        let sealed = Sealed {
            v: VERSION,
            updated_at,
            nonce: STANDARD.encode(nonce),
            ciphertext: STANDARD.encode(ciphertext),
        };
        serde_json::to_vec(&sealed).map_err(|_| SecretStoreError::Corrupt)
    }

    fn open(
        &self,
        namespace: &Namespace,
        key: &str,
        bytes: &[u8],
    ) -> Result<String, SecretStoreError> {
        let sealed: Sealed =
            serde_json::from_slice(bytes).map_err(|_| SecretStoreError::Corrupt)?;
        let nonce = STANDARD
            .decode(&sealed.nonce)
            .map_err(|_| SecretStoreError::Corrupt)?;
        let ciphertext = STANDARD
            .decode(&sealed.ciphertext)
            .map_err(|_| SecretStoreError::Corrupt)?;
        if sealed.v != VERSION || nonce.len() != 12 {
            return Err(SecretStoreError::Corrupt);
        }
        let aad = binding(namespace, key);
        let plain = self
            .cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| SecretStoreError::Corrupt)?;
        String::from_utf8(plain).map_err(|_| SecretStoreError::Corrupt)
    }

    /// Store a value (blocking).
    pub fn write_now(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        updated_at: i64,
    ) -> Result<(), SecretStoreError> {
        let target = self.file(namespace, key);
        let Some(dir) = target.parent() else {
            return Err(SecretStoreError::Unavailable(
                "secret store: no directory".into(),
            ));
        };
        std::fs::create_dir_all(dir).map_err(|e| io(&e))?;
        restrict(dir, 0o700).map_err(|e| io(&e))?;
        let sealed = self.seal(namespace, key, value, updated_at)?;
        let tmp = dir.join(format!(".{}.tmp", Uuid::new_v4()));
        let written = std::fs::write(&tmp, sealed)
            .and_then(|()| restrict(&tmp, 0o600))
            .and_then(|()| std::fs::rename(&tmp, &target));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(&e));
        }
        Ok(())
    }

    /// The value, if stored (blocking; for synchronous readers such as the
    /// AI gateway's provider keys).
    pub fn read_now(
        &self,
        namespace: &Namespace,
        key: &str,
    ) -> Result<Option<String>, SecretStoreError> {
        match std::fs::read(self.file(namespace, key)) {
            Ok(bytes) => self.open(namespace, key, &bytes).map(Some),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(&e)),
        }
    }

    fn delete_now(&self, namespace: &Namespace, key: &str) -> Result<bool, SecretStoreError> {
        match std::fs::remove_file(self.file(namespace, key)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(&e)),
        }
    }

    fn purge_now(&self, namespace: &Namespace) -> Result<bool, SecretStoreError> {
        match std::fs::remove_dir_all(self.dir.join(namespace.name())) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(&e)),
        }
    }

    fn list_now(&self, namespace: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        let entries = match std::fs::read_dir(self.dir.join(namespace.name())) {
            Ok(e) => e,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(io(&e)),
        };
        let mut out = vec![];
        for entry in entries {
            let entry = entry.map_err(|e| io(&e))?;
            let name = entry.file_name().to_string_lossy().to_string();
            // Temporary files (`.<uuid>.tmp`) have no suffix and are skipped.
            let Some(key) = name.strip_suffix(SUFFIX).filter(|k| !k.is_empty()) else {
                continue;
            };
            let bytes = std::fs::read(entry.path()).map_err(|e| io(&e))?;
            let sealed: Sealed =
                serde_json::from_slice(&bytes).map_err(|_| SecretStoreError::Corrupt)?;
            out.push((key.to_string(), sealed.updated_at));
        }
        out.sort();
        Ok(out)
    }
}

#[async_trait::async_trait]
impl SecretStore for SecretFiles {
    async fn put(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        updated_at: i64,
    ) -> Result<(), SecretStoreError> {
        self.write_now(namespace, key, value, updated_at)
    }

    async fn get(
        &self,
        namespace: &Namespace,
        key: &str,
    ) -> Result<Option<String>, SecretStoreError> {
        self.read_now(namespace, key)
    }

    async fn delete(&self, namespace: &Namespace, key: &str) -> Result<bool, SecretStoreError> {
        self.delete_now(namespace, key)
    }

    async fn list(&self, namespace: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        self.list_now(namespace)
    }

    async fn purge(&self, namespace: &Namespace) -> Result<bool, SecretStoreError> {
        self.purge_now(namespace)
    }
}

/// The store of a data plane without a key: every call is refused.
pub struct NoSecretStore;

#[async_trait::async_trait]
impl SecretStore for NoSecretStore {
    async fn put(&self, _: &Namespace, _: &str, _: &str, _: i64) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn get(&self, _: &Namespace, _: &str) -> Result<Option<String>, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn delete(&self, _: &Namespace, _: &str) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn list(&self, _: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn purge(&self, _: &Namespace) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (SecretFiles, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lake-secrets-{}", Uuid::new_v4()));
        let key = SecretKey::parse(&"ab".repeat(32)).unwrap();
        (SecretFiles::new(dir.clone(), &key), dir)
    }

    #[tokio::test]
    async fn values_round_trip_encrypted_and_list_without_values() {
        let (s, dir) = store();
        let ns = Namespace::Scope(Uuid::new_v4());
        s.put(&ns, "api_key", "sk-very-secret", 5).await.unwrap();
        s.put(&ns, "b.pw", "pw", 7).await.unwrap();
        assert_eq!(
            s.get(&ns, "api_key").await.unwrap().as_deref(),
            Some("sk-very-secret")
        );
        let raw = std::fs::read_to_string(dir.join(ns.name()).join("api_key.secret")).unwrap();
        assert!(!raw.contains("sk-very-secret"), "stored encrypted");
        assert_eq!(
            s.list(&ns).await.unwrap(),
            vec![("api_key".to_string(), 5), ("b.pw".to_string(), 7)]
        );
        s.put(&ns, "api_key", "rotated", 9).await.unwrap();
        assert_eq!(
            s.read_now(&ns, "api_key").unwrap().as_deref(),
            Some("rotated")
        );
        assert!(s.delete(&ns, "api_key").await.unwrap());
        assert!(!s.delete(&ns, "api_key").await.unwrap());
        assert_eq!(s.get(&ns, "api_key").await.unwrap(), None);
        assert_eq!(
            s.list(&Namespace::Scope(Uuid::new_v4())).await.unwrap(),
            vec![]
        );
        assert!(s.purge(&ns).await.unwrap(), "b.pw was still stored");
        assert!(!s.purge(&ns).await.unwrap());
        assert_eq!(s.list(&ns).await.unwrap(), vec![]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_moved_file_or_another_key_does_not_open() {
        let (s, dir) = store();
        let (a, b) = (
            Namespace::Scope(Uuid::new_v4()),
            Namespace::Scope(Uuid::new_v4()),
        );
        s.put(&a, "k", "v", 1).await.unwrap();
        std::fs::create_dir_all(dir.join(b.name())).unwrap();
        std::fs::copy(
            dir.join(a.name()).join("k.secret"),
            dir.join(b.name()).join("k.secret"),
        )
        .unwrap();
        assert_eq!(s.get(&b, "k").await, Err(SecretStoreError::Corrupt));
        let other = SecretFiles::new(dir.clone(), &SecretKey::parse(&"cd".repeat(32)).unwrap());
        assert_eq!(other.get(&a, "k").await, Err(SecretStoreError::Corrupt));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_parse_from_hex_or_base64_and_never_print() {
        let hex = SecretKey::parse(&"0f".repeat(32)).unwrap();
        let b64 = SecretKey::parse(&STANDARD.encode([15u8; 32])).unwrap();
        assert_eq!(hex.0, b64.0);
        assert_eq!(format!("{hex:?}"), "SecretKey(..)");
        assert_eq!(SecretKey::parse("short").unwrap_err(), KeyFileError::BadKey);
        assert_eq!(
            SecretKey::parse(&STANDARD.encode([1u8; 16])).unwrap_err(),
            KeyFileError::BadKey
        );
    }

    #[tokio::test]
    async fn without_a_key_nothing_is_stored() {
        let ns = Namespace::Connection(Uuid::nil());
        assert_eq!(
            NoSecretStore.put(&ns, "k", "v", 1).await,
            Err(SecretStoreError::NotConfigured)
        );
    }
}
