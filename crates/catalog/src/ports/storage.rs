//! Storage ports: credential vending (P-CRED-01) and Iceberg metadata files.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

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
    /// The table the location belongs to (named in a signed grant).
    pub table_id: Uuid,
    /// True when the caller is an engine the platform does not run.
    pub external: bool,
    /// The caller's tenant: its account decides how storage is reached
    /// (saas credentials or hybrid grants, ADR-024) and whether external
    /// engines may get credentials at all (MetastoreInfo).
    pub tenant: Tenant,
}

/// Short-lived storage keys minted by the metastore itself (saas).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageKeys {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    pub expires_at: DateTime<Utc>,
    pub endpoint: String,
    pub region: String,
    pub path_style: bool,
}

/// Hybrid: a grant the control plane signed; the data-plane agent swaps it
/// for credentials it mints (R-07). Carries no key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedGrant {
    /// base64url(StorageGrant bytes) "." base64url(Ed25519 signature).
    pub token: String,
    pub expires_at: DateTime<Utc>,
}

/// What a vendor hands out for one table location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VendedCredential {
    Keys(StorageKeys),
    Grant(SignedGrant),
}

impl VendedCredential {
    /// When the credential (or the grant) stops being honoured.
    pub fn expires_at(&self) -> DateTime<Utc> {
        match self {
            VendedCredential::Keys(k) => k.expires_at,
            VendedCredential::Grant(g) => g.expires_at,
        }
    }
}

/// Strategy: in saas the metastore mints STS credentials itself; in hybrid
/// it signs a grant and the data-plane agent mints them (R-07).
#[async_trait]
pub trait CredentialVendor: Send + Sync {
    /// Credentials (or a signed grant) for exactly the requested location.
    async fn vend(&self, request: &CredentialRequest) -> AppResult<VendedCredential>;
}

/// Iceberg metadata files: written by the service identity (saas) or relayed
/// to a data-plane agent of the tenant's workspace over its stream (hybrid).
#[async_trait]
pub trait MetadataStore: Send + Sync {
    /// Writes one metadata file at `location` (`s3://bucket/key`) for `tenant`.
    async fn write(&self, tenant: Tenant, location: &str, body: Vec<u8>) -> AppResult<()>;
    /// Reads one metadata file for `tenant`.
    async fn read(&self, tenant: Tenant, location: &str) -> AppResult<Vec<u8>>;
}
