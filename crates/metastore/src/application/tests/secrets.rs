//! The data plane's secrets as the control plane sees them: a connection's
//! secret option names (putConnectionSecrets' channel half, MANAGE checked
//! again) and the tombstones deleted scopes and connections leave for the
//! query gateways' sweep. No value ever reaches the control plane.

use uuid::Uuid;

use super::super::gateway::TokenCaller;
use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::domain::data_plane::managed_plane_id;
use lake_catalog::domain::SecurableKind;
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;
use lake_kernel::domain::principal::principal_id;

fn caller(h: &Harness, name: &str) -> TokenCaller {
    let caller = TokenCaller {
        tenant: Tenant::dev(),
        principal_id: principal_id(name),
        expires_at: chrono::Utc::now().timestamp() + 60,
    };
    let mut mem = h.mem.lock().unwrap();
    mem.principals.push((caller.principal_id, name.into()));
    caller
}

fn object_id(h: &Harness, name: &str) -> Uuid {
    let mem = h.mem.lock().unwrap();
    mem.phase9
        .objects
        .iter()
        .find(|o| o.name == name)
        .unwrap()
        .id
}

fn options_of(h: &Harness, connection: Uuid) -> Vec<(String, i64)> {
    let mem = h.mem.lock().unwrap();
    let rows = &mem.phase9.identity.connection_options;
    rows.iter()
        .filter(|r| r.0 == connection)
        .map(|r| (r.2.clone(), r.3))
        .collect()
}

#[tokio::test]
async fn connection_secret_names_are_recorded_for_managers_only() {
    let h = harness();
    seed(&h).await;
    let admin = caller(&h, "admin");
    let g = &h.services.gateway;
    let web = object_id(&h, "web");
    let keys = vec!["password".to_string(), "api_key".to_string()];
    assert_eq!(
        g.record_connection_secrets(admin, "web", &keys, 7)
            .await
            .unwrap(),
        web
    );
    let only = vec!["api_key".to_string()];
    g.record_connection_secrets(admin, "web", &only, 9)
        .await
        .unwrap();
    assert_eq!(options_of(&h, web), vec![("api_key".to_string(), 9)]);
    // Connection.secret_options: names per data plane, the caller's plane.
    let p = ext("admin");
    let objects = &h.services.workspace_objects;
    let shown = objects.connection_secret_options(&p, &[web]).await.unwrap();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].names, vec!["api_key".to_string()]);
    assert_eq!(shown[0].updated_at, 9);
    assert_eq!(shown[0].data_plane_id, managed_plane_id());
    let bad = vec!["a/b".to_string()];
    let r = g.record_connection_secrets(admin, "web", &bad, 1).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
    let many: Vec<String> = (0..33).map(|i| format!("k{i}")).collect();
    let r = g.record_connection_secrets(admin, "web", &many, 1).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
    let r = g.record_connection_secrets(admin, "nope", &only, 1).await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
    h.authz.denied.lock().unwrap().push("can_manage".into());
    let r = g.record_connection_secrets(admin, "web", &only, 1).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    assert_eq!(options_of(&h, web), vec![("api_key".to_string(), 9)]);
}

#[tokio::test]
async fn deleted_scopes_and_connections_leave_tombstones_for_the_sweep() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let w = &h.services.workspace_objects;
    let scope = w.create_scope(&admin, "doomed").await.unwrap();
    w.delete_scope(&admin, &scope.id.to_string()).await.unwrap();
    let web = object_id(&h, "web");
    h.services
        .objects
        .delete(&admin, SecurableKind::Connection, "web", false)
        .await
        .unwrap();
    let g = &h.services.gateway;
    let all = g.deleted_secrets(0, None).await.unwrap();
    let names: Vec<&str> = all.iter().map(|t| t.namespace.as_str()).collect();
    assert_eq!(
        names,
        vec![format!("scope-{}", scope.id), format!("connection-{web}")]
    );
    let later = g.deleted_secrets(all[0].seq, None).await.unwrap();
    assert_eq!(later.len(), 1, "after the cursor only");
    let mine = g
        .deleted_secrets(0, Some(Tenant::dev().account_id))
        .await
        .unwrap();
    assert_eq!(mine, all);
    let other = g.deleted_secrets(0, Some(Uuid::new_v4())).await.unwrap();
    assert!(other.is_empty(), "another account's gateway sees none");
}
