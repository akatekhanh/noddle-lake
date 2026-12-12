//! AC-INS-01, the control plane's half for jobs: a sql job that ends (an
//! agent's result, or its last lease running out) leaves an M1 query
//! history entry - statement id = job id, its compute, the statement's
//! keyword, rows and an error class - never the SQL text or the error
//! message; a workflow task's job is recorded with source `workflow`. The
//! entry cues the query.history export, for which the data plane writes the
//! full row from its own statement log.

use std::collections::BTreeMap;

use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::workflows::{settings, sql_task};
use super::{int, managed, seed};
use crate::application::jobs::SubmitJob;
use crate::domain::JobKind;
use crate::domain::insights::{QueryHistoryEntry, statement_keyword};

const SECRET_SQL: &str = "INSERT INTO c.s.t SELECT 'top secret'";

async fn sql_job(h: &Harness, max_attempts: i32) -> String {
    let req = SubmitJob {
        kind: "sql".into(),
        max_attempts: Some(max_attempts),
        payload: json!({ "catalog": "c", "sql": SECRET_SQL }),
    };
    let view = h.services.jobs.submit(&int("alice"), req).await.unwrap();
    view.job.id.to_string()
}

fn entry_of(h: &Harness, id: &str) -> Option<QueryHistoryEntry> {
    let mem = h.mem.lock().unwrap();
    mem.daily
        .history
        .iter()
        .find(|(_, e)| e.statement_id.to_string() == id)
        .map(|(_, e)| e.clone())
}

fn no_text(e: &QueryHistoryEntry) {
    let shown = format!("{e:?}");
    assert!(!shown.contains("top secret"), "{shown}");
    assert!(!shown.contains("boom"), "{shown}");
}

// covers("AC-INS-01")
#[tokio::test]
async fn an_ended_sql_job_leaves_an_m1_entry_without_its_text() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.scheduler;
    let id = sql_job(&h, 1).await;
    assert!(s.claim("agent-a", managed(), &id).await.unwrap().granted);
    assert!(entry_of(&h, &id).is_none(), "nothing while it runs");
    let summary =
        r#"{"kind":"sql","row_counts":[2,3],"started_at":1765000000000,"duration_ms":40}"#;
    assert!(s.complete("agent-a", &id, 1, summary).await.unwrap());
    let e = entry_of(&h, &id).unwrap();
    no_text(&e);
    assert_eq!(
        (
            e.source.as_str(),
            e.statement_kind.as_str(),
            e.status.as_str()
        ),
        ("job", "INSERT", "succeeded")
    );
    assert_eq!((e.principal.as_str(), e.rows), ("alice", Some(5)));
    assert_eq!((e.started_at, e.duration_ms), (1_765_000_000_000, Some(40)));
    assert_ne!(e.compute_id, Uuid::nil(), "the job's compute");
    assert!(e.validate().is_ok());

    let failed = sql_job(&h, 1).await;
    s.claim("agent-a", managed(), &failed).await.unwrap();
    let error = ("Failed: Binder Error 'top secret' boom", false);
    assert!(s.fail("agent-a", &failed, 1, error).await.unwrap());
    let e = entry_of(&h, &failed).unwrap();
    no_text(&e);
    assert_eq!(e.status, "failed");
    assert_eq!(e.error_class.as_deref(), Some("JOB_FAILED"));
}

// covers("AC-INS-01")
#[tokio::test]
async fn retries_wait_for_the_last_attempt_and_an_expired_last_lease_is_recorded() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.scheduler;
    let id = sql_job(&h, 2).await;
    s.claim("agent-a", managed(), &id).await.unwrap();
    assert!(
        s.fail("agent-a", &id, 1, ("Failed: Catalog Error", true))
            .await
            .unwrap()
    );
    assert!(entry_of(&h, &id).is_none(), "a retry is not the end");
    s.claim("agent-a", managed(), &id).await.unwrap();
    assert!(
        s.fail("agent-a", &id, 2, ("Failed: Catalog Error", true))
            .await
            .unwrap()
    );
    let e = entry_of(&h, &id).unwrap();
    assert_eq!(e.error_class.as_deref(), Some("CATALOG_ERROR"));

    let lost = sql_job(&h, 1).await;
    s.claim("agent-a", managed(), &lost).await.unwrap();
    *h.clock.0.lock().unwrap() += Duration::seconds(31);
    assert_eq!(s.sweep().await.unwrap(), 1);
    let e = entry_of(&h, &lost).unwrap();
    assert_eq!(
        (e.status.as_str(), e.error_class.as_deref()),
        ("failed", Some("LEASE_EXPIRED"))
    );
}

// covers("AC-INS-01")
#[tokio::test]
async fn a_workflow_task_s_statement_is_recorded_with_source_workflow() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let w = &h.services.workflows;
    let wf = w
        .create(&admin, settings("wf-hist", vec![sql_task("a", &[])]))
        .await
        .unwrap();
    let id = wf.workflow.id.to_string();
    let run = w.run(&admin, &id, BTreeMap::new()).await.unwrap().id;
    w.tick().await.unwrap();
    let job = {
        let mem = h.mem.lock().unwrap();
        let r = mem.workflows.runs.iter().find(|r| r.id == run).unwrap();
        r.task_run("a").unwrap().job_id.unwrap().to_string()
    };
    let s = &h.services.scheduler;
    let claim = s.claim("agent-a", managed(), &job).await.unwrap();
    assert!(claim.granted);
    assert_eq!(claim.spec.unwrap().kind, JobKind::Sql);
    assert!(s.complete("agent-a", &job, 1, "{}").await.unwrap());
    let e = entry_of(&h, &job).unwrap();
    assert_eq!(
        (e.source.as_str(), e.statement_kind.as_str()),
        ("workflow", "SELECT")
    );
}

#[test]
fn keywords_and_classes_never_carry_text() {
    assert_eq!(statement_keyword("/* x */ select 'a'"), "SELECT");
    assert_eq!(
        statement_keyword("create table t as select 1"),
        "CREATE TABLE"
    );
    assert_eq!(statement_keyword("42"), "UNKNOWN");
    use crate::domain::insights::job_error_class;
    assert_eq!(job_error_class("Failed: Catalog Error"), "CATALOG_ERROR");
    assert_eq!(
        job_error_class("lease of agent agent-a expired"),
        "LEASE_EXPIRED"
    );
    assert_eq!(job_error_class("Crashed: worker exited"), "WORKER_EXITED");
    assert_eq!(job_error_class("Failed: value 'x'"), "JOB_FAILED");
}
