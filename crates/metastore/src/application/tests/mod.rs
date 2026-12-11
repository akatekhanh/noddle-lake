//! Service tests over in-memory fakes. `recording` is the handler half of the
//! P-AUTHZ-02 guard: driving every operation through its service with a
//! recording Authorizer must produce exactly the operation's declared checks.

mod behaviour;
mod fakes;
mod phase2;
mod recording;
mod scheduler;

use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use serde_json::json;
use uuid::Uuid;

use super::bootstrap::Admins;
use super::catalogs::{CreateCatalog, CreateSchema};
use super::iceberg::{CreateTable, NamespacePath, TableChange, TablePath};
use super::jobs::SubmitJob;
use super::serving::CreateMart;
use crate::domain::{Principal, Tenant};
use fakes::Harness;

fn ext(name: &str) -> Principal {
    Principal::new(name, Tenant::dev(), true)
}

fn int(name: &str) -> Principal {
    Principal::new(name, Tenant::dev(), false)
}

fn iceberg_schema() -> IcebergSchema {
    IcebergSchema::builder()
        .with_fields(vec![
            NestedField::required(1, "id", Type::Primitive(PrimitiveType::Long)).into(),
        ])
        .build()
        .unwrap()
}

fn create_table(name: &str) -> CreateTable {
    CreateTable {
        name: name.into(),
        location: None,
        schema: iceberg_schema(),
        partition_spec: None,
        write_order: None,
        stage_create: false,
        properties: Default::default(),
    }
}

fn change(table: &str) -> TableChange {
    TableChange {
        namespace: "s".into(),
        table: table.into(),
        requirements: vec![],
        updates: vec![],
    }
}

fn ns() -> NamespacePath {
    NamespacePath {
        catalog: "c".into(),
        namespace: "s".into(),
    }
}

fn path(table: &str) -> TablePath {
    TablePath {
        catalog: "c".into(),
        namespace: "s".into(),
        table: table.into(),
    }
}

/// Ids of what `seed` created.
pub struct Seeded {
    pub job: String,
    pub workspace: String,
    pub group: String,
    pub spare_group: String,
    pub mart: String,
}

/// Metastore, catalog c, schema s, tables t, t2 and t3 (t3 has a snapshot), one job.
async fn seed_lake(h: &Harness) -> Uuid {
    let admin = int("admin");
    let admins = Admins {
        account: vec!["admin".into()],
        metastore: vec!["admin".into()],
    };
    h.services
        .bootstrap
        .ensure_metastore(Tenant::dev(), "dev", &admins)
        .await
        .unwrap();
    let cat = CreateCatalog {
        name: "c".into(),
        ..Default::default()
    };
    h.services
        .catalogs
        .create_catalog(&admin, cat)
        .await
        .unwrap();
    let sch = CreateSchema {
        catalog_name: "c".into(),
        name: "s".into(),
        ..Default::default()
    };
    h.services
        .catalogs
        .create_schema(&admin, sch)
        .await
        .unwrap();
    for t in ["t", "t2", "t3"] {
        h.services
            .iceberg
            .create_table(&admin, &ns(), create_table(t), false)
            .await
            .unwrap();
    }
    set_snapshot(h, "t3", 42);
    let job = SubmitJob {
        kind: "transform".into(),
        max_attempts: None,
        payload: json!({}),
    };
    h.services.jobs.submit(&admin, job).await.unwrap().id
}

/// Pretend the table's current snapshot is `id` (no Iceberg commit needed).
fn set_snapshot(h: &Harness, table: &str, id: i64) {
    let mut mem = h.mem.lock().unwrap();
    let t = mem.tables.iter_mut().find(|t| t.name == table).unwrap();
    if let Some(m) = t.metadata.as_mut() {
        m["current-snapshot-id"] = json!(id);
    }
}

/// The lake plus a workspace, two groups and a mart.
async fn seed(h: &Harness) -> Seeded {
    let job = seed_lake(h).await.to_string();
    let admin = int("admin");
    let s = &h.services;
    let workspace = s
        .workspaces
        .create(&admin, "w2")
        .await
        .unwrap()
        .id
        .to_string();
    let group = s
        .groups
        .create(&admin, "eng", vec!["bob".into()])
        .await
        .unwrap()
        .id
        .to_string();
    let spare_group = s
        .groups
        .create(&admin, "tmp", vec![])
        .await
        .unwrap()
        .id
        .to_string();
    let mart = CreateMart {
        name: "m1".into(),
        source_table: "c.s.t3".into(),
    };
    let mart = s
        .serving
        .create_mart(&admin, mart)
        .await
        .unwrap()
        .id
        .to_string();
    Seeded {
        job,
        workspace,
        group,
        spare_group,
        mart,
    }
}
