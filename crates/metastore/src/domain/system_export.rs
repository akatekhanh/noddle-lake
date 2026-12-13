//! System-table exports (data_paths.system_table_export): which source rows
//! an export batch holds, how they become rows of a system table, and how a
//! table's export cursor moves.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use lake_catalog::domain::system::SYSTEM_CATALOG;
use lake_kernel::domain::DomainError;
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;

use super::JobKind;
use super::audit::AuditEvent;
use super::platform_ops::usage::UsageRecord;
use super::system_tables::{MAX_EXPORT_ROWS, SystemSource, SystemTable};
use lake_billing::domain::list_prices::ListPrice;
use prices::price_row;

mod prices;

/// A job as lakeflow.job_runs records it: its latest state.
#[derive(Clone, Debug, PartialEq)]
pub struct JobRun {
    pub job_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub kind: String,
    pub status: String,
    pub owner: String,
    pub run_as: String,
    pub attempt: i32,
    pub max_attempts: i32,
    /// jobs.error.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    /// The workflow and run whose task ran this job
    /// (workflow_task_jobs, every job a task run produced), if any.
    pub workflow_id: Option<Uuid>,
    pub workflow_run_id: Option<Uuid>,
}

/// The cursor range of one export job: source rows after `from` up to and
/// including `to`, of one system table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportRange {
    pub table: SystemTable,
    pub from: i64,
    pub to: i64,
}

impl ExportRange {
    /// The range a system_export job's payload names. Only the table name
    /// (a known system table) and the cursors are read; nothing else in the
    /// payload is ever used.
    pub fn from_payload(payload: &Value) -> Result<Self, DomainError> {
        let name = payload
            .get("system_table")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let table = SystemTable::by_name(name)
            .ok_or_else(|| DomainError::Invalid(format!("{name:?} is not a system table")))?;
        let cursor = |key: &str| payload.get(key).and_then(Value::as_i64);
        match (cursor("from_cursor"), cursor("to_cursor")) {
            (Some(from), Some(to)) if 0 <= from && from < to => Ok(ExportRange { table, from, to }),
            _ => Err(DomainError::Invalid(
                "an export range needs 0 <= from_cursor < to_cursor".into(),
            )),
        }
    }

    /// The payload a queued export job carries (JobPayload).
    pub fn payload(&self) -> Value {
        json!({
            "catalog": SYSTEM_CATALOG,
            "system_table": self.table.name,
            "from_cursor": self.from,
            "to_cursor": self.to,
        })
    }
}

/// A source row's cursor and when it was recorded.
pub type Recorded = (i64, DateTime<Utc>);

/// The end of the next batch: the last of the first `MAX_EXPORT_ROWS` rows
/// (in cursor order) that were all recorded before `before`. Rows recorded
/// within the export lag stop the batch, so a later row never gets ahead of
/// an earlier one still being written.
pub fn batch_end(rows: &[Recorded], before: DateTime<Utc>) -> Option<i64> {
    rows.iter()
        .take(MAX_EXPORT_ROWS)
        .take_while(|(_, at)| *at < before)
        .map(|(cursor, _)| *cursor)
        .last()
}

/// A completed export moves the cursor forward, never back.
pub fn advance(current: i64, to: i64) -> i64 {
    current.max(to)
}

/// Whether an audit event belongs in access.audit: the export jobs' own
/// calls (principal `system`) stay in the live log only.
pub fn exports_event(e: &AuditEvent) -> bool {
    e.principal.as_deref() != Some(SYSTEM_PRINCIPAL)
}

/// Whether a job belongs in lakeflow.job_runs: system_export jobs do not.
pub fn exports_job(j: &JobRun) -> bool {
    j.kind != JobKind::SystemExport.as_str()
}

fn ts(t: DateTime<Utc>) -> Value {
    Value::String(t.to_rfc3339_opts(SecondsFormat::Micros, true))
}

fn opt<T: ToString>(v: Option<T>) -> Value {
    v.map_or(Value::Null, |x| Value::String(x.to_string()))
}

fn audit_row(e: &AuditEvent) -> Map<String, Value> {
    let params = e.request_params.as_ref().map(Value::to_string);
    let pairs = [
        ("event_id", json!(e.event_id.to_string())),
        ("event_time", ts(e.event_time)),
        ("account_id", json!(e.account_id.to_string())),
        ("workspace_id", opt(e.workspace_id)),
        ("principal", opt(e.principal.as_ref())),
        ("internal", json!(e.internal)),
        ("job_id", opt(e.job_id)),
        ("source_address", opt(e.source_address.as_ref())),
        ("user_agent", opt(e.user_agent.as_ref())),
        ("service", json!(e.service)),
        ("action", json!(e.action)),
        ("method", json!(e.method)),
        ("path", json!(e.path)),
        ("status_code", json!(e.status_code)),
        ("error_code", opt(e.error_code.as_ref())),
        ("request_params", opt(params)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn job_row(j: &JobRun) -> Map<String, Value> {
    let pairs = [
        ("job_id", json!(j.job_id.to_string())),
        ("account_id", json!(j.account_id.to_string())),
        ("workspace_id", json!(j.workspace_id.to_string())),
        ("kind", json!(j.kind)),
        ("status", json!(j.status)),
        ("owner", json!(j.owner)),
        ("run_as", json!(j.run_as)),
        ("attempt", json!(j.attempt)),
        ("max_attempts", json!(j.max_attempts)),
        ("error", opt(j.error.as_ref())),
        ("created_at", ts(j.created_at)),
        ("finished_at", j.finished_at.map_or(Value::Null, ts)),
        ("updated_at", ts(j.updated_at)),
        ("workflow_id", opt(j.workflow_id)),
        ("workflow_run_id", opt(j.workflow_run_id)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// One call of a payload-logging endpoint as the control plane knows it
/// (M1 ids only): the cue for the data plane to write ai.gateway_requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayCue {
    pub request_id: uuid::Uuid,
    pub workspace_id: uuid::Uuid,
    pub at: DateTime<Utc>,
}

fn cue_row(c: &GatewayCue) -> Map<String, Value> {
    let pairs = [
        ("request_id", json!(c.request_id.to_string())),
        ("workspace_id", json!(c.workspace_id.to_string())),
        ("event_time", ts(c.at)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// One finished warehouse statement as the control plane knows it (M1
/// ids only): the cue for the data plane to write query.history from its
/// statement log, text included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementCue {
    pub statement_id: Uuid,
    pub workspace_id: Uuid,
    /// When the statement started.
    pub started_at: DateTime<Utc>,
}

fn statement_cue_row(c: &StatementCue) -> Map<String, Value> {
    let pairs = [
        ("statement_id", json!(c.statement_id.to_string())),
        ("workspace_id", json!(c.workspace_id.to_string())),
        ("start_time", ts(c.started_at)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// One usage record as system.billing.usage holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct BilledUsage {
    pub record: UsageRecord,
    pub recorded_at: DateTime<Utc>,
}

fn json_text(m: &Map<String, Value>) -> Value {
    Value::String(Value::Object(m.clone()).to_string())
}

fn usage_row(u: &BilledUsage) -> Map<String, Value> {
    let r = &u.record;
    let micros = (r.quantity * 1e6).round();
    let pairs = [
        ("record_id", json!(r.id.to_string())),
        ("account_id", json!(r.account_id.to_string())),
        ("workspace_id", opt(r.workspace_id)),
        ("usage_hour", ts(r.usage_hour)),
        ("meter", json!(r.meter.as_str())),
        ("unit", json!(r.meter.unit())),
        ("usage_quantity_micros", json!(micros as i64)),
        ("product", opt(r.meter.product().map(|p| p.as_str()))),
        ("compute_id", opt(r.compute_id)),
        ("job_id", opt(r.job_id)),
        ("run_as", opt(r.run_as.as_ref())),
        ("usage_keys", json_text(&r.keys)),
        ("custom_tags", json_text(&r.tags)),
        ("source", json!(r.source.as_str())),
        ("recorded_at", ts(u.recorded_at)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// The source rows of one batch, as the store returned them.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceRows {
    Audit(Vec<AuditEvent>),
    JobRuns(Vec<JobRun>),
    /// ai.gateway_requests: ids only; the agent writes the rows from the
    /// data plane's payload log of the workspaces named.
    GatewayRequests(Vec<GatewayCue>),
    /// query.history: ids only; the agent writes the rows from the data
    /// plane's statement log.
    Statements(Vec<StatementCue>),
    /// billing.usage: the account's usage records (M1).
    BillingUsage(Vec<BilledUsage>),
    /// billing.list_prices: the account's list prices (M1).
    BillingListPrices(Vec<ListPrice>),
}

impl SourceRows {
    /// The rows of `table` (agent.proto SystemExport.rows_json): one object
    /// per row keyed by every column name, leaving out what the spec
    /// excludes. Errors when the rows are not of the table's source.
    pub fn rows(&self, table: &SystemTable) -> Result<Vec<Value>, DomainError> {
        let rows: Vec<Map<String, Value>> = match (self, table.source) {
            (SourceRows::Audit(events), SystemSource::Audit) => events
                .iter()
                .filter(|e| exports_event(e))
                .map(audit_row)
                .collect(),
            (SourceRows::JobRuns(jobs), SystemSource::JobRuns) => jobs
                .iter()
                .filter(|j| exports_job(j))
                .map(job_row)
                .collect(),
            (SourceRows::GatewayRequests(cues), SystemSource::GatewayRequests) => {
                cues.iter().map(cue_row).collect()
            }
            (SourceRows::Statements(cues), SystemSource::QueryHistory) => {
                cues.iter().map(statement_cue_row).collect()
            }
            (SourceRows::BillingUsage(records), SystemSource::BillingUsage) => {
                records.iter().map(usage_row).collect()
            }
            (SourceRows::BillingListPrices(prices), SystemSource::BillingListPrices) => {
                prices.iter().map(price_row).collect()
            }
            _ => {
                return Err(DomainError::Invalid(format!(
                    "rows of another source for {}",
                    table.name
                )));
            }
        };
        Ok(rows.into_iter().map(Value::Object).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::system_tables::{AUDIT, JOB_RUNS};

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_765_000_000 + secs, 0).unwrap()
    }

    #[test]
    fn a_batch_ends_before_the_first_row_inside_the_lag() {
        let rows = [(3, at(0)), (7, at(5)), (9, at(40)), (12, at(1))];
        assert_eq!(batch_end(&rows, at(30)), Some(7));
        assert_eq!(batch_end(&rows[2..], at(30)), None);
        let many: Vec<Recorded> = (1..=1500).map(|i| (i, at(0))).collect();
        assert_eq!(batch_end(&many, at(30)), Some(1000));
    }

    #[test]
    fn the_cursor_never_moves_backwards() {
        assert_eq!(advance(10, 20), 20);
        assert_eq!(advance(20, 10), 20);
    }

    #[test]
    fn ranges_read_only_the_table_and_the_cursors() {
        let r = ExportRange::from_payload(&json!({
            "catalog": "evil", "system_table": "access.audit",
            "from_cursor": 1, "to_cursor": 5, "sql": "DROP TABLE x"
        }))
        .unwrap();
        assert_eq!((r.table, r.from, r.to), (AUDIT, 1, 5));
        assert_eq!(r.payload()["catalog"], "system");
        for bad in [
            json!({ "system_table": "access.secrets", "from_cursor": 0, "to_cursor": 1 }),
            json!({ "system_table": "access.audit", "from_cursor": 5, "to_cursor": 5 }),
            json!({ "system_table": "access.audit", "from_cursor": -1, "to_cursor": 5 }),
            json!({ "system_table": "access.audit" }),
        ] {
            assert!(ExportRange::from_payload(&bad).is_err(), "{bad}");
        }
    }

    fn job(kind: &str) -> JobRun {
        JobRun {
            job_id: Uuid::from_u128(1),
            account_id: Uuid::from_u128(2),
            workspace_id: Uuid::from_u128(3),
            kind: kind.into(),
            status: "failed".into(),
            owner: "alice".into(),
            run_as: "alice".into(),
            attempt: 1,
            max_attempts: 3,
            error: Some("boom".into()),
            created_at: at(0),
            finished_at: None,
            updated_at: at(1),
            workflow_id: None,
            workflow_run_id: Some(Uuid::from_u128(9)),
        }
    }

    fn event(principal: Option<&str>) -> AuditEvent {
        AuditEvent {
            event_id: Uuid::from_u128(5),
            event_time: at(2),
            account_id: Uuid::from_u128(2),
            workspace_id: None,
            principal: principal.map(String::from),
            internal: true,
            job_id: None,
            source_address: Some("127.0.0.1:5000".into()),
            user_agent: None,
            service: "catalog".into(),
            action: "createCatalog".into(),
            method: "POST".into(),
            path: "/api/2.1/unity-catalog/catalogs".into(),
            status_code: 403,
            error_code: Some("PERMISSION_DENIED".into()),
            request_params: Some(json!({ "name": "c", "n": 1 })),
        }
    }

    /// The encoding the data-plane agent enforces: integers as JSON
    /// integers, booleans as JSON booleans, timestamps as RFC 3339 strings,
    /// JSON documents as strings, NULL as null, the key never null.
    #[test]
    fn audit_rows_follow_the_agent_encoding_and_skip_the_system_principal() {
        let rows = SourceRows::Audit(vec![
            event(Some("alice")),
            event(Some("system")),
            event(None),
        ])
        .rows(&AUDIT)
        .unwrap();
        assert_eq!(rows.len(), 2, "the principal system's events stay out");
        let row = rows[0].as_object().unwrap();
        assert_eq!(row.len(), AUDIT.columns.len());
        assert!(AUDIT.columns.iter().all(|(c, _)| row.contains_key(*c)));
        assert_eq!(row["status_code"], json!(403));
        assert!(row["status_code"].is_i64());
        assert_eq!(row["internal"], json!(true));
        assert_eq!(row["workspace_id"], Value::Null);
        assert_eq!(row["event_time"], "2025-12-06T05:46:42.000000Z");
        let params = row["request_params"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(params).unwrap(),
            json!({ "name": "c", "n": 1 })
        );
        assert!(!row["event_id"].is_null());
        assert_eq!(rows[1]["principal"], Value::Null);
        for (name, _) in AUDIT.columns.iter().chain(JOB_RUNS.columns) {
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
                "{name}"
            );
        }
    }

    #[test]
    fn job_rows_skip_system_exports_and_carry_every_column() {
        let rows = SourceRows::JobRuns(vec![job("sql"), job("system_export")])
            .rows(&JOB_RUNS)
            .unwrap();
        assert_eq!(rows.len(), 1);
        let row = rows[0].as_object().unwrap();
        assert_eq!(row.len(), JOB_RUNS.columns.len());
        assert_eq!(row["error"], "boom");
        assert!(row["attempt"].is_i64() && row["max_attempts"].is_i64());
        assert_eq!(row["finished_at"], Value::Null);
        assert_eq!(row["created_at"], "2025-12-06T05:46:40.000000Z");
        assert_eq!(row["workflow_id"], Value::Null);
        assert_eq!(row["workflow_run_id"], Uuid::from_u128(9).to_string());
        assert!(SourceRows::JobRuns(vec![]).rows(&AUDIT).is_err());
    }

    #[test]
    fn statement_cues_carry_ids_and_never_text() {
        use crate::domain::system_tables::QUERY_HISTORY;
        let cue = StatementCue {
            statement_id: Uuid::from_u128(1),
            workspace_id: Uuid::from_u128(2),
            started_at: at(0),
        };
        let rows = SourceRows::Statements(vec![cue])
            .rows(&QUERY_HISTORY)
            .unwrap();
        let row = rows[0].as_object().unwrap();
        assert_eq!(row.len(), 3);
        assert!(!row.contains_key("statement_text"));
        assert_eq!(row["workspace_id"], Uuid::from_u128(2).to_string());
        assert!(SourceRows::Statements(vec![]).rows(&JOB_RUNS).is_err());
    }
}
