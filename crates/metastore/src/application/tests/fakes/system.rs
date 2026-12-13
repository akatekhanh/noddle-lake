//! Fakes of the audit log and the system tables' store over the shared
//! in-memory state. An event's cursor is its position in `Mem::audit` (+1),
//! a job's its position in `Mem::jobs` (+1); one account.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Mem;
use crate::domain::system_export::{
    GatewayCue, Recorded, StatementCue, advance, exports_event, exports_job,
};
use crate::domain::{
    AuditEvent, AuditQuery, ExportRange, Job, JobKind, JobRun, SourceRows, SystemSource,
    SystemTable,
};
use crate::ports::{AuditLog, ExportState, SystemTableStore};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

pub struct MemAudit(pub Arc<Mutex<Mem>>);

#[async_trait]
impl AuditLog for MemAudit {
    async fn record(&self, event: &AuditEvent) -> AppResult<()> {
        self.0.lock().unwrap().audit.push(event.clone());
        Ok(())
    }
    async fn list(&self, account: Uuid, q: &AuditQuery) -> AppResult<Vec<AuditEvent>> {
        let mem = self.0.lock().unwrap();
        let mut out: Vec<AuditEvent> = mem
            .audit
            .iter()
            .filter(|e| e.account_id == account && q.matches(e))
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse((a.event_time, a.event_id)));
        out.truncate(q.limit);
        Ok(out)
    }
}

/// A job as lakeflow.job_runs reads it.
pub fn run_of(j: &Job) -> JobRun {
    JobRun {
        job_id: j.id,
        account_id: Tenant::dev().account_id,
        workspace_id: j.workspace_id,
        kind: j.kind.as_str().into(),
        status: j.status.as_str().into(),
        owner: j.owner.clone(),
        run_as: j.run_as.clone(),
        attempt: j.attempt,
        max_attempts: j.max_attempts,
        error: j.error.clone(),
        created_at: j.created_at,
        finished_at: j.finished_at,
        updated_at: j.finished_at.unwrap_or(j.created_at),
        workflow_id: None,
        workflow_run_id: None,
    }
}

pub struct MemSystem(pub Arc<Mutex<Mem>>);

impl MemSystem {
    /// (cursor, recorded at, source row) past `cursor`, spec exclusions left out.
    fn past(&self, table: &SystemTable, cursor: i64) -> Vec<(i64, DateTime<Utc>, SourceRows)> {
        let mem = self.0.lock().unwrap();
        let seq = |i: usize| i64::try_from(i).unwrap() + 1;
        match table.source {
            SystemSource::Audit => (mem.audit.iter().enumerate())
                .filter(|(i, e)| seq(*i) > cursor && exports_event(e))
                .map(|(i, e)| (seq(i), e.event_time, SourceRows::Audit(vec![e.clone()])))
                .collect(),
            SystemSource::JobRuns => (mem.jobs.iter().enumerate())
                .map(|(i, j)| (i, run_of(j)))
                .filter(|(i, r)| seq(*i) > cursor && exports_job(r))
                .map(|(i, r)| (seq(i), r.updated_at, SourceRows::JobRuns(vec![r])))
                .collect(),
            // A history entry's cursor is its position (entries are
            // reported finished in these tests, so none moves).
            SystemSource::QueryHistory => (mem.daily.history.iter().enumerate())
                .filter(|(i, (_, e))| seq(*i) > cursor && e.status != "running")
                .map(|(i, (_, e))| {
                    let started_at = DateTime::from_timestamp_millis(e.started_at).unwrap();
                    let cue = StatementCue {
                        statement_id: e.statement_id,
                        workspace_id: e.workspace_id,
                        started_at,
                    };
                    (seq(i), started_at, SourceRows::Statements(vec![cue]))
                })
                .collect(),
            SystemSource::GatewayRequests => {
                let logged = |id: &Uuid| {
                    let e = mem.ai.endpoints.iter().find(|e| e.id == *id);
                    e.is_some_and(|e| e.config.payload_logging)
                };
                (mem.ai.usage.iter().enumerate())
                    .filter(|(i, u)| seq(*i) > cursor && logged(&u.endpoint_id))
                    .map(|(i, u)| {
                        let cue = GatewayCue {
                            request_id: u.request_id,
                            workspace_id: Tenant::dev().workspace_id,
                            at: u.at,
                        };
                        (seq(i), u.at, SourceRows::GatewayRequests(vec![cue]))
                    })
                    .collect()
            }
            SystemSource::BillingUsage | SystemSource::BillingListPrices => Vec::new(),
        }
    }
}

#[async_trait]
impl SystemTableStore for MemSystem {
    async fn accounts(&self) -> AppResult<Vec<Uuid>> {
        Ok(vec![Tenant::dev().account_id])
    }
    async fn state(&self, _account: Uuid, table: &SystemTable) -> AppResult<ExportState> {
        let mem = self.0.lock().unwrap();
        let (cursor, last_exported_at) = mem
            .system_exports
            .iter()
            .find(|(t, _, _)| t == table.name)
            .map_or((0, None), |(_, c, at)| (*c, Some(*at)));
        let last_job = mem
            .jobs
            .iter()
            .rev()
            .find(|j| j.kind == JobKind::SystemExport && j.payload["system_table"] == table.name)
            .map(|j| (j.id, j.status));
        Ok(ExportState {
            cursor,
            last_exported_at,
            last_job,
        })
    }
    async fn pending(&self, _account: Uuid, table: &SystemTable, cursor: i64) -> AppResult<i64> {
        Ok(i64::try_from(self.past(table, cursor).len()).unwrap())
    }
    async fn recorded(
        &self,
        _account: Uuid,
        table: &SystemTable,
        cursor: i64,
        limit: usize,
    ) -> AppResult<Vec<Recorded>> {
        Ok(self
            .past(table, cursor)
            .into_iter()
            .take(limit)
            .map(|(c, at, _)| (c, at))
            .collect())
    }
    async fn rows(&self, _job: Uuid, range: &ExportRange, limit: usize) -> AppResult<SourceRows> {
        let picked = self
            .past(&range.table, range.from)
            .into_iter()
            .filter(|(c, _, _)| *c <= range.to)
            .take(limit);
        let (mut events, mut runs, mut cues, mut statements) = (vec![], vec![], vec![], vec![]);
        for (_, _, row) in picked {
            match row {
                SourceRows::Audit(e) => events.extend(e),
                SourceRows::JobRuns(r) => runs.extend(r),
                SourceRows::GatewayRequests(c) => cues.extend(c),
                SourceRows::Statements(c) => statements.extend(c),
                SourceRows::BillingUsage(_) | SourceRows::BillingListPrices(_) => {}
            }
        }
        Ok(match range.table.source {
            SystemSource::Audit => SourceRows::Audit(events),
            SystemSource::JobRuns => SourceRows::JobRuns(runs),
            SystemSource::QueryHistory => SourceRows::Statements(statements),
            SystemSource::GatewayRequests => SourceRows::GatewayRequests(cues),
            SystemSource::BillingUsage => SourceRows::BillingUsage(Vec::new()),
            SystemSource::BillingListPrices => SourceRows::BillingListPrices(Vec::new()),
        })
    }
    async fn purge_audit(&self, _before: DateTime<Utc>) -> AppResult<u64> {
        Ok(0)
    }
}

/// A completed export moves the table's cursor (never backwards).
pub fn exported(mem: &mut Mem, table: &str, to_cursor: i64) {
    let now = Utc::now();
    match mem.system_exports.iter_mut().find(|(t, _, _)| t == table) {
        Some(row) => {
            row.1 = advance(row.1, to_cursor);
            row.2 = now;
        }
        None => mem.system_exports.push((table.to_string(), to_cursor, now)),
    }
}
