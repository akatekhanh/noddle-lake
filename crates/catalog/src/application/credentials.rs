//! Temporary table credentials (P-CRED-01, AC-CRED-01, AC-PERM-08), never for
//! a table whose policies restrict the caller (AC-POL-03, AC-CRED-02).

use std::sync::Arc;

use uuid::Uuid;

use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Principal;

use super::Core;
use super::access::{self, Target};
use crate::domain::{AccessPath, CredentialScope, SecurableKind, Table, TableState};
use crate::ports::{Access, CredentialRequest, VendedCredential};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOperation {
    Read,
    ReadWrite,
}

impl TableOperation {
    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw {
            "READ" => Ok(TableOperation::Read),
            "READ_WRITE" => Ok(TableOperation::ReadWrite),
            other => Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: unsupported operation {other:?}"
            ))),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TableCredential {
    pub credential: VendedCredential,
    pub url: String,
}

#[derive(Clone)]
pub struct CredentialService {
    core: Arc<Core>,
}

impl CredentialService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        CredentialService { core }
    }

    pub async fn temporary_table_credentials(
        &self,
        p: &Principal,
        table_id: &str,
        operation: TableOperation,
    ) -> AppResult<TableCredential> {
        let g = self
            .core
            .guard("generateTemporaryTableCredentials", p)
            .await?;
        let id = Uuid::parse_str(table_id)
            .map_err(|_| AppError::invalid("INVALID_PARAMETER_VALUE: table_id must be a UUID"))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let t: Table = uow
            .tables()
            .table_by_id(id)
            .await?
            .filter(|t| t.state == TableState::Active)
            .ok_or_else(|| AppError::not_found(Missing::Table, table_id))?;
        drop(uow);
        super::foreign::ensure_lake_table(&t)?;
        if operation == TableOperation::ReadWrite {
            super::system::ensure_writable(&t.catalog_name, p)?;
        }
        // The operation's declared checks: SELECT, MODIFY for READ_WRITE,
        // and EXTERNAL USE SCHEMA for external engines.
        let path = AccessPath::ExternalEngineCredentials {
            write: operation == TableOperation::ReadWrite,
        };
        let target = Target::within(SecurableKind::Table, t.id, t.schema_id);
        let decision = access::require(&g, path, target).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        access::credential_policies(uow.as_mut(), p, t.id, &decision).await?;
        drop(uow);
        let mode = match decision.credentials {
            CredentialScope::ReadWrite => Access::ReadWrite,
            CredentialScope::Read | CredentialScope::None => Access::Read,
        };
        let credential = self
            .core
            .deps
            .vendor
            .vend(&CredentialRequest {
                location: t.storage_location.clone(),
                access: mode,
                principal: p.name.clone(),
                table_id: t.id,
                external: p.external,
                tenant: p.tenant,
            })
            .await?;
        Ok(TableCredential {
            credential,
            url: t.storage_location,
        })
    }
}
