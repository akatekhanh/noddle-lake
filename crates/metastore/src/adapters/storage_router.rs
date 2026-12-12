//! Storage per account (ADR-024): one process serves saas and hybrid
//! accounts, so credential vending and Iceberg metadata files are routed by
//! the caller's account mode - saas (and a byoc deployment's own account)
//! to STS and S3, hybrid to signed grants and the agent relay. It also
//! refuses external engines when the account's metastore turned external
//! access off (MetastoreInfo.external_access_enabled).

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::DeploymentMode;
use crate::ports::{AccountStore, UnitOfWorkFactory};
use lake_catalog::ports::{CredentialRequest, CredentialVendor, MetadataStore, VendedCredential};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

/// One way of reaching storage.
#[derive(Clone)]
pub struct StoragePath {
    pub vendor: Arc<dyn CredentialVendor>,
    pub metadata: Arc<dyn MetadataStore>,
}

pub struct StorageRouter {
    accounts: Arc<dyn AccountStore>,
    uow: Arc<dyn UnitOfWorkFactory>,
    /// STS and S3 (a saas process, a byoc deployment).
    direct: Option<StoragePath>,
    /// Signed grants and the relay (a hybrid process, or a saas one with
    /// LAKE_GRANT_SIGNING_KEY).
    hybrid: Option<StoragePath>,
    /// account -> mode; an account's mode is fixed after creation.
    modes: RwLock<HashMap<Uuid, DeploymentMode>>,
}

impl StorageRouter {
    pub fn new(
        accounts: Arc<dyn AccountStore>,
        uow: Arc<dyn UnitOfWorkFactory>,
        direct: Option<StoragePath>,
        hybrid: Option<StoragePath>,
    ) -> Self {
        StorageRouter {
            accounts,
            uow,
            direct,
            hybrid,
            modes: RwLock::new(HashMap::new()),
        }
    }

    async fn mode(&self, account: Uuid) -> AppResult<DeploymentMode> {
        if let Some(m) = self
            .modes
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&account)
        {
            return Ok(*m);
        }
        let mode = self
            .accounts
            .get(account)
            .await?
            .ok_or_else(|| AppError::internal(format!("account {account} does not exist")))?
            .mode;
        self.modes
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account, mode);
        Ok(mode)
    }

    async fn path(&self, tenant: Tenant) -> AppResult<&StoragePath> {
        let (path, what) = match self.mode(tenant.account_id).await? {
            DeploymentMode::Hybrid => (&self.hybrid, "LAKE_GRANT_SIGNING_KEY (hybrid accounts)"),
            DeploymentMode::Saas | DeploymentMode::Byoc => {
                (&self.direct, "storage settings (saas accounts)")
            }
        };
        path.as_ref()
            .ok_or_else(|| AppError::internal(format!("this process has no {what}")))
    }

    /// PERMISSION_DENIED for an external engine when the account's
    /// metastore does not allow external access.
    async fn external_allowed(&self, tenant: Tenant) -> AppResult<()> {
        let mut uow = self.uow.begin(tenant).await?;
        let open = uow
            .metastores()
            .list()
            .await?
            .iter()
            .all(|m| m.external_access_enabled);
        if open {
            return Ok(());
        }
        Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: the metastore admin turned external access off; external engines get no credentials."
                .into(),
        ))
    }
}

#[async_trait]
impl CredentialVendor for StorageRouter {
    async fn vend(&self, request: &CredentialRequest) -> AppResult<VendedCredential> {
        if request.external {
            self.external_allowed(request.tenant).await?;
        }
        self.path(request.tenant).await?.vendor.vend(request).await
    }
}

#[async_trait]
impl MetadataStore for StorageRouter {
    async fn write(&self, tenant: Tenant, location: &str, body: Vec<u8>) -> AppResult<()> {
        let path = self.path(tenant).await?;
        path.metadata.write(tenant, location, body).await
    }

    async fn read(&self, tenant: Tenant, location: &str) -> AppResult<Vec<u8>> {
        self.path(tenant)
            .await?
            .metadata
            .read(tenant, location)
            .await
    }
}
