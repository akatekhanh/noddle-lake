//! deleteCatalog over the fakes, and the managed storage layout of new
//! catalogs (ADR-038 default, DB6).

use std::collections::BTreeMap;

use super::fakes::{Harness, harness};
use super::phase9::new_object;
use super::{create_table, int, seed};
use lake_catalog::application::catalogs::{CreateCatalog, CreateSchema};
use lake_catalog::application::iceberg::NamespacePath;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_catalog::domain::{Catalog, SecurableKind};
use lake_kernel::application::AppError;
use lake_kernel::domain::{Tenant, TupleOp};

fn catalog(h: &Harness, name: &str) -> Option<Catalog> {
    let mem = h.mem.lock().unwrap();
    mem.catalogs.iter().find(|c| c.name == name).cloned()
}

/// Catalog `name` with schema s, table t (SELECT granted to bob), a managed
/// volume and a function, created by admin.
pub(super) async fn seed_spare_catalog(h: &Harness, name: &str) {
    let (admin, s) = (int("admin"), &h.services);
    let req = CreateCatalog {
        name: name.into(),
        ..Default::default()
    };
    s.catalogs.create_catalog(&admin, req).await.unwrap();
    let req = CreateSchema {
        catalog_name: name.into(),
        name: "s".into(),
        ..Default::default()
    };
    s.catalogs.create_schema(&admin, req).await.unwrap();
    let ns = NamespacePath {
        catalog: name.into(),
        namespace: "s".into(),
    };
    s.iceberg
        .create_table(&admin, &ns, create_table("t"), false)
        .await
        .unwrap();
    let full = format!("{name}.s.t");
    let table = SecurableRef {
        securable_type: "table",
        full_name: &full,
    };
    let grant = vec![RawChange {
        principal: "bob".into(),
        add: vec!["SELECT".into()],
        remove: vec![],
    }];
    s.permissions.update(&admin, table, grant).await.unwrap();
    for kind in [SecurableKind::Volume, SecurableKind::Function] {
        let mut o = new_object(kind, "o1");
        o.catalog_name = Some(name.into());
        s.objects.create(&admin, o).await.unwrap();
    }
}

/// The recording driver of deleteCatalog (P-AUTHZ-02): a spare catalog,
/// dropped with force so every teardown path runs.
pub(super) async fn drive_catalog_drop(
    h: &Harness,
    op: &str,
    p: &lake_kernel::domain::Principal,
) -> Option<Result<(), AppError>> {
    if op != "deleteCatalog" {
        return None;
    }
    seed_spare_catalog(h, "c_drop").await;
    h.authz.take();
    let r = h.services.catalogs.delete_catalog(p, "c_drop", true).await;
    Some(r.map(drop))
}

#[tokio::test]
async fn a_new_catalog_and_its_children_live_under_the_account() {
    let h = harness();
    seed(&h).await;
    seed_spare_catalog(&h, "fresh").await;
    let c = catalog(&h, "fresh").unwrap();
    let account = Tenant::dev().account_id;
    let root = format!("s3://lake/accounts/{account}/catalogs/{}/", c.id);
    assert_eq!(c.storage_root, root);
    let mem = h.mem.lock().unwrap();
    let t = mem.tables.iter().find(|t| t.catalog_id == c.id).unwrap();
    assert_eq!(
        t.storage_location,
        format!("{root}{}/{}", t.schema_id, t.id)
    );
    let volume = (mem.phase9.objects.iter())
        .find(|o| o.kind() == SecurableKind::Volume && o.parent.catalog_id == Some(c.id))
        .unwrap();
    assert!(
        format!("{:?}", volume.spec).contains(&format!("{root}{}/volumes/", t.schema_id)),
        "{:?}",
        volume.spec
    );
}

#[tokio::test]
async fn a_catalog_from_before_the_layout_change_keeps_its_root() {
    let h = harness();
    seed(&h).await;
    let legacy = {
        let mut mem = h.mem.lock().unwrap();
        let c = mem.catalogs.iter_mut().find(|c| c.name == "c").unwrap();
        c.storage_root = format!("s3://lake/metastore/{}/", c.id);
        c.clone()
    };
    h.services
        .iceberg
        .create_table(&int("admin"), &super::ns(), create_table("t9"), false)
        .await
        .unwrap();
    let mem = h.mem.lock().unwrap();
    let t = mem.tables.iter().find(|t| t.name == "t9").unwrap();
    assert_eq!(
        t.storage_location,
        format!("s3://lake/metastore/{}/{}/{}", legacy.id, t.schema_id, t.id)
    );
}

#[tokio::test]
async fn a_catalog_with_schemas_needs_force() {
    let h = harness();
    seed(&h).await;
    seed_spare_catalog(&h, "full").await;
    let r = h
        .services
        .catalogs
        .delete_catalog(&int("admin"), "full", false)
        .await;
    assert!(
        matches!(&r, Err(AppError::FailedPrecondition(m)) if m.contains("force=true")),
        "{r:?}"
    );
    assert!(catalog(&h, "full").is_some());
}

/// Ids of the catalog and everything in it; clears the outbox.
fn held_ids(h: &Harness, c: &Catalog) -> Vec<uuid::Uuid> {
    let mut mem = h.mem.lock().unwrap();
    mem.outbox.clear();
    let schemas = mem.schemas.iter().filter(|s| s.catalog_id == c.id);
    let tables = mem.tables.iter().filter(|t| t.catalog_id == c.id);
    let objects = (mem.phase9.objects.iter()).filter(|o| o.parent.catalog_id == Some(c.id));
    let mut ids: Vec<_> = schemas.map(|s| s.id).collect();
    ids.extend(tables.map(|t| t.id));
    ids.extend(objects.map(|o| o.id));
    ids.push(c.id);
    ids
}

/// The tuple deletes in the outbox, as `subject relation object`.
fn deletes(h: &Harness) -> Vec<String> {
    let mem = h.mem.lock().unwrap();
    (mem.outbox.iter())
        .filter_map(|op| match op {
            TupleOp::Delete(t) => Some(format!("{} {} {}", t.subject, t.relation, t.object)),
            TupleOp::Write(_) => None,
        })
        .collect()
}

#[tokio::test]
async fn force_drops_the_tree_its_grants_and_tuples_and_records_the_storage() {
    let h = harness();
    seed(&h).await;
    seed_spare_catalog(&h, "full").await;
    let c = catalog(&h, "full").unwrap();
    let held = held_ids(&h, &c);
    let granted = |h: &Harness| {
        let mem = h.mem.lock().unwrap();
        mem.grants.iter().any(|(_, id, _, _)| held.contains(id))
    };
    assert!(granted(&h), "the seeded SELECT grant");
    let orphans = h
        .services
        .catalogs
        .delete_catalog(&int("admin"), "full", true)
        .await
        .unwrap();
    assert!(!granted(&h), "grants go");
    {
        let mem = h.mem.lock().unwrap();
        assert!(mem.catalogs.iter().all(|x| x.id != c.id));
        assert!(mem.schemas.iter().all(|s| s.catalog_id != c.id));
        assert!(mem.tables.iter().all(|t| t.catalog_id != c.id));
        let mut objects = mem.phase9.objects.iter();
        assert!(objects.all(|o| o.parent.catalog_id != Some(c.id)));
        assert_eq!(mem.orphans, orphans);
    }
    let deletes = deletes(&h);
    let catalog_object = format!("catalog:{}", c.id);
    for needle in [
        format!("metastore:{} parent {catalog_object}", c.metastore_id),
        "owner ".to_string() + &catalog_object,
        " g_select table:".to_string(),
        " parent table:".to_string(),
        " parent schema:".to_string(),
        " parent volume:".to_string(),
        " parent function:".to_string(),
    ] {
        assert!(
            deletes.iter().any(|d| d.contains(&needle)),
            "no delete containing {needle:?} in {deletes:?}"
        );
    }
    // Everything managed sits under the catalog root: one orphan.
    assert_eq!(orphans.len(), 1, "{orphans:?}");
    assert_eq!(orphans[0].securable, SecurableKind::Catalog);
    assert_eq!(orphans[0].location, c.storage_root);
    assert_eq!(orphans[0].reason, "deleteCatalog");
}

#[tokio::test]
async fn the_system_and_instance_catalogs_are_refused() {
    let h = harness();
    seed(&h).await;
    h.services
        .system
        .ensure_catalog(Tenant::dev())
        .await
        .unwrap();
    // The system catalog is read-only (business-spec system_catalog);
    // an instance's catalog goes with its instance.
    for name in ["system", "oltp_db1"] {
        assert!(catalog(&h, name).is_some(), "{name} is seeded");
        let r = h
            .services
            .catalogs
            .delete_catalog(&int("admin"), name, true)
            .await;
        let refused = if name == "system" {
            matches!(&r, Err(AppError::PermissionDenied(_)))
        } else {
            matches!(&r, Err(AppError::FailedPrecondition(_)))
        };
        assert!(refused, "{name}: {r:?}");
        assert!(catalog(&h, name).is_some());
    }
}

#[tokio::test]
async fn a_foreign_catalog_drops_without_force_and_leaves_no_storage() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    s.objects
        .create(&admin, new_object(SecurableKind::Connection, "pg"))
        .await
        .unwrap();
    let req = CreateCatalog {
        name: "shop".into(),
        connection_name: Some("pg".into()),
        options: BTreeMap::from([("database".into(), "shop".into())]),
        ..Default::default()
    };
    s.catalogs.create_catalog(&admin, req).await.unwrap();
    // A cached remote schema does not make it "not empty".
    let req = CreateSchema {
        catalog_name: "shop".into(),
        name: "public".into(),
        ..Default::default()
    };
    let c = catalog(&h, "shop").unwrap();
    {
        let mut mem = h.mem.lock().unwrap();
        let mut sch = mem.schemas.iter().find(|x| x.name == "s").unwrap().clone();
        sch.id = uuid::Uuid::new_v4();
        sch.catalog_id = c.id;
        sch.catalog_name = c.name.clone();
        sch.name = req.name.clone();
        mem.schemas.push(sch);
    }
    let orphans = s
        .catalogs
        .delete_catalog(&admin, "shop", false)
        .await
        .unwrap();
    assert!(orphans.is_empty(), "{orphans:?}");
    assert!(catalog(&h, "shop").is_none());
    let schemas_left = {
        let mem = h.mem.lock().unwrap();
        mem.schemas.iter().any(|x| x.catalog_id == c.id)
    };
    assert!(!schemas_left);
    // The connection is free again.
    s.objects
        .delete(&admin, SecurableKind::Connection, "pg", false)
        .await
        .unwrap();
}
