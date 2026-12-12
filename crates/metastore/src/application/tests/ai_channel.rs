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
