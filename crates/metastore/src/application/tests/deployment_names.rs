//! Workspace deployment names (architecture.yaml#web_app.hosts) over the fakes.

use super::fakes::harness;
use super::{int, seed_lake};
use lake_kernel::application::AppError;

#[tokio::test]
async fn create_takes_a_deployment_name_or_picks_the_default() {
    let h = harness();
    seed_lake(&h).await;
    let ws = &h.services.workspaces;
    let named = ws
        .create_named(&int("admin"), "sales", Some("sales-eu"), None)
        .await
        .unwrap();
    assert_eq!(named.deployment_name, "sales-eu");
    let picked = ws.create(&int("admin"), "Data_Eng", None).await.unwrap();
    let (prefix, suffix) = picked.deployment_name.rsplit_once('-').unwrap();
    assert_eq!(prefix, "data-eng");
    assert_eq!(suffix.len(), 6);
    assert!(
        suffix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    );
    let me = h.services.account.me(&int("admin")).await.unwrap();
    let sales = me.workspaces.iter().find(|w| w.name == "sales").unwrap();
    assert_eq!(sales.deployment_name, "sales-eu");
}

#[tokio::test]
async fn a_reserved_or_malformed_deployment_name_is_invalid() {
    let h = harness();
    seed_lake(&h).await;
    for bad in ["admin", "platform", "docs", "ab", "Sales", "-sales", "a_b"] {
        let r = h
            .services
            .workspaces
            .create_named(&int("admin"), "w-bad", Some(bad), None)
            .await;
        assert!(
            matches!(r, Err(AppError::InvalidParameter(_))),
            "{bad}: {r:?}"
        );
    }
}

#[tokio::test]
async fn a_taken_deployment_name_already_exists() {
    let h = harness();
    seed_lake(&h).await;
    let ws = &h.services.workspaces;
    ws.create_named(&int("admin"), "one", Some("shared-host"), None)
        .await
        .unwrap();
    let r = ws
        .create_named(&int("admin"), "two", Some("shared-host"), None)
        .await;
    match r {
        Err(AppError::AlreadyExists(m)) => assert!(m.contains("shared-host"), "{m}"),
        other => panic!("expected ALREADY_EXISTS, got {other:?}"),
    }
}
