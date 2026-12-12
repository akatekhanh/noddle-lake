//! Foreign catalogs over the fakes (ADR-032): a connection in use refuses
//! deleteConnection, and database instances' catalogs follow their
//! instances (registered, owned by `system`, bound to the workspace, dropped
//! with the instance, not re-owned or rebound by anyone).

use std::collections::BTreeMap;

use super::fakes::{Harness, harness};
use super::phase9::new_object;
use super::{int, seed};
use crate::application::oltp::CreateInstance;
use lake_catalog::application::bindings::{UpdateBindings, UpdateCatalog};
use lake_catalog::application::catalogs::CreateCatalog;
use lake_catalog::domain::foreign::ForeignOrigin;
use lake_catalog::domain::{BindingType, Catalog, IsolationMode, SecurableKind};
use lake_kernel::application::AppError;
use lake_kernel::domain::{Tenant, TupleOp};

fn catalog(h: &Harness, name: &str) -> Option<Catalog> {
    let mem = h.mem.lock().unwrap();
    mem.catalogs.iter().find(|c| c.name == name).cloned()
}

fn instance_id(h: &Harness, name: &str) -> uuid::Uuid {
    let mem = h.mem.lock().unwrap();
    mem.instances.iter().find(|i| i.name == name).unwrap().id
}

// covers("AC-FED-01")
#[tokio::test]
async fn a_connection_with_foreign_catalogs_is_not_deleted_even_with_force() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    s.objects
        .create(&admin, new_object(SecurableKind::Connection, "pg"))
        .await
        .unwrap();
    for name in ["shop", "crm"] {
        let req = CreateCatalog {
            name: name.into(),
            connection_name: Some("pg".into()),
            options: BTreeMap::from([("database".into(), name.into())]),
            ..Default::default()
        };
        s.catalogs.create_catalog(&admin, req).await.unwrap();
    }
    for force in [false, true] {
        let r = s
            .objects
            .delete(&admin, SecurableKind::Connection, "pg", force)
            .await;
        assert!(
            matches!(&r, Err(AppError::FailedPrecondition(m)) if m.contains("crm, shop") && m.contains("connection pg")),
            "{r:?}"
        );
    }
    // A connection nothing reads through still goes.
    s.objects
        .create(&admin, new_object(SecurableKind::Connection, "idle"))
        .await
        .unwrap();
    s.objects
        .delete(&admin, SecurableKind::Connection, "idle", false)
        .await
        .unwrap();
}

// covers("AC-FED-01")
#[tokio::test]
async fn an_instance_gets_a_system_owned_catalog_bound_to_its_workspace() {
    let h = harness();
    seed(&h).await;
    let id = instance_id(&h, "db1");
    let c = catalog(&h, "oltp_db1").expect("db1's catalog");
    assert_eq!(c.audit.owner, "system");
    assert_eq!(c.isolation_mode, IsolationMode::Isolated);
    let source = c.foreign.clone().unwrap();
    assert_eq!(source.origin, ForeignOrigin::DatabaseInstance { id });
    assert_eq!(source.database, format!("db_{}", id.simple()));
    let mem = h.mem.lock().unwrap();
    let bindings: Vec<_> = mem
        .bindings
        .iter()
        .filter(|(cat, _)| *cat == c.id)
        .collect();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].1.workspace_id, Tenant::dev().workspace_id);
    assert_eq!(bindings[0].1.binding_type, BindingType::ReadOnly);
    let mut held: Vec<&str> = mem
        .grants
        .iter()
        .filter(|(k, on, g, _)| {
            *k == SecurableKind::Catalog && *on == c.id && g.principal == "admin"
        })
        .map(|(_, _, g, _)| g.privilege.as_str())
        .collect();
    held.sort();
    assert_eq!(held, ["MANAGE", "SELECT", "USE CATALOG", "USE SCHEMA"]);
    let on = format!("catalog:{}", c.id);
    let written = |relation: &str| {
        mem.outbox
            .iter()
            .any(|op| matches!(op, TupleOp::Write(t) if t.object == on && t.relation == relation))
    };
    for relation in [
        "owner", "parent", "isolated", "bound_ro", "g_select", "g_manage",
    ] {
        assert!(written(relation), "{relation}");
    }
}

#[tokio::test]
async fn an_instance_catalog_keeps_its_owner_and_bindings_and_goes_with_the_instance() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let transfer = UpdateCatalog {
        owner: Some("bob".into()),
        ..Default::default()
    };
    let r = s
        .bindings
        .update_catalog(&admin, "oltp_db1", transfer)
        .await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    let open = UpdateCatalog {
        isolation_mode: Some("OPEN".into()),
        ..Default::default()
    };
    let r = s.bindings.update_catalog(&admin, "oltp_db1", open).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    let rebind = UpdateBindings {
        remove: vec![Tenant::dev().workspace_id.to_string()],
        ..Default::default()
    };
    let r = s
        .bindings
        .update(&admin, "catalog", "oltp_db1", rebind)
        .await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    let comment = UpdateCatalog {
        comment: Some("orders app".into()),
        ..Default::default()
    };
    s.bindings
        .update_catalog(&admin, "oltp_db1", comment)
        .await
        .unwrap();

    let c = catalog(&h, "oltp_db2").expect("db2's catalog");
    s.oltp.delete_instance(&admin, "db2").await.unwrap();
    assert!(catalog(&h, "oltp_db2").is_none());
    let mem = h.mem.lock().unwrap();
    assert!(!mem.bindings.iter().any(|(cat, _)| *cat == c.id));
    assert!(!mem.grants.iter().any(|(_, on, _, _)| *on == c.id));
    let on = format!("catalog:{}", c.id);
    let deleted = |relation: &str| {
        mem.outbox
            .iter()
            .any(|op| matches!(op, TupleOp::Delete(t) if t.object == on && t.relation == relation))
    };
    for relation in [
        "owner", "parent", "isolated", "bound_ro", "g_select", "g_manage",
    ] {
        assert!(deleted(relation), "{relation}");
    }
}

#[tokio::test]
async fn a_taken_name_gets_the_instance_id_and_the_backfill_is_idempotent() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let taken = CreateCatalog {
        name: "oltp_db3".into(),
        ..Default::default()
    };
    s.catalogs.create_catalog(&admin, taken).await.unwrap();
    let req = CreateInstance { name: "db3".into() };
    let db3 = s.oltp.create_instance(&admin, req).await.unwrap();
    let name = format!("oltp_db3_{}", &db3.id.simple().to_string()[..8]);
    let c = catalog(&h, &name).expect("suffixed catalog");
    assert_eq!(c.foreign.unwrap().instance_id(), Some(db3.id));
    assert_eq!(s.oltp.ensure_catalogs(Tenant::dev()).await.unwrap(), 0);
    // An instance from before its catalog existed gets one.
    h.mem
        .lock()
        .unwrap()
        .catalogs
        .retain(|c| c.foreign.as_ref().and_then(|f| f.instance_id()) != Some(db3.id));
    assert_eq!(s.oltp.ensure_catalogs(Tenant::dev()).await.unwrap(), 1);
    assert!(catalog(&h, "oltp_db3").is_some_and(|c| c.foreign.is_none()));
    assert!(catalog(&h, &name).is_some());
}
