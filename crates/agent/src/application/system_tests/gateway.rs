//! ai.gateway_requests exports: the cue names workspaces, the rows come
//! from the payload log, and the log is marked once the MERGE ran.

use super::columns;
use super::executor::{NoProgress, NoServing, NoTables, RecordingWorker, export_job};
use crate::application::executor::JobExecutor;
use crate::domain::job::{JobOutcome, SystemExport};
use crate::ports::{PayloadSpool, SpoolBatch, SpoolMark};
use serde_json::json;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const WS: &str = "6f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";

/// Hands out its lines once; records the marks committed.
#[derive(Default)]
struct MemSpool {
    lines: Mutex<Vec<String>>,
    committed: Mutex<Vec<SpoolMark>>,
}

#[async_trait::async_trait]
impl PayloadSpool for MemSpool {
    async fn read(&self, workspace: Uuid, max: usize) -> Result<SpoolBatch, String> {
        let mut lines = self.lines.lock().unwrap();
        let n = max.min(lines.len());
        let taken: Vec<String> = lines.drain(..n).collect();
        let marks = if taken.is_empty() {
            vec![]
        } else {
            vec![SpoolMark {
                workspace,
                file: "f.jsonl".into(),
                offset: 1,
            }]
        };
        Ok(SpoolBatch {
            lines: taken,
            marks,
        })
    }
    async fn commit(&self, marks: &[SpoolMark]) -> Result<(), String> {
        self.committed.lock().unwrap().extend_from_slice(marks);
        Ok(())
    }
}

fn cue() -> SystemExport {
    SystemExport {
        table: "ai.gateway_requests".into(),
        columns: columns(&[
            ("request_id", "string"),
            ("event_time", "timestamp"),
            ("account_id", "string"),
            ("workspace_id", "string"),
            ("endpoint", "string"),
            ("served_entity", "string"),
            ("principal", "string"),
            ("status_code", "int"),
            ("input_tokens", "long"),
            ("output_tokens", "long"),
            ("latency_ms", "long"),
            ("request", "string"),
            ("response", "string"),
        ]),
        key_columns: vec!["request_id".into()],
        rows_json: json!([{ "request_id": "r1", "workspace_id": WS }]).to_string(),
    }
}

fn logged(ws: &str, prompt: &str) -> String {
    json!({
        "request_id": Uuid::new_v4().to_string(), "workspace_id": ws,
        "account_id": "acc-1", "endpoint": "chat", "principal": "carol",
        "at": 1_765_000_000_000_i64, "status": "ok", "status_code": 200,
        "input_tokens": 3, "output_tokens": 4, "latency_ms": 9,
        "request": {"prompt": prompt}, "response": {"text": "fine"},
    })
    .to_string()
}

async fn run(worker: Arc<RecordingWorker>, spool: Option<Arc<MemSpool>>) -> JobOutcome {
    let mut executor = JobExecutor::new(
        worker,
        Arc::new(NoServing),
        Arc::new(NoTables),
        std::env::temp_dir(),
    );
    if let Some(s) = spool {
        executor = executor.with_spool(s);
    }
    let cancel = tokio::sync::watch::channel(false).1;
    executor
        .execute(&export_job(Some(cue())), cancel, &NoProgress)
        .await
}

#[tokio::test]
async fn payload_log_lines_are_merged_as_system_and_marked() {
    let spool = Arc::new(MemSpool::default());
    let other = "7f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";
    *spool.lines.lock().unwrap() = vec![
        logged(WS, "secret-prompt"),
        logged(other, "theirs"),
        "torn".into(),
    ];
    let worker = Arc::new(RecordingWorker::default());
    let out = run(worker.clone(), Some(spool.clone())).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary, json!({"rows": 1, "table": "ai.gateway_requests"}));
    assert!(!summary.to_string().contains("secret-prompt"));
    let runs = worker.runs.lock().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].catalog, "system");
    let merge = runs[0].statements.last().unwrap();
    assert!(merge.starts_with("MERGE INTO \"lake\".\"ai\".\"gateway_requests\""));
    assert!(
        merge.contains("secret-prompt"),
        "the payload lands in the lake"
    );
    assert!(
        !merge.contains("theirs"),
        "another workspace's line stays out"
    );
    assert_eq!(spool.committed.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn without_a_payload_log_or_lines_nothing_runs() {
    let worker = Arc::new(RecordingWorker::default());
    let out = run(worker.clone(), None).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let out = run(worker.clone(), Some(Arc::new(MemSpool::default()))).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    assert!(worker.runs.lock().unwrap().is_empty());
}
