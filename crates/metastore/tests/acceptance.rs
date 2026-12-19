//! Acceptance criteria of the privilege model (business-spec
//! acceptance_criteria) against the real dev stack: Postgres, OpenFGA and
//! RustFS from dev/compose.yaml. Every test uses unique names and
//! principals, so the suite can rerun on the same stack.

#![cfg(test)]

mod common;

use common::*;
use reqwest::{Method, StatusCode};
use serde_json::json;

// covers("AC-PERM-01")
#[tokio::test]
async fn select_needs_use_schema_and_use_catalog() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let t = format!("{c}.s.t");

    // Without the usage path carol may not even browse the table: getTable
    // answers NOT_FOUND (business-spec errors), as for a missing table.
    srv.grant(&job(&owner), ("table", &t), &carol, &["SELECT"])
        .await;
    assert_eq!(
        srv.get(&job(&carol), &table_path(&c, "t")).await.0,
        StatusCode::NOT_FOUND,
        "SELECT alone"
    );
    srv.grant(&job(&owner), ("catalog", &c), &carol, &["USE CATALOG"])
        .await;
    assert_eq!(
        srv.get(&job(&carol), &table_path(&c, "t")).await.0,
        StatusCode::NOT_FOUND,
        "no USE SCHEMA"
    );
    srv.grant(
        &job(&owner),
        ("schema", &format!("{c}.s")),
        &carol,
        &["USE_SCHEMA"],
    )
    .await;
    let (s, v) = srv.get(&job(&carol), &table_path(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["columns"][0]["name"], "id");
}

// covers("AC-PERM-02")
#[tokio::test]
async fn catalog_select_applies_to_tables_created_later() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &carol,
        &["USE CATALOG", "USE SCHEMA", "SELECT"],
    )
    .await;
    srv.table(&job(&owner), &c, "s", "later").await;
    let (s, v) = srv.get(&job(&carol), &table_path(&c, "later")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// `creator` gets USE CATALOG + CREATE SCHEMA from `owner`, then creates
/// schema `sb` and table `tb` in it. Returns the table's full name.
async fn schema_and_table_by(srv: &Server, owner: &str, creator: &str, c: &str) -> String {
    let privileges = ["USE CATALOG", "CREATE SCHEMA"];
    srv.grant(&job(owner), ("catalog", c), creator, &privileges)
        .await;
    let body = json!({ "name": "sb", "catalog_name": c });
    let (s, v) = srv
        .post(&job(creator), "/2.1/unity-catalog/schemas", body)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let created = srv.table(&job(creator), c, "sb", "tb").await;
    assert!(created["metadata-location"].is_string());
    format!("{c}.sb.tb")
}

// covers("AC-PERM-03")
#[tokio::test]
async fn catalog_owner_manages_children_but_cannot_read_them() {
    let srv = Server::start().await;
    let sfx = unique();
    let (alice, bob, dave) = (
        format!("alice-{sfx}"),
        format!("bob-{sfx}"),
        format!("dave-{sfx}"),
    );
    let c = srv.catalog(&alice, &sfx).await;
    let full = schema_and_table_by(&srv, &alice, &bob, &c).await;

    // MANAGE includes READ METADATA: the owner sees the table, not its data.
    let (s, v) = srv
        .get(&job(&alice), &format!("/2.1/unity-catalog/tables/{full}"))
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "owner of the catalog reads metadata: {v}"
    );
    let table_id = v["table_id"].as_str().unwrap().to_string();
    assert_eq!(
        read_credentials(&srv, job(&alice), &table_id).await,
        StatusCode::FORBIDDEN,
        "owner of the catalog has no data access"
    );
    let (s, _) = srv
        .get(&job(&alice), &format!("{}/tb", tables_path(&c, "sb")))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no Iceberg load either");
    srv.grant(&job(&alice), ("table", &full), &dave, &["SELECT"])
        .await;
    let (s, v) = srv
        .get(
            &job(&alice),
            &format!("/2.1/unity-catalog/permissions/table/{full}"),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v["privilege_assignments"][0]["principal"],
        dave.as_str(),
        "MANAGE holders see every grant"
    );
    let (s, _) = srv
        .call(
            &job(&alice),
            Method::DELETE,
            &format!("{}/tb", tables_path(&c, "sb")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "and may drop it");
}

// covers("AC-PERM-04")
#[tokio::test]
async fn all_privileges_never_confers_manage() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave, eve) = (
        format!("owner-{sfx}"),
        format!("dave-{sfx}"),
        format!("eve-{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    srv.grant(&job(&owner), ("catalog", &c), &dave, &["ALL PRIVILEGES"])
        .await;
    srv.grant(
        &job(&owner),
        ("table", &format!("{c}.s.t")),
        &dave,
        &["ALL_PRIVILEGES"],
    )
    .await;
    assert_eq!(
        srv.get(&job(&dave), &table_path(&c, "t")).await.0,
        StatusCode::OK,
        "ALL PRIVILEGES reads"
    );
    for (kind, name) in [
        ("table", format!("{c}.s.t")),
        ("schema", format!("{c}.s")),
        ("catalog", c.clone()),
    ] {
        let (s, _) = srv
            .change(&job(&dave), (kind, &name), &eve, (&["SELECT"], &[]))
            .await;
        assert_eq!(
            s,
            StatusCode::FORBIDDEN,
            "ALL PRIVILEGES granted MANAGE on {kind}"
        );
    }
    let (s, _) = srv
        .call(&job(&dave), Method::DELETE, &ice_table(&c, "t"), None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nor drop");
}

// covers("AC-PERM-07")
#[tokio::test]
async fn revoke_takes_effect_on_the_next_request() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &carol,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    let t = format!("{c}.s.t");
    for round in 0..5 {
        srv.grant(&job(&owner), ("table", &t), &carol, &["SELECT"])
            .await;
        assert_eq!(
            srv.get(&job(&carol), &table_path(&c, "t")).await.0,
            StatusCode::OK,
            "round {round}: grant"
        );
        let (s, _) = srv
            .change(&job(&owner), ("table", &t), &carol, (&[], &["SELECT"]))
            .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(
            srv.get(&job(&carol), &table_path(&c, "t")).await.0,
            StatusCode::NOT_FOUND,
            "round {round}: revoke (no longer browsable)"
        );
    }
}

/// Status of a READ temporary-table-credentials call.
async fn read_credentials(srv: &Server, token: String, table_id: &str) -> StatusCode {
    let body = json!({ "table_id": table_id, "operation": "READ" });
    let path = "/2.1/unity-catalog/temporary-table-credentials";
    srv.post(&token, path, body).await.0
}

// covers("AC-PERM-08")
#[tokio::test]
async fn external_engines_need_external_use_schema() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave) = (format!("owner-{sfx}"), format!("dave-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    let created = srv.table(&job(&owner), &c, "s", "t").await;
    let table_id = srv.get(&job(&owner), &table_path(&c, "t")).await.1["table_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        created["config"]["s3.session-token"].is_string(),
        "internal creator gets credentials"
    );
    srv.grant(&job(&owner), ("catalog", &c), &dave, &["ALL PRIVILEGES"])
        .await;
    let creds = |token: String| read_credentials(&srv, token, &table_id);

    for who in [&owner, &dave] {
        assert_eq!(
            creds(ext(who)).await,
            StatusCode::FORBIDDEN,
            "{who}: external without EXTERNAL USE SCHEMA"
        );
        assert_eq!(
            srv.get(&ext(who), &ice_table(&c, "t")).await.0,
            StatusCode::FORBIDDEN,
            "{who}: Iceberg load"
        );
        assert_eq!(
            creds(job(who)).await,
            StatusCode::OK,
            "{who}: platform workers do not need it"
        );
    }
    srv.grant(
        &job(&owner),
        ("schema", &format!("{c}.s")),
        &dave,
        &["EXTERNAL USE SCHEMA"],
    )
    .await;
    assert_eq!(creds(ext(&dave)).await, StatusCode::OK);
    let (s, v) = srv.get(&ext(&dave), &ice_table(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["config"]["s3.access-key-id"].is_string());
    assert_eq!(
        creds(ext(&owner)).await,
        StatusCode::FORBIDDEN,
        "ownership never implies it"
    );
}

/// Names listed by `path`'s `key` array, or the refusal status.
async fn names(
    srv: &Server,
    token: &str,
    path: &str,
    key: &str,
) -> Result<Vec<String>, StatusCode> {
    let (s, v) = srv.get(token, path).await;
    if s != StatusCode::OK {
        return Err(s);
    }
    Ok(v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect())
}

/// Names listed by UC listTables in schema `s` of `c`, or the refusal status.
async fn listed(srv: &Server, token: &str, c: &str) -> Result<Vec<String>, StatusCode> {
    let path = format!("/2.1/unity-catalog/tables?catalog_name={c}&schema_name=s");
    names(srv, token, &path, "tables").await
}

/// Names listed by UC listSchemas in `c`, or the refusal status.
async fn schemas_listed(srv: &Server, token: &str, c: &str) -> Result<Vec<String>, StatusCode> {
    let path = format!("/2.1/unity-catalog/schemas?catalog_name={c}");
    names(srv, token, &path, "schemas").await
}

/// The UC browse operations show `who` catalog `c`, schema `s` and
/// `tables` (sorted) without USE CATALOG or USE SCHEMA (browse_metadata).
async fn assert_browses(srv: &Server, who: &str, c: &str, tables: &[&str]) {
    let token = job(who);
    let catalog = format!("/2.1/unity-catalog/catalogs/{c}");
    let (s, v) = srv.get(&token, &catalog).await;
    assert_eq!(s, StatusCode::OK, "{who}: getCatalog: {v}");
    assert_eq!(
        schemas_listed(srv, &token, c).await,
        Ok(vec!["s".to_string()]),
        "{who}: listSchemas"
    );
    let schema = format!("/2.1/unity-catalog/schemas/{c}.s");
    let (s, v) = srv.get(&token, &schema).await;
    assert_eq!(s, StatusCode::OK, "{who}: getSchema: {v}");
    let expected: Vec<String> = tables.iter().map(|t| t.to_string()).collect();
    assert_eq!(
        listed(srv, &token, c).await,
        Ok(expected),
        "{who}: listTables"
    );
    for t in tables {
        let (s, v) = srv.get(&token, &table_path(c, t)).await;
        assert_eq!(s, StatusCode::OK, "{who}: getTable {t}: {v}");
        assert_eq!(v["columns"][0]["name"], "id");
    }
}

/// Every data path to `c.s.t` is refused to `who`: READ credentials and
/// the Iceberg load (both SELECT), and Iceberg listTables shows nothing.
async fn assert_no_data(srv: &Server, who: &str, c: &str, table_id: &str) {
    assert_eq!(
        read_credentials(srv, job(who), table_id).await,
        StatusCode::FORBIDDEN,
        "{who}: READ credentials"
    );
    assert_eq!(
        srv.get(&job(who), &ice_table(c, "t")).await.0,
        StatusCode::FORBIDDEN,
        "{who}: Iceberg load"
    );
    let (s, v) = srv.get(&job(who), &tables_path(c, "s")).await;
    let none = s == StatusCode::FORBIDDEN
        || v["identifiers"]
            .as_array()
            .is_some_and(|ids| ids.is_empty());
    assert!(none, "{who}: Iceberg listTables shows no table: {s} {v}");
}

/// Iceberg REST keeps the read_table path: without USE CATALOG / USE
/// SCHEMA `who` cannot list or load the namespaces it browses in UC.
async fn assert_iceberg_needs_usage(srv: &Server, who: &str, c: &str) {
    let namespaces = format!("/2.1/unity-catalog/iceberg/v1/catalogs/{c}/namespaces");
    for path in [namespaces.clone(), format!("{namespaces}/s")] {
        let (s, v) = srv.get(&job(who), &path).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{who}: {path}: {v}");
    }
}

/// The table id of `c.s.t`, read by its owner.
async fn table_id(srv: &Server, owner: &str, c: &str) -> String {
    let (s, v) = srv.get(&job(owner), &table_path(c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["table_id"].as_str().unwrap().to_string()
}

// covers("AC-UC-02")
#[tokio::test]
async fn read_metadata_reads_table_metadata_but_no_data() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, meta, lister) = (
        format!("owner-{sfx}"),
        format!("meta-{sfx}"),
        format!("lister-{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    srv.table(&job(&owner), &c, "s", "hidden").await;
    let table_id = table_id(&srv, &owner, &c).await;
    let ms = srv.metastore_id().await;
    srv.grant(&admin(), ("metastore", &ms), &meta, &["READ METADATA"])
        .await;

    // READ METADATA on the metastore: every object's metadata through the
    // UC browse operations, no usage anywhere, and no data.
    assert_browses(&srv, &meta, &c, &["hidden", "t"]).await;
    assert_no_data(&srv, &meta, &c, &table_id).await;
    assert_iceberg_needs_usage(&srv, &meta, &c).await;

    // READ METADATA on one table: getTable without usage; listing its
    // schema needs READ METADATA on the schema.
    let t = format!("{c}.s.t");
    srv.grant(&job(&owner), ("table", &t), &lister, &["READ METADATA"])
        .await;
    let (s, v) = srv.get(&job(&lister), &table_path(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        listed(&srv, &job(&lister), &c).await,
        Err(StatusCode::NOT_FOUND),
        "a schema it may not browse is NOT_FOUND"
    );
    assert_no_data(&srv, &lister, &c, &table_id).await;

    // USE SCHEMA implies the schema's READ METADATA; listTables still
    // filters tables by READ METADATA, not SELECT, and no data comes with it.
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &lister,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    assert_eq!(listed(&srv, &job(&lister), &c).await, Ok(vec!["t".into()]));
    assert_no_data(&srv, &lister, &c, &table_id).await;
}

// covers("AC-PERM-05")
#[tokio::test]
async fn browse_on_a_catalog_shows_table_metadata_but_no_data() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, browser, user) = (
        format!("owner-{sfx}"),
        format!("browser-{sfx}"),
        format!("user-{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let table_id = table_id(&srv, &owner, &c).await;
    srv.grant(&job(&owner), ("catalog", &c), &browser, &["BROWSE"])
        .await;

    // BROWSE alone: catalog, schema and table metadata, no data.
    assert_browses(&srv, &browser, &c, &["t"]).await;
    assert_no_data(&srv, &browser, &c, &table_id).await;
    assert_iceberg_needs_usage(&srv, &browser, &c).await;

    // Without BROWSE the catalog's schemas are not listed; usage alone
    // lists the schema (USE CATALOG implies BROWSE, USE SCHEMA the
    // schema's READ METADATA) but not the table it cannot read.
    assert_eq!(
        schemas_listed(&srv, &job(&user), &c).await,
        Err(StatusCode::NOT_FOUND),
        "a catalog it may not browse is NOT_FOUND"
    );
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &user,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    assert_eq!(
        schemas_listed(&srv, &job(&user), &c).await,
        Ok(vec!["s".into()])
    );
    assert_eq!(listed(&srv, &job(&user), &c).await, Ok(vec![]));
    assert_no_data(&srv, &user, &c, &table_id).await;
}
