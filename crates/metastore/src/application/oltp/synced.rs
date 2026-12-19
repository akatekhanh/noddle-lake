//! Synced tables: a lake table copied into a Postgres table of an instance at
//! a pinned snapshot (business-spec oltp, AC-OLTP-01, AC-OLTP-03).

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    MAX_OLTP_ITEMS, OltpService, current_snapshot, instance_by_id, instance_by_name, parse_id,
    queue, queue_cleanup,
};
use crate::application::Core;
use crate::domain::oltp::pg_table;
use crate::domain::{CleanupTarget, DatabaseInstance, JobKind, SyncMode, SyncedTable};
use crate::ports::UnitOfWork;
use lake_catalog::application::resolve;
use lake_catalog::domain::{Table, TableFullName};
use lake_kernel::application::PageRequest;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

#[derive(Clone, Debug)]
pub struct CreateSyncedTable {
    /// Database instance name.
    pub instance: String,
    /// catalog.schema.table of the lake table.
    pub source_table: String,
    /// Postgres schema.table (bare name: public).
    pub target_table: String,
    /// SNAPSHOT (default) or TRIGGERED.
    pub mode: Option<String>,
}

fn sync_payload(t: &SyncedTable, i: &DatabaseInstance, catalog: &str) -> Value {
    json!({
        "drop": false,
        "synced_table_id": t.id.to_string(),
        "catalog": catalog,
        "source_table": t.source_table,
        "source_table_id": t.source_table_id.to_string(),
        "snapshot_id": t.snapshot_id,
        "database": i.database(),
        "target_table": t.target_table,
    })
}

/// The cleanup job of a deleted synced table: drop its Postgres table.
pub(super) fn drop_payload(t: &SyncedTable, i: &DatabaseInstance) -> Value {
    let catalog = t.source_table.split('.').next().unwrap_or_default();
    json!({
        "drop": true,
        "synced_table_id": t.id.to_string(),
        "catalog": catalog,
        "source_table": t.source_table,
        "source_table_id": t.source_table_id.to_string(),
        "snapshot_id": t.snapshot_id,
        "database": i.database(),
        "target_table": t.target_table,
    })
}

/// A synced table makes the source readable to every CAN_USE holder of the
/// instance, so a source with a row filter or column mask is refused
/// (business-spec policies.rules, AC-OLTP-03).
pub(super) async fn refuse_policies(uow: &mut dyn UnitOfWork, t: &Table) -> AppResult<()> {
    if uow.policies().table_policies(t.id).await?.is_empty() {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: table {} has a row filter or column mask and cannot be synced to Postgres.",
        t.full_name()
    )))
}

/// Record a synced table of `t` on `instance` and queue its first copy at
/// the source's current snapshot, run as the caller; the caller's checks
/// and the policy refusal are made (createSyncedTable, createOnlineTable).
pub(super) async fn insert_synced_in(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    (t, instance): (&Table, &DatabaseInstance),
    (target_table, mode): (String, SyncMode),
) -> AppResult<SyncedTable> {
    let mut synced = SyncedTable {
        id: core.new_id(),
        workspace_id: p.tenant.workspace_id,
        instance_id: instance.id,
        source_table_id: t.id,
        source_table: t.full_name(),
        target_table,
        mode,
        snapshot_id: current_snapshot(t)?,
        synced_snapshot_id: None,
        last_job_id: Uuid::nil(),
        created_by: p.name.clone(),
        created_at: core.now(),
        synced_at: None,
    };
    let payload = sync_payload(&synced, instance, &t.catalog_name);
    synced.last_job_id = queue(core, uow, p, &p.name, (JobKind::SyncTable, payload)).await?;
    uow.oltp().insert_synced(&synced).await?;
    Ok(synced)
}

async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<SyncedTable> {
    let uuid = parse_id(id, Missing::SyncedTable)?;
    uow.oltp()
        .synced(uuid)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::SyncedTable, id))
}

impl OltpService {
    /// Record the synced table and queue its first copy at the source's
    /// current snapshot. Needs MANAGE on the source and CAN_MANAGE on the instance.
    pub async fn create_synced(
        &self,
        p: &Principal,
        req: CreateSyncedTable,
    ) -> AppResult<SyncedTable> {
        let g = self.core.guard("createSyncedTable", p).await?;
        let source = TableFullName::parse(&req.source_table)?;
        let target_table = pg_table(&req.target_table)?;
        let mode = match req.mode.as_deref() {
            Some(m) => SyncMode::parse(m)?,
            None => SyncMode::Snapshot,
        };
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table_by_name(uow.as_mut(), &source, false).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let instance = instance_by_name(uow.as_mut(), &req.instance).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        refuse_policies(uow.as_mut(), &t).await?;
        let synced = insert_synced_in(
            &self.core,
            uow.as_mut(),
            p,
            (&t, &instance),
            (target_table, mode),
        )
        .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(synced)
    }

    /// Synced tables of one instance (`instance` names it).
    pub async fn list_synced(
        &self,
        p: &Principal,
        instance: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<SyncedTable>, Option<String>)> {
        let g = self.core.guard("listSyncedTables", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), instance).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_OLTP_ITEMS,
            MAX_OLTP_ITEMS,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.oltp().list_synced(instance.id, cur.after(), n).await?;
            let ok = vec![true; batch.len()];
            cur.absorb(batch, ok, n, |t| t.target_table.clone());
        }
        Ok(cur.finish())
    }

    pub async fn get_synced(&self, p: &Principal, id: &str) -> AppResult<SyncedTable> {
        let g = self.core.guard("getSyncedTable", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let synced = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            synced.instance_id,
        )
        .await?;
        Ok(synced)
    }

    /// Forget the synced table and queue the drop of its Postgres table, run
    /// as the caller; returns the cleanup job.
    pub async fn delete_synced(&self, p: &Principal, id: &str) -> AppResult<Uuid> {
        let g = self.core.guard("deleteSyncedTable", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let synced = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            synced.instance_id,
        )
        .await?;
        let instance = instance_by_id(uow.as_mut(), synced.instance_id).await?;
        let payload = drop_payload(&synced, &instance);
        let target = CleanupTarget::SyncedTable {
            synced_table_id: synced.id,
            instance_id: instance.id,
            target_table: synced.target_table.clone(),
        };
        let job = queue_cleanup(&self.core, uow.as_mut(), p, target, payload).await?;
        uow.oltp().delete_synced(synced.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(job)
    }

    /// Triggered mode only: queue a copy at the source's current snapshot,
    /// run as the creator (the scheduler re-checks the creator's MANAGE and
    /// the source's policies when an agent claims it).
    pub async fn refresh_synced(&self, p: &Principal, id: &str) -> AppResult<SyncedTable> {
        let g = self.core.guard("refreshSyncedTable", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut synced = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            synced.instance_id,
        )
        .await?;
        if synced.mode != SyncMode::Triggered {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: only a TRIGGERED synced table can be refreshed",
            ));
        }
        let t = uow
            .tables()
            .table_by_id(synced.source_table_id)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Table, &synced.source_table))?;
        let instance = instance_by_id(uow.as_mut(), synced.instance_id).await?;
        synced.snapshot_id = current_snapshot(&t)?;
        let payload = sync_payload(&synced, &instance, &t.catalog_name);
        let creator = synced.created_by.clone();
        synced.last_job_id = queue(
            &self.core,
            uow.as_mut(),
            p,
            &creator,
            (JobKind::SyncTable, payload),
        )
        .await?;
        uow.oltp().update_synced(&synced).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(synced)
    }
}
