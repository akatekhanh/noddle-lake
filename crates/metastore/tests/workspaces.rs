//! Workspaces, catalog bindings and the EXTERNAL USE SCHEMA owner rule
//! against the dev stack.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const NOT_MEMBER: &str = "PERMISSION_DENIED: you are not a member of this workspace.";

fn table_path(t: &str) -> String {
    format!("/2.1/unity-catalog/tables/{t}")
}

/// `devjob:<who>@<workspace>`.
fn job_in(who: &str, ws: &str) -> String {
    format!("{}@{ws}", job(who))
}

/// Catalog c_<sfx>.s.t owned by `owner`; `reader` may SELECT and MODIFY t.
async fn shared_table(srv: &Server, owner: &str, reader: &str, sfx: &str) -> String {
    let c = srv.catalog(owner, sfx).await;
    srv.table(&job(owner), &c, "s", "t").await;
    srv.grant(&job(owner), ("catalog", &c), reader, &["USE CATALOG"])
        .await;
    srv.grant(
        &job(owner),
        ("schema", &format!("{c}.s")),
        reader,
        &["USE SCHEMA"],
    )
    .await;
    srv.grant(
        &job(owner),
        ("table", &format!("{c}.s.t")),
        reader,
        &["SELECT", "MODIFY"],
    )
    .await;
    c
}

/// Every workspace the caller may see, over all pages.
async fn workspace_names(srv: &Server, token: &str) -> Vec<String> {
    let (mut names, mut next) = (Vec::new(), None::<String>);
    loop {
        let path = match &next {
            Some(t) => format!("/1.0/lake/workspaces?page_token={t}"),
            None => "/1.0/lake/workspaces".to_string(),
        };
        let (s, v) = srv.get(token, &path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let page = v["workspaces"].as_array().unwrap();
        names.extend(
            page.iter()
                .filter_map(|w| w["name"].as_str().map(String::from)),
        );
        next = v["next_page_token"].as_str().map(String::from);
        if next.is_none() {
            return names;
        }
    }
}

// covers("AC-WS-01")
#[tokio::test]
async fn non_members_are_denied_in_a_workspace_whatever_their_grants() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = shared_table(&srv, &owner, &carol, &sfx).await;
    let ws_name = format!("w{sfx}");
    let ws = srv.workspace(&ws_name).await;
    let t = table_path(&format!("{c}.s.t"));

    let (s, _) = srv.get(&job(&carol), &t).await;
    assert_eq!(
        s,
        StatusCode::OK,
        "the default workspace is open to everyone"
    );
    for path in [
        t.as_str(),
        "/2.1/unity-catalog/catalogs",
        "/1.0/lake/workspaces",
    ] {
        let (s, v) = srv.get(&job_in(&carol, &ws_name), path).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {v}");
        assert_eq!(v["message"], NOT_MEMBER);
    }
    srv.add_member(&ws, &carol, "MEMBER").await;
    let (s, v) = srv.get(&job_in(&carol, &ws_name), &t).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let names = workspace_names(&srv, &job_in(&carol, &ws_name)).await;
    assert!(names.contains(&ws_name), "{names:?}");

    let (s, v) = srv
        .get(&job(&format!("x@nope{sfx}")), "/2.1/unity-catalog/catalogs")
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error_code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn only_account_and_workspace_admins_manage_workspaces() {
    let srv = Server::start().await;
    let sfx = unique();
    let bob = format!("bob-{sfx}");
    let (s, v) = srv
        .post(
            &job(&bob),
            "/1.0/lake/workspaces",
            json!({ "name": format!("b{sfx}") }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let ws = srv.workspace(&format!("w{sfx}")).await;
    let (s, _) = srv
        .post(
            &admin(),
            "/1.0/lake/workspaces",
            json!({ "name": format!("w{sfx}") }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    srv.add_member(&ws, &bob, "MEMBER").await;
    let members = format!("/1.0/lake/workspaces/{ws}/members");
    let body = json!({ "changes": [{ "principal": "eve", "add": ["MEMBER"] }] });
    let (s, _) = srv.patch(&job(&bob), &members, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a MEMBER cannot add members");
    srv.add_member(&ws, &bob, "WORKSPACE_ADMIN").await;
    let (s, v) = srv.patch(&job(&bob), &members, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&job(&bob), &members).await;
    assert_eq!(s, StatusCode::OK);
    let bob_row = v["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["principal"] == bob.as_str())
        .cloned()
        .unwrap();
    assert_eq!(bob_row["roles"], json!(["MEMBER", "WORKSPACE_ADMIN"]));
    let (s, v) = srv
        .get(&job(&bob), &format!("/1.0/lake/workspaces/{ws}"))
        .await;
    assert_eq!(
        (s, v["name"].clone()),
        (StatusCode::OK, json!(format!("w{sfx}")))
    );
}

async fn credentials(srv: &Server, token: &str, table_id: &str, op: &str) -> StatusCode {
    let body = json!({ "table_id": table_id, "operation": op });
    srv.post(
        token,
        "/2.1/unity-catalog/temporary-table-credentials",
        body,
    )
    .await
    .0
}

/// One catalog shared with bob, and a workspace `ws` bob is a MEMBER of.
struct Isolation {
    srv: Server,
    owner: String,
    bob: String,
    /// bob calling from `ws`.
    bob_in_ws: String,
    ws: String,
    catalog: String,
    table_path: String,
    table_id: String,
    bindings: String,
}

impl Isolation {
    async fn start() -> Self {
        let srv = Server::start().await;
        let sfx = unique();
        let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
        let catalog = shared_table(&srv, &owner, &bob, &sfx).await;
        let ws_name = format!("w{sfx}");
        let ws = srv.workspace(&ws_name).await;
        srv.add_member(&ws, &bob, "MEMBER").await;
        let bob_in_ws = job_in(&bob, &ws_name);
        let table_path = table_path(&format!("{catalog}.s.t"));
        let (s, v) = srv.get(&bob_in_ws, &table_path).await;
        assert_eq!(s, StatusCode::OK, "open catalog: {v}");
        let table_id = v["table_id"].as_str().unwrap().to_string();
        let bindings = format!("/2.1/unity-catalog/bindings/catalog/{catalog}");
        Self {
            srv,
            owner,
            bob,
            bob_in_ws,
            ws,
            catalog,
            table_path,
            table_id,
            bindings,
        }
    }

    async fn read_from(&self, token: &str) -> StatusCode {
        self.srv.get(token, &self.table_path).await.0
    }

    async fn credentials_from(&self, token: &str, op: &str) -> StatusCode {
        credentials(&self.srv, token, &self.table_id, op).await
    }

    async fn isolate(&self) {
        let path = format!("/2.1/unity-catalog/catalogs/{}", self.catalog);
        let body = json!({ "isolation_mode": "ISOLATED" });
        let (s, v) = self.srv.patch(&job(&self.owner), &path, body).await;
        assert_eq!(
            (s, v["isolation_mode"].clone()),
            (StatusCode::OK, json!("ISOLATED")),
            "{v}"
        );
        let (_, v) = self.srv.get(&job(&self.owner), &self.bindings).await;
        let bound = v["bindings"].as_array().unwrap().len();
        assert_eq!(bound, 1, "the caller's workspace is bound: {v}");
    }

    async fn change_bindings(
        &self,
        token: &str,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        self.srv.patch(token, &self.bindings, body).await
    }
}

// covers("AC-PERM-06")
#[tokio::test]
async fn isolated_catalogs_answer_only_bound_workspaces() {
    let it = Isolation::start().await;
    it.isolate().await;
    let bob_home = job(&it.bob);
    assert_eq!(
        it.read_from(&it.bob_in_ws).await,
        StatusCode::FORBIDDEN,
        "unbound, despite grants"
    );
    assert_eq!(
        it.read_from(&bob_home).await,
        StatusCode::OK,
        "bound read_write"
    );
    assert_eq!(
        it.credentials_from(&bob_home, "READ_WRITE").await,
        StatusCode::OK
    );
}

// covers("AC-PERM-06")
#[tokio::test]
async fn read_only_bindings_read_but_never_write() {
    let it = Isolation::start().await;
    it.isolate().await;
    let ro =
        json!({ "add": [{ "workspace_id": it.ws, "binding_type": "BINDING_TYPE_READ_ONLY" }] });
    let (s, v) = it.change_bindings(&job(&it.owner), ro).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["bindings"].as_array().unwrap().len(), 2);
    assert_eq!(
        it.read_from(&it.bob_in_ws).await,
        StatusCode::OK,
        "read_only binding reads"
    );
    assert_eq!(
        it.credentials_from(&it.bob_in_ws, "READ").await,
        StatusCode::OK
    );
    assert_eq!(
        it.credentials_from(&it.bob_in_ws, "READ_WRITE").await,
        StatusCode::FORBIDDEN,
        "read_only denies writes"
    );

    let gone = json!({ "remove": [{ "workspace_id": it.ws }] });
    it.change_bindings(&job(&it.owner), gone).await;
    assert_eq!(
        it.read_from(&it.bob_in_ws).await,
        StatusCode::FORBIDDEN,
        "unbinding takes effect at once"
    );
    let (s, _) = it
        .change_bindings(&job(&it.bob), json!({ "remove": [] }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "bindings need MANAGE");
}

fn external_use(principal: &str) -> Value {
    json!({ "changes": [{ "principal": principal, "add": ["EXTERNAL USE SCHEMA"] }] })
}

#[tokio::test]
async fn only_the_catalog_owner_grants_external_use_schema() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, mgr, eve) = (
        format!("owner-{sfx}"),
        format!("mgr-{sfx}"),
        format!("eve-{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    let schema = format!("/2.1/unity-catalog/permissions/schema/{c}.s");
    srv.grant(
        &job(&owner),
        ("schema", &format!("{c}.s")),
        &mgr,
        &["MANAGE"],
    )
    .await;
    let (s, v) = srv.patch(&job(&mgr), &schema, external_use(&eve)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "MANAGE is not ownership: {v}");
    assert_eq!(
        v["message"],
        "PERMISSION_DENIED: only the catalog owner can grant EXTERNAL USE SCHEMA."
    );
    let (s, v) = srv.patch(&job(&owner), &schema, external_use(&eve)).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let group = format!("g{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": mgr }] });
    let (s, v) = srv
        .post(&admin(), "/2.0/preview/scim/v2/Groups", body)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (s, v) = srv
        .patch(
            &job(&owner),
            &format!("/2.1/unity-catalog/catalogs/{c}"),
            json!({ "owner": group }),
        )
        .await;
    assert_eq!(
        (s, v["owner"].clone()),
        (StatusCode::OK, json!(group)),
        "{v}"
    );
    let (s, v) = srv
        .patch(&job(&mgr), &schema, external_use(&format!("x{sfx}")))
        .await;
    assert_eq!(s, StatusCode::OK, "a member of the owning group: {v}");
    let (s, _) = srv
        .patch(&job(&owner), &schema, external_use(&format!("y{sfx}")))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the previous owner");
}

/// createWorkspace as the admin, with `deployment_name` when given.
async fn create_hosted(srv: &Server, name: &str, deployment: Option<&str>) -> (StatusCode, Value) {
    let body = match deployment {
        Some(d) => json!({ "name": name, "deployment_name": d }),
        None => json!({ "name": name }),
    };
    srv.post(&admin(), "/1.0/lake/workspaces", body).await
}

// web_app.hosts: every workspace has a platform-unique deployment name.
#[tokio::test]
async fn workspaces_carry_a_platform_unique_deployment_name() {
    let srv = Server::start().await;
    let sfx = unique();
    let wanted = format!("host-{sfx}");
    let (s, v) = create_hosted(&srv, &format!("hosted_{sfx}"), Some(&wanted)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["deployment_name"], wanted.as_str());

    let (s, v) = create_hosted(&srv, &format!("picked_{sfx}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let picked = v["deployment_name"].as_str().unwrap();
    assert!(picked.starts_with(&format!("picked-{sfx}-")), "{picked}");
    assert_eq!(picked.len(), format!("picked-{sfx}-").len() + 6);

    let (s, v) = create_hosted(&srv, &format!("again_{sfx}"), Some(&wanted)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error_code"], "ALREADY_EXISTS");

    for bad in ["admin", "www", "x", "Upper-case"] {
        let (s, v) = create_hosted(&srv, &format!("bad_{sfx}"), Some(bad)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE", "{bad}");
    }

    let (s, v) = srv.get(&admin(), "/1.0/lake/me").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mine = v["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["deployment_name"] == wanted.as_str());
    assert!(mine.is_some(), "{v}");
    let (s, v) = srv.get(&admin(), "/1.0/lake/account/workspaces").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["deployment_name"].as_str().is_some_and(|d| d.len() >= 3)),
        "{v}"
    );
}
