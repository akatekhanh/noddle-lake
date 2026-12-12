//! Security review 2026-12-11, finding 1, against the real stack: an
//! internal job's agent spec is rebuilt from its record in the job's own
//! workspace, whatever its stored payload says, and a completion changes no
//! record of another workspace. Jobs and records are written straight into
//! the database, as a tampered row would be.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::agent::FakeAgent;
use common::agent::proto::CompleteJob;
use common::agent::proto::FailJob;
use common::agent::proto::agent_message::Body as In;
use common::pki::Pki;
use common::*;
use lake_kernel::domain::Tenant;
use lake_metastore::domain::oltp::database_of;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

/// A server with the agent stream and one fresh agent identity registered
/// on the managed plane (R-11).
async fn agent_server(pki: &Pki) -> (Server, String) {
    let cn = format!("rv-{}", unique());
    let srv = Server::start_with(Options {
        agent_tls: Some(pki.server_files()),
        lease_secs: Some(60),
        managed_agents: vec![cn.clone()],
        ..Default::default()
    })
    .await;
    (srv, cn)
}

async fn db(srv: &Server) -> PgConnection {
    PgConnection::connect(&srv.env.database_url).await.unwrap()
}

/// A job row in `workspace`: (kind, status, payload, claimed_by).
async fn plant_job(
    conn: &mut PgConnection,
    workspace: Uuid,
    (kind, status, payload, claimed_by): (&str, &str, Value, Option<&str>),
) -> Uuid {
    let id = Uuid::new_v4();
    let lease = claimed_by.map(|_| chrono::Utc::now() + chrono::Duration::minutes(5));
    sqlx::query(
        "INSERT INTO jobs (id, account_id, workspace_id, kind, status, owner, run_as, payload, attempt, max_attempts, claimed_by, lease_expires_at) \
         VALUES ($1, $2, $3, $4, $5, 'review-mallory', 'review-mallory', $6, $7, 1, $8, $9)",
    )
    .bind(id)
    .bind(Tenant::dev().account_id)
    .bind(workspace)
    .bind(kind)
    .bind(status)
    .bind(payload)
    .bind(i32::from(claimed_by.is_some()))
    .bind(claimed_by)
    .bind(lease)
    .execute(conn)
    .await
    .unwrap();
    id
}

/// A PROVISIONING instance in `workspace` whose own job is already cancelled,
/// so no agent ever works on it.
async fn plant_instance(conn: &mut PgConnection, workspace: Uuid) -> Uuid {
    let last = plant_job(
        conn,
        workspace,
        ("oltp_provision", "cancelled", json!({}), None),
    )
    .await;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO database_instances (id, account_id, workspace_id, name, owner, state, last_job_id) \
         VALUES ($1, $2, $3, $4, 'review-owner', 'PROVISIONING', $5)",
    )
    .bind(id)
    .bind(Tenant::dev().account_id)
    .bind(workspace)
    .bind(format!("rv_{}", unique()))
    .bind(last)
    .execute(conn)
    .await
    .unwrap();
    id
}

async fn job_status(conn: &mut PgConnection, id: Uuid) -> (String, Option<String>) {
    sqlx::query_as("SELECT status, error FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_one(conn)
        .await
        .unwrap()
}

async fn other_workspace(srv: &Server) -> Uuid {
    let id = srv.workspace(&format!("rv{}", unique())).await;
    Uuid::parse_str(&id).unwrap()
}

#[tokio::test]
async fn a_planted_provision_job_gets_its_instances_own_database_and_never_drops() {
    let pki = Pki::new();
    let (srv, cn) = agent_server(&pki).await;
    let mut conn = db(&srv).await;
    let ws = Tenant::dev().workspace_id;
    let instance = plant_instance(&mut conn, ws).await;
    let payload = json!({ "instance_id": instance.to_string(), "database": "db_review_victim", "drop": true });
    let id = plant_job(&mut conn, ws, ("oltp_provision", "pending", payload, None)).await;
    let mut agent = FakeAgent::connect(srv.agent_port, &pki, &cn).await;
    agent.claim(&id.to_string()).await;
    let r = agent.claim_result().await;
    assert!(r.granted, "{r:?}");
    let spec = r.spec.unwrap().oltp_provision.unwrap();
    assert_eq!(spec.database, database_of(instance));
    assert!(!spec.drop, "a drop comes only from a cleanup record");
    let fail = FailJob {
        job_id: id.to_string(),
        error: "review test".into(),
        retryable: false,
        // 0 = an agent from before attempts were reported (agent.proto).
        attempt: 0,
    };
    agent.send(In::Fail(fail)).await;
}

#[tokio::test]
async fn a_planted_job_naming_another_workspaces_instance_is_refused() {
    let pki = Pki::new();
    let (srv, cn) = agent_server(&pki).await;
    let mut conn = db(&srv).await;
    let elsewhere = other_workspace(&srv).await;
    let instance = plant_instance(&mut conn, elsewhere).await;
    let payload = json!({ "instance_id": instance.to_string(), "database": database_of(instance), "drop": true });
    let ws = Tenant::dev().workspace_id;
    let id = plant_job(&mut conn, ws, ("oltp_provision", "pending", payload, None)).await;
    let mut agent = FakeAgent::connect(srv.agent_port, &pki, &cn).await;
    agent.claim(&id.to_string()).await;
    let r = agent.claim_result().await;
    assert!(!r.granted, "{r:?}");
    let (status, error) = job_status(&mut conn, id).await;
    assert_eq!(status, "failed");
    assert!(error.unwrap_or_default().contains("deleted"));
}

#[tokio::test]
async fn a_completion_never_changes_a_record_of_another_workspace() {
    let pki = Pki::new();
    let (srv, cn) = agent_server(&pki).await;
    let mut conn = db(&srv).await;
    let elsewhere = other_workspace(&srv).await;
    let instance = plant_instance(&mut conn, elsewhere).await;
    let payload = json!({ "instance_id": instance.to_string() });
    let ws = Tenant::dev().workspace_id;
    let id = plant_job(
        &mut conn,
        ws,
        ("oltp_provision", "running", payload, Some(&cn)),
    )
    .await;
    let agent = FakeAgent::connect(srv.agent_port, &pki, &cn).await;
    let done = CompleteJob {
        job_id: id.to_string(),
        result_json: "{}".into(),
        attempt: 0,
    };
    agent.send(In::Complete(done)).await;
    let mut status = String::new();
    for _ in 0..50 {
        status = job_status(&mut conn, id).await.0;
        if status != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, "succeeded");
    let (state,): (String,) = sqlx::query_as("SELECT state FROM database_instances WHERE id = $1")
        .bind(instance)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(
        state, "PROVISIONING",
        "0 rows changed in the other workspace"
    );
}
