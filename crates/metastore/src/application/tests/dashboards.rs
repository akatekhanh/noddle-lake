//! Dashboards over the fakes (phase 15, P15c): the recording driver, the
//! ACL ladder, publish snapshots and the definition checks that need the
//! workspace. The fake authorizer grants every relation not denied, so a
//! lower level is modelled by denying the relations above it.

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::{ext, int};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeSize, ComputeState, Engine, Placement, RunMode,
};
use crate::domain::dashboards::DashboardLevel;
use crate::domain::dashboards::tests::sample;
use lake_kernel::application::{AppError, PageRequest};
use lake_kernel::domain::{Principal, RelationTuple, Tenant, TupleOp};

type Outcome = Option<Result<(), AppError>>;

fn deny(h: &Harness, relations: &[&str]) {
    let mut denied = h.authz.denied.lock().unwrap();
    denied.extend(relations.iter().map(|r| (*r).to_string()));
}

fn titled(title: &str) -> Value {
    let mut raw = sample();
    raw["title"] = json!(title);
    raw
}

async fn create(h: &Harness, title: &str) -> String {
    let view = h
        .services
        .dashboards
        .create(&int("admin"), titled(title))
        .await
        .unwrap();
    view.dashboard.id.to_string()
}

/// Drivers of the dashboard operations for the recording test. Each makes
/// its own dashboard first and drops the checks that took.
pub async fn drive_dashboards(h: &Harness, op: &str, p: &Principal) -> Outcome {
    if !op.ends_with("Dashboard") && op != "listDashboards" {
        return None;
    }
    let id = create(h, "recorded").await;
    h.authz.take();
    let s = &h.services.dashboards;
    Some(match op {
        "listDashboards" => s.list(p, PageRequest::default()).await.map(drop),
        "createDashboard" => s.create(p, titled("new")).await.map(drop),
        "getDashboard" => s.get(p, &id).await.map(drop),
        "updateDashboard" => s.update(p, &id, titled("changed")).await.map(drop),
        "deleteDashboard" => s.delete(p, &id).await,
        "publishDashboard" => s.publish(p, &id).await.map(drop),
        _ => return None,
    })
}

fn warehouse(h: &Harness, kind: ComputeKind) -> Uuid {
    let id = Uuid::new_v4();
    let c = Compute {
        id,
        workspace_id: Tenant::dev().workspace_id,
        name: format!("wh-{id}"),
        engine: Engine::Duckdb,
        kind,
        run_mode: RunMode::Managed,
        placement: Placement::Classic,
        size: Some(ComputeSize::XSmall),
        max_workers: 1,
        auto_stop_minutes: 10,
        state: ComputeState::Stopped,
        state_message: None,
        is_default: false,
        principal: None,
        client_id: None,
        owner: "admin".into(),
        created_at: Utc::now(),
        created_by: "admin".into(),
        last_heartbeat_at: None,
    };
    h.mem.lock().unwrap().compute.computes.push(c);
    id
}

fn invalid(r: Result<impl std::fmt::Debug, AppError>) -> String {
    match r {
        Err(AppError::InvalidParameter(m)) => m,
        other => panic!("expected INVALID_PARAMETER_VALUE, got {other:?}"),
    }
}

// covers("AC-AI15-21")
#[tokio::test]
async fn the_ladder_decides_draft_edit_manage_and_visibility() {
    let h = harness();
    let s = &h.services.dashboards;
    let admin = int("admin");
    let id = create(&h, "Sales").await;
    let outbox = h.mem.lock().unwrap().outbox.clone();
    let owner = RelationTuple::owner(
        "admin",
        lake_kernel::domain::AuthzKind::Dashboard,
        id.parse().unwrap(),
    );
    assert!(outbox.contains(&TupleOp::Write(owner)), "owner tuple");
    let mine = s.get(&admin, &id).await.unwrap();
    assert_eq!(mine.caller_level, Some(DashboardLevel::IsOwner));
    assert!(mine.visible_draft().is_some());

    // bob holds CAN_VIEW only: no draft, no edit, no manage.
    deny(&h, &["can_run", "can_edit", "can_manage"]);
    let bob = int("bob");
    let seen = s.get(&bob, &id).await.unwrap();
    assert_eq!(seen.caller_level, Some(DashboardLevel::CanView));
    assert!(seen.visible_draft().is_none());
    assert!(seen.dashboard.published.is_none());
    for r in [
        s.update(&bob, &id, titled("mine now")).await.map(drop),
        s.publish(&bob, &id).await.map(drop),
        s.delete(&bob, &id).await,
    ] {
        assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    }
    let perms = h
        .services
        .workspace_objects
        .get_permissions(&bob, "dashboards", &id)
        .await;
    assert!(matches!(perms, Err(AppError::PermissionDenied(_))));

    // carol holds nothing: NOT_FOUND, and never listed.
    deny(&h, &["can_view"]);
    let carol = int("carol");
    assert!(matches!(
        s.get(&carol, &id).await,
        Err(AppError::NotFound(..))
    ));
    let (listed, _) = s.list(&carol, PageRequest::default()).await.unwrap();
    assert!(listed.is_empty());
    let (mine, _) = s.list(&admin, PageRequest::default()).await.unwrap();
    assert_eq!(mine.len(), 1, "the owner still sees it");
}

#[tokio::test]
async fn the_permissions_api_grants_the_dashboard_ladder() {
    let h = harness();
    let id = create(&h, "Ops").await;
    let api = &h.services.workspace_objects;
    let admin = int("admin");
    let body = vec![("bob".to_string(), "can run".to_string())];
    let acl = api
        .update_permissions(&admin, "dashboards", &id, &body)
        .await
        .unwrap();
    let levels: Vec<(String, String)> = acl
        .entries
        .iter()
        .flat_map(|e| {
            e.levels
                .iter()
                .map(|l| (e.principal.clone(), l.level.clone()))
        })
        .collect();
    assert!(levels.contains(&("bob".into(), "CAN_RUN".into())));
    assert!(levels.contains(&("admin".into(), "IS_OWNER".into())));
    let outbox = h.mem.lock().unwrap().outbox.clone();
    assert!(outbox.iter().any(|op| matches!(op,
        TupleOp::Write(t) if t.relation == "g_can_run" && t.object == format!("dashboard:{id}"))));
    let owner = vec![("bob".to_string(), "IS_OWNER".to_string())];
    assert!(
        api.update_permissions(&admin, "dashboards", &id, &owner)
            .await
            .is_err()
    );
    let docs = api
        .permission_levels(&admin, "dashboards", &id)
        .await
        .unwrap();
    assert_eq!(docs.len(), 5);
    // Deleting revokes the grant's tuple with the owner's.
    h.services.dashboards.delete(&admin, &id).await.unwrap();
    let outbox = h.mem.lock().unwrap().outbox.clone();
    assert!(outbox.iter().any(|op| matches!(op,
        TupleOp::Delete(t) if t.relation == "g_can_run")));
    assert!(h.mem.lock().unwrap().dashboards.defs.is_empty());
}

// covers("AC-AI15-22")
#[tokio::test]
async fn viewers_see_the_published_snapshot_until_the_next_publish() {
    let h = harness();
    let s = &h.services.dashboards;
    let admin = int("admin");
    let id = create(&h, "Revenue").await;
    let published = s.publish(&admin, &id).await.unwrap();
    assert!(!published.dashboard.has_unpublished_changes());
    assert!(published.next_refresh_at.is_some(), "0 6 * * * UTC");
    let edited = s.update(&admin, &id, titled("Revenue v2")).await.unwrap();
    assert!(edited.dashboard.has_unpublished_changes());

    deny(&h, &["can_run", "can_edit", "can_manage"]);
    let viewer = int("bob");
    let seen = s.get(&viewer, &id).await.unwrap();
    assert_eq!(seen.title(), "Revenue");
    let p = seen.dashboard.published.as_ref().unwrap();
    assert_eq!(p.definition.title, "Revenue");
    assert_eq!(p.published_by, "admin");
    assert!(seen.visible_draft().is_none());

    h.authz.denied.lock().unwrap().clear();
    s.publish(&admin, &id).await.unwrap();
    deny(&h, &["can_run", "can_edit", "can_manage"]);
    let seen = s.get(&viewer, &id).await.unwrap();
    assert_eq!(seen.title(), "Revenue v2");
}

// covers("AC-AI15-23")
#[tokio::test]
async fn definitions_are_checked_against_the_workspace_when_saved() {
    let h = harness();
    let s = &h.services.dashboards;
    let admin = int("admin");
    let with = |w: Uuid| {
        let mut raw = sample();
        raw["warehouse_id"] = json!(w.to_string());
        raw
    };
    let pool = warehouse(&h, ComputeKind::JobPool);
    let m = invalid(s.create(&admin, with(pool)).await);
    assert!(m.contains("not a SQL warehouse"), "{m}");
    let m = invalid(s.create(&admin, with(Uuid::new_v4())).await);
    assert!(m.contains("not a compute of this workspace"), "{m}");
    let wh = warehouse(&h, ComputeKind::SqlWarehouse);
    let view = s.create(&admin, with(wh)).await.unwrap();
    assert_eq!(view.dashboard.draft.warehouse_id, Some(wh));

    let mut bad = sample();
    bad["filters"][0]["column"] = json!("region\" OR 1=1 --");
    let m = invalid(s.create(&admin, bad).await);
    assert!(m.contains("identifier"), "{m}");
    let mut bad = sample();
    bad["refresh"]["timezone"] = json!("Mars/Base");
    assert!(s.create(&admin, bad).await.is_err());

    // A new warehouse needs the editor's CAN_USE; an unchanged one does not.
    let id = view.dashboard.id.to_string();
    deny(&h, &["can_use"]);
    let other = warehouse(&h, ComputeKind::SqlWarehouse);
    let m = invalid(s.update(&admin, &id, with(other)).await);
    assert!(m.contains("CAN_USE"), "{m}");
    s.update(&admin, &id, with(wh)).await.unwrap();
}

#[tokio::test]
async fn the_recording_driver_covers_every_dashboard_operation() {
    let h = harness();
    for op in [
        "listDashboards",
        "createDashboard",
        "getDashboard",
        "updateDashboard",
        "deleteDashboard",
        "publishDashboard",
    ] {
        drive_dashboards(&h, op, &ext("eve"))
            .await
            .unwrap()
            .unwrap();
    }
}
