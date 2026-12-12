//! SecretStore over a directory of the data plane, encrypted at rest with
//! envelope encryption (ADR-039, `secret_envelope`): each value is sealed
//! with its account's data key, and the data keys are wrapped by the one
//! data-plane key (`LAKE_SECRET_STORE_KEY_FILE`). Files are
//! `<dir>/<namespace>/<key>.secret`, JSON `{v, updated_at, owner, nonce,
//! ciphertext}`, bound to their namespace, key and owner (additional data),
//! so a file moved elsewhere does not open; the data keys live in
//! `<dir>/keys/`. Values written before ADR-039 (v1, sealed with the plane
//! key itself) still open, and `migrate_legacy` rewrites them under an
//! owner's data key. Writes go to a temporary file then rename (mode 0600,
//! directories 0700). Neither a value nor a key nor a path is ever logged
//! or put in an error.
//!
//! The same files serve every reader in the data plane (the query gateway
//! writes; the AI gateway and jobs read), so `read_now` is offered as a
//! blocking call for synchronous consumers.

use std::io::ErrorKind;
use std::path::PathBuf;

use uuid::Uuid;

pub use super::secret_envelope::{KeyFileError, SecretKey};
use super::secret_envelope::{KeyRing, LEGACY, Sealed, io, write_private};
use crate::domain::secrets::{KeyOwner, Namespace, Stamp};
use crate::ports::secrets::{SecretDataKeys, SecretStore, SecretStoreError};

const SUFFIX: &str = ".secret";

/// Encrypted secret files under one directory.
pub struct SecretFiles {
    dir: PathBuf,
    ring: KeyRing,
}

impl SecretFiles {
    pub fn new(dir: PathBuf, key: &SecretKey) -> Self {
        let ring = KeyRing::new(&dir, key);
        Self { dir, ring }
    }

    fn file(&self, namespace: &Namespace, key: &str) -> PathBuf {
        self.dir
            .join(namespace.name())
            .join(format!("{key}{SUFFIX}"))
    }

    fn sealed(bytes: &[u8]) -> Result<Sealed, SecretStoreError> {
        serde_json::from_slice(bytes).map_err(|_| SecretStoreError::Corrupt)
    }

    /// Store a value under its owner's data key (blocking).
    pub fn write_now(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        stamp: Stamp,
    ) -> Result<(), SecretStoreError> {
        let sealed = self.ring.seal(namespace, key, value, stamp)?;
        write_private(&self.file(namespace, key), &sealed, true).map_err(|e| io(&e))
    }

    /// The value, if stored (blocking; for synchronous readers such as the
    /// AI gateway's provider keys).
    pub fn read_now(
        &self,
        namespace: &Namespace,
        key: &str,
    ) -> Result<Option<String>, SecretStoreError> {
        match std::fs::read(self.file(namespace, key)) {
            Ok(bytes) => self
                .ring
                .open(namespace, key, &Self::sealed(&bytes)?)
                .map(Some),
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

    /// The namespace's stored keys with their sealed values, by key.
    fn entries(&self, namespace: &Namespace) -> Result<Vec<(String, Sealed)>, SecretStoreError> {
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
            out.push((key.to_string(), Self::sealed(&bytes)?));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn list_now(&self, namespace: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        let entries = self.entries(namespace)?;
        Ok(entries
            .into_iter()
            .map(|(k, s)| (k, s.updated_at))
            .collect())
    }

    /// Namespaces that still hold values sealed with the plane key itself
    /// (before ADR-039), with how many; never a value.
    pub fn legacy_namespaces(&self) -> Result<Vec<(Namespace, usize)>, SecretStoreError> {
        let dirs = match std::fs::read_dir(&self.dir) {
            Ok(d) => d,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(io(&e)),
        };
        let mut out = vec![];
        for dir in dirs {
            let name = dir.map_err(|e| io(&e))?.file_name();
            let Some(namespace) = name.to_str().and_then(Namespace::parse) else {
                continue; // the key ring, temporary files
            };
            let legacy = self.entries(&namespace)?;
            let count = legacy.iter().filter(|(_, s)| s.v == LEGACY).count();
            if count > 0 {
                out.push((namespace, count));
            }
        }
        out.sort_by_key(|(n, _)| n.name());
        Ok(out)
    }

    /// The one-shot rewrite of a namespace's legacy values under `owner`'s
    /// data key, keeping their update times; returns how many there were.
    /// `apply` false only counts. Run it while no gateway writes to the
    /// namespace: a value put meanwhile could be replaced by its old one.
    pub fn migrate_legacy(
        &self,
        namespace: &Namespace,
        owner: KeyOwner,
        apply: bool,
    ) -> Result<usize, SecretStoreError> {
        let mut count = 0;
        for (key, sealed) in self.entries(namespace)? {
            if sealed.v != LEGACY {
                continue;
            }
            count += 1;
            if apply {
                let value = self.ring.open(namespace, &key, &sealed)?;
                let stamp = Stamp {
                    owner,
                    updated_at: sealed.updated_at,
                };
                self.write_now(namespace, &key, &value, stamp)?;
            }
        }
        Ok(count)
    }
}

#[async_trait::async_trait]
impl SecretStore for SecretFiles {
    async fn put(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        stamp: Stamp,
    ) -> Result<(), SecretStoreError> {
        self.write_now(namespace, key, value, stamp)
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

#[async_trait::async_trait]
impl SecretDataKeys for SecretFiles {
    async fn shred_account(&self, account: Uuid) -> Result<bool, SecretStoreError> {
        let now = chrono::Utc::now().timestamp_millis();
        self.ring.shred(&KeyOwner::Account(account), now)
    }
}

/// The store of a data plane without a key: every call is refused.
pub struct NoSecretStore;

#[async_trait::async_trait]
impl SecretStore for NoSecretStore {
    async fn put(&self, _: &Namespace, _: &str, _: &str, _: Stamp) -> Result<(), SecretStoreError> {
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

#[async_trait::async_trait]
impl SecretDataKeys for NoSecretStore {
    async fn shred_account(&self, _: Uuid) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "abababababababababababababababababababababababababababababababab";

    fn store() -> (SecretFiles, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lake-secrets-{}", Uuid::new_v4()));
        let key = SecretKey::parse(KEY).unwrap();
        (SecretFiles::new(dir.clone(), &key), dir)
    }

    fn at(updated_at: i64) -> Stamp {
        Stamp {
            owner: KeyOwner::Account(Uuid::nil()),
            updated_at,
        }
    }

    #[tokio::test]
    async fn values_round_trip_encrypted_and_list_without_values() {
        let (s, dir) = store();
        let ns = Namespace::Scope(Uuid::new_v4());
        s.put(&ns, "api_key", "sk-very-secret", at(5))
            .await
            .unwrap();
        s.put(&ns, "b.pw", "pw", at(7)).await.unwrap();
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
        s.put(&ns, "api_key", "rotated", at(9)).await.unwrap();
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
        s.put(&a, "k", "v", at(1)).await.unwrap();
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

    #[tokio::test]
    async fn shredding_an_account_leaves_only_its_values_unreadable() {
        let (s, dir) = store();
        let (gone, kept) = (Uuid::new_v4(), Uuid::new_v4());
        let (ns_gone, ns_kept) = (
            Namespace::Connection(Uuid::new_v4()),
            Namespace::Connection(Uuid::new_v4()),
        );
        let owned = |id, updated_at| Stamp {
            owner: KeyOwner::Account(id),
            updated_at,
        };
        s.put(&ns_gone, "password", "pw-1", owned(gone, 1))
            .await
            .unwrap();
        s.put(&ns_kept, "password", "pw-2", owned(kept, 1))
            .await
            .unwrap();
        assert!(s.shred_account(gone).await.unwrap());
        assert!(!s.shred_account(gone).await.unwrap());
        assert_eq!(
            s.get(&ns_gone, "password").await,
            Err(SecretStoreError::Corrupt)
        );
        assert_eq!(
            s.list(&ns_gone).await.unwrap().len(),
            1,
            "names stay, values do not"
        );
        let refused = s.put(&ns_gone, "password", "new", owned(gone, 2)).await;
        assert!(matches!(refused, Err(SecretStoreError::Unavailable(_))));
        assert_eq!(
            s.get(&ns_kept, "password").await.unwrap().as_deref(),
            Some("pw-2")
        );
        assert_eq!(
            NoSecretStore.shred_account(gone).await,
            Err(SecretStoreError::NotConfigured)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn legacy_values_load_and_migrate_once_under_the_owner_key() {
        let (s, dir) = store();
        let ns = Namespace::Scope(Uuid::new_v4());
        let account = Uuid::new_v4();
        let legacy = s.ring.seal_legacy(&ns, "k", "old-value", 42);
        std::fs::create_dir_all(dir.join(ns.name())).unwrap();
        std::fs::write(dir.join(ns.name()).join("k.secret"), legacy).unwrap();
        s.put(&ns, "new", "n", at(1)).await.unwrap();
        assert_eq!(s.get(&ns, "k").await.unwrap().as_deref(), Some("old-value"));
        assert_eq!(s.legacy_namespaces().unwrap(), vec![(ns, 1)]);
        let owner = KeyOwner::Account(account);
        assert_eq!(s.migrate_legacy(&ns, owner, false).unwrap(), 1);
        assert_eq!(s.legacy_namespaces().unwrap(), vec![(ns, 1)], "dry run");
        assert_eq!(s.migrate_legacy(&ns, owner, true).unwrap(), 1);
        assert_eq!(s.legacy_namespaces().unwrap(), vec![]);
        assert_eq!(s.migrate_legacy(&ns, owner, true).unwrap(), 0);
        assert_eq!(s.get(&ns, "k").await.unwrap().as_deref(), Some("old-value"));
        assert_eq!(
            s.list(&ns).await.unwrap(),
            vec![("k".to_string(), 42), ("new".to_string(), 1)]
        );
        assert!(s.shred_account(account).await.unwrap());
        assert_eq!(s.get(&ns, "k").await, Err(SecretStoreError::Corrupt));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn without_a_key_nothing_is_stored() {
        let ns = Namespace::Connection(Uuid::nil());
        assert_eq!(
            NoSecretStore.put(&ns, "k", "v", at(1)).await,
            Err(SecretStoreError::NotConfigured)
        );
    }
}
