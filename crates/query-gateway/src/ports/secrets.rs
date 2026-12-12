//! What the secret service needs: the data plane's secret store (values,
//! encrypted at rest) and the control plane's key registry (key names and
//! times only, for listSecrets). Consumers of values in the data plane -
//! the AI gateway's provider keys, jobs' connection options - read through
//! `SecretStore` too.

use crate::domain::secrets::{Namespace, Stamp};
use uuid::Uuid;

/// Why the store failed. Never carries a value, a key file or a path.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SecretStoreError {
    /// This data plane has no secret store configured.
    #[error("FAILED_PRECONDITION: this data plane stores no secrets")]
    NotConfigured,
    /// A stored value cannot be opened (wrong key or tampered file).
    #[error("a stored secret cannot be read with this data plane's key")]
    Corrupt,
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
}

/// The data plane's secret values.
#[async_trait::async_trait]
pub trait SecretStore: Send + Sync {
    /// Store or replace a value, sealed under the data key of
    /// `stamp.owner` (`stamp.updated_at` is epoch ms).
    async fn put(
        &self,
        namespace: &Namespace,
        key: &str,
        value: &str,
        stamp: Stamp,
    ) -> Result<(), SecretStoreError>;
    /// The value, if stored.
    async fn get(
        &self,
        namespace: &Namespace,
        key: &str,
    ) -> Result<Option<String>, SecretStoreError>;
    /// Remove a value; false when there was none.
    async fn delete(&self, namespace: &Namespace, key: &str) -> Result<bool, SecretStoreError>;
    /// Key names and update times (epoch ms), by name; never values.
    async fn list(&self, namespace: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError>;
    /// Remove a whole namespace (its scope or connection was deleted);
    /// false when nothing was stored.
    async fn purge(&self, namespace: &Namespace) -> Result<bool, SecretStoreError>;
}

/// The store's per-account data keys (ADR-039). Destroying an account's
/// key is crypto-shredding: every value sealed under it, and every copy of
/// one in a backup, can no longer be opened with the plane key. Called by
/// the secret sweeper on an `account-<id>` tombstone, which the control
/// plane's account purge writes; nothing else destroys a key.
#[async_trait::async_trait]
pub trait SecretDataKeys: Send + Sync {
    /// Destroy the account's data key and refuse to make a new one; true
    /// when a key existed. Repeating it is harmless.
    async fn shred_account(&self, account: Uuid) -> Result<bool, SecretStoreError>;
}

/// The control plane's record of a scope's key names (gateway channel
/// `secret-key`), called with the caller's data token: it checks WRITE on
/// the scope again and never receives a value.
#[async_trait::async_trait]
pub trait SecretKeyRegistry: Send + Sync {
    /// `updated_at` epoch ms; None records a deletion.
    async fn record_secret_key(
        &self,
        data_token: &str,
        scope: Uuid,
        key: &str,
        updated_at: Option<i64>,
    ) -> Result<(), super::warehouse::ControlError>;

    /// putConnectionSecrets' control-plane half (gateway channel
    /// `connection-secret-options`): resolves the connection `name` in the
    /// token's metastore, checks MANAGE and records the option names and
    /// the time, never a value. Returns the connection's id.
    async fn record_connection_secrets(
        &self,
        data_token: &str,
        name: &str,
        keys: &[String],
        updated_at: i64,
    ) -> Result<Uuid, super::warehouse::ControlError>;
}

/// A secret namespace whose scope or connection the control plane deleted
/// (`seq` orders the deletions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tombstone {
    pub seq: i64,
    /// `scope-<id>` or `connection-<id>`, or `account-<id>` for a purged
    /// account (its data key is shredded), as the control plane sent it.
    pub namespace: String,
}

/// The control plane's deleted scopes and connections and purged accounts
/// (gateway channel `deleted-secrets`, service token only): the data plane
/// removes their values or destroys the account's data key. The control plane never sends or receives a value here.
#[async_trait::async_trait]
pub trait SecretTombstones: Send + Sync {
    /// Deletions after `after`, oldest first, of `account` when the
    /// gateway serves one account only.
    async fn deleted_since(
        &self,
        after: i64,
        account: Option<Uuid>,
    ) -> Result<Vec<Tombstone>, super::warehouse::ControlError>;
}
