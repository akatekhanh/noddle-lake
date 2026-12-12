//! Phase-9 exit criteria (architecture rollout.phase_9), catalog half:
//! AC-UC-01, AC-UC-02 and AC-PERM-01 in saas, hybrid and byoc, through the
//! metastore serving each mode's account and jobs on the mode's agent.
//!
//! - AC-UC-01: every new securable type (volume, function, registered model
//!   with a version and an alias, storage credential, external location,
//!   connection, service credential) is created, read, updated, granted
//!   and deleted; a member without the create privilege of the matrix is
//!   refused, and gets in once granted it.
//! - AC-UC-02: READ METADATA on the metastore reads a table's metadata but
//!   not its rows; ALL PRIVILEGES does not let its holder manage grants,
//!   while the object's owner does.
//! - AC-PERM-01: SELECT reads rows only together with USE SCHEMA and USE
//!   CATALOG.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::lake::{JobOutcome, ok};
use lake_e2e::harness::phase5::text;
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};

const OWNER: &str = "e2e_uc_owner";
const MEMBER: &str = "e2e_uc_member";
const READER: &str = "e2e_uc_reader";
const UC: &str = "/2.1/unity-catalog";

/// One new securable type: its route, grant type, the privilege that the
/// test grants, and its create body.
struct Kind {
    route: &'static str,
    securable: &'static str,
    privilege: &'static str,
    body: Value,
}

fn kinds(sb: &Sandbox, n: &str) -> Vec<Kind> {
    let in_schema = |extra: Value| {
        let mut b = json!({ "catalog_name": sb.catalog, "schema_name": sb.schema, "name": n });
        if let (Some(b), Some(e)) = (b.as_object_mut(), extra.as_object()) {
            b.extend(e.clone());
        }
        b
    };
    let cred = format!("{n}_sc");
    vec![
        Kind {
            route: "volumes",
            securable: "volume",
            privilege: "READ VOLUME",
            body: in_schema(json!({ "volume_type": "MANAGED" })),
        },
        Kind {
            route: "functions",
            securable: "function",
            privilege: "EXECUTE",
            body: in_schema(
                json!({ "input_params": [{ "name": "x", "type_text": "BIGINT" }],
                   "data_type": "BIGINT", "routine_body": "SQL", "routine_definition": "x + 1" }),
            ),
        },
        Kind {
            route: "models",
            securable: "registered_model",
            privilege: "EXECUTE",
            body: in_schema(json!({})),
        },
        Kind {
            route: "storage-credentials",
            securable: "storage_credential",
            privilege: "CREATE EXTERNAL LOCATION",
            body: json!({ "name": cred, "kind": "s3_role",
                   "role_arn": "arn:aws:iam::000000000000:role/example" }),
        },
        Kind {
            route: "external-locations",
            securable: "external_location",
            privilege: "READ FILES",
            body: json!({ "name": format!("{n}_loc"), "credential_name": cred,
                   "url": format!("s3://external-example/{n}") }),
        },
        Kind {
            route: "connections",
            securable: "connection",
            privilege: "USE CONNECTION",
            body: json!({ "name": format!("{n}_conn"), "connection_type": "POSTGRESQL",
                   "options": { "host": "db.example", "port": "5432" } }),
        },
        Kind {
            route: "credentials",
            securable: "service_credential",
            privilege: "ACCESS",
            body: json!({ "name": format!("{n}_svc"),
                   "role_arn": "arn:aws:iam::000000000000:role/service" }),
        },
    ]
}

/// AC-UC-01 for every type, as the account admin.
async fn objects(site: &Site, sb: &Sandbox) -> Result<()> {
    let admin = site.admin();
    let n = unique("obj");
    let kinds = kinds(sb, &n);
    // In create order; deleted in reverse (the location uses the credential).
    let mut made = Vec::new();
    for k in &kinds {
        let created = ok(
            k.route,
            admin
                .post(&format!("{UC}/{}", k.route), k.body.clone())
                .await?,
        )?;
        let full = text(&created, "full_name")?.to_string();
        let path = format!("{UC}/{}/{full}", k.route);
        let got = ok("get", admin.get(&path).await?)?;
        ensure!(got["full_name"] == json!(full), "{got}");
        let up = ok(
            "update",
            admin.patch(&path, json!({ "comment": "updated" })).await?,
        )?;
        ensure!(up["comment"] == json!("updated"), "{} {up}", k.route);
        let granted = admin
            .grant(k.securable, &full, MEMBER, &[k.privilege])
            .await?;
        ensure!(
            granted.to_string().contains(MEMBER),
            "{} {granted}",
            k.route
        );
        made.push((k.route, path));
    }
    model_version(&admin, &made[2].1).await?;
    for (route, path) in made.iter().rev() {
        let (s, v) = admin.delete(&format!("{path}?force=true")).await?;
        ensure!((200..300).contains(&s), "delete {route}: HTTP {s} {v}");
        let (s, _) = admin.get(path).await?;
        ensure!(s == 404, "{route} still there: HTTP {s}");
    }
    Ok(())
}

/// A registered model gets a version and an alias on it.
async fn model_version(admin: &lake_e2e::clients::metastore::Api, model: &str) -> Result<()> {
    let got = ok("getRegisteredModel", admin.get(model).await?)?;
    // A version's files live under the model's storage location.
    let source = format!(
        "{}/v1/",
        text(&got, "storage_location")?.trim_end_matches('/')
    );
    let version = ok(
        "createModelVersion",
        admin
            .post(&format!("{model}/versions"), json!({ "source": source }))
            .await?,
    )?;
    let v = version["version"].as_i64().context("version")?;
    ok(
        "setAlias",
        admin
            .put(
                &format!("{model}/aliases/champion"),
                json!({ "version_num": v }),
            )
            .await?,
    )?;
    let listed = ok(
        "listModelVersions",
        admin.get(&format!("{model}/versions")).await?,
    )?;
    ensure!(listed.to_string().contains(&source), "{listed}");
    Ok(())
}

/// The matrix's create privilege: refused without it, allowed with it.
async fn create_privilege(site: &Site, sb: &Sandbox) -> Result<()> {
    let member = site.user(MEMBER);
    let body = json!({ "catalog_name": sb.catalog, "schema_name": sb.schema,
                       "name": unique("v"), "volume_type": "MANAGED" });
    let (s, v) = member.post(&format!("{UC}/volumes"), body.clone()).await?;
    ensure!(s == 403, "no CREATE VOLUME: HTTP {s} {v}");
    let admin = site.admin();
    admin
        .grant(
            "catalog",
            &sb.catalog,
            MEMBER,
            &["USE CATALOG", "USE SCHEMA"],
        )
        .await?;
    let schema = format!("{}.{}", sb.catalog, sb.schema);
    admin
        .grant("schema", &schema, MEMBER, &["CREATE VOLUME"])
        .await?;
    let made = ok(
        "createVolume",
        member.post(&format!("{UC}/volumes"), body).await?,
    )?;
    ensure!(
        made["owner"] == json!(MEMBER),
        "the creator owns it: {made}"
    );
    Ok(())
}

/// Runs `sql` as `user`; Succeeded or Failed with the job.
async fn outcome(site: &Site, user: &str, catalog: &str, sql: &str) -> Result<JobOutcome> {
    site.user(user).sql_outcome(catalog, sql).await
}

/// AC-PERM-01, then AC-UC-02.
async fn privileges(site: &Site) -> Result<()> {
    let sb = site.sandbox(OWNER, &[]).await?;
    let t = unique("t");
    let full = format!("{}.{}.{t}", sb.catalog, sb.schema);
    let lake = format!("lake.{}.{t}", sb.schema);
    site.sql_ok(
        OWNER,
        &sb.catalog,
        &format!("CREATE TABLE {lake} AS SELECT 1 AS id"),
    )
    .await?;
    let select = format!("SELECT * FROM {lake}");
    let admin = site.admin();

    admin
        .grant("catalog", &sb.catalog, READER, &["USE CATALOG"])
        .await?;
    admin.grant("table", &full, READER, &["SELECT"]).await?;
    let without = outcome(site, READER, &sb.catalog, &select).await?;
    ensure!(
        !without.succeeded(),
        "SELECT without USE SCHEMA: {without:?}"
    );
    let schema = format!("{}.{}", sb.catalog, sb.schema);
    admin
        .grant("schema", &schema, READER, &["USE SCHEMA"])
        .await?;
    let with = outcome(site, READER, &sb.catalog, &select).await?;
    ensure!(with.succeeded(), "SELECT with both USE: {with:?}");
    metadata_and_ownership(site, &sb, &full, &select).await
}

/// AC-UC-02 on the table `full` (`select` reads it).
async fn metadata_and_ownership(site: &Site, sb: &Sandbox, full: &str, select: &str) -> Result<()> {
    let admin = site.admin();
    // READ METADATA on the metastore: metadata, no data.
    let summary = ok(
        "metastore summary",
        admin.get(&format!("{UC}/metastore_summary")).await?,
    )?;
    let metastore = text(&summary, "metastore_id")?.to_string();
    admin
        .grant("metastore", &metastore, MEMBER, &["READ METADATA"])
        .await?;
    let member = site.user(MEMBER);
    // getTable is READ METADATA-gated (openapi x-authz), like the phase-9
    // objects: the table and a volume the member has no grant on.
    let (s, got) = member.get(&format!("{UC}/tables/{full}")).await?;
    ensure!(
        s == 200 && full.ends_with(&format!(".{}", text(&got, "name")?)),
        "READ METADATA reads table metadata: HTTP {s} {got}"
    );
    let volume = json!({ "catalog_name": sb.catalog, "schema_name": sb.schema,
                         "name": unique("v"), "volume_type": "MANAGED" });
    let made = ok(
        "createVolume",
        admin.post(&format!("{UC}/volumes"), volume).await?,
    )?;
    let path = format!("{UC}/volumes/{}", text(&made, "full_name")?);
    let (s, got) = member.get(&path).await?;
    ensure!(
        s == 200 && got["full_name"] == made["full_name"],
        "READ METADATA reads metadata: HTTP {s} {got}"
    );
    let rows = outcome(site, MEMBER, &sb.catalog, select).await?;
    ensure!(!rows.succeeded(), "READ METADATA reads no rows: {rows:?}");

    // ALL PRIVILEGES does not include MANAGE; the owner manages.
    admin
        .grant("catalog", &sb.catalog, MEMBER, &["ALL PRIVILEGES"])
        .await?;
    let change = json!({ "changes": [{ "principal": READER, "add": ["MODIFY"] }] });
    let path = format!("{UC}/permissions/table/{full}");
    let (s, v) = member.patch(&path, change.clone()).await?;
    ensure!(s == 403, "ALL PRIVILEGES grants nothing: HTTP {s} {v}");
    let (s, v) = site.user(OWNER).get(&path).await?;
    ensure!(s == 200, "the table owner reads its grants: HTTP {s} {v}");
    let (s, v) = site.user(OWNER).patch(&path, change).await?;
    ensure!(s == 200, "the table owner grants: HTTP {s} {v}");
    Ok(())
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    let opts = SiteOptions {
        members: vec![OWNER.into(), MEMBER.into(), READER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    let sb = site.sandbox(OWNER, &[]).await?;
    objects(&site, &sb).await?;
    create_privilege(&site, &sb).await?;
    privileges(&site).await?;
    Ok(())
}

// covers("AC-UC-01")
// covers("AC-UC-02")
// covers("AC-PERM-01")
#[tokio::test]
async fn uc_objects_and_privileges_hold_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-UC-01")
// covers("AC-UC-02")
// covers("AC-PERM-01")
#[tokio::test]
async fn uc_objects_and_privileges_hold_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-UC-01")
// covers("AC-UC-02")
// covers("AC-PERM-01")
#[tokio::test]
async fn uc_objects_and_privileges_hold_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
