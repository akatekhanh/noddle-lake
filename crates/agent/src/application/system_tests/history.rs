//! query.history exports: the cue names statements, the rows - statement
//! text included - come from the query gateway's statement log, and a
//! statement missing from the log is counted, not retried.

use super::columns;
use super::executor::{NoProgress, NoServing, NoTables, RecordingWorker, export_job};
use crate::application::executor::JobExecutor;
use crate::domain::job::{JobOutcome, SystemExport};
use crate::ports::StatementArchive;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

const WS: &str = "6f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";

struct MemLog(Vec<String>);

#[async_trait::async_trait]
impl StatementArchive for MemLog {
    async fn lines_of(&self, ids: &BTreeSet<Uuid>, _since: i64) -> Result<Vec<String>, String> {
        Ok(self
            .0
            .iter()
            .filter(|l| ids.iter().any(|id| l.contains(&id.to_string())))
            .cloned()
            .collect())
    }
}

fn cue(ids: &[Uuid]) -> SystemExport {
    let rows: Vec<_> = ids
        .iter()
        .map(|id| json!({ "statement_id": id.to_string(), "workspace_id": WS, "start_time": "2025-12-06T05:46:40.000000Z" }))
        .collect();
    SystemExport {
        table: "query.history".into(),
        columns: columns(&[
            ("statement_id", "string"),
            ("event_time", "timestamp"),
            ("account_id", "string"),
            ("workspace_id", "string"),
            ("compute_id", "string"),
            ("principal", "string"),
            ("statement_kind", "string"),
            ("statement_text", "string"),
            ("tables_read", "string"),
            ("start_time", "timestamp"),
            ("duration_ms", "long"),
            ("rows", "long"),
            ("bytes", "long"),
            ("status", "string"),
            ("error_class", "string"),
        ]),
        key_columns: vec!["statement_id".into()],
        rows_json: serde_json::Value::Array(rows).to_string(),
    }
}

fn logged(id: Uuid, ws: &str, text: &str) -> String {
    json!({
        "id": id.to_string(),
        "origin": {
            "account_id": null, "workspace_id": ws, "author": WS, "principal": "carol",
            "warehouse_id": "b1b2c3d4-0000-4000-8000-000000000002", "warehouse_name": "wh",
        },
        "text": text, "kind": "SELECT", "tables": ["main.s.t"], "status": "failed",
        "error": {"error_code": "PERMISSION_DENIED", "message": "no"},
        "row_count": null, "bytes_read": null, "profile": null,
        "started_at": 1_765_000_000_000_i64, "finished_at": 1_765_000_001_000_i64,
    })
    .to_string()
}

async fn run(worker: Arc<RecordingWorker>, log: Option<MemLog>, ids: &[Uuid]) -> JobOutcome {
    let mut executor = JobExecutor::new(
        worker,
        Arc::new(NoServing),
        Arc::new(NoTables),
        std::env::temp_dir(),
    );
    if let Some(l) = log {
        executor = executor.with_archive(Arc::new(l));
    }
    let cancel = tokio::sync::watch::channel(false).1;
    executor
        .execute(&export_job(Some(cue(ids))), cancel, &NoProgress)
        .await
}

#[tokio::test]
async fn logged_statements_are_merged_with_their_text_as_system() {
    let (mine, theirs, lost) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let other = "7f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";
    let log = MemLog(vec![
        logged(mine, WS, "SELECT secret_column FROM t"),
        logged(theirs, other, "SELECT theirs"),
    ]);
    let worker = Arc::new(RecordingWorker::default());
    let out = run(worker.clone(), Some(log), &[mine, theirs, lost]).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(
        summary,
        json!({"rows": 1, "missing": 2, "table": "query.history"})
    );
    assert!(!summary.to_string().contains("secret_column"));
    let runs = worker.runs.lock().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].catalog, "system");
    let merge = runs[0].statements.last().unwrap();
    assert!(merge.starts_with("MERGE INTO \"lake\".\"query\".\"history\""));
    assert!(
        merge.contains("secret_column"),
        "the text lands in the lake"
    );
    assert!(merge.contains("PERMISSION_DENIED"));
    assert!(
        !merge.contains("SELECT theirs"),
        "a statement logged in another workspace stays out"
    );
}

#[tokio::test]
async fn without_a_statement_log_nothing_runs() {
    let worker = Arc::new(RecordingWorker::default());
    let out = run(worker.clone(), None, &[Uuid::new_v4()]).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary["missing"], 1);
    assert!(worker.runs.lock().unwrap().is_empty());
}
