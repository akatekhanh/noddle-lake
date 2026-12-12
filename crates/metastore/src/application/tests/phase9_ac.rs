//! Acceptance tests of phase 9: UC objects (AC-UC-01), service principals
//! and run-as (AC-ID-01), entitlements (AC-ID-02) and the permissions API
//! (AC-PERM-10).

use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::phase9::{named, new_object};
use super::workflows::{settings, sql_task};
use super::{ext, int, seed};
use crate::application::identity::Admission;
use crate::application::wsobjects::ObjectPermissions;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_catalog::domain::SecurableKind;
use lake_kernel::application::{AppError, PageRequest};
use lake_kernel::domain::{Principal, Tenant};

const KINDS: [(SecurableKind, &str, &str); 7] = [
    (SecurableKind::Volume, "v", "READ VOLUME"),
    (SecurableKind::Function, "f", "EXECUTE"),
    (SecurableKind::RegisteredModel, "m", "EXECUTE"),
    (
        SecurableKind::StorageCredential,
        "sc",
        "CREATE EXTERNAL LOCATION",
    ),
    (SecurableKind::ExternalLocation, "loc", "READ FILES"),
    (SecurableKind::Connection, "conn", "USE CONNECTION"),
    (SecurableKind::ServiceCredential, "svc", "ACCESS"),
];

fn denied(h: &Harness, relation: &str) {
    h.authz.denied.lock().unwrap().push(relation.into());
}

fn allow_all(h: &Harness) {
    h.authz.denied.lock().unwrap().clear();
}

// covers("AC-UC-01")
#[tokio::test]
async fn every_uc_object_type_is_created_read_updated_granted_and_deleted() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let s = &h.services;
    for (kind, prefix, privilege) in KINDS {
        let name = named(kind, &format!("{prefix}1"));
        let got = s.objects.get(&admin, kind, &name).await.unwrap();
        assert_eq!(got.full_name(), name);
        let req = lake_catalog::application::objects::ObjectUpdate {
            comment: Some("updated".into()),
            ..Default::default()
        };
        let up = s.objects.update(&admin, kind, &name, req).await.unwrap();
        assert_eq!(up.comment.as_deref(), Some("updated"));
        let target = SecurableRef {
            securable_type: kind.as_str(),
            full_name: &name,
        };
        let change = vec![RawChange {
            principal: "bob".into(),
            add: vec![privilege.into()],
            remove: vec![],
        }];
        let acl = s.permissions.update(&admin, target, change).await.unwrap();
        assert!(
            acl.iter().any(|a| a.principal == "bob"),
            "{kind:?}: {acl:?}"
        );
        let spare = named(kind, &format!("{prefix}2"));
        s.objects.delete(&admin, kind, &spare, false).await.unwrap();
        let gone = s.objects.get(&admin, kind, &spare).await;
        assert!(matches!(gone, Err(AppError::NotFound(..))), "{kind:?}");
    }
    // The create privilege of the matrix is required.
    denied(&h, "can_create_volume");
    let refused = s
        .objects
        .create(&ext("eve"), new_object(SecurableKind::Volume, "v8"))
        .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    allow_all(&h);
    // Models list across catalogs; schema_name needs catalog_name.
    let pg = PageRequest::default;
    let kind = SecurableKind::RegisteredModel;
    let (all, _) = s
        .objects
        .list(&admin, kind, (None, None), pg())
        .await
        .unwrap();
    assert!(all.iter().any(|m| m.full_name() == "c.s.m1"));
    let (in_c, _) = s
        .objects
        .list(&admin, kind, (Some("c"), None), pg())
        .await
        .unwrap();
    assert_eq!(in_c.len(), all.len());
    let bad = s.objects.list(&admin, kind, (None, Some("s")), pg()).await;
    assert!(matches!(bad, Err(AppError::InvalidParameter(_))));
}

// covers("AC-ID-01")
#[tokio::test]
async fn a_service_principal_authenticates_once_and_run_as_needs_its_user_role() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let id = &h.services.identity;
    let sp = id.create_sp(&admin, "runner", None).await.unwrap();
    let created = id.create_secret(&admin, &sp.id.to_string()).await.unwrap();
    // Shown once: the stored record has only its hash and a hint.
    let listed = id.list_secrets(&admin, &sp.id.to_string()).await.unwrap();
    let stored = listed.iter().find(|x| x.id == created.secret.id).unwrap();
    assert_ne!(stored.hash, created.value);
    assert!(!format!("{stored:?}").contains(&created.value));
    let app = sp.application_id.to_string();
    let token = id.issue_token(&app, &created.value, None).await.unwrap();
    let signed = token.access_token.strip_prefix("oauth:").unwrap();
    let p = id.authenticate_access(signed).await.unwrap();
    assert_eq!(p.name, app);
    let wrong = id.issue_token(&app, "lsp_0_nope", None).await;
    assert!(matches!(wrong, Err(AppError::Unauthenticated(_))));
    // Run-as the service principal: SERVICE_PRINCIPAL_USER, not MANAGER.
    let wf = &h.services.workflows;
    let mut as_sp = settings("as-sp", vec![sql_task("a", &[])]);
    as_sp.run_as = Some(app.clone());
    denied(&h, "can_service_principal_user");
    let refused = wf.create(&admin, as_sp.clone()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    allow_all(&h);
    let made = wf.create(&admin, as_sp).await.unwrap();
    assert_eq!(made.workflow.run_as, app);
    // Deactivated: its tokens are refused at once.
    id.patch_sp(&admin, &sp.id.to_string(), None, Some(false))
        .await
        .unwrap();
    let after = id.authenticate_access(signed).await;
    assert!(matches!(after, Err(AppError::Unauthenticated(_))));
}

fn in_workspace(name: &str, ws: &str) -> Principal {
    let tenant = Tenant {
        account_id: Tenant::dev().account_id,
        workspace_id: Uuid::parse_str(ws).unwrap(),
    };
    Principal::new(name, tenant, true)
}

fn call<'a>(operation: &'a str, tag: &'a str, checks: &'a [&'a str]) -> Admission<'a> {
    Admission {
        operation,
        tag,
        checks,
    }
}

// covers("AC-ID-02")
#[tokio::test]
async fn entitlements_gate_every_call_in_the_workspace() {
    let h = harness();
    let ids = seed(&h).await;
    let admin = int("admin");
    let id = &h.services.identity;
    let ws = &ids.workspace;
    id.set_assignment(&admin, ws, "sam", &["SQL_ACCESS".into()])
        .await
        .unwrap();
    id.set_assignment(&admin, ws, "zed", &["ALLOW_COMPUTE_CREATE".into()])
        .await
        .unwrap();
    let member = ["check workspace MEMBER"];
    let sam = in_workspace("sam", ws);
    let sql = call("listQueryHistory", "insights", &member);
    id.admit(&sam, sql).await.unwrap();
    for (op, tag) in [("submitJob", "jobs"), ("listWorkflows", "workflows")] {
        let r = id.admit(&sam, call(op, tag, &member)).await;
        assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{op}");
    }
    let zed = in_workspace("zed", ws);
    for (op, tag) in [
        ("listCatalogs", "catalog"),
        ("listQueryHistory", "insights"),
    ] {
        let r = id.admit(&zed, call(op, tag, &member)).await;
        assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{op}");
    }
    // Account-console operations are not gated by workspace entitlements.
    let account = ["check account ACCOUNT_ADMIN"];
    id.admit(&zed, call("createGroup", "identity", &account))
        .await
        .unwrap();
    // A workspace without assignments keeps every entitlement.
    id.admit(&ext("eve"), call("submitJob", "jobs", &member))
        .await
        .unwrap();
}

fn acl(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|(p, l)| (p.to_string(), l.to_string()))
        .collect()
}

fn direct(o: &ObjectPermissions) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = o
        .entries
        .iter()
        .flat_map(|e| {
            e.levels
                .iter()
                .filter(|l| !l.inherited)
                .map(|l| (e.principal.clone(), l.level.clone()))
        })
        .collect();
    v.sort();
    v
}

// covers("AC-PERM-10")
#[tokio::test]
async fn the_permissions_api_replaces_adds_and_keeps_inherited_entries() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let w = &h.services.workspace_objects;
    let scope = w.create_scope(&admin, "team").await.unwrap().id.to_string();
    let t = "secret-scopes";
    let put = acl(&[("bob", "READ"), ("carol", "WRITE")]);
    let after = w.set_permissions(&admin, t, &scope, &put).await.unwrap();
    // PUT replaced the creator's MANAGE too.
    assert_eq!(direct(&after), put);
    let admins = after
        .entries
        .iter()
        .find(|e| e.principal == "admins")
        .unwrap();
    assert!(admins.levels[0].inherited);
    assert_eq!(admins.levels[0].inherited_from, vec!["workspace-admins"]);
    assert_eq!(admins.levels[0].level, "MANAGE");
    let patched = w
        .update_permissions(&admin, t, &scope, &acl(&[("dan", "MANAGE")]))
        .await
        .unwrap();
    assert_eq!(direct(&patched).len(), 3, "PATCH only adds");
    let wrong = w
        .set_permissions(&admin, t, &scope, &acl(&[("bob", "CAN_USE")]))
        .await;
    assert!(
        matches!(wrong, Err(AppError::InvalidParameter(_))),
        "{wrong:?}"
    );
    // Only managers read an ACL.
    denied(&h, "can_manage");
    let other = w.get_permissions(&ext("eve"), t, &scope).await;
    assert!(matches!(other, Err(AppError::PermissionDenied(_))));
}

// covers("AC-PERM-10")
#[tokio::test]
async fn delegated_types_keep_their_acl_and_owner_and_tokens_use_the_workspace_id() {
    let h = harness();
    let ids = seed(&h).await;
    let admin = int("admin");
    let w = &h.services.workspace_objects;
    // Delegated types keep their own ACL and their owner.
    let job = &ids.job;
    let jobs = w
        .set_permissions(&admin, "jobs", job, &acl(&[("bob", "CAN_VIEW")]))
        .await
        .unwrap();
    let levels = direct(&jobs);
    assert!(
        levels.contains(&("bob".into(), "CAN_VIEW".into())),
        "{levels:?}"
    );
    assert!(levels.iter().any(|(_, l)| l == "IS_OWNER"), "{levels:?}");
    let owner = w
        .set_permissions(&admin, "jobs", job, &acl(&[("bob", "IS_OWNER")]))
        .await;
    assert!(matches!(owner, Err(AppError::InvalidParameter(_))));
    // The tokens object: object_id is the workspace id.
    let dev = Tenant::dev().workspace_id.to_string();
    let tokens = w.get_permissions(&admin, "tokens", &dev).await.unwrap();
    assert_eq!(tokens.object_id, dev);
    let levels = w
        .permission_levels(&admin, "compute-policies", &policy_of(&h))
        .await
        .unwrap();
    assert_eq!(
        levels.iter().map(|(l, _)| *l).collect::<Vec<_>>(),
        ["CAN_USE"]
    );
}

fn policy_of(h: &Harness) -> String {
    let mem = h.mem.lock().unwrap();
    mem.phase9.identity.policies[0].id.to_string()
}
