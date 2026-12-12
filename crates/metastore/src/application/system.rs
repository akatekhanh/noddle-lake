//! The system catalog (business-spec system_catalog): its bootstrap,
//! listSystemTables, and the export side of the scheduler - queueing
//! system_export jobs, rebuilding their spec at claim time, and the audit
//! retention. Its read-only rule is lake-catalog's (application::system).

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::oltp::claims::{InternalSpec, Rebuilt};
use super::{Core, jobs};
use crate::domain::system_export::batch_end;
use crate::domain::system_tables::{EXPORT_LAG_SECS, MAX_EXPORT_ROWS, SYSTEM_TABLES};
use crate::domain::{ExportRange, Job, JobKind, JobStatus, SystemTable, Workspace};
use crate::ports::ExportState;
use lake_catalog::application::resolve;
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::system::{CATALOG_COMMENT, SYSTEM_CATALOG};
use lake_catalog::domain::{Catalog, IsolationMode};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;
use lake_kernel::domain::tuple::user;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};

/// A granted system_export job's work (agent.proto SystemExport).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemExportSpec {
    /// `<schema>.<table>` in the system catalog.
    pub table: String,
    /// (name, type) in order.
    pub columns: Vec<(String, String)>,
    pub key_columns: Vec<String>,
    /// JSON array of objects keyed by column name; never empty.
    pub rows_json: String,
}

/// One system table as listSystemTables shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemTableView {
    pub table: SystemTable,
    pub pending_rows: i64,
    pub last_exported_at: Option<DateTime<Utc>>,
    pub last_job: Option<(Uuid, JobStatus)>,
}

/// The spec of a system_export job, rebuilt from the job's cursor range:
/// the table's columns and key come from the domain and the rows from the
/// source tables; the payload is read for the table name and the range
/// only. A run as anyone but `system`, an unknown table or an empty or
/// oversized range can never run.
pub(super) async fn rebuild(core: &Core, job: &Job) -> AppResult<Rebuilt> {
    let range = match ExportRange::from_payload(&job.payload) {
        Ok(r) => r,
        Err(e) => return Ok(Rebuilt::Refused(e.to_string())),
    };
    if job.run_as != SYSTEM_PRINCIPAL {
        return Ok(Rebuilt::Refused(
            "a system_export job runs as the principal system only".into(),
        ));
    }
    let source = core
        .deps
        .system
        .rows(job.id, &range, MAX_EXPORT_ROWS + 1)
        .await?;
    let rows = source.rows(&range.table)?;
    if rows.is_empty() {
        return Ok(Rebuilt::Refused("nothing to export in this range".into()));
    }
    if rows.len() > MAX_EXPORT_ROWS {
        return Ok(Rebuilt::Refused(format!(
            "the range holds more than {MAX_EXPORT_ROWS} rows"
        )));
    }
    let rows_json = serde_json::Value::Array(rows).to_string();
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: SYSTEM_CATALOG.to_string(),
        system_export: Some(spec_of(&range.table, rows_json)),
        ..InternalSpec::default()
    })))
}

fn spec_of(table: &SystemTable, rows_json: String) -> SystemExportSpec {
    SystemExportSpec {
        table: table.name.to_string(),
        columns: table
            .columns
            .iter()
            .map(|(n, t)| (n.to_string(), t.as_str().to_string()))
            .collect(),
        key_columns: table.key.iter().map(|k| k.to_string()).collect(),
        rows_json,
    }
}

#[derive(Clone)]
pub struct SystemService {
    core: Arc<Core>,
}

impl SystemService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        SystemService { core }
    }

    /// listSystemTables: columns, key and export state of every system
    /// table; ACCOUNT_ADMIN only. Returns no rows (reading them needs SELECT).
    pub async fn list_tables(&self, p: &Principal) -> AppResult<Vec<SystemTableView>> {
        let g = self.core.guard("listSystemTables", p).await?;
        let account = p.tenant.account_id;
        g.check("check account ACCOUNT_ADMIN", AuthzKind::Account, account)
            .await?;
        let store = &self.core.deps.system;
        let mut out = Vec::with_capacity(SYSTEM_TABLES.len());
        for table in SYSTEM_TABLES {
            let state = store.state(account, &table).await?;
            let pending_rows = store.pending(account, &table, state.cursor).await?;
            out.push(SystemTableView {
                table,
                pending_rows,
                last_exported_at: state.last_exported_at,
                last_job: state.last_job,
            });
        }
        Ok(out)
    }

    /// Idempotent startup step: the metastore's system catalog exists,
    /// owned by `system` and open to every workspace, its tuples written
    /// through the outbox like any catalog's. A catalog already named
    /// system is taken as it is.
    pub async fn ensure_catalog(&self, tenant: Tenant) -> AppResult<()> {
        let mut uow = self.core.begin(tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        if let Some(c) = uow
            .catalogs()
            .catalog_by_name(ms.id, SYSTEM_CATALOG)
            .await?
        {
            if c.audit.owner != SYSTEM_PRINCIPAL {
                tracing::warn!(owner = %c.audit.owner, "catalog system predates the system catalog");
            }
            return Ok(());
        }
        let id = self.core.new_id();
        let catalog = Catalog {
            id,
            metastore_id: ms.id,
            name: SYSTEM_CATALOG.to_string(),
            comment: Some(CATALOG_COMMENT.to_string()),
            properties: Default::default(),
            storage_root: self.core.layout.catalog_root(tenant.account_id, id),
            isolation_mode: IsolationMode::Open,
            owner_subject: Some(user(SYSTEM_PRINCIPAL)),
            foreign: None,
            audit: Audit::new(SYSTEM_PRINCIPAL, self.core.now()),
        };
        match uow.catalogs().insert_catalog(&catalog).await {
            // Another instance bootstrapped it first.
            Err(AppError::AlreadyExists(_)) => return Ok(()),
            other => other?,
        }
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::parent(
                    AuthzKind::Catalog,
                    id,
                    AuthzKind::Metastore,
                    ms.id,
                )),
                TupleOp::Write(RelationTuple::owner(
                    SYSTEM_PRINCIPAL,
                    AuthzKind::Catalog,
                    id,
                )),
            ])
            .await?;
        self.core.commit(uow, tenant).await
    }

    /// One scheduler run: per account and system table with no open export
    /// job, queue one for the rows past the cursor recorded before the
    /// export lag (at most MAX_EXPORT_ROWS). Returns how many were queued.
    pub async fn export_tick(&self) -> AppResult<usize> {
        let before = self.core.now() - Duration::seconds(EXPORT_LAG_SECS);
        let mut queued = 0;
        for account in self.core.deps.system.accounts().await? {
            // Phase 5: only accounts this process serves (a byoc account's
            // record on the platform has no data here).
            let served = self.core.deps.tenancy.accounts.get(account).await?;
            if !served.is_some_and(|a| super::tenancy::serves(&self.core, &a)) {
                continue;
            }
            for table in SYSTEM_TABLES {
                let state = self.core.deps.system.state(account, &table).await?;
                if self.export_due(account, &table, &state, before).await? {
                    queued += 1;
                }
            }
        }
        Ok(queued)
    }

    async fn export_due(
        &self,
        account: Uuid,
        table: &SystemTable,
        state: &ExportState,
        before: DateTime<Utc>,
    ) -> AppResult<bool> {
        if state.open() {
            return Ok(false);
        }
        let recorded = self
            .core
            .deps
            .system
            .recorded(account, table, state.cursor, MAX_EXPORT_ROWS)
            .await?;
        let Some(to) = batch_end(&recorded, before) else {
            return Ok(false);
        };
        let range = ExportRange {
            table: *table,
            from: state.cursor,
            to,
        };
        self.queue(account, &range).await
    }

    /// Queue the export job in the account's default workspace, owned by
    /// and running as `system`. Losing the race to another instance (the
    /// one-open-job index) is not an error.
    async fn queue(&self, account: Uuid, range: &ExportRange) -> AppResult<bool> {
        let lookup = Tenant {
            account_id: account,
            workspace_id: Uuid::nil(),
        };
        let mut uow = self.core.begin(lookup).await?;
        let Some(ws) = uow.workspaces().by_name(Workspace::DEFAULT_NAME).await? else {
            return Ok(false);
        };
        drop(uow);
        let tenant = Tenant {
            account_id: account,
            workspace_id: ws.id,
        };
        let system = Principal::new(SYSTEM_PRINCIPAL, tenant, false);
        let mut uow = self.core.begin(tenant).await?;
        let new = (JobKind::SystemExport, range.payload(), 3);
        match jobs::enqueue(&self.core, uow.as_mut(), &system, new).await {
            Err(AppError::AlreadyExists(_)) => return Ok(false),
            other => other?,
        };
        match self.core.commit(uow, tenant).await {
            Err(AppError::AlreadyExists(_)) => Ok(false),
            other => other.map(|()| true),
        }
    }

    /// Audit retention: delete events older than `retention_days` that
    /// already reached access.audit. Returns how many went.
    pub async fn purge(&self) -> AppResult<u64> {
        let days = self.core.deps.settings.audit_retention_days.max(1);
        let before = self.core.now() - Duration::days(days);
        self.core.deps.system.purge_audit(before).await
    }
}
