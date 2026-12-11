//! Storage ports: credential vending (P-CRED-01) and Iceberg metadata files.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::application::AppResult;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    ReadWrite,
}

/// What to vend: short-lived credentials for one table location only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialRequest {
    /// `s3://bucket/prefix` of the table.
    pub location: String,
    pub access: Access,
    /// Principal the credentials are issued for (audit / session name).
    pub principal: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendedCredential {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    pub expires_at: DateTime<Utc>,
    pub endpoint: String,
    pub region: String,
    pub path_style: bool,
}

/// Strategy: today the metastore mints STS credentials itself; in hybrid the
/// data-plane agent will mint them from a signed grant (R-07).
#[async_trait]
pub trait CredentialVendor: Send + Sync {
    async fn vend(&self, request: &CredentialRequest) -> AppResult<VendedCredential>;
}

/// Iceberg metadata files, written by the service identity.
#[async_trait]
pub trait MetadataStore: Send + Sync {
    async fn write(&self, location: &str, body: Vec<u8>) -> AppResult<()>;
    async fn read(&self, location: &str) -> AppResult<Vec<u8>>;
}
