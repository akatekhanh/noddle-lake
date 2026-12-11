//! Startup use case: the account's metastore exists and its admins hold the
//! admin relation (business-spec actors.metastore_admin).

use std::sync::Arc;

use super::{AppError, AppResult, Core};
use crate::domain::{AuthzKind, Metastore, RelationTuple, Tenant, TupleOp};

#[derive(Clone)]
pub struct BootstrapService {
    core: Arc<Core>,
}

impl BootstrapService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        BootstrapService { core }
    }

    /// Idempotent: creates the account and metastore on first start and
    /// (re)writes the admin tuples.
    pub async fn ensure_metastore(
        &self,
        tenant: Tenant,
        account_name: &str,
        admins: &[String],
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
        admins: &[String],
    ) -> AppResult<Metastore> {
        let mut uow = self.core.begin(tenant).await?;
        uow.catalogs().ensure_account(account_name).await?;
        let ms = match uow.catalogs().metastore().await? {
            Some(ms) => ms,
            None => {
                let ms = Metastore {
                    id: self.core.deps.ids.new_id(),
                    name: "main".to_string(),
                };
                uow.catalogs().insert_metastore(&ms).await?;
                ms
            }
        };
        let ops: Vec<TupleOp> = admins
            .iter()
            .map(|a| {
                TupleOp::Write(RelationTuple::grant(
                    a,
                    "admin",
                    AuthzKind::Metastore,
                    ms.id,
                ))
            })
            .collect();
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, tenant).await?;
        Ok(ms)
    }
}
