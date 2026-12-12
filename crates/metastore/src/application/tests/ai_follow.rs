//! Phase 10 follow-ups: continuous vector indexes follow their sources,
//! and data tokens name the gateways of the workspace's data plane.

use uuid::Uuid;

use super::ai::{index_req, last_sync_job, seeded};
use super::fakes::Harness;
use super::{ext, int};
use crate::domain::ai::UsageEvent;
use crate::domain::data_plane::PlaneUrls;
use crate::domain::{DeploymentMode, JobKind};
use lake_kernel::domain::Tenant;

fn move_source(h: &Harness, snapshot: i64) {
    let mut mem = h.mem.lock().unwrap();
    let t = mem.tables.iter_mut().find(|t| t.name == "docs").unwrap();
    t.metadata.as_mut().unwrap()["current-snapshot-id"] = serde_json::json!(snapshot);
}

fn job_snapshot(h: &Harness, job: Uuid) -> Option<i64> {
    let mem = h.mem.lock().unwrap();
    let j = mem.jobs.iter().find(|j| j.id == job).unwrap();
    j.payload
        .get("snapshot_id")
        .and_then(serde_json::Value::as_i64)
}

// covers("AC-AI-04")
#[tokio::test]
async fn a_continuous_index_follows_new_source_snapshots() {
    let h = seeded().await;
    let (ai, sched) = (&h.services.ai, &h.services.scheduler);
    let mut req = index_req("c.s.live_idx", "vs");
    req.sync = Some("continuous".into());
    ai.create_index(&ext("eve"), req).await.unwrap();
    let first = last_sync_job(&h, "c.s.live_idx");
    // The first build is open: nothing more is queued.
    assert_eq!(ai.follow_sources().await.unwrap(), 0);
    let job = first.to_string();
    sched
        .claim("agent-a", super::managed(), &job)
        .await
        .unwrap();
    assert!(
        sched
            .complete("agent-a", &job, 0, r#"{"indexed_rows": 2}"#)
            .await
            .unwrap()
    );
    // Built at the current snapshot: nothing to follow.
    assert_eq!(ai.follow_sources().await.unwrap(), 0);
    move_source(&h, 8);
    assert_eq!(ai.follow_sources().await.unwrap(), 1);
    let next = last_sync_job(&h, "c.s.live_idx");
    assert_ne!(next, first);
    assert_eq!(job_snapshot(&h, next), Some(8));
    assert_eq!(
        ai.follow_sources().await.unwrap(),
        0,
        "a sync is already open"
    );
    // A triggered index never follows on its own.
    let triggered = last_sync_job(&h, "c.s.docs_idx");
    assert_eq!(job_snapshot(&h, triggered), Some(7));
    // A source that gained a row filter is no longer followed.
    let job = next.to_string();
    sched
        .claim("agent-a", super::managed(), &job)
        .await
        .unwrap();
    assert!(
        sched
            .complete("agent-a", &job, 0, r#"{"indexed_rows": 2}"#)
            .await
            .unwrap()
    );
    h.services
        .policies
        .set_row_filter(&int("admin"), "c.s.docs", "id > 1")
        .await
        .unwrap();
    move_source(&h, 9);
    assert_eq!(ai.follow_sources().await.unwrap(), 0);
}

fn hybrid(h: &Harness) {
    let mut reg = h.tenancy.reg.lock().unwrap();
    for (a, _) in reg.accounts.iter_mut() {
        if a.id == Tenant::dev().account_id {
            a.mode = DeploymentMode::Hybrid;
        }
    }
}

#[tokio::test]
async fn data_tokens_name_the_gateways_of_the_workspace_plane() {
    let h = seeded().await;
    let serving = &h.services.serving;
    let t = serving.create_data_token(&ext("eve"), None).await.unwrap();
    assert_eq!(t.gateway_url, "http://gateway.invalid");
    assert_eq!(
        t.ai_gateway_url.as_deref(),
        Some("http://ai-gateway.invalid")
    );
    hybrid(&h);
    let bad = PlaneUrls {
        gateway_url: Some("ftp://east".into()),
        ai_gateway_url: None,
    };
    let planes = &h.services.data_planes;
    let refused = planes
        .register_with(&int("admin"), ("east", "east-1"), bad)
        .await;
    assert!(refused.is_err());
    let urls = PlaneUrls {
        gateway_url: None,
        ai_gateway_url: Some("https://ai.east.invalid".into()),
    };
    let plane = planes
        .register_with(&int("admin"), ("east", "east-1"), urls.clone())
        .await
        .unwrap();
    assert_eq!(plane.urls, urls);
    {
        let mut mem = h.mem.lock().unwrap();
        let ws = mem.workspaces.iter_mut();
        for w in ws.filter(|w| w.id == Tenant::dev().workspace_id) {
            w.data_plane_id = Some(plane.id);
        }
    }
    let t = serving.create_data_token(&ext("eve"), None).await.unwrap();
    assert_eq!(
        t.gateway_url, "http://gateway.invalid",
        "unset: the default"
    );
    assert_eq!(t.ai_gateway_url.as_deref(), Some("https://ai.east.invalid"));
}

fn logged_call(h: &Harness, endpoint: &str) -> Uuid {
    let mut mem = h.mem.lock().unwrap();
    let id = mem
        .ai
        .endpoints
        .iter()
        .find(|e| e.name == endpoint)
        .unwrap()
        .id;
    let request_id = Uuid::new_v4();
    let at = *h.clock.0.lock().unwrap() - chrono::Duration::minutes(5);
    mem.ai.usage.push(UsageEvent {
        request_id,
        endpoint_id: id,
        principal: "carol".into(),
        served_entity: Some("main".into()),
        at,
        input_tokens: 3,
        output_tokens: 4,
        latency_ms: 50,
        status: "ok".into(),
    });
    request_id
}

#[tokio::test]
async fn payload_logged_calls_cue_a_gateway_requests_export_with_ids_only() {
    let h = seeded().await;
    h.services
        .system
        .ensure_catalog(Tenant::dev())
        .await
        .unwrap();
    {
        let mut mem = h.mem.lock().unwrap();
        let chat = mem.ai.endpoints.iter_mut().find(|e| e.name == "chat");
        chat.unwrap().config.payload_logging = true;
    }
    let logged = logged_call(&h, "chat");
    logged_call(&h, "embed"); // no payload logging: no cue
    h.services.system.export_tick().await.unwrap();
    let job = {
        let mem = h.mem.lock().unwrap();
        let mut jobs = mem.jobs.iter().filter(|j| {
            j.kind == JobKind::SystemExport && j.payload["system_table"] == "ai.gateway_requests"
        });
        jobs.next_back().unwrap().clone()
    };
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &job.id.to_string())
        .await
        .unwrap();
    let export = claim.spec.unwrap().system_export.unwrap();
    assert_eq!(export.key_columns, vec!["request_id".to_string()]);
    assert_eq!(export.columns.len(), 13);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&export.rows_json).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["request_id"], logged.to_string());
    let keys: Vec<&String> = rows[0].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["event_time", "request_id", "workspace_id"]);
}
