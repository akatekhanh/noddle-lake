//! Startup use case: the account, its metastore and its default workspace
//! exist, and the configured admins hold their relations (business-spec
//! actors.account_admin, actors.metastore_admin).

use std::sync::Arc;

use super::Core;
use crate::domain::Workspace;
use crate::domain::account_admin::AccountAdmin;
use crate::ports::UnitOfWork;
use lake_catalog::domain::Metastore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{ANY_USER, object};
use lake_kernel::domain::{AuthzKind, RelationTuple, Tenant, TupleOp};

/// Who administers what, from configuration.
#[derive(Clone, Debug, Default)]
pub struct Admins {
    pub account: Vec<String>,
    pub metastore: Vec<String>,
}

#[derive(Clone)]
pub struct BootstrapService {
    core: Arc<Core>,
}

/// Tuples that place a workspace in the account, attach it to the metastore
/// and link its `tokens` object (workspace_objects.tokens).
pub(super) fn workspace_tuples(
    tenant: Tenant,
    workspace: uuid::Uuid,
    metastore: uuid::Uuid,
) -> [TupleOp; 3] {
    [
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Workspace, workspace),
            "workspace",
            object(AuthzKind::Tokens, workspace),
        )),
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Account, tenant.account_id),
            "account",
            object(AuthzKind::Workspace, workspace),
        )),
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Workspace, workspace),
            "attached",
            object(AuthzKind::Metastore, metastore),
        )),
    ]
}

impl BootstrapService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        BootstrapService { core }
    }

    /// Idempotent: creates the account, metastore and default workspace on
    /// first start and (re)writes the admin tuples.
    pub async fn ensure_metastore(
        &self,
        tenant: Tenant,
        account_name: &str,
        admins: &Admins,
    ) -> AppResult<Metastore> {
        // Two instances starting together may race on the first insert; the
        // loser retries and finds the winner's rows.
        let mut attempt = 0;
        loop {
            match self.try_ensure(tenant, account_name, admins).await {
                Err(AppError::AlreadyExists(_)) if attempt < 3 => attempt += 1,
                other => return other,
            }
        }
    }

    async fn try_ensure(
        &self,
        tenant: Tenant,
        account_name: &str,
        admins: &Admins,
    ) -> AppResult<Metastore> {
        let mut uow = self.core.begin(tenant).await?;
        uow.workspaces().ensure_account(account_name).await?;
        let ms = self.ensure_metastore_row(uow.as_mut()).await?;
        self.ensure_default_workspace(uow.as_mut(), tenant).await?;
        let mut ops: Vec<TupleOp> = workspace_tuples(tenant, tenant.workspace_id, ms.id).into();
        ops.push(TupleOp::Write(RelationTuple::new(
            ANY_USER,
            "member",
            object(AuthzKind::Workspace, tenant.workspace_id),
        )));
        for a in &admins.metastore {
            ops.push(TupleOp::Write(RelationTuple::grant(
                a,
                "admin",
                AuthzKind::Metastore,
                ms.id,
            )));
        }
        // Configured account admins become rows once (AC-ID-03); one an
        // account admin removed since stays removed.
        let configured: Vec<AccountAdmin> = admins
            .account
            .iter()
            .map(|a| AccountAdmin::user(a))
            .collect();
        let held = uow
            .account_admins()
            .seed_account_admins(&configured, "system")
            .await?;
        for a in &held {
            ops.push(TupleOp::Write(RelationTuple::new(
                a.subject()?,
                "admin",
                object(AuthzKind::Account, tenant.account_id),
            )));
        }
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, tenant).await?;
        Ok(ms)
    }

    async fn ensure_metastore_row(&self, uow: &mut dyn UnitOfWork) -> AppResult<Metastore> {
        if let Some(ms) = uow.catalogs().metastore().await? {
            return Ok(ms);
        }
        let ms = Metastore {
            id: self.core.new_id(),
            name: "main".to_string(),
        };
        uow.catalogs().insert_metastore(&ms).await?;
        Ok(ms)
    }

    /// The default workspace has the tenant's workspace id; tokens without a
    /// workspace act there and every principal is its member.
    async fn ensure_default_workspace(
        &self,
        uow: &mut dyn UnitOfWork,
        tenant: Tenant,
    ) -> AppResult<()> {
        if uow.workspaces().by_id(tenant.workspace_id).await?.is_some() {
            return Ok(());
        }
        let ws = Workspace {
            id: tenant.workspace_id,
            name: Workspace::DEFAULT_NAME.to_string(),
            deployment_name: super::workspaces::default_deployment_name(
                Workspace::DEFAULT_NAME,
                tenant.workspace_id,
            )
            .into_string(),
            created_at: self.core.now(),
            created_by: "system".to_string(),
            // Placed by provisioning (tenancy::provisioning).
            data_plane_id: None,
        };
        uow.workspaces().insert(&ws).await
    }
}
