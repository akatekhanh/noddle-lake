//! A metastore as the account console manages it (openapi MetastoreInfo):
//! its admin (business-spec actors.metastore_admin, set by updateMetastore
//! from phase 5), region, storage root and whether external engines may get
//! credentials at all.

use chrono::{DateTime, Utc};
use uuid::Uuid;

/// One metastore of the account (one per region, business-spec tenancy).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetastoreRecord {
    pub id: Uuid,
    pub name: String,
    pub region: Option<String>,
    /// The metastore admin, a user or group name; None on a metastore of an
    /// earlier phase whose admins came from configuration only.
    pub owner: Option<String>,
    /// The owner's tuple subject when the owner was set (user or group).
    pub owner_subject: Option<String>,
    pub storage_root: Option<String>,
    pub external_access_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub created_by: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// What updateMetastore may change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetastoreChange {
    pub owner: Option<String>,
    pub external_access_enabled: Option<bool>,
}

impl MetastoreChange {
    pub fn is_empty(&self) -> bool {
        self.owner.is_none() && self.external_access_enabled.is_none()
    }
}
