//! Values of deleted secret scopes and connections leave the data plane
//! too (deleteSecretScope, deleteConnection), and a purged account's
//! values become unreadable everywhere they were copied (ADR-039). The
//! control plane cannot call the data plane (outbound only,
//! P-BOUNDARY-01), so it keeps a tombstone per deleted scope or connection,
//! plus one `account-<id>` tombstone per purged account, and this sweeper
//! asks for the ones after its cursor (gateway channel `deleted-secrets`).
//! A scope or connection tombstone removes that namespace from the store;
//! an account tombstone destroys the account's data key (crypto-shredding),
//! which also reaches backups that still hold its sealed values. Only ids
//! travel; values never reach the control plane. A name that parses as
//! neither is skipped - the plane's own key is never shredded - so nothing
//! outside the store can be named. The cursor lives in memory: a restarted
//! gateway sweeps every tombstone again, which removes nothing (purge and
//! shred are both idempotent).

use super::query::QueryError;
use crate::domain::secrets::{KeyOwner, Namespace};
use crate::ports::secrets::{SecretDataKeys, SecretStore, SecretTombstones, Tombstone};
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Pages read per sweep, at most (the channel caps a page).
const MAX_PAGES: usize = 20;

/// What one sweep did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// Namespaces that held values and were removed.
    pub purged: usize,
    /// Account data keys that existed and were destroyed.
    pub shredded: usize,
}

impl Swept {
    /// True when the sweep removed nothing.
    pub fn is_empty(&self) -> bool {
        self.purged == 0 && self.shredded == 0
    }
}

/// Removes the values of deleted scopes and connections and the data keys
/// of purged accounts.
pub struct SecretSweeper {
    tombstones: Arc<dyn SecretTombstones>,
    store: Arc<dyn SecretStore>,
    keys: Arc<dyn SecretDataKeys>,
    /// The only account served, when pinned.
    account: Option<Uuid>,
    cursor: Mutex<i64>,
}

impl SecretSweeper {
    /// A sweeper starting at cursor 0; `keys` is the same store's key ring.
    pub fn new(
        tombstones: Arc<dyn SecretTombstones>,
        store: Arc<dyn SecretStore>,
        keys: Arc<dyn SecretDataKeys>,
        account: Option<Uuid>,
    ) -> Self {
        Self {
            tombstones,
            store,
            keys,
            account,
            cursor: Mutex::new(0),
        }
    }

    /// One sweep: every tombstone after the cursor. The cursor moves past a
    /// tombstone only once its namespace is gone or its key destroyed; an
    /// error stops the sweep there, and the next one retries it.
    pub async fn sweep(&self) -> Result<Swept, QueryError> {
        let mut cursor = self.cursor.lock().await;
        let mut swept = Swept::default();
        for _ in 0..MAX_PAGES {
            let page = self.tombstones.deleted_since(*cursor, self.account).await?;
            if page.is_empty() {
                break;
            }
            for t in page {
                self.apply(&t, &mut swept).await?;
                *cursor = (*cursor).max(t.seq);
            }
        }
        Ok(swept)
    }

    /// Act on one tombstone: purge a scope or connection namespace, shred
    /// an account's data key, skip anything else.
    async fn apply(&self, t: &Tombstone, swept: &mut Swept) -> Result<(), QueryError> {
        if let Some(namespace) = Namespace::parse(&t.namespace) {
            if self.store.purge(&namespace).await? {
                swept.purged += 1;
            }
            return Ok(());
        }
        if let Some(KeyOwner::Account(account)) = KeyOwner::parse(&t.namespace)
            && self.keys.shred_account(account).await?
        {
            swept.shredded += 1;
        }
        Ok(())
    }
}
