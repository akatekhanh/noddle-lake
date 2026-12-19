//! Agents served by endpoints, evaluation datasets and runs, and the AI
//! channel's review and dataset sessions over the fakes (phase 17, P17a).

use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use serde_json::json;

use super::ai::{deny, seeded};
use super::ai_channel::{caller, record_principal};
use super::fakes::Harness;
use super::{create_table, ext, int, managed, ns};
use crate::application::ai::evaluation::NewRun;
use crate::domain::ai::config::ServedEntity;
use crate::domain::ai::evaluation::Scorer;
use crate::domain::ai::{NO_HOSTING, ServingConfig};
use crate::domain::{JobKind, JobStatus};
use lake_catalog::application::objects::NewVersion;
use lake_catalog::domain::agent::AgentConfig;
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;

type Outcome = Option<Result<(), AppError>>;

fn agent() -> AgentConfig {
    AgentConfig::parse(
        json!({"system_prompt": "Answer from the tools.", "chat_endpoint": "chat",
        "tools": [{"type": "uc_function", "ref": "c.s.revenue"}], "max_steps": 4}),
    )
    .unwrap()
}

fn agent_endpoint(version: &str) -> ServingConfig {
    ServingConfig {
        served_entities: vec![ServedEntity {
            name: "v".into(),
            entity_name: Some("c.s.m".into()),
            entity_version: Some(version.into()),
            external_model: None,
            compute_size: None,
            scale_to_zero: false,
            entity_type: None,
        }],
        traffic: vec![],
        rate_limits: vec![],
        usage_tracking: true,
        payload_logging: false,
        guardrails: None,
        fallback: vec![],
        inference_table: None,
    }
}

/// Table c.s.<name> with the evaluation columns request and expected_response.
async fn qa_table(h: &Harness, name: &str) {
    let mut req = create_table(name);
    req.schema = IcebergSchema::builder()
        .with_fields(vec![
            NestedField::required(1, "request", Type::Primitive(PrimitiveType::String)).into(),
            NestedField::optional(
                2,
                "expected_response",
                Type::Primitive(PrimitiveType::String),
            )
            .into(),
        ])
        .build()
        .unwrap();
    h.services
        .iceberg
        .create_table(&int("admin"), &ns(), req, false)
        .await
        .unwrap();
}

fn scorers(v: serde_json::Value) -> Vec<Scorer> {
    serde_json::from_value(v).unwrap()
}

fn run_req(dataset: &str) -> NewRun {
    NewRun {
        dataset_id: dataset.into(),
        candidate_endpoint: "chat".into(),
        judge_endpoint: Some("chat".into()),
        scorers: scorers(json!([{"type": "correctness"}, {"type": "json_valid"}])),
        label: Some("v1".into()),
        max_rows: None,
        compute_id: None,
    }
}

/// A registered dataset on c.s.<table> (created when missing); its id.
async fn dataset(h: &Harness, table: &str) -> String {
    let s = &h.services.ai;
    let full = format!("c.s.{table}");
    if let Some(d) = s
        .list_datasets(&int("admin"))
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.table == full)
    {
        return d.dataset.id.to_string();
    }
    qa_table(h, table).await;
    let v = s.create_dataset(&int("admin"), &full, false).await.unwrap();
    v.dataset.id.to_string()
}

pub async fn drive_evaluations(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let ours = [
        "createAgentVersion",
        "listEvaluationDatasets",
        "createEvaluationDataset",
        "deleteEvaluationDataset",
        "listEvaluationRuns",
        "createEvaluationRun",
        "getEvaluationRun",
    ];
    if !ours.contains(&op) {
        return None;
    }
    let ds = dataset(h, "recorded_qa").await;
    let run = h
        .services
        .ai
        .create_run(&int("admin"), run_req(&ds))
        .await
        .unwrap();
    let fresh = format!(
        "c.s.mine_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let mine = h.services.ai.create_dataset(p, &fresh, true).await.ok();
    h.authz.take();
    let s = &h.services.ai;
    Some(match op {
        "createAgentVersion" => {
            let o = &h.services.objects;
            o.create_agent_version(p, "c.s.m", agent(), None)
                .await
                .map(drop)
        }
        "listEvaluationDatasets" => s.list_datasets(p).await.map(drop),
        "createEvaluationDataset" => s.create_dataset(p, "c.s.new_qa", true).await.map(drop),
        "deleteEvaluationDataset" => {
            let id = mine.map(|m| m.dataset.id.to_string()).unwrap_or_default();
            s.delete_dataset(p, &id).await
        }
        "listEvaluationRuns" => s.list_runs(p, Some(&ds)).await.map(drop),
        "createEvaluationRun" => s.create_run(p, run_req(&ds)).await.map(drop),
        "getEvaluationRun" => s.get_run(p, &run.run.id.to_string()).await.map(drop),
        _ => return None,
    })
}

// covers("AC-AI17-01")
#[tokio::test]
async fn an_endpoint_serves_an_agent_version_and_still_refuses_other_models() {
    let h = seeded().await;
    let (admin, o, s) = (int("admin"), &h.services.objects, &h.services.ai);
    let v = o
        .create_agent_version(&admin, "c.s.m", agent(), Some("first".into()))
        .await
        .unwrap();
    assert_eq!(
        (v.version, v.status.as_str(), v.kind()),
        (1, "READY", "agent")
    );
    let ep = s
        .create_endpoint(&admin, "agent-ep", agent_endpoint("1"))
        .await
        .unwrap();
    assert_eq!(ep.endpoint.state.as_str(), "READY");
    record_principal(&h, "carol");
    let session = s
        .endpoint_session(caller("carol"), "agent-ep")
        .await
        .unwrap();
    assert_eq!(session.agents.len(), 1);
    assert_eq!(session.agents[0].config.chat_endpoint, "chat");
    assert_eq!(
        (session.agents[0].model.as_str(), session.agents[0].version),
        ("c.s.m", 1)
    );
    let files = NewVersion {
        source: "s3://bucket/m/run-1".into(),
        comment: None,
        run_id: None,
    };
    o.create_version(&admin, "c.s.m", files).await.unwrap();
    for version in ["2", "9"] {
        let err = s
            .create_endpoint(&admin, "model-ep", agent_endpoint(version))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, AppError::FailedPrecondition(m) if m == NO_HOSTING),
            "{err:?}"
        );
    }
    deny(&h, "can_create_model_version");
    let err = o
        .create_agent_version(&ext("eve"), "c.s.m", agent(), None)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
}

// covers("AC-AI17-05")
#[tokio::test]
async fn a_run_is_checked_as_the_caller_and_queues_one_evaluation_job() {
    let h = seeded().await;
    let ds = dataset(&h, "qa").await;
    let s = &h.services.ai;
    let mut bad = run_req(&ds);
    bad.judge_endpoint = None;
    assert!(matches!(
        s.create_run(&ext("eve"), bad).await,
        Err(AppError::InvalidParameter(_))
    ));
    let v = s.create_run(&ext("eve"), run_req(&ds)).await.unwrap();
    assert_eq!(v.state, JobStatus::Pending);
    assert!(v.run.results_table.starts_with("c.s.qa_eval_"));
    let job = {
        let mem = h.mem.lock().unwrap();
        mem.jobs
            .iter()
            .find(|j| j.id == v.run.job_id)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        (job.kind, job.run_as.as_str(), job.max_attempts),
        (JobKind::Evaluation, "eve", 1)
    );
    // The claim rebuilds the spec from the run and adds the AI access.
    let claim = h
        .services
        .scheduler
        .claim("agent-a", managed(), &job.id.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap();
    assert_eq!(
        (spec.kind, spec.catalog.as_str()),
        (JobKind::Evaluation, "c")
    );
    let doc: serde_json::Value = serde_json::from_str(&spec.sql).unwrap();
    assert_eq!(doc["dataset_table"], "c.s.qa");
    assert_eq!(doc["columns"], json!(["request", "expected_response"]));
    assert!(spec.ai.is_some());
    let summary = r#"{"kind": "evaluation", "rows": 2, "failed_rows": 0, "scorers": {
        "correctness": {"passed": 1, "failed": 1, "skipped": 0},
        "json_valid": {"passed": 2, "failed": 0, "skipped": 0}}}"#;
    let job_id = job.id.to_string();
    assert!(
        h.services
            .scheduler
            .complete("agent-a", &job_id, 0, summary)
            .await
            .unwrap()
    );
    let done = s.get_run(&ext("eve"), &v.run.id.to_string()).await.unwrap();
    assert_eq!(done.state, JobStatus::Succeeded);
    assert_eq!(done.results[0].scorer, "correctness");
    assert_eq!((done.results[0].passed, done.results[0].failed), (1, 1));
}

// covers("AC-AI17-05")
#[tokio::test]
async fn nothing_is_queued_without_the_callers_rights() {
    // Without SELECT on the dataset, CREATE TABLE on its schema or
    // CAN_QUERY on an endpoint, nothing is queued.
    for relation in ["can_select", "can_create_table", "can_query"] {
        let h = seeded().await;
        let ds = dataset(&h, "qa").await;
        deny(&h, relation);
        let err = h
            .services
            .ai
            .create_run(&ext("eve"), run_req(&ds))
            .await
            .unwrap_err();
        assert!(
            matches!(err, AppError::PermissionDenied(_)),
            "{relation}: {err:?}"
        );
        let mem = h.mem.lock().unwrap();
        assert!(
            !mem.jobs.iter().any(|j| j.kind == JobKind::Evaluation),
            "{relation}"
        );
    }
}

// covers("AC-AI17-06")
#[tokio::test]
async fn the_first_label_creates_the_assessments_table_for_the_creator() {
    let h = seeded().await;
    let (admin, s) = (int("admin"), &h.services.ai);
    let mut config = s
        .get_endpoint(&admin, "chat")
        .await
        .unwrap()
        .endpoint
        .config;
    config.inference_table = serde_json::from_value(
        json!({"enabled": true, "catalog": "c", "schema": "s", "table_prefix": "chat"}),
    )
    .unwrap();
    s.update_endpoint(&admin, "chat", config).await.unwrap();
    record_principal(&h, "carol");
    let read = s
        .review_session(caller("carol"), "chat", false)
        .await
        .unwrap();
    assert_eq!(read.assessments_table, None);
    let write = s
        .review_session(caller("carol"), "chat", true)
        .await
        .unwrap();
    assert_eq!(
        write.assessments_table.as_deref(),
        Some("c.s.chat_assessments")
    );
    assert!(write.writer_token.is_some());
    let again = s
        .review_session(caller("carol"), "chat", true)
        .await
        .unwrap();
    assert_eq!(again.assessments_table_id, write.assessments_table_id);
    // Appending to a dataset needs MODIFY on its table, as the caller.
    dataset(&h, "qa").await;
    let d = s.dataset_session(caller("carol"), "c.s.qa").await.unwrap();
    assert_eq!(
        d.columns,
        vec!["request".to_string(), "expected_response".to_string()]
    );
    deny(&h, "can_modify");
    let err = s
        .dataset_session(caller("carol"), "c.s.qa")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
    deny(&h, "can_query");
    let err = s
        .review_session(caller("carol"), "chat", true)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
}

#[tokio::test]
async fn datasets_need_a_request_column_and_are_registered_once() {
    let h = seeded().await;
    let s = &h.services.ai;
    let err = s
        .create_dataset(&int("admin"), "c.s.docs", false)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    let made = s
        .create_dataset(&ext("eve"), "c.s.fresh", true)
        .await
        .unwrap();
    assert_eq!(made.dataset.columns.len(), 5);
    let err = s
        .create_dataset(&ext("eve"), "c.s.fresh", false)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::AlreadyExists(_)), "{err:?}");
    deny(&h, "can_workspace_admin");
    let err = s
        .delete_dataset(&ext("bob"), &made.dataset.id.to_string())
        .await;
    assert!(err.is_err());
    s.delete_dataset(&ext("eve"), &made.dataset.id.to_string())
        .await
        .unwrap();
}
