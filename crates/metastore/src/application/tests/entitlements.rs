//! The entitlement gate beyond the area mapping: AI objects for
//! CONSUMER_ACCESS (entitlements.rules[3]) and SQL warehouses for
//! SQL_ACCESS without WORKSPACE_ACCESS.

use uuid::Uuid;

use super::super::compute::CreateCompute;
use super::fakes::harness;
use super::{int, seed};
use crate::application::identity::Admission;
use crate::domain::compute::ComputeKind;
use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

const MEMBER: &[&str] = &["check workspace MEMBER"];

fn call<'a>(operation: &'a str, tag: &'a str) -> Admission<'a> {
    Admission {
        operation,
        tag,
        checks: MEMBER,
    }
}

fn in_workspace(name: &str, ws: &str) -> Principal {
    let tenant = Tenant {
        account_id: Tenant::dev().account_id,
        workspace_id: Uuid::parse_str(ws).unwrap(),
    };
    Principal::new(name, tenant, true)
}

#[tokio::test]
async fn consumer_access_alone_lists_and_queries_ai_objects_but_creates_none() {
    let h = harness();
    let ids = seed(&h).await;
    let id = &h.services.identity;
    let consumer = ["CONSUMER_ACCESS".to_string()];
    id.set_assignment(&int("admin"), &ids.workspace, "cora", &consumer)
        .await
        .unwrap();
    let cora = in_workspace("cora", &ids.workspace);
    for (op, tag) in [
        ("listServingEndpoints", "ai"),
        ("getServingEndpoint", "ai"),
        ("listVectorIndexes", "ai"),
        ("getVectorIndex", "ai"),
        ("createDataToken", "serving"),
    ] {
        id.admit(&cora, call(op, tag)).await.unwrap();
    }
    for op in [
        "createServingEndpoint",
        "createVectorIndex",
        "syncVectorIndex",
    ] {
        let r = id.admit(&cora, call(op, "ai")).await;
        assert!(
            matches!(r, Err(AppError::PermissionDenied(_))),
            "{op}: {r:?}"
        );
    }
}

fn compute(name: &str, kind: &str) -> CreateCompute {
    CreateCompute {
        name: name.into(),
        engine: "duckdb".into(),
        kind: kind.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn sql_access_alone_reaches_warehouses_but_no_job_pool() {
    let h = harness();
    let ids = seed(&h).await;
    let (id, s) = (&h.services.identity, &h.services.compute);
    let admin = in_workspace("admin", &ids.workspace);
    let pool = s.create(&admin, compute("pool-1", "job_pool")).await;
    let pool = pool.unwrap().compute.id.to_string();
    let wh = s.create(&admin, compute("wh-1", "sql_warehouse")).await;
    let wh = wh.unwrap().compute.id.to_string();
    let sql = ["SQL_ACCESS".to_string()];
    id.set_assignment(&int("admin"), &ids.workspace, "sam", &sql)
        .await
        .unwrap();
    let sam = in_workspace("sam", &ids.workspace);
    for op in ["listComputes", "getCompute"] {
        id.admit(&sam, call(op, "compute")).await.unwrap();
    }
    for (op, tag) in [("startCompute", "compute"), ("submitJob", "jobs")] {
        let r = id.admit(&sam, call(op, tag)).await;
        assert!(
            matches!(r, Err(AppError::PermissionDenied(_))),
            "{op}: {r:?}"
        );
    }

    let listed = s.list(&sam, None, None).await.unwrap();
    assert!(!listed.is_empty());
    assert!(
        listed
            .iter()
            .all(|v| v.compute.kind == ComputeKind::SqlWarehouse),
        "warehouses only"
    );
    let pools = s.list(&sam, None, Some("job_pool")).await.unwrap();
    assert!(pools.is_empty());
    s.get(&sam, &wh).await.unwrap();
    let r = s.get(&sam, &pool).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");

    // WORKSPACE_ACCESS (the default of the unassigned admin) sees both.
    let all = s.list(&admin, None, None).await.unwrap();
    assert!(all.iter().any(|v| v.compute.kind == ComputeKind::JobPool));
    s.get(&admin, &pool).await.unwrap();
}
