//! The AI gateway's channel over the fakes (phase 10): usage recorded once
//! per request and bucketed, and the endpoint and index sessions, which
//! check CAN_QUERY and SELECT again for the data token's principal.

use chrono::Utc;
use uuid::Uuid;

use super::super::ai::channel::IndexSession;
use super::super::gateway::TokenCaller;
use super::ai::{deny, seeded};
use super::ext;
use super::fakes::Harness;
use crate::domain::ai::UsageEvent;
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;
use lake_kernel::domain::principal::principal_id;

pub(super) fn caller(name: &str) -> TokenCaller {
    TokenCaller {
        tenant: Tenant::dev(),
        principal_id: principal_id(name),
        expires_at: Utc::now().timestamp() + 600,
    }
}

pub(super) fn record_principal(h: &Harness, name: &str) {
    let mut mem = h.mem.lock().unwrap();
    mem.principals.push((principal_id(name), name.to_string()));
}

fn usage(h: &Harness, request_id: Uuid, status: &str) -> UsageEvent {
    UsageEvent {
        request_id,
        endpoint_id: Uuid::nil(),
        principal: String::new(),
        served_entity: Some("main".into()),
        at: *h.clock.0.lock().unwrap() - chrono::Duration::minutes(5),
        input_tokens: 10,
        output_tokens: 5,
        latency_ms: 120,
        status: status.into(),
    }
}

#[tokio::test]
async fn usage_is_recorded_once_per_request_and_bucketed() {
    let h = seeded().await;
    record_principal(&h, "carol");
    let s = &h.services.ai;
    let first = Uuid::new_v4();
    for (id, status) in [
        (first, "ok"),
        (first, "ok"),
        (Uuid::new_v4(), "RATE_LIMITED"),
    ] {
        s.record_usage(caller("carol"), "chat", usage(&h, id, status))
            .await
            .unwrap();
    }
    let buckets = s
        .endpoint_usage(&ext("eve"), "chat", (None, None))
        .await
        .unwrap();
    let total: i64 = buckets.iter().map(|b| b.requests).sum();
    let errors: i64 = buckets.iter().map(|b| b.errors).sum();
    let tokens: i64 = buckets.iter().map(|b| b.input_tokens).sum();
    assert_eq!((total, errors, tokens), (2, 1, 20));
    let mem = h.mem.lock().unwrap();
    assert!(mem.ai.usage.iter().all(|u| u.principal == "carol"));
}

#[tokio::test]
async fn the_channel_rechecks_can_query_and_select() {
    let h = seeded().await;
    record_principal(&h, "carol");
    let s = &h.services.ai;
    let session = s.endpoint_session(caller("carol"), "chat").await.unwrap();
    assert_eq!(session.connections.len(), 1);
    assert_eq!(
        session.connections[0].base_url.as_deref(),
        Some("http://provider.invalid/v1")
    );
    let index: IndexSession = s
        .index_session(caller("carol"), "c.s.docs_idx")
        .await
        .unwrap();
    assert_eq!(index.table, "c.s.docs_idx");
    assert_eq!(index.text_column.as_deref(), Some("body"));
    assert!(index.catalog_token.starts_with("job:"));
    deny(&h, "can_query");
    let err = s
        .endpoint_session(caller("carol"), "chat")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)));
    deny(&h, "can_select");
    let err = s
        .index_session(caller("carol"), "c.s.docs_idx")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)));
}

fn with_inference(prefix: &str) -> crate::domain::ai::ServingConfig {
    let mut config = super::ai::external("openai", crate::domain::ai::Task::Chat);
    config.inference_table = Some(crate::domain::ai::gateway::InferenceTableConfig {
        enabled: true,
        catalog: "c".into(),
        schema: "s".into(),
        table_prefix: prefix.into(),
    });
    config
}

fn table_owner(h: &Harness, name: &str) -> Option<String> {
    let mem = h.mem.lock().unwrap();
    mem.tables
        .iter()
        .find(|t| t.name == name)
        .map(|t| t.audit.owner.clone())
}

// covers("AC-AI13-03")
#[tokio::test]
async fn enabling_an_inference_table_needs_create_table_and_the_creator_owns_it() {
    let h = seeded().await;
    record_principal(&h, "carol");
    let s = &h.services.ai;
    deny(&h, "can_create_table");
    let err = s
        .update_endpoint(&ext("bob"), "chat", with_inference("chat"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::PermissionDenied(m) if m.contains("CREATE TABLE")),
        "{err:?}"
    );
    assert!(table_owner(&h, "chat_payload").is_none());
    h.authz.denied.lock().unwrap().clear();
    let view = s
        .update_endpoint(&ext("bob"), "chat", with_inference("chat"))
        .await
        .unwrap();
    assert_eq!(view.tables.payload.as_deref(), Some("c.s.chat_payload"));
    assert_eq!(view.tables.traces.as_deref(), Some("c.s.chat_traces"));
    // Owned by the endpoint's creator (admin), not the caller.
    assert_eq!(table_owner(&h, "chat_payload").as_deref(), Some("admin"));
    assert_eq!(table_owner(&h, "chat_traces").as_deref(), Some("admin"));
    // The gateway's session names the tables and a write token for the creator.
    let session = s.endpoint_session(caller("carol"), "chat").await.unwrap();
    let writer = session.inference.expect("an inference writer");
    assert_eq!(writer.payload_table.as_deref(), Some("c.s.chat_payload"));
    assert!(writer.catalog_token.starts_with("job:"));
    // Saving again keeps the tables without asking for CREATE TABLE.
    deny(&h, "can_create_table");
    s.update_endpoint(&ext("bob"), "chat", with_inference("chat"))
        .await
        .unwrap();
    let count = h.mem.lock().unwrap().tables.len();
    // Disabled: no writer, the tables stay and the traces stay readable.
    let mut off = with_inference("chat");
    off.inference_table.as_mut().unwrap().enabled = false;
    s.update_endpoint(&ext("bob"), "chat", off).await.unwrap();
    assert_eq!(h.mem.lock().unwrap().tables.len(), count);
    let session = s.endpoint_session(caller("carol"), "chat").await.unwrap();
    assert!(session.inference.is_none());
    let traces = s.trace_session(caller("carol"), "chat").await.unwrap();
    assert_eq!(traces.traces_table, "c.s.chat_traces");
    assert!(traces.catalog_token.starts_with("job:"));
}

#[tokio::test]
async fn a_foreign_table_of_the_name_is_refused_and_traces_need_a_table() {
    let h = seeded().await;
    record_principal(&h, "carol");
    let s = &h.services.ai;
    let err = s.trace_session(caller("carol"), "chat").await.unwrap_err();
    assert!(matches!(err, AppError::FailedPrecondition(_)), "{err:?}");
    s.create_endpoint(&super::int("admin"), "other", with_inference("shared"))
        .await
        .unwrap();
    let err = s
        .update_endpoint(&ext("bob"), "chat", with_inference("shared"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::AlreadyExists(_)), "{err:?}");
    deny(&h, "can_view");
    let err = s.trace_session(caller("carol"), "other").await.unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
}

// covers("AC-AI13-01")
#[tokio::test]
async fn the_session_names_only_the_limited_groups_the_caller_is_in() {
    use crate::domain::Group;
    use crate::domain::ai::config::{LimitKey, RateLimit};
    let h = seeded().await;
    record_principal(&h, "carol");
    {
        let mut mem = h.mem.lock().unwrap();
        for (name, members) in [
            ("analysts", vec!["carol"]),
            ("ops", vec!["dave"]),
            ("all", vec!["carol"]),
        ] {
            mem.groups.push(Group {
                id: Uuid::new_v4(),
                display_name: name.into(),
                members: members.into_iter().map(String::from).collect(),
                created_at: Utc::now(),
            });
        }
    }
    let mut config = super::ai::external("openai", crate::domain::ai::Task::Chat);
    for (key, who) in [
        (LimitKey::Group, Some("analysts")),
        (LimitKey::Group, Some("ops")),
        (LimitKey::User, Some("carol")),
        (LimitKey::Endpoint, None),
    ] {
        config.rate_limits.push(RateLimit {
            key,
            principal: who.map(String::from),
            calls: Some(5),
            tokens: None,
            renewal_period: "minute".into(),
        });
    }
    let s = &h.services.ai;
    s.update_endpoint(&ext("bob"), "chat", config)
        .await
        .unwrap();
    let session = s.endpoint_session(caller("carol"), "chat").await.unwrap();
    assert_eq!(session.groups, vec!["analysts".to_string()]);
}
