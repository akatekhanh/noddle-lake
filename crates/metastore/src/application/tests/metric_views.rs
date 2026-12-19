//! Metric views (business-spec metric_views, phase 15): the catalog
//! operations over the in-memory fakes, and their recording driver.

use lake_catalog::application::metric_views::{CreateMetricView, UpdateMetricView};
use lake_catalog::domain::Privilege;
use lake_catalog::domain::metric_view::METRIC_VIEW_TYPE;
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;

use super::fakes::{Harness, harness};
use super::{int, path, seed, seed_lake};

const DEFINITION: &str = r"
version: 0.1
source: c.s.t
joins:
  - name: other
    source: c.s.t3
    on: source.id = other.id
dimensions:
  - name: bucket
    expr: source.id % 10
    comment: Ten buckets
measures:
  - name: rows
    expr: COUNT(*)
  - name: total
    expr: SUM(other.id)
    format: number
";

fn request(name: &str, definition: &str) -> CreateMetricView {
    CreateMetricView {
        catalog_name: "c".into(),
        schema_name: "s".into(),
        name: name.into(),
        definition: definition.into(),
        comment: Some("Buckets of t".into()),
    }
}

fn table_id(h: &Harness, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    mem.tables
        .iter()
        .find(|t| t.name == name)
        .unwrap()
        .id
        .to_string()
}

fn deny(h: &Harness, privilege: Privilege, table: &str) {
    let relation = privilege.check_relation().unwrap();
    let on = (relation, format!("table:{}", table_id(h, table)));
    h.authz.denied_on.lock().unwrap().push(on);
}

/// Metric view `mv` over t and t3, created by admin; the recording forgets
/// the checks its creation made.
async fn ensure_view(h: &Harness) {
    let exists = h.mem.lock().unwrap().tables.iter().any(|t| t.name == "mv");
    if !exists {
        let s = &h.services.metric_views;
        s.create(&int("admin"), request("mv", DEFINITION))
            .await
            .unwrap();
        h.authz.take();
    }
}

/// The phase-9 recording driver, then the metric view one.
pub(super) async fn drive_phase9_and_later(
    h: &Harness,
    op: &str,
    p: &Principal,
    ids: &super::Seeded,
) -> Option<Result<(), AppError>> {
    match super::phase9::drive_phase9(h, op, p, ids).await {
        Some(r) => Some(r),
        None => drive_metric_views(h, op, p).await,
    }
}

/// The recording driver of the metric view operations.
pub(super) async fn drive_metric_views(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    let s = &h.services.metric_views;
    if matches!(
        op,
        "getMetricView" | "listMetricViews" | "updateMetricView" | "deleteMetricView"
    ) {
        ensure_view(h).await;
    }
    Some(match op {
        "validateMetricView" => s.validate(p, DEFINITION).await.map(drop),
        "createMetricView" => s.create(p, request("mv9", DEFINITION)).await.map(drop),
        "getMetricView" => s.get(p, "c.s.mv").await.map(drop),
        "listMetricViews" => s.list(p, "c", "s").await.map(drop),
        "updateMetricView" => {
            let req = UpdateMetricView {
                definition: Some(DEFINITION.into()),
                comment: None,
            };
            s.update(p, "c.s.mv", req).await.map(drop)
        }
        "deleteMetricView" => s.delete(p, "c.s.mv").await,
        _ => return None,
    })
}

// covers("AC-AI15-01")
#[tokio::test]
async fn creating_needs_create_table_and_select_on_every_source_and_owns_the_view() {
    let h = harness();
    seed_lake(&h).await;
    let s = &h.services.metric_views;
    let bob = int("bob");

    deny(&h, Privilege::Select, "t3");
    let refused = s.create(&bob, request("mv", DEFINITION)).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    assert!(!h.mem.lock().unwrap().tables.iter().any(|t| t.name == "mv"));
    h.authz.denied_on.lock().unwrap().clear();

    let v = s.create(&bob, request("mv", DEFINITION)).await.unwrap();
    assert_eq!(v.table.table_type, METRIC_VIEW_TYPE);
    assert_eq!(v.table.audit.owner, "bob");
    assert_eq!(v.definition.sources, ["c.s.t", "c.s.t3"]);
    let owner = format!("table:{}", v.table.id);
    let mem = h.mem.lock().unwrap();
    assert!(
        mem.outbox
            .iter()
            .any(|op| format!("{op:?}").contains(&owner) && format!("{op:?}").contains("owner")),
        "no owner tuple: {:?}",
        mem.outbox
    );
    assert_eq!(mem.metric_views.len(), 1);
}

// covers("AC-AI15-01")
#[tokio::test]
async fn an_invalid_definition_or_a_metric_view_source_is_refused() {
    let h = harness();
    seed_lake(&h).await;
    let s = &h.services.metric_views;
    let admin = int("admin");
    let bad = DEFINITION.replace("COUNT(*)", "id + 1");
    let e = s.create(&admin, request("mv", &bad)).await.unwrap_err();
    assert!(
        e.to_string()
            .starts_with("INVALID_PARAMETER_VALUE: measures[0].expr:"),
        "{e}"
    );
    s.create(&admin, request("mv", DEFINITION)).await.unwrap();
    let stacked = DEFINITION.replace("source: c.s.t\n", "source: c.s.mv\n");
    let e = s
        .create(&admin, request("mv2", &stacked))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("never the source"), "{e}");
    let dup = s.create(&admin, request("t", DEFINITION)).await;
    assert!(matches!(dup, Err(AppError::AlreadyExists(_))), "{dup:?}");
    let missing = DEFINITION.replace("c.s.t3", "c.s.nope");
    let e = s
        .create(&admin, request("mv3", &missing))
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::NotFound(..)), "{e:?}");
}

// covers("AC-AI15-04")
#[tokio::test]
async fn update_needs_manage_and_select_on_the_new_sources_delete_needs_manage() {
    let h = harness();
    seed_lake(&h).await;
    let s = &h.services.metric_views;
    let admin = int("admin");
    s.create(&admin, request("mv", DEFINITION)).await.unwrap();
    let to_t2 = DEFINITION.replace("c.s.t3", "c.s.t2");
    let change = |def: Option<&str>, comment: Option<&str>| UpdateMetricView {
        definition: def.map(str::to_string),
        comment: comment.map(str::to_string),
    };

    deny(&h, Privilege::Manage, "mv");
    let e = s.update(&admin, "c.s.mv", change(Some(&to_t2), None)).await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))), "{e:?}");
    let e = s.delete(&admin, "c.s.mv").await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))), "{e:?}");
    h.authz.denied_on.lock().unwrap().clear();

    deny(&h, Privilege::Select, "t2");
    let e = s.update(&admin, "c.s.mv", change(Some(&to_t2), None)).await;
    assert!(matches!(e, Err(AppError::PermissionDenied(_))), "{e:?}");
    h.authz.denied_on.lock().unwrap().clear();

    let v = s
        .update(&admin, "c.s.mv", change(Some(&to_t2), Some("")))
        .await
        .unwrap();
    assert_eq!(v.definition.sources, ["c.s.t", "c.s.t2"]);
    assert_eq!(v.table.comment, None);
    let got = s.get(&admin, "c.s.mv").await.unwrap();
    assert_eq!(got.item.definition.yaml, to_t2);
    let e = s.update(&admin, "c.s.mv", change(None, None)).await;
    assert!(matches!(e, Err(AppError::InvalidParameter(_))), "{e:?}");

    s.delete(&admin, "c.s.mv").await.unwrap();
    let mem = h.mem.lock().unwrap();
    assert!(!mem.tables.iter().any(|t| t.name == "mv"));
    assert!(mem.metric_views.is_empty());
}

// covers("AC-AI15-03")
#[tokio::test]
async fn listings_reads_and_the_engine_paths_treat_it_as_a_view() {
    let h = harness();
    seed_lake(&h).await;
    let s = &h.services.metric_views;
    let admin = int("admin");
    s.create(&admin, request("mv", DEFINITION)).await.unwrap();

    let list = s.list(&admin, "c", "s").await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].item.table.name, "mv");
    let e = s.get(&admin, "c.s.t").await.unwrap_err();
    assert!(matches!(e, AppError::NotFound(..)), "{e:?}");

    // The engine never reads it: Iceberg REST refuses to load it.
    let load = h
        .services
        .iceberg
        .load_table(&admin, &path("mv"), true)
        .await;
    assert!(
        matches!(load, Err(AppError::InvalidParameter(_))),
        "{load:?}"
    );

    let names = [
        "c.s.mv".to_string(),
        "c.s.t".to_string(),
        "x.y.z".to_string(),
    ];
    let found = s.for_statement(admin.tenant, &names).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].full_name, "c.s.mv");
    assert_eq!(found[0].definition.spec.measures.len(), 2);

    let v = s
        .validate(&admin, "version: 2\nsource: c.s.t")
        .await
        .unwrap();
    assert!(v.validated.is_none());
    assert!(v.problems.iter().any(|p| p.path == "version"));
}

// covers("AC-AI15-02")
#[tokio::test]
async fn reading_it_needs_read_metadata_and_it_is_granted_as_a_table() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.metric_views;
    s.create(&int("admin"), request("mv", DEFINITION))
        .await
        .unwrap();
    deny(&h, Privilege::ReadMetadata, "mv");
    let hidden = s.get(&int("eve"), "c.s.mv").await;
    assert!(matches!(hidden, Err(AppError::NotFound(..))), "{hidden:?}");
}
