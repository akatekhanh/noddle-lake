//! Connection secrets from the data plane's secret store, read only: the
//! encrypted files the query gateway writes for putConnectionSecrets
//! (`LAKE_SECRET_STORE_DIR`, key file `LAKE_SECRET_STORE_KEY_FILE`).
//! `<dir>/connection-<id>/<key>.secret` is JSON `{v, updated_at, owner,
//! nonce, ciphertext}`, AES-256-GCM. Format v2 (ADR-039, envelope
//! encryption): sealed with the owner's data key, which the plane key
//! wraps in `<dir>/keys/<owner>.dek` (`{v, owner, kek, created_at, nonce,
//! wrapped}`, additional data `lake-dek/v1/<owner>`); the value's
//! additional data is `lake-secret/v2/<owner>/connection-<id>/<key>`. A
//! destroyed data key (a purged account) opens nothing. Format v1 (before
//! ADR-039): sealed with the plane key, additional data
//! `connection-<id>/<key>`. Either way a file moved to another name does
//! not open. The format is the query gateway's (`secret_envelope`); this
//! reader keeps the agent free of that crate's engine dependencies, and a
//! test opens what it writes. Neither a value, a key nor a path is ever
//! logged or put in an error.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::ports::ConnectionSecrets;

const LEGACY: u64 = 1;
const ENVELOPE: u64 = 2;
const DEK_VERSION: u64 = 1;

/// Secret files under one directory, opened with the data-plane key.
pub struct StoreSecrets {
    store: Option<(PathBuf, Aes256Gcm)>,
}

/// 32 bytes from 64 hex digits or standard base64.
fn parse_key(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    let bytes = if text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        hex::decode(text).ok()?
    } else {
        STANDARD.decode(text).ok()?
    };
    bytes.try_into().ok()
}

fn corrupt() -> String {
    "a stored secret cannot be opened".to_string()
}

/// `account-<uuid>` or `plane`: the only names that may name a data key.
fn owner_name(name: &str) -> bool {
    name == "plane"
        || name
            .strip_prefix("account-")
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .is_some_and(|id| name == format!("account-{id}"))
}

/// Decrypt the `nonce` and `ciphertext` (base64 fields `ct`) of `doc`.
fn decrypt(cipher: &Aes256Gcm, doc: &Value, ct: &str, aad: &str) -> Result<Vec<u8>, String> {
    let field = |k: &str| {
        doc[k]
            .as_str()
            .and_then(|s| STANDARD.decode(s).ok())
            .ok_or_else(corrupt)
    };
    let (nonce, msg) = (field("nonce")?, field(ct)?);
    if nonce.len() != 12 {
        return Err(corrupt());
    }
    let payload = Payload {
        msg: &msg,
        aad: aad.as_bytes(),
    };
    cipher
        .decrypt(Nonce::from_slice(&nonce), payload)
        .map_err(|_| corrupt())
}

impl StoreSecrets {
    /// The store at `dir` with the key in `key_file`; None (no key file
    /// configured) holds no secret at all.
    pub fn open(dir: &Path, key_file: Option<&Path>) -> Result<Self, String> {
        let Some(key_file) = key_file else {
            return Ok(Self { store: None });
        };
        let text = std::fs::read_to_string(key_file)
            .map_err(|_| "the secret store key file cannot be read".to_string())?;
        let key = parse_key(&text)
            .ok_or_else(|| "the secret store key must be 32 bytes, hex or base64".to_string())?;
        Ok(Self {
            store: Some((dir.to_path_buf(), Aes256Gcm::new(&key.into()))),
        })
    }

    /// The owner's data key, unwrapped with the plane key; Err when it
    /// was destroyed or does not open.
    fn data_key(dir: &Path, plane: &Aes256Gcm, owner: &str) -> Result<Aes256Gcm, String> {
        let path = dir.join("keys").join(format!("{owner}.dek"));
        let bytes = std::fs::read(path).map_err(|_| corrupt())?;
        let doc: Value = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
        if doc["v"].as_u64() != Some(DEK_VERSION) || doc["owner"].as_str() != Some(owner) {
            return Err(corrupt());
        }
        let aad = format!("lake-dek/v{DEK_VERSION}/{owner}");
        let key: [u8; 32] = decrypt(plane, &doc, "wrapped", &aad)?
            .try_into()
            .map_err(|_| corrupt())?;
        Ok(Aes256Gcm::new(&key.into()))
    }

    fn open_value(
        dir: &Path,
        plane: &Aes256Gcm,
        place: &str,
        bytes: &[u8],
    ) -> Result<String, String> {
        let doc: Value = serde_json::from_slice(bytes).map_err(|_| corrupt())?;
        let plain = match (doc["v"].as_u64(), doc["owner"].as_str()) {
            (Some(LEGACY), None) => decrypt(plane, &doc, "ciphertext", place)?,
            (Some(ENVELOPE), Some(owner)) if owner_name(owner) => {
                let key = Self::data_key(dir, plane, owner)?;
                let aad = format!("lake-secret/v{ENVELOPE}/{owner}/{place}");
                decrypt(&key, &doc, "ciphertext", &aad)?
            }
            _ => return Err(corrupt()),
        };
        String::from_utf8(plain).map_err(|_| corrupt())
    }
}

/// A connection id is a UUID; anything else never names a file.
fn safe(connection_id: &str, key: &str) -> bool {
    uuid::Uuid::parse_str(connection_id).is_ok()
        && !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !key.starts_with('.')
}

impl ConnectionSecrets for StoreSecrets {
    fn get(&self, connection_id: &str, key: &str) -> Result<Option<String>, String> {
        let Some((dir, cipher)) = &self.store else {
            return Ok(None);
        };
        if !safe(connection_id, key) {
            return Ok(None);
        }
        let namespace = format!("connection-{connection_id}");
        let path = dir.join(&namespace).join(format!("{key}.secret"));
        match std::fs::read(path) {
            Ok(bytes) => {
                Self::open_value(dir, cipher, &format!("{namespace}/{key}"), &bytes).map(Some)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("secret store: {}", e.kind())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
    use lake_query_gateway::domain::secrets::{KeyOwner, Namespace, Stamp};
    use lake_query_gateway::ports::secrets::SecretDataKeys;

    #[tokio::test]
    async fn opens_what_the_query_gateway_writes_until_the_account_is_shredded() {
        let root = std::env::temp_dir().join(format!("agent-secrets-{}", uuid::Uuid::new_v4()));
        let key_hex = "ab".repeat(32);
        let writer = SecretFiles::new(root.join("store"), &SecretKey::parse(&key_hex).unwrap());
        let (id, account) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let stamp = Stamp {
            owner: KeyOwner::Account(account),
            updated_at: 1,
        };
        writer
            .write_now(
                &Namespace::Connection(id),
                "sasl_password",
                "pw-value",
                stamp,
            )
            .unwrap();
        std::fs::write(root.join("key"), &key_hex).unwrap();
        let store = StoreSecrets::open(&root.join("store"), Some(&root.join("key"))).unwrap();
        let id = id.to_string();
        assert_eq!(
            store.get(&id, "sasl_password").unwrap().as_deref(),
            Some("pw-value")
        );
        assert_eq!(store.get(&id, "other").unwrap(), None);
        assert_eq!(store.get("../x", "sasl_password").unwrap(), None);
        std::fs::write(root.join("wrong"), "cd".repeat(32)).unwrap();
        let wrong = StoreSecrets::open(&root.join("store"), Some(&root.join("wrong"))).unwrap();
        let err = wrong.get(&id, "sasl_password").unwrap_err();
        assert!(!err.contains("pw-value"));
        let none = StoreSecrets::open(&root.join("store"), None).unwrap();
        assert_eq!(none.get(&id, "sasl_password").unwrap(), None);
        assert!(writer.shred_account(account).await.unwrap());
        assert!(store.get(&id, "sasl_password").is_err(), "shredded");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_values_sealed_with_the_plane_key_still_open() {
        let root = std::env::temp_dir().join(format!("agent-legacy-{}", uuid::Uuid::new_v4()));
        let id = uuid::Uuid::new_v4();
        let place = format!("connection-{id}/password");
        let plane = Aes256Gcm::new(&[0xab; 32].into());
        let nonce = [7u8; 12];
        let payload = Payload {
            msg: b"legacy-pw".as_slice(),
            aad: place.as_bytes(),
        };
        let ct = plane.encrypt(Nonce::from_slice(&nonce), payload).unwrap();
        let doc = serde_json::json!({
            "v": 1, "updated_at": 1,
            "nonce": STANDARD.encode(nonce), "ciphertext": STANDARD.encode(ct),
        });
        let file = root.join("store").join(format!("connection-{id}"));
        std::fs::create_dir_all(&file).unwrap();
        std::fs::write(file.join("password.secret"), doc.to_string()).unwrap();
        std::fs::write(root.join("key"), "ab".repeat(32)).unwrap();
        let store = StoreSecrets::open(&root.join("store"), Some(&root.join("key"))).unwrap();
        let got = store.get(&id.to_string(), "password").unwrap();
        assert_eq!(got.as_deref(), Some("legacy-pw"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn owner_names_never_leave_the_key_ring() {
        let id = uuid::Uuid::new_v4();
        assert!(owner_name("plane") && owner_name(&format!("account-{id}")));
        for bad in ["", "../plane", "account-", "account-../../x", "keys/plane"] {
            assert!(!owner_name(bad), "{bad}");
        }
    }
}
