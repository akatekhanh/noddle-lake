//! Connection secrets from the data plane's secret store, read only: the
//! encrypted files the query gateway writes for putConnectionSecrets
//! (`LAKE_SECRET_STORE_DIR`, key file `LAKE_SECRET_STORE_KEY_FILE`).
//! `<dir>/connection-<id>/<key>.secret` is JSON `{v, updated_at, nonce,
//! ciphertext}`, AES-256-GCM with `connection-<id>/<key>` as additional
//! data, so a file moved to another name does not open. The format is the
//! query gateway's (`secret_files`); this reader keeps the agent free of
//! that crate's engine dependencies, and a test opens what it writes.
//! Neither a value, the key nor a path is ever logged or put in an error.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::ports::ConnectionSecrets;

const VERSION: u64 = 1;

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

    fn open_value(cipher: &Aes256Gcm, aad: &str, bytes: &[u8]) -> Result<String, String> {
        let corrupt = || "a stored secret cannot be opened".to_string();
        let sealed: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| corrupt())?;
        let field = |k: &str| {
            sealed[k]
                .as_str()
                .and_then(|s| STANDARD.decode(s).ok())
                .ok_or_else(corrupt)
        };
        let (nonce, ciphertext) = (field("nonce")?, field("ciphertext")?);
        if sealed["v"].as_u64() != Some(VERSION) || nonce.len() != 12 {
            return Err(corrupt());
        }
        let plain = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| corrupt())?;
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
            Ok(bytes) => Self::open_value(cipher, &format!("{namespace}/{key}"), &bytes).map(Some),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("secret store: {}", e.kind())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
    use lake_query_gateway::domain::secrets::Namespace;

    #[test]
    fn opens_what_the_query_gateway_writes() {
        let root = std::env::temp_dir().join(format!("agent-secrets-{}", uuid::Uuid::new_v4()));
        let key_hex = "ab".repeat(32);
        let writer = SecretFiles::new(root.join("store"), &SecretKey::parse(&key_hex).unwrap());
        let id = uuid::Uuid::new_v4();
        writer
            .write_now(&Namespace::Connection(id), "sasl_password", "pw-value", 1)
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
        std::fs::remove_dir_all(root).unwrap();
    }
}
