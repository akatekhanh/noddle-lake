//! Service tests over in-memory fakes. `recording` is the handler half of the
//! P-AUTHZ-02 guard: driving every operation through its service with a
//! recording Authorizer must produce exactly the operation's declared checks.

mod account_admins;
mod ai;
mod ai_channel;
mod ai_follow;
mod ai_functions;
mod behaviour;
mod billing;
mod browse_only;
mod browse_only_metastore;
mod catalog_drop;
mod catalog_list;
mod compute;
mod console;
mod daily;
mod dashboards;
mod deployment_names;
mod entitlements;
mod evaluations;
mod fakes;
mod feature_serving;
mod foreign;
mod freshness;
mod job_ai;
mod job_history;
mod job_list;
mod metric_views;
mod oltp;
mod oltp_cleanup;
mod phase2;
mod phase9;
mod phase9_ac;
mod platform_ops;
mod policies;
mod purge;
mod purge_planes;
mod qa_spaces;
mod quality;
mod recording;
mod review_jobs;
mod review_names;
mod scheduler;
mod search;
mod secrets;
mod sign_in;
mod system;
mod tenancy;
mod workflows;

use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use serde_json::json;
use uuid::Uuid;

use super::bootstrap::Admins;
use super::jobs::SubmitJob;
use super::serving::CreateMart;
use fakes::Harness;
use lake_catalog::application::catalogs::{CreateCatalog, CreateSchema};
use lake_catalog::application::iceberg::{CreateTable, NamespacePath, TableChange, TablePath};
use lake_kernel::domain::{Principal, Tenant};

/// The managed data plane, where the fakes' workspaces run.
fn managed() -> Uuid {
    crate::domain::data_plane::managed_plane_id()
}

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
    pub oltp: SeededOltp,
    pub compute: compute::SeededCompute,
    pub workflows: workflows::SeededWorkflows,
}

/// Instance db1 with a triggered synced table and a feed each to use, plus
/// spares to delete (instance db2, one synced table, one feed).
pub struct SeededOltp {
    pub synced: String,
    pub spare_synced: String,
    pub feed: String,
    pub spare_feed: String,
}

async fn seed_oltp(h: &Harness) -> SeededOltp {
    use super::oltp::{CreateChangeFeed, CreateInstance, CreateSyncedTable};
    let admin = int("admin");
    let s = &h.services.oltp;
    for name in ["db1", "db2"] {
        let req = CreateInstance { name: name.into() };
        s.create_instance(&admin, req).await.unwrap();
    }
    let mut synced = Vec::new();
    for target in ["public.s1", "public.s2"] {
        let req = CreateSyncedTable {
            instance: "db1".into(),
            source_table: "c.s.t3".into(),
            target_table: target.into(),
            mode: Some("TRIGGERED".into()),
        };
        synced.push(s.create_synced(&admin, req).await.unwrap().id.to_string());
    }
    let mut feeds = Vec::new();
    for (source, target) in [("f1", "c.s.t"), ("f2", "c.s.t2")] {
        let req = CreateChangeFeed {
            instance: "db1".into(),
            source_table: source.into(),
            target_table: target.into(),
        };
        feeds.push(s.create_feed(&admin, req).await.unwrap().id.to_string());
    }
    SeededOltp {
        synced: synced[0].clone(),
        spare_synced: synced[1].clone(),
        feed: feeds[0].clone(),
        spare_feed: feeds[1].clone(),
    }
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
    h.services.jobs.submit(&admin, job).await.unwrap().job.id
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
        .create(&admin, "w2", None)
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
    let oltp = seed_oltp(h).await;
    let compute = compute::seed_compute(h).await;
    let workflows = workflows::seed_workflows(h).await;
    ai::seed_ai(h).await;
    let seeded = Seeded {
        job,
        workspace,
        group,
        spare_group,
        mart,
        oltp,
        compute,
        workflows,
    };
    phase9::seed_phase9(h).await;
    seeded
}
