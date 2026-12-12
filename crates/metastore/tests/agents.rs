//! The agent stream (contracts/agent.proto) with fake agents over mutual TLS.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::agent::{FakeAgent, open};
use common::pki::Pki;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn agent_server(pki: &Pki, lease_secs: u32) -> Server {
    Server::start_with(Options {
        agent_tls: Some(pki.server_files()),
        lease_secs: Some(lease_secs),
        ..Default::default()
    })
    .await
}

/// A pending sql job submitted by `who`; returns its id.
async fn sql_job(srv: &Server, who: &str) -> String {
    let body = json!({ "kind": "sql", "max_attempts": 3, "payload": { "catalog": "c", "sql": "SELECT 1" } });
    let (s, v) = srv.post(&job(who), "/1.0/lake/jobs", body).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn job_state(srv: &Server, who: &str, id: &str) -> Value {
    srv.get(&job(who), &format!("/1.0/lake/jobs/{id}")).await.1
}

// covers("AC-JOB-01")
#[tokio::test]
async fn two_agents_never_both_win_a_claim() {
    let pki = Pki::new();
    let srv = agent_server(&pki, 30).await;
    let alice = format!("alice-{}", unique());
    let id = sql_job(&srv, &alice).await;
    let mut a = FakeAgent::connect(srv.agent_port, &pki, "agent-a").await;
    let mut b = FakeAgent::connect(srv.agent_port, &pki, "agent-b").await;
    assert_eq!(
        a.welcome.agent_id, "agent-a",
        "identity is the certificate CN"
    );
    assert_eq!(a.welcome.lease_seconds, 30);
    a.claim(&id).await;
    b.claim(&id).await;
    let (ra, rb) = (a.claim_result().await, b.claim_result().await);
    assert!(ra.granted ^ rb.granted, "exactly one wins: {ra:?} {rb:?}");
    let winner = if ra.granted { ra } else { rb };
    let spec = winner.spec.unwrap();
    assert_eq!(
        (spec.kind.as_str(), spec.run_as.as_str()),
        ("sql", alice.as_str())
    );
    assert_eq!(winner.attempt, 1);

    let token = &spec.catalog_token;
    assert!(token.starts_with("job:"));
    let (s, v) = srv.get(token, &format!("/1.0/lake/jobs/{id}")).await;
    assert_eq!(
        s,
        StatusCode::OK,
        "the job token acts as its run-as principal: {v}"
    );
    assert_eq!(v["status"], "running");
}

// covers("AC-JOB-03")
#[tokio::test]
async fn an_abandoned_lease_returns_the_job_for_another_agent() {
    let pki = Pki::new();
    let srv = agent_server(&pki, 3).await;
    let alice = format!("alice-{}", unique());
    let id = sql_job(&srv, &alice).await;
    let mut a = FakeAgent::connect(srv.agent_port, &pki, "agent-a").await;
    a.claim(&id).await;
    assert!(a.claim_result().await.granted);
    a.heartbeat(&[&id]).await;
    let mut state = Value::Null;
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        state = job_state(&srv, &alice, &id).await;
        if state["status"] == "pending" {
            break;
        }
    }
    assert_eq!(state["status"], "pending", "lease expired: {state}");
    assert_eq!(state["attempt"], 1, "the attempt count is kept");
    let mut b = FakeAgent::connect(srv.agent_port, &pki, "agent-b").await;
    b.claim(&id).await;
    let r = b.claim_result().await;
    assert!(r.granted, "{r:?}");
    assert_eq!(r.attempt, 2);
    drop(a);
}

#[tokio::test]
async fn the_agent_stream_requires_a_client_certificate() {
    let pki = Pki::new();
    let srv = agent_server(&pki, 30).await;
    let opened = open(srv.agent_port, &pki, None).await;
    let refused = match opened {
        Err(_) => true,
        Ok((_tx, mut rx)) => rx.message().await.is_err(),
    };
    assert!(refused, "a stream without a client certificate must fail");
    let other = Pki::new();
    let foreign = other.client("intruder");
    let refused = match open(srv.agent_port, &pki, Some(&foreign)).await {
        Err(_) => true,
        Ok((_tx, mut rx)) => rx.message().await.is_err(),
    };
    assert!(refused, "a certificate from another CA must fail");
}
