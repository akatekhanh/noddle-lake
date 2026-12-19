//! Q&A spaces over the fakes (phase 16, P16a): the recording driver, the
//! ACL ladder (dashboards' machinery), the curation hidden below CAN_EDIT,
//! the AI gateway's space and catalog sessions, and the definition checks
//! that need the workspace. The fake authorizer grants every relation not
//! denied, so a lower level is modelled by denying the relations above it.

use chrono::{Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::ai_channel::{caller, record_principal};
use super::fakes::{FakeTokens, Harness, harness};
use super::{ext, int};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeSize, ComputeState, Engine, Placement, RunMode,
};
use crate::domain::qa_spaces::QaSpaceLevel;
use crate::domain::qa_spaces::tests::sample;
use crate::ports::TokenSigner;
use lake_kernel::application::{AppError, PageRequest};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};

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
        .qa_spaces
        .create(&int("admin"), titled(title))
        .await
        .unwrap();
    view.space.id.to_string()
}

/// Drivers of the Q&A space operations for the recording test. Each makes
/// its own space first and drops the checks that took.
pub async fn drive_qa_spaces(h: &Harness, op: &str, p: &Principal) -> Outcome {
    if !op.ends_with("QaSpace") && op != "listQaSpaces" {
        return None;
    }
    let id = create(h, "recorded").await;
    h.authz.take();
    let s = &h.services.qa_spaces;
    Some(match op {
        "listQaSpaces" => s.list(p, PageRequest::default()).await.map(drop),
        "createQaSpace" => s.create(p, titled("new")).await.map(drop),
        "getQaSpace" => s.get(p, &id).await.map(drop),
        "updateQaSpace" => s.update(p, &id, titled("changed")).await.map(drop),
        "deleteQaSpace" => s.delete(p, &id).await,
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

// covers("AC-AI16-01")
#[tokio::test]
async fn the_ladder_decides_curation_edit_manage_and_visibility() {
    let h = harness();
    let s = &h.services.qa_spaces;
    let admin = int("admin");
    let id = create(&h, "Sales").await;
    let uuid: Uuid = id.parse().unwrap();
    let outbox = h.mem.lock().unwrap().outbox.clone();
    let owner = RelationTuple::owner("admin", AuthzKind::QaSpace, uuid);
    assert!(outbox.contains(&TupleOp::Write(owner)), "owner tuple");
    let mine = s.get(&admin, &id).await.unwrap();
    assert_eq!(mine.caller_level, Some(QaSpaceLevel::IsOwner));
    assert!(mine.curation_visible());
    assert_eq!(mine.definition().trusted_queries.len(), 1);

    // bob holds CAN_RUN: he sees the space and may ask, not its curation.
    deny(&h, &["can_edit", "can_manage"]);
    let bob = int("bob");
    let seen = s.get(&bob, &id).await.unwrap();
    assert_eq!(seen.caller_level, Some(QaSpaceLevel::CanRun));
    assert!(!seen.curation_visible());
    let d = seen.definition();
    assert!(d.instructions.is_none() && d.trusted_queries.is_empty() && d.benchmarks.is_empty());
    assert_eq!(d.sample_questions, ["Top customers?"]);
    for r in [
        s.update(&bob, &id, titled("mine now")).await.map(drop),
        s.delete(&bob, &id).await,
    ] {
        assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    }
    let perms = h
        .services
        .workspace_objects
        .get_permissions(&bob, "qa-spaces", &id)
        .await;
    assert!(matches!(perms, Err(AppError::PermissionDenied(_))));
    // The AI gateway's session names his level (it decides CAN_RUN itself).
    record_principal(&h, "bob");
    let session = s.session(caller("bob"), &id).await.unwrap();
    assert_eq!(session.level, QaSpaceLevel::CanRun);
    assert_eq!(session.principal, "bob");
    assert_eq!(
        session.definition.trusted_queries.len(),
        1,
        "the gateway matches trusted queries"
    );

    // carol holds nothing: NOT_FOUND everywhere, and never listed.
    deny(&h, &["can_run", "can_view"]);
    let carol = int("carol");
    assert!(matches!(
        s.get(&carol, &id).await,
        Err(AppError::NotFound(..))
    ));
    let (listed, _) = s.list(&carol, PageRequest::default()).await.unwrap();
    assert!(listed.is_empty());
    record_principal(&h, "carol");
    assert!(matches!(
        s.session(caller("carol"), &id).await,
        Err(AppError::NotFound(..))
    ));
    let (mine, _) = s.list(&admin, PageRequest::default()).await.unwrap();
    assert_eq!(mine.len(), 1, "the owner still sees it");
    record_principal(&h, "admin");
    let own = s.session(caller("admin"), &id).await.unwrap();
    assert_eq!(own.level, QaSpaceLevel::IsOwner);
}

#[tokio::test]
async fn the_permissions_api_grants_the_qa_space_ladder() {
    let h = harness();
    let id = create(&h, "Ops").await;
    let api = &h.services.workspace_objects;
    let admin = int("admin");
    let body = vec![("bob".to_string(), "can run".to_string())];
    let acl = api
        .update_permissions(&admin, "qa-spaces", &id, &body)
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
        TupleOp::Write(t) if t.relation == "g_can_run" && t.object == format!("qa_space:{id}"))));
    let owner = vec![("bob".to_string(), "IS_OWNER".to_string())];
    assert!(
        api.update_permissions(&admin, "qa-spaces", &id, &owner)
            .await
            .is_err()
    );
    let docs = api
        .permission_levels(&admin, "qa-spaces", &id)
        .await
        .unwrap();
    assert_eq!(docs.len(), 5);
    h.services.qa_spaces.delete(&admin, &id).await.unwrap();
    let outbox = h.mem.lock().unwrap().outbox.clone();
    assert!(outbox.iter().any(|op| matches!(op,
        TupleOp::Delete(t) if t.relation == "g_can_run")));
    assert!(h.mem.lock().unwrap().qa_spaces.defs.is_empty());
}

#[tokio::test]
async fn definitions_are_checked_against_the_workspace_when_saved() {
    let h = harness();
    let s = &h.services.qa_spaces;
    let admin = int("admin");
    let with = |w: Uuid| {
        let mut raw = sample();
        raw["warehouse_id"] = json!(w.to_string());
        raw
    };
    let pool = warehouse(&h, ComputeKind::JobPool);
    let m = invalid(s.create(&admin, with(pool)).await);
    assert!(m.contains("not a SQL warehouse"), "{m}");
    let wh = warehouse(&h, ComputeKind::SqlWarehouse);
    let view = s.create(&admin, with(wh)).await.unwrap();
    assert_eq!(view.space.definition.warehouse_id, Some(wh));
    let mut raw = sample();
    raw["chat_endpoint"] = json!("no-such-endpoint");
    let m = invalid(s.create(&admin, raw).await);
    assert!(m.contains("chat_endpoint"), "{m}");
    let mut bad = sample();
    bad["assets"][0]["full_name"] = json!("orders");
    assert!(invalid(s.create(&admin, bad).await).contains("catalog.schema.name"));

    // A new warehouse needs the editor's CAN_USE; an unchanged one does not.
    let id = view.space.id.to_string();
    deny(&h, &["can_use"]);
    let other = warehouse(&h, ComputeKind::SqlWarehouse);
    let m = invalid(s.update(&admin, &id, with(other)).await);
    assert!(m.contains("CAN_USE"), "{m}");
    s.update(&admin, &id, with(wh)).await.unwrap();
}

// covers("AC-AI16-05")
#[tokio::test]
async fn the_catalog_session_never_outlives_the_data_token() {
    let h = harness();
    record_principal(&h, "carol");
    let now = *h.clock.0.lock().unwrap();
    let mut short = caller("carol");
    short.expires_at = (now + Duration::seconds(45)).timestamp();
    let ai = &h.services.ai;
    let session = ai.catalog_session(short).await.unwrap();
    assert_eq!(session.principal, "carol");
    let token = session.catalog_token.strip_prefix("job:").expect("job:");
    let claims = FakeTokens.verify_job(token, now).unwrap();
    assert_eq!(claims.sub, "carol");
    assert_eq!(claims.ws, Tenant::dev().workspace_id);
    assert_eq!(claims.exp, short.expires_at, "capped by the data token");
    let mut long = caller("carol");
    long.expires_at = (now + Duration::days(1)).timestamp();
    let token = ai.catalog_session(long).await.unwrap().catalog_token;
    let claims = FakeTokens.verify_job(&token[4..], now).unwrap();
    assert!(claims.exp < long.expires_at, "the job token TTL is shorter");
    let mut stranger = caller("nobody");
    stranger.expires_at = long.expires_at;
    assert!(matches!(
        ai.catalog_session(stranger).await,
        Err(AppError::Unauthenticated(_))
    ));
}

#[tokio::test]
async fn the_recording_driver_covers_every_qa_space_operation() {
    let h = harness();
    for op in [
        "listQaSpaces",
        "createQaSpace",
        "getQaSpace",
        "updateQaSpace",
        "deleteQaSpace",
    ] {
        drive_qa_spaces(&h, op, &ext("eve")).await.unwrap().unwrap();
    }
}
