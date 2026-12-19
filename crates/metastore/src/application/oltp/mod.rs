//! Operational Postgres (business-spec oltp, CAP-OLTP, ADR-014): database
//! instances here, synced tables in `synced`, change feeds in `feeds`.
//!
//! The control plane records names and queues jobs; the data plane creates
//! databases, copies snapshots and decodes WAL. A record and the job it
//! queues commit in one unit of work.
//!
//! Deleting a synced table or a change feed forgets the record at once and
//! queues a cleanup job (agent.proto SyncTable.drop, ChangeFeed.drop) in the
//! same unit of work; the API answers 200 with `cleanup_job_id`. Cleanup is
//! idempotent and retried like any job; if it still fails, nothing is left
//! that blocks deleteDatabaseInstance, whose drop removes the database's
//! slots and the database itself.
//!
//! Each instance's database also appears in the catalog as a read-only
//! foreign catalog (ADR-032 part 3, catalog `foreign_managed`), registered
//! with the instance and dropped with it in the same unit of work.

mod acl;
pub mod claims;
mod daily;
mod feeds;
pub mod online;
mod synced;

use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;

use super::Core;
use super::jobs::{DEFAULT_MAX_ATTEMPTS, enqueue_as};
use crate::domain::{CleanupTarget, DatabaseInstance, InstanceState, JobKind, OltpCleanup};
use crate::ports::UnitOfWork;
use lake_catalog::application::foreign_listing::ListingContext;
use lake_catalog::application::foreign_managed::{
    InstanceCatalog, drop_instance_catalog, register_instance_catalog,
};
use lake_catalog::domain::Table;
use lake_kernel::application::PageRequest;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

pub use daily::{MAX_BACKUPS, SetInstanceState};
pub use feeds::CreateChangeFeed;
pub use online::{CreateOnlineTable, OnlineTableView};
pub use synced::CreateSyncedTable;

pub const MAX_OLTP_ITEMS: usize = 1000;

#[derive(Clone, Debug)]
pub struct CreateInstance {
    pub name: String,
}

#[derive(Clone)]
pub struct OltpService {
    core: Arc<Core>,
}

/// The table's current Iceberg snapshot; an empty table has nothing to copy.
fn current_snapshot(t: &Table) -> AppResult<i64> {
    t.metadata
        .as_ref()
        .and_then(|m| m.get("current-snapshot-id"))
        .and_then(Value::as_i64)
        .filter(|id| *id >= 0)
        .ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: table {} has no snapshot to copy yet",
                t.full_name()
            ))
        })
}

fn parse_id(id: &str, what: Missing) -> AppResult<Uuid> {
    Uuid::parse_str(id).map_err(|_| AppError::not_found(what, id))
}

async fn instance_by_name(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<DatabaseInstance> {
    uow.oltp()
        .instance_by_name(name)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::DatabaseInstance, name))
}

async fn instance_by_id(uow: &mut dyn UnitOfWork, id: Uuid) -> AppResult<DatabaseInstance> {
    uow.oltp()
        .instance(id)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::DatabaseInstance, id))
}

/// A job of an OLTP kind, owned by the caller and run as `run_as`.
async fn queue(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    run_as: &str,
    job: (JobKind, Value),
) -> AppResult<Uuid> {
    let new = (job.0, job.1, DEFAULT_MAX_ATTEMPTS);
    Ok(enqueue_as(core, uow, p, Some(run_as), new).await?.id)
}

/// Queue the cleanup job of a deleted record, run as the caller, with the
/// row its agent spec is rebuilt from (claims::rebuild): the payload is
/// kept for display only.
async fn queue_cleanup(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    target: CleanupTarget,
    payload: Value,
) -> AppResult<Uuid> {
    let job = queue(core, uow, p, &p.name, (target.kind(), payload)).await?;
    let cleanup = OltpCleanup {
        job_id: job,
        workspace_id: p.tenant.workspace_id,
        target,
    };
    uow.oltp().insert_cleanup(&cleanup).await?;
    Ok(job)
}

/// The account purge's drop of one instance's database and logins
/// (ADR-039): the cleanup job deleteDatabaseInstance queues, run as
/// `system`, with no permission check - the purge itself is the platform's
/// decision, and the instance's records go with the account's later.
pub(crate) async fn queue_purge_drop(
    core: &Core,
    tenant: lake_kernel::domain::Tenant,
    instance: Uuid,
) -> AppResult<Uuid> {
    let mut uow = core.begin(tenant).await?;
    let i = instance_by_id(uow.as_mut(), instance).await?;
    let system = Principal::new("system", tenant, false);
    let target = CleanupTarget::Instance { instance_id: i.id };
    let job = queue_cleanup(
        core,
        uow.as_mut(),
        &system,
        target,
        provision_payload(&i, true),
    )
    .await?;
    core.commit(uow, tenant).await?;
    Ok(job)
}

/// Register the instance's catalog; returns the tuples to write.
async fn register_catalog(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    i: &DatabaseInstance,
) -> AppResult<Vec<TupleOp>> {
    let request = InstanceCatalog {
        instance_id: i.id,
        instance_name: i.name.clone(),
        workspace_id: i.workspace_id,
        database: i.database(),
        owner: i.owner.clone(),
    };
    let ctx = ListingContext {
        now: core.now(),
        ids: core.deps.ids.as_ref(),
    };
    Ok(register_instance_catalog(uow, &request, &ctx)
        .await?
        .map(|(_, ops)| ops)
        .unwrap_or_default())
}

fn provision_payload(i: &DatabaseInstance, drop: bool) -> Value {
    json!({
        "instance_id": i.id.to_string(),
        "database": i.database(),
        "drop": drop,
    })
}

impl OltpService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        OltpService { core }
    }

    /// Instances of the calling workspace the caller can use.
    pub async fn list_instances(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<DatabaseInstance>, Option<String>)> {
        let g = self.core.guard("listDatabaseInstances", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_OLTP_ITEMS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.oltp().list_instances(cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|i| i.id).collect();
            let ok = g
                .filter(
                    "filter database_instance CAN_USE",
                    AuthzKind::DatabaseInstance,
                    &ids,
                )
                .await?;
            cur.absorb(batch, ok, n, |i| i.name.clone());
        }
        Ok(cur.finish())
    }

    /// Record the instance, make the caller IS_OWNER, queue its database.
    pub async fn create_instance(
        &self,
        p: &Principal,
        req: CreateInstance,
    ) -> AppResult<DatabaseInstance> {
        let g = self.core.guard("createDatabaseInstance", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        DatabaseInstance::check_name(&req.name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut instance = DatabaseInstance {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            name: req.name,
            owner: p.name.clone(),
            state: InstanceState::Provisioning,
            last_job_id: Uuid::nil(),
            created_at: self.core.now(),
            capacity: crate::domain::oltp_daily::DEFAULT_CAPACITY.into(),
            backup_retention_days: crate::domain::oltp_daily::DEFAULT_RETENTION_DAYS,
        };
        let payload = provision_payload(&instance, false);
        instance.last_job_id = queue(
            &self.core,
            uow.as_mut(),
            p,
            &p.name,
            (JobKind::OltpProvision, payload),
        )
        .await?;
        uow.oltp().insert_instance(&instance).await?;
        let on = object(AuthzKind::DatabaseInstance, instance.id);
        let ws = object(AuthzKind::Workspace, instance.workspace_id);
        let mut ops = vec![
            TupleOp::Write(RelationTuple::owner(
                &p.name,
                AuthzKind::DatabaseInstance,
                instance.id,
            )),
            TupleOp::Write(RelationTuple::new(ws, "workspace", on)),
        ];
        ops.extend(register_catalog(&self.core, uow.as_mut(), &instance).await?);
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(instance)
    }

    pub async fn get_instance(&self, p: &Principal, name: &str) -> AppResult<DatabaseInstance> {
        let g = self.core.guard("getDatabaseInstance", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        Ok(instance)
    }

    /// Idempotent startup step: every instance of `tenant`'s workspace that
    /// predates its catalog (ADR-032 part 3) gets one. Returns how many.
    pub async fn ensure_catalogs(&self, tenant: lake_kernel::domain::Tenant) -> AppResult<usize> {
        let mut uow = self.core.begin(tenant).await?;
        let mut after: Option<String> = None;
        let mut ops = Vec::new();
        let mut added = 0;
        loop {
            let batch = uow
                .oltp()
                .list_instances(after.as_deref(), MAX_OLTP_ITEMS)
                .await?;
            let done = batch.len() < MAX_OLTP_ITEMS;
            after = batch.last().map(|i| i.name.clone());
            for i in &batch {
                let new = register_catalog(&self.core, uow.as_mut(), i).await?;
                added += usize::from(!new.is_empty());
                ops.extend(new);
            }
            if done {
                break;
            }
        }
        if added == 0 {
            return Ok(0);
        }
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, tenant).await?;
        Ok(added)
    }

    /// Drop the record and queue the drop of its database. An instance that
    /// still has synced tables or change feeds is refused.
    pub async fn delete_instance(&self, p: &Principal, name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteDatabaseInstance", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance IS_OWNER",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        if uow.oltp().dependents(instance.id).await? > 0 {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: database instance {name} still has synced tables or change feeds"
            )));
        }
        let payload = provision_payload(&instance, true);
        let target = CleanupTarget::Instance {
            instance_id: instance.id,
        };
        queue_cleanup(&self.core, uow.as_mut(), p, target, payload).await?;
        let mut ops = acl::revoke_all(uow.as_mut(), instance.id).await?;
        ops.extend(drop_instance_catalog(uow.as_mut(), instance.id).await?);
        uow.oltp().delete_instance(instance.id).await?;
        let on = object(AuthzKind::DatabaseInstance, instance.id);
        let ws = object(AuthzKind::Workspace, instance.workspace_id);
        ops.extend([
            TupleOp::Delete(RelationTuple::owner(
                &instance.owner,
                AuthzKind::DatabaseInstance,
                instance.id,
            )),
            TupleOp::Delete(RelationTuple::new(ws, "workspace", on)),
        ]);
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}
