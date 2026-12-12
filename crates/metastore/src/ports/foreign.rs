//! Pending listings of foreign catalogs (ADR-032) across accounts, for the
//! query gateways' channel: what a data plane needs to list one remote
//! database, never a secret.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use lake_kernel::application::AppResult;
use uuid::Uuid;

/// One claimed listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignSyncWork {
    pub catalog_id: Uuid,
    pub account_id: Uuid,
    /// The workspace whose caller asked (the listing lands in its tenant).
    pub workspace_id: Uuid,
    /// The connection it reads through; None for a database instance's
    /// catalog.
    pub connection_id: Option<Uuid>,
    /// The database instance it mirrors (ADR-032 part 3): the data plane
    /// lists it with a login it issues itself.
    pub instance_id: Option<Uuid>,
    /// `POSTGRESQL` or `MYSQL`.
    pub connection_type: String,
    /// The connection's non-secret options (host, port, user, ...).
    pub options: BTreeMap<String, String>,
    pub database: String,
    pub claimed_at: DateTime<Utc>,
}

#[async_trait]
pub trait ForeignSyncQueue: Send + Sync {
    /// Claim up to `limit` pending listings (of `account` when given) that
    /// nobody claimed within `lease`, oldest request first.
    async fn claim(
        &self,
        account: Option<Uuid>,
        limit: usize,
        lease: Duration,
    ) -> AppResult<Vec<ForeignSyncWork>>;
}
