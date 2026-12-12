//! The audit log and the system tables' sources (business-spec audit,
//! system_catalog).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::system_export::Recorded;
use crate::domain::{AuditEvent, AuditQuery, ExportRange, JobStatus, SourceRows, SystemTable};
use lake_kernel::application::AppResult;

/// The append-only audit log, as the request path sees it: it can add an
/// event and read the account's events, never change or delete one.
#[async_trait]
pub trait AuditLog: Send + Sync {
    /// Append one event.
    async fn record(&self, event: &AuditEvent) -> AppResult<()>;
    /// Events of `account` matching `query`, newest first (event_time, then
    /// event_id, descending), at most `query.limit`.
    async fn list(&self, account: Uuid, query: &AuditQuery) -> AppResult<Vec<AuditEvent>>;
}

/// Where one system table's export stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportState {
    /// The last source cursor that reached the table (0: none yet).
    pub cursor: i64,
    pub last_exported_at: Option<DateTime<Utc>>,
    /// The newest system_export job of the table.
    pub last_job: Option<(Uuid, JobStatus)>,
}

impl ExportState {
    /// Whether an export job of the table is pending or running.
    pub fn open(&self) -> bool {
        self.last_job
            .is_some_and(|(_, s)| matches!(s, JobStatus::Pending | JobStatus::Running))
    }
}

/// The sources of the system tables and their export cursors, read across
/// every workspace of an account (lake_scheduler, like the job queue).
/// Every read leaves out what the spec excludes from the table (the
/// principal `system`'s events, system_export jobs).
#[async_trait]
pub trait SystemTableStore: Send + Sync {
    /// Every active account.
    async fn accounts(&self) -> AppResult<Vec<Uuid>>;
    /// The export state of `table` in `account`.
    async fn state(&self, account: Uuid, table: &SystemTable) -> AppResult<ExportState>;
    /// Source rows past `cursor`.
    async fn pending(&self, account: Uuid, table: &SystemTable, cursor: i64) -> AppResult<i64>;
    /// The first `limit` source rows past `cursor`, in cursor order, with
    /// the time each was recorded.
    async fn recorded(
        &self,
        account: Uuid,
        table: &SystemTable,
        cursor: i64,
        limit: usize,
    ) -> AppResult<Vec<Recorded>>;
    /// The source rows of `range`, of the account that owns job `job`, at
    /// most `limit`, in cursor order.
    async fn rows(&self, job: Uuid, range: &ExportRange, limit: usize) -> AppResult<SourceRows>;
    /// Delete audit events recorded before `before` that already reached
    /// access.audit (at or below its export cursor); returns how many.
    async fn purge_audit(&self, before: DateTime<Utc>) -> AppResult<u64>;
}
