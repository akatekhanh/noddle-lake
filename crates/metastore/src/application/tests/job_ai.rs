//! Batch inference in jobs over the fakes (phase 14, P14c): a claimed sql
//! job that calls AI functions carries a data token of its run-as principal
//! and the workspace's AI defaults; its AI counts are kept from progress
//! and completion, for the current attempt of the agent holding it only.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use super::super::jobs::SubmitJob;
use super::fakes::{Harness, harness};
use super::{int, managed, seed};
use crate::domain::ai_functions::{AiFunctionDefaults, AiFunctionSettings};
use crate::domain::job_ai::AiUsage;
use lake_kernel::domain::Tenant;
use lake_kernel::domain::principal::principal_id;

const BATCH: &str = "CREATE TABLE lake.s1.answers AS SELECT id, \
    ai_query('chat', body, '{\"fail_on_error\": false}') AS r FROM lake.s1.docs";

async fn job(h: &Harness, sql: &str) -> String {
    let req = SubmitJob {
        kind: "sql".into(),
        max_attempts: Some(2),
        payload: json!({ "catalog": "c", "sql": sql }),
    };
    let submitted = h.services.jobs.submit(&int("alice"), req).await.unwrap();
    submitted.job.id.to_string()
}

fn set_defaults(h: &Harness) {
    let defaults = AiFunctionDefaults {
        chat_endpoint: Some("chat".into()),
        embedding_endpoint: None,
        task_endpoints: [("ai_mask".to_string(), "masker".to_string())].into(),
    };
    let settings = AiFunctionSettings {
        defaults,
        ..AiFunctionSettings::default()
    };
    let ws = Tenant::dev().workspace_id;
    h.mem.lock().unwrap().ai_functions.push((ws, settings));
}

fn claims(token: &str) -> Value {
    let body = token.strip_suffix(".fake").unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap()
}

fn usage(h: &Harness, id: &str) -> Option<AiUsage> {
    let mem = h.mem.lock().unwrap();
    mem.jobs
        .iter()
        .find(|j| j.id.to_string() == id)
        .unwrap()
        .ai_usage
}

fn counts(rows: u64, failed_rows: u64) -> AiUsage {
    AiUsage {
        rows,
        failed_rows,
        calls: 2,
        tokens: 36,
    }
}

#[tokio::test]
async fn a_batch_inference_job_carries_a_run_as_data_token_and_the_defaults() {
    let h = harness();
    seed(&h).await;
    set_defaults(&h);
    let id = job(&h, BATCH).await;
    let s = &h.services.scheduler;
    let claim = s.claim("agent-a", managed(), &id).await.unwrap();
    let ai = claim
        .spec
        .unwrap()
        .ai
        .expect("AI access for an ai_query job");
    let c = claims(&ai.data_token);
    assert_eq!(c["typ"], "data");
    assert_eq!(c["sub"], principal_id("alice").to_string());
    assert_eq!(c["ws"], Tenant::dev().workspace_id.to_string());
    let defaults: Value = serde_json::from_str(&ai.defaults_json).unwrap();
    assert_eq!(defaults["chat_endpoint"], "chat");
    assert_eq!(defaults["task_endpoints"]["ai_mask"], "masker");

    let plain = job(&h, "SELECT 1").await;
    let claim = s.claim("agent-a", managed(), &plain).await.unwrap();
    assert!(claim.granted);
    assert!(claim.spec.unwrap().ai.is_none(), "no AI, no token");
}

// covers("AC-AI14-05")
#[tokio::test]
async fn a_jobs_ai_counts_come_from_its_holders_current_attempt() {
    let h = harness();
    seed(&h).await;
    let id = job(&h, BATCH).await;
    let s = &h.services.scheduler;
    let claim = s.claim("agent-a", managed(), &id).await.unwrap();
    let attempt = u32::try_from(claim.attempt).unwrap();

    assert!(
        s.ai_progress("agent-a", &id, attempt, counts(2, 1))
            .await
            .unwrap()
    );
    assert_eq!(
        usage(&h, &id),
        Some(counts(2, 1)),
        "rows done while it runs"
    );
    let other = s.ai_progress("agent-b", &id, attempt, counts(9, 9)).await;
    assert!(!other.unwrap(), "another agent's report is ignored");
    let stale = s
        .ai_progress("agent-a", &id, attempt + 1, counts(9, 9))
        .await;
    assert!(!stale.unwrap(), "another attempt's report is ignored");
    assert_eq!(usage(&h, &id), Some(counts(2, 1)));

    let summary = json!({ "kind": "sql", "row_counts": [0],
        "ai": { "rows": 3, "failed_rows": 1, "calls": 2, "tokens": 36 } });
    assert!(
        s.complete("agent-a", &id, attempt, &summary.to_string())
            .await
            .unwrap()
    );
    assert_eq!(usage(&h, &id), Some(counts(3, 1)), "the final counts");
    let late = s.ai_progress("agent-a", &id, attempt, counts(9, 9)).await;
    assert!(!late.unwrap(), "nothing changes a finished job's counts");
}
