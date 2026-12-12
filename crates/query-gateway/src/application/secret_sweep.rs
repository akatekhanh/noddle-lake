//! Values of deleted secret scopes and connections leave the data plane
//! too (deleteSecretScope, deleteConnection). The control plane cannot
//! call the data plane (outbound only, P-BOUNDARY-01), so it keeps a
//! tombstone per deleted scope or connection and this sweeper asks for the
//! ones after its cursor (gateway channel `deleted-secrets`) and removes
//! their namespaces from the store. Only ids travel; values never reach
//! the control plane. A namespace name that does not parse is skipped, so
//! nothing outside the store can be named. The cursor lives in memory: a
//! restarted gateway sweeps every tombstone again, which removes nothing.

use super::query::QueryError;
use crate::domain::secrets::Namespace;
use crate::ports::secrets::{SecretStore, SecretTombstones};
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Pages read per sweep, at most (the channel caps a page).
const MAX_PAGES: usize = 20;

/// Removes the values of deleted scopes and connections.
pub struct SecretSweeper {
    tombstones: Arc<dyn SecretTombstones>,
    store: Arc<dyn SecretStore>,
    /// The only account served, when pinned.
    account: Option<Uuid>,
    cursor: Mutex<i64>,
}

impl SecretSweeper {
    pub fn new(
        tombstones: Arc<dyn SecretTombstones>,
        store: Arc<dyn SecretStore>,
        account: Option<Uuid>,
    ) -> Self {
        Self {
            tombstones,
            store,
            account,
            cursor: Mutex::new(0),
        }
    }

    /// One sweep: every tombstone after the cursor; returns how many
    /// namespaces held values and were removed. The cursor moves past a
    /// tombstone only once its namespace is gone.
    pub async fn sweep(&self) -> Result<usize, QueryError> {
        let mut cursor = self.cursor.lock().await;
        let mut removed = 0;
        for _ in 0..MAX_PAGES {
            let page = self.tombstones.deleted_since(*cursor, self.account).await?;
            if page.is_empty() {
                break;
            }
            for t in page {
                if let Some(namespace) = Namespace::parse(&t.namespace)
                    && self.store.purge(&namespace).await?
                {
                    removed += 1;
                }
                *cursor = (*cursor).max(t.seq);
            }
        }
        Ok(removed)
    }
}
