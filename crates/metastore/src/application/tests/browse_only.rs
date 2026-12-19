//! browse_only (architecture.yaml#web_app.access_cues, lake_catalog
//! application::browse) and the NOT_FOUND rule (business-spec errors) over
//! the fakes. The fake authorizer answers relations, not the model, so each
//! persona is the set of can_* relations authz/model.fga denies it, denied
//! here by relation (or on one object).

use std::collections::HashSet;

use super::fakes::{Call, Harness, harness};
use super::{ext, int, seed};
use lake_catalog::application::credentials::TableOperation;
use lake_catalog::domain::SecurableKind;
use lake_kernel::application::{AppError, Missing, PageRequest};
use lake_kernel::domain::Principal;
use lake_kernel::domain::tuple::user;

/// Schema-level object types and their seeded names in c.s.
const IN_SCHEMA: [(SecurableKind, &str); 3] = [
    (SecurableKind::Volume, "c.s.v1"),
    (SecurableKind::Function, "c.s.f1"),
    (SecurableKind::RegisteredModel, "c.s.m1"),
];

/// Metastore-level object types and one seeded name each.
const IN_METASTORE: [(SecurableKind, &str); 4] = [
    (SecurableKind::StorageCredential, "sc1"),
    (SecurableKind::ExternalLocation, "loc1"),
    (SecurableKind::Connection, "conn1"),
    (SecurableKind::ServiceCredential, "svc1"),
];

/// Every usage or data relation the model can deny (browse::beyond_metadata).
const USAGE: [&str; 15] = [
    "can_use_catalog",
    "can_use_schema",
    "can_select",
    "can_manage",
    "can_read_volume",
    "can_execute",
    "can_read_files",
    "can_write_files",
    "can_create_external_table",
    "can_create_external_location",
    "can_create_external_volume",
    "can_create_managed_storage",
    "can_use_connection",
    "can_create_foreign_catalog",
    "can_access",
];

fn deny(h: &Harness, relations: &[&str]) {
    let mut denied = h.authz.denied.lock().unwrap();
    denied.extend(relations.iter().map(|r| r.to_string()));
}

fn deny_on(h: &Harness, relation: &str, object: String) {
    let on = (relation.to_string(), object);
    h.authz.denied_on.lock().unwrap().push(on);
}

fn id_of(h: &Harness, kind: &str, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    let id = match kind {
        "catalog" => mem.catalogs.iter().find(|c| c.name == name).map(|c| c.id),
        "schema" => (mem.schemas.iter())
            .find(|s| s.catalog_name == "c" && s.name == name)
            .map(|s| s.id),
        _ => (mem.tables.iter())
            .find(|t| {
                (t.catalog_name.as_str(), t.schema_name.as_str()) == ("c", "s") && t.name == name
            })
            .map(|t| t.id),
    };
    format!("{kind}:{}", id.unwrap())
}

/// What `p` sees and how, by name: catalog c, schema c.s, the tables of c.s.
#[derive(Debug, PartialEq, Eq)]
struct Lake {
    catalog: (bool, bool),
    schema: (bool, bool),
    tables: Vec<(String, bool)>,
    table_t: bool,
}

async fn lake(h: &Harness, p: &Principal) -> Lake {
    let c = &h.services.catalogs;
    let pg = PageRequest::default;
    let (cats, _) = c.list_catalogs_browsed(p, pg()).await.unwrap();
    let listed_c = cats.iter().find(|b| b.item.name == "c").unwrap();
    let got_c = c.get_catalog_browsed(p, "c").await.unwrap();
    let (schemas, _) = c.list_schemas_browsed(p, "c", pg()).await.unwrap();
    let listed_s = schemas.iter().find(|b| b.item.name == "s").unwrap();
    let got_s = c.get_schema_browsed(p, "c.s").await.unwrap();
    // Every page (the fakes' scan budget is 3 candidates per request).
    let (mut tables, mut token) = (Vec::new(), None);
    loop {
        let req = PageRequest {
            max_results: None,
            page_token: token,
        };
        let (page, next) = c.list_tables_browsed(p, "c", "s", req).await.unwrap();
        tables.extend(page);
        match next {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    let got_t = c.get_table_browsed(p, "c.s.t").await.unwrap();
    Lake {
        catalog: (listed_c.browse_only, got_c.browse_only),
        schema: (listed_s.browse_only, got_s.browse_only),
        tables: (tables.into_iter())
            .filter(|b| ["t", "t2", "t3"].contains(&b.item.name.as_str()))
            .map(|b| (b.item.name, b.browse_only))
            .collect(),
        table_t: got_t.browse_only,
    }
}

fn tables(flag: bool) -> Vec<(String, bool)> {
    ["t", "t2", "t3"].map(|t| (t.to_string(), flag)).to_vec()
}

/// browse_only of each object type, listed and got: (kind, listed, got).
async fn objects(h: &Harness, p: &Principal) -> Vec<(SecurableKind, bool, bool)> {
    let o = &h.services.objects;
    let mut out = Vec::new();
    for (kind, name) in IN_SCHEMA.into_iter().chain(IN_METASTORE) {
        let at = match kind {
            SecurableKind::Volume | SecurableKind::Function | SecurableKind::RegisteredModel => {
                (Some("c"), Some("s"))
            }
            _ => (None, None),
        };
        let (items, _) = o
            .list_browsed(p, kind, at, PageRequest::default())
            .await
            .unwrap();
        let listed = items.iter().find(|b| b.item.full_name() == name).unwrap();
        let got = o.get_browsed(p, kind, name).await.unwrap();
        out.push((kind, listed.browse_only, got.browse_only));
    }
    out
}

fn all_objects(flag: bool) -> Vec<(SecurableKind, bool, bool)> {
    let kinds = IN_SCHEMA.into_iter().chain(IN_METASTORE);
    kinds.map(|(k, _)| (k, flag, flag)).collect()
}

// covers("AC-PERM-05")
#[tokio::test]
async fn browse_on_the_catalog_alone_is_browse_only_everywhere() {
    let h = harness();
    seed(&h).await;
    // BROWSE on c (or READ METADATA): can_browse and can_read_metadata
    // hold, no usage, data or MANAGE relation does.
    deny(&h, &USAGE);
    let viewer = ext("viewer");
    let expected = Lake {
        catalog: (true, true),
        schema: (true, true),
        tables: tables(true),
        table_t: true,
    };
    assert_eq!(lake(&h, &viewer).await, expected);
    assert_eq!(objects(&h, &viewer).await, all_objects(true));
}

#[tokio::test]
async fn use_catalog_use_schema_and_select_read_the_data() {
    let h = harness();
    seed(&h).await;
    deny(&h, &["can_manage", "can_read_volume", "can_execute"]);
    let reader = ext("reader");
    let expected = Lake {
        catalog: (false, false),
        schema: (false, false),
        tables: tables(false),
        table_t: false,
    };
    assert_eq!(lake(&h, &reader).await, expected);
    // No READ VOLUME or EXECUTE: those objects are seen through BROWSE only.
    let seen = objects(&h, &reader).await;
    for (kind, listed, got) in &seen[..3] {
        assert!(*listed && *got, "{kind:?}");
    }
}

#[tokio::test]
async fn use_catalog_without_use_schema_browses_the_schema_and_its_tables() {
    let h = harness();
    seed(&h).await;
    deny(&h, &["can_use_schema", "can_select", "can_manage"]);
    let expected = Lake {
        catalog: (false, false),
        schema: (true, true),
        tables: tables(true),
        table_t: true,
    };
    assert_eq!(lake(&h, &ext("eve")).await, expected);
}

#[tokio::test]
async fn metastore_admins_owners_and_all_privileges_are_not_browse_only() {
    let h = harness();
    seed(&h).await;
    let none = Lake {
        catalog: (false, false),
        schema: (false, false),
        tables: tables(false),
        table_t: false,
    };
    // The metastore admin owns everything the seed made.
    let admin = int("admin");
    assert_eq!(lake(&h, &admin).await, none);
    assert_eq!(objects(&h, &admin).await, all_objects(false));
    // ALL PRIVILEGES on the catalog: every usage and data privilege, never MANAGE.
    deny(&h, &["can_manage"]);
    let all = ext("all-privileges");
    assert_eq!(lake(&h, &all).await, none);
    assert_eq!(objects(&h, &all).await, all_objects(false));
}

#[tokio::test]
async fn owning_a_table_without_usage_is_not_browse_only_on_that_table() {
    let h = harness();
    seed(&h).await;
    // Owner of t only: no USE CATALOG / USE SCHEMA, so no effective SELECT
    // anywhere; MANAGE only on t (ownership does not inherit).
    deny(&h, &["can_use_catalog", "can_use_schema", "can_select"]);
    let managed_elsewhere = [
        id_of(&h, "catalog", "c"),
        id_of(&h, "schema", "s"),
        id_of(&h, "table", "t2"),
        id_of(&h, "table", "t3"),
    ];
    for object in managed_elsewhere {
        deny_on(&h, "can_manage", object);
    }
    let expected = Lake {
        catalog: (true, true),
        schema: (true, true),
        tables: vec![
            ("t".into(), false),
            ("t2".into(), true),
            ("t3".into(), true),
        ],
        table_t: false,
    };
    assert_eq!(lake(&h, &ext("ann")).await, expected);
}

/// The checks of one call, without the explain questions.
fn checks(h: &Harness) -> HashSet<Call> {
    h.authz.take().into_iter().collect()
}

#[tokio::test]
async fn a_page_is_one_explain_about_the_caller_and_the_same_checks() {
    let h = harness();
    seed(&h).await;
    let eve = ext("eve");
    let c = &h.services.catalogs;
    let pg = PageRequest::default;
    h.authz.take();
    *h.authz.explain_batches.lock().unwrap() = 0;
    h.authz.explained.lock().unwrap().clear();
    c.list_tables(&eve, "c", "s", pg()).await.unwrap();
    let plain = checks(&h);
    assert_eq!(*h.authz.explain_batches.lock().unwrap(), 0);
    let (page, _) = c.list_tables_browsed(&eve, "c", "s", pg()).await.unwrap();
    assert!(!page.is_empty());
    assert_eq!(checks(&h), plain, "browse_only adds no check");
    assert_eq!(*h.authz.explain_batches.lock().unwrap(), 1, "one per page");
    let asked: Vec<(String, String, String)> = (h.authz.explained.lock().unwrap().iter())
        .map(|(subject, q)| (subject.clone(), q.relation.clone(), q.object.clone()))
        .collect();
    let mut expected = Vec::new();
    for t in &page {
        for relation in ["can_select", "can_manage"] {
            let object = format!("table:{}", t.item.id);
            expected.push((user("eve"), relation.to_string(), object));
        }
    }
    assert_eq!(asked, expected);
    // An empty page asks nothing.
    deny(&h, &["can_read_metadata"]);
    deny(&h, &["can_browse"]);
    *h.authz.explain_batches.lock().unwrap() = 0;
    let (cats, _) = c.list_catalogs_browsed(&eve, pg()).await.unwrap();
    assert!(cats.is_empty());
    assert_eq!(*h.authz.explain_batches.lock().unwrap(), 0);
}

/// The relations browse_only asks exist in the model the fakes and
/// OpenFGA serve (a missing one would fail every real explain).
#[tokio::test]
async fn browse_only_asks_only_relations_of_the_model() {
    use lake_catalog::application::browse::relations;
    use lake_catalog::domain::descriptor;
    use lake_kernel::ports::Authorizer;
    let h = harness();
    for kind in SecurableKind::ALL {
        let Some(authz) = descriptor(kind).authz_type else {
            continue;
        };
        for relation in relations(kind) {
            assert!(
                h.authz.has_relation(authz.as_str(), &relation),
                "{} has no {relation}",
                authz.as_str()
            );
        }
    }
}

fn not_found<T: std::fmt::Debug>(r: Result<T, AppError>, missing: Missing) {
    match r {
        Err(AppError::NotFound(m, _)) => assert_eq!(m, missing),
        other => panic!("expected NOT_FOUND {missing:?}, got {other:?}"),
    }
}

// business-spec errors: 404 NOT_FOUND when the caller may not even browse.
#[tokio::test]
async fn what_the_caller_may_not_even_browse_is_not_found() {
    let h = harness();
    seed(&h).await;
    let eve = ext("eve");
    let (c, o) = (&h.services.catalogs, &h.services.objects);
    let pg = PageRequest::default;
    deny(&h, &["can_read_metadata"]);
    not_found(c.get_schema(&eve, "c.s").await, Missing::Schema);
    not_found(c.get_schema_browsed(&eve, "c.s").await, Missing::Schema);
    not_found(c.get_table(&eve, "c.s.t").await, Missing::Table);
    not_found(c.get_table_browsed(&eve, "c.s.t").await, Missing::Table);
    not_found(c.list_tables(&eve, "c", "s", pg()).await, Missing::Schema);
    for (kind, name) in IN_SCHEMA.into_iter().chain(IN_METASTORE) {
        let r = o.get(&eve, kind, name).await;
        not_found(r, Missing::Object(kind.as_str()));
    }
    deny(&h, &["can_browse"]);
    not_found(c.get_catalog(&eve, "c").await, Missing::Catalog);
    not_found(c.list_schemas(&eve, "c", pg()).await, Missing::Catalog);
    not_found(
        c.list_schemas_browsed(&eve, "c", pg()).await,
        Missing::Catalog,
    );
}

// business-spec errors: 403 when the caller browses it but lacks the privilege.
#[tokio::test]
async fn a_browsable_object_without_the_privilege_is_permission_denied() {
    let h = harness();
    seed(&h).await;
    let eve = ext("eve");
    deny(&h, &USAGE);
    deny(&h, &["can_modify"]);
    let t = h.services.catalogs.get_table_browsed(&eve, "c.s.t").await;
    assert!(t.unwrap().browse_only);
    let id = id_of(&h, "table", "t");
    let id = id.trim_start_matches("table:");
    let creds = h
        .services
        .credentials
        .temporary_table_credentials(&ext("eve"), id, TableOperation::Read)
        .await;
    assert!(
        matches!(creds, Err(AppError::PermissionDenied(_))),
        "{creds:?}"
    );
}

/// Make catalog c isolated, bound to `bound` workspaces only.
fn isolate(h: &Harness, bound: &[uuid::Uuid]) {
    use lake_catalog::domain::{BindingType, CatalogBinding, IsolationMode};
    let mut mem = h.mem.lock().unwrap();
    let c = mem.catalogs.iter_mut().find(|c| c.name == "c").unwrap();
    c.isolation_mode = IsolationMode::Isolated;
    let id = c.id;
    mem.bindings.retain(|(c, _)| *c != id);
    for ws in bound {
        let b = CatalogBinding {
            workspace_id: *ws,
            binding_type: BindingType::ReadWrite,
        };
        mem.bindings.push((id, b));
    }
}

// business-spec errors: 403 for a call from a workspace the catalog is not
// bound to (AC-PERM-06); from a bound one, what the caller may not browse
// stays NOT_FOUND.
#[tokio::test]
async fn an_unbound_workspace_is_permission_denied_not_not_found() {
    let h = harness();
    seed(&h).await;
    let eve = ext("eve");
    let (c, o) = (&h.services.catalogs, &h.services.objects);
    let pg = PageRequest::default;
    // The model denies every catalog-tree relation from an unbound workspace.
    deny(&h, &["can_read_metadata", "can_browse"]);
    isolate(&h, &[]);
    let denied = |r: Result<(), AppError>| {
        assert!(
            matches!(r, Err(AppError::PermissionDenied(ref m)) if m.contains("not bound")),
            "{r:?}"
        );
    };
    denied(c.get_schema(&eve, "c.s").await.map(drop));
    denied(c.get_table(&eve, "c.s.t").await.map(drop));
    denied(c.list_schemas(&eve, "c", pg()).await.map(drop));
    denied(c.list_tables(&eve, "c", "s", pg()).await.map(drop));
    denied(o.get(&eve, SecurableKind::Volume, "c.s.v1").await.map(drop));
    isolate(&h, &[lake_kernel::domain::Tenant::dev().workspace_id]);
    not_found(c.get_schema(&eve, "c.s").await, Missing::Schema);
    not_found(c.get_table(&eve, "c.s.t").await, Missing::Table);
    let v = o.get(&eve, SecurableKind::Volume, "c.s.v1").await;
    not_found(v, Missing::Object("volume"));
}
