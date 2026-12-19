//! Console support over the fakes: getCurrentPrincipal,
//! getEffectivePermissions, getSchema, listAccountWorkspaces,
//! listAccountWorkspaceMembers, getDataPlanes.

use chrono::Utc;

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::domain::ConnectedAgent;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_catalog::domain::Privilege;
use lake_catalog::domain::effective::SourceKind;
use lake_kernel::application::{AppError, Missing};
use lake_kernel::domain::tuple::user;
use lake_kernel::domain::{AdminLevel, Tenant};

const TABLE: SecurableRef<'static> = SecurableRef {
    securable_type: "table",
    full_name: "c.s.t",
};

fn deny(h: &Harness, relations: &[&str]) {
    let mut denied = h.authz.denied.lock().unwrap();
    denied.extend(relations.iter().map(|r| r.to_string()));
}

async fn grant(h: &Harness, on: SecurableRef<'_>, principal: &str, privilege: &str) {
    let change = vec![RawChange {
        principal: principal.into(),
        add: vec![privilege.into()],
        remove: vec![],
    }];
    h.services
        .permissions
        .update(&int("admin"), on, change)
        .await
        .unwrap();
}

#[tokio::test]
async fn me_reads_roles_from_the_authorizer_and_groups_from_the_directory() {
    let h = harness();
    seed(&h).await;
    deny(&h, &["can_account_admin", "can_workspace_admin"]);
    h.authz.take();
    let me = h.services.account.me(&ext("bob")).await.unwrap();
    assert_eq!(me.name, "bob");
    assert_eq!(me.id, ext("bob").id());
    assert!(!me.account_admin);
    assert_eq!(me.workspace_id, Tenant::dev().workspace_id);
    let names: Vec<_> = me.workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["default", "w2"]);
    assert!(me.workspaces.iter().all(|w| w.level == AdminLevel::Member));
    assert_eq!(me.groups, ["eng"]);
    let asked = h.authz.explained.lock().unwrap().clone();
    assert!(asked.iter().all(|(subject, _)| *subject == user("bob")));
    assert!(
        h.authz.take().len() == 1,
        "only the workspace gate is a check"
    );
}

#[tokio::test]
async fn effective_permissions_name_their_sources() {
    let h = harness();
    seed(&h).await;
    grant(
        &h,
        SecurableRef {
            securable_type: "schema",
            full_name: "c.s",
        },
        "eng",
        "SELECT",
    )
    .await;
    grant(&h, TABLE, "bob", "ALL PRIVILEGES").await;
    deny(&h, &["can_manage"]);
    h.authz.take();
    let e = h
        .services
        .permissions
        .effective(&ext("bob"), TABLE, None)
        .await
        .unwrap();
    assert_eq!(e.principal, "bob");
    let held: Vec<_> = e.privileges.iter().map(|p| p.privilege).collect();
    assert_eq!(held, [Privilege::Select, Privilege::Modify]);
    let select: Vec<_> = e.privileges[0].sources.iter().map(|s| s.kind).collect();
    assert_eq!(select, [SourceKind::Direct, SourceKind::Inherited]);
    assert_eq!(e.privileges[0].sources[1].group.as_deref(), Some("eng"));
    assert_eq!(
        e.privileges[1].sources[0].granted,
        Some(Privilege::AllPrivileges)
    );
    // Asking about oneself needs no MANAGE: only the gate was checked.
    assert_eq!(h.authz.take().len(), 1);
}

#[tokio::test]
async fn only_the_authorizer_decides_what_is_effective() {
    let h = harness();
    seed(&h).await;
    grant(&h, TABLE, "bob", "SELECT").await;
    // SELECT is granted, but USE SCHEMA is missing: can_select says no.
    deny(&h, &["can_select"]);
    let e = h
        .services
        .permissions
        .effective(&int("admin"), TABLE, Some("bob"))
        .await
        .unwrap();
    assert!(
        e.privileges
            .iter()
            .all(|p| p.privilege != Privilege::Select)
    );
    // The fake says yes to can_modify; nothing explains it, and it is still
    // reported, because the authorizer is the judge.
    let modify = e
        .privileges
        .iter()
        .find(|p| p.privilege == Privilege::Modify);
    assert!(modify.is_some_and(|m| m.sources.is_empty()), "{e:?}");
}

#[tokio::test]
async fn asking_about_someone_else_needs_manage() {
    let h = harness();
    seed(&h).await;
    deny(&h, &["can_manage"]);
    let err = h
        .services
        .permissions
        .effective(&ext("eve"), TABLE, Some("bob"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
    let ok = h
        .services
        .permissions
        .effective(&ext("eve"), TABLE, Some("eve"))
        .await;
    assert!(ok.is_ok());
}

#[tokio::test]
async fn owners_and_metastore_admins_are_sources() {
    let h = harness();
    seed(&h).await;
    let catalog = SecurableRef {
        securable_type: "catalog",
        full_name: "c",
    };
    let e = h
        .services
        .permissions
        .effective(&int("admin"), catalog, None)
        .await
        .unwrap();
    let browse = e
        .privileges
        .iter()
        .find(|p| p.privilege == Privilege::Browse)
        .unwrap();
    let kinds: Vec<_> = browse.sources.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [SourceKind::Ownership, SourceKind::MetastoreAdmin]);
}

#[tokio::test]
async fn get_schema_is_checked_on_read_metadata() {
    let h = harness();
    seed(&h).await;
    let s = h
        .services
        .catalogs
        .get_schema(&ext("bob"), "c.s")
        .await
        .unwrap();
    assert_eq!((s.catalog_name.as_str(), s.name.as_str()), ("c", "s"));
    let missing = h.services.catalogs.get_schema(&ext("bob"), "c.nope").await;
    assert!(matches!(missing, Err(AppError::NotFound(..))));
    // browse_metadata: no usage on the schema or its catalog is asked.
    deny(&h, &["can_use_schema", "can_use_catalog"]);
    h.services
        .catalogs
        .get_schema(&ext("bob"), "c.s")
        .await
        .unwrap();
    // business-spec errors: a schema the caller may not even browse is
    // NOT_FOUND, like getCatalog, so the answer reveals nothing.
    deny(&h, &["can_read_metadata"]);
    let hidden = h.services.catalogs.get_schema(&ext("bob"), "c.s").await;
    assert!(matches!(hidden, Err(AppError::NotFound(..))), "{hidden:?}");
}

#[tokio::test]
async fn account_views_are_for_account_admins() {
    let h = harness();
    seed(&h).await;
    let all = h.services.account.workspaces(&int("admin")).await.unwrap();
    let w2 = all.iter().find(|w| w.workspace.name == "w2").unwrap();
    assert_eq!((w2.member_count, w2.admin_count), (1, 1));
    h.agents.0.lock().unwrap().push(ConnectedAgent {
        agent_id: "agent-a".into(),
        version: "1".into(),
        capabilities: vec!["sql".into()],
        connected_at: Utc::now(),
        last_heartbeat_at: None,
        free_slots: 2,
        running_jobs: 0,
    });
    let planes = h.services.account.data_planes(&int("admin")).await.unwrap();
    assert_eq!(planes.deployment_mode.as_str(), "saas");
    assert_eq!(planes.agents.len(), 1);
    deny(&h, &["can_account_admin"]);
    let e = h.services.account.workspaces(&ext("bob")).await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))));
    let e = h.services.account.data_planes(&ext("bob")).await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))));
}

#[tokio::test]
async fn account_admins_list_the_members_of_any_workspace() {
    let h = harness();
    let seeded = seed(&h).await;
    let account = &h.services.account;
    let admin = int("admin");
    let members = account.members(&admin, &seeded.workspace).await.unwrap();
    let rows: Vec<_> = members
        .iter()
        .map(|m| (m.principal.as_str(), m.roles.clone()))
        .collect();
    assert_eq!(rows, [("admin", vec![AdminLevel::WorkspaceAdmin])]);
    let missing = account.members(&admin, "not-a-uuid").await;
    assert!(
        matches!(missing, Err(AppError::NotFound(..))),
        "{missing:?}"
    );

    deny(&h, &["can_account_admin"]);
    let e = account.members(&ext("bob"), &seeded.workspace).await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))), "{e:?}");
}

// G1: the schema objects answer like tables - a volume, a function and a
// registered model, each privilege with its sources; one the caller may not
// see is the object's own NOT_FOUND; metastore-level objects are not served.
// covers("AC-PERM-11")
#[tokio::test]
async fn schema_objects_have_effective_permissions() {
    let h = harness();
    seed(&h).await;
    let volume = SecurableRef {
        securable_type: "volume",
        full_name: "c.s.v1",
    };
    let schema = SecurableRef {
        securable_type: "schema",
        full_name: "c.s",
    };
    grant(&h, volume, "bob", "READ VOLUME").await;
    grant(&h, schema, "eng", "EXECUTE").await;
    deny(
        &h,
        &[
            "can_manage",
            "can_write_volume",
            "can_apply_tag",
            "can_create_model_version",
        ],
    );
    let p = &h.services.permissions;
    let bob = ext("bob");
    let e = p.effective(&bob, volume, None).await.unwrap();
    let held: Vec<_> = e.privileges.iter().map(|p| p.privilege).collect();
    assert_eq!(held, [Privilege::ReadVolume]);
    assert_eq!(e.privileges[0].sources[0].kind, SourceKind::Direct);
    for (kind, name) in [("function", "c.s.f1"), ("registered_model", "c.s.m1")] {
        let on = SecurableRef {
            securable_type: kind,
            full_name: name,
        };
        let e = p.effective(&bob, on, None).await.unwrap();
        let held: Vec<_> = e.privileges.iter().map(|p| p.privilege).collect();
        assert_eq!(held, [Privilege::Execute], "{kind}");
        let source = &e.privileges[0].sources[0];
        assert_eq!(source.kind, SourceKind::Inherited);
        assert_eq!(
            (source.group.as_deref(), source.full_name.as_str()),
            (Some("eng"), "c.s")
        );
    }
    // Someone else's answer needs MANAGE on the object.
    let other = p.effective(&bob, volume, Some("eve")).await.unwrap_err();
    assert!(matches!(other, AppError::PermissionDenied(_)), "{other:?}");
    // eve holds no grant and may not browse it: the volume's NOT_FOUND.
    deny(&h, &["can_read_metadata"]);
    let hidden = p.effective(&ext("eve"), volume, None).await.unwrap_err();
    assert!(
        matches!(hidden, AppError::NotFound(Missing::Object("volume"), _)),
        "{hidden:?}"
    );
    let credential = SecurableRef {
        securable_type: "storage_credential",
        full_name: "sc1",
    };
    let unserved = p.effective(&int("admin"), credential, None).await;
    assert!(
        matches!(unserved, Err(AppError::InvalidParameter(_))),
        "{unserved:?}"
    );
}
