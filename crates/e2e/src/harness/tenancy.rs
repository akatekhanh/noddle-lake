//! Phase-5 tenancy fixture (business-spec tenancy, ADR-024): accounts made
//! through the platform API of the e2e metastore, and their principals.
//!
//! Tokens follow phase5-common: `dev:<name>@<account>/<workspace>` (an
//! empty workspace is the account's default one), `devjob:` the same,
//! `devplatform:<name>` for the platform admin.
//!
//! Every run makes new accounts (`e2e-<hex>`; names are never reused). A
//! saas or hybrid `Tenant` suspends its account when dropped, so earlier
//! runs' accounts get no system exports and offer no jobs to the next
//! run's agents; nothing is ever deleted.

use super::database::run_blocking;
use super::metastore::platform_admin;
use super::{Sandbox, Stack, Worker, unique};
use crate::clients::metastore::Api;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

/// The first account admin of every account the tests create. The same
/// name in two accounts is two principals (business-spec tenancy.rules).
pub const FIRST_ADMIN: &str = "e2e_ten_admin";

/// The products every account the tests create has unless a test names
/// others (business-spec products; createAccount's default).
pub const PRODUCTS: [&str; 2] = ["lakehouse", "ai"];

/// A platform-unique account name: `e2e-<10 hex>`.
pub fn account_name() -> String {
    format!("e2e-{}", &uuid::Uuid::new_v4().simple().to_string()[..10])
}

/// A workspace name (letters, digits, underscores), unique to this run.
pub fn workspace_name(prefix: &str) -> String {
    unique(prefix)
}

/// One account and how to call it.
pub struct Tenant {
    pub id: String,
    pub name: String,
    /// saas, hybrid or byoc.
    pub mode: String,
    pub admin_name: String,
    /// Base URL of the metastore that serves the account.
    pub base: String,
    /// createAccount's response (deployment_token for byoc).
    pub created: Value,
    /// Platform base URL and admin token to suspend the account on drop.
    retire: Option<(String, String)>,
}

impl Tenant {
    /// `<kind>:<name>@<account>/<workspace>`.
    pub fn token(&self, kind: &str, name: &str, workspace: &str) -> String {
        format!("{kind}:{name}@{}/{workspace}", self.name)
    }

    /// `dev:<name>@<account>/` (the account's default workspace).
    pub fn user(&self, name: &str) -> Api {
        self.user_in(name, "")
    }

    /// `dev:<name>@<account>/<workspace>`.
    pub fn user_in(&self, name: &str, workspace: &str) -> Api {
        Api::new(&self.base, &self.token("dev", name, workspace))
    }

    /// `devjob:<name>@<account>/`.
    pub fn job(&self, name: &str) -> Api {
        Api::new(&self.base, &self.token("devjob", name, ""))
    }

    /// The first account admin, from the account console.
    pub fn admin(&self) -> Api {
        self.user(&self.admin_name)
    }

    /// The same account served by another metastore (a byoc deployment).
    /// The copy never suspends the account.
    pub fn on(&self, base: &str) -> Tenant {
        Tenant {
            id: self.id.clone(),
            name: self.name.clone(),
            mode: self.mode.clone(),
            admin_name: self.admin_name.clone(),
            base: base.trim_end_matches('/').to_string(),
            created: self.created.clone(),
            retire: None,
        }
    }

    /// Keeps the account active after the test.
    pub fn keep(&mut self) {
        self.retire = None;
    }

    pub fn iceberg_endpoint(&self) -> String {
        format!("{}/api/2.1/unity-catalog/iceberg", self.base)
    }

    /// A DuckDB worker attached to `catalog` as the platform job for `name`.
    pub fn worker(&self, catalog: &str, name: &str) -> Result<Worker> {
        let token = self.token("devjob", name, "");
        Worker::new(&self.iceberg_endpoint(), catalog, &token)
    }

    /// New catalog + schema `s1` made by the first admin (who administers
    /// the account's new metastore); `user` gets what a job needs.
    pub async fn sandbox(&self, user: &str, extra: &[&str]) -> Result<Sandbox> {
        let admin = self.admin();
        let catalog = unique("e2e");
        let schema = "s1".to_string();
        admin.create_catalog(&catalog).await?;
        admin.create_schema(&catalog, &schema).await?;
        let mut privs = vec![
            "USE CATALOG",
            "USE SCHEMA",
            "CREATE TABLE",
            "SELECT",
            "MODIFY",
        ];
        privs.extend_from_slice(extra);
        admin.grant("catalog", &catalog, user, &privs).await?;
        Ok(Sandbox { catalog, schema })
    }

    /// createWorkspace as the first admin (`data_plane_id` for hybrid);
    /// `members` become MEMBERs. Returns the workspace id.
    pub async fn workspace(
        &self,
        name: &str,
        data_plane_id: Option<&str>,
        members: &[&str],
    ) -> Result<String> {
        let mut body = json!({ "name": name });
        if let Some(plane) = data_plane_id {
            body["data_plane_id"] = json!(plane);
        }
        let (s, v) = self.admin().try_create_workspace(body).await?;
        ensure!(s == 200, "createWorkspace {name}: HTTP {s} {v}");
        let id = v["id"].as_str().context("workspace id")?.to_string();
        for member in members {
            self.admin()
                .add_workspace_roles(&id, member, &["MEMBER"])
                .await?;
        }
        Ok(id)
    }
}

impl Drop for Tenant {
    fn drop(&mut self) {
        let Some((base, token)) = self.retire.take() else {
            return;
        };
        let id = self.id.clone();
        let result = run_blocking(move || async move {
            let platform = Api::new(&base, &token);
            let body = json!({ "status": "suspended" });
            let (s, v) = platform.update_account(&id, body).await?;
            ensure!(s == 200, "suspend {id}: HTTP {s} {v}");
            Ok(())
        });
        if let Err(e) = result {
            eprintln!("could not retire an e2e account: {e:#}");
        }
    }
}

impl Stack {
    /// Name of the e2e metastore's platform admin (LAKE_PLATFORM_ADMINS).
    pub fn platform_admin_name(&self) -> String {
        platform_admin(&self.storage.env)
    }

    /// `devplatform:<platform admin>`.
    pub fn platform(&self) -> Api {
        Api::new(
            &self.base,
            &format!("devplatform:{}", self.platform_admin_name()),
        )
    }

    /// createAccount body for a new account of this run, with both
    /// products (the contract's default, named so the fixture says it).
    pub fn account_body(&self, mode: &str, quotas: Option<Value>) -> Value {
        let mut body = json!({
            "name": account_name(),
            "display_name": "e2e tenancy",
            "deployment_mode": mode,
            "first_admin": FIRST_ADMIN,
            "products": PRODUCTS,
        });
        if let Some(q) = quotas {
            body["quotas"] = q;
        }
        body
    }

    /// A new account in `mode`, made by the platform admin. saas and
    /// hybrid accounts are suspended when the `Tenant` is dropped.
    pub async fn create_account(&self, mode: &str, quotas: Option<Value>) -> Result<Tenant> {
        self.create_account_from(mode, self.account_body(mode, quotas))
            .await
    }

    /// Like `create_account`, with only `products` enabled.
    pub async fn create_account_with(
        &self,
        mode: &str,
        quotas: Option<Value>,
        products: &[&str],
    ) -> Result<Tenant> {
        let mut body = self.account_body(mode, quotas);
        body["products"] = json!(products);
        self.create_account_from(mode, body).await
    }

    async fn create_account_from(&self, mode: &str, body: Value) -> Result<Tenant> {
        let platform = self.platform();
        let (s, created) = platform.create_account(body.clone()).await?;
        if s != 201 {
            bail!("createAccount {body}: HTTP {s} {created}");
        }
        let retire = (mode != "byoc").then(|| (self.base.clone(), platform.token.clone()));
        Ok(Tenant {
            id: created["id"].as_str().context("account id")?.to_string(),
            name: created["name"]
                .as_str()
                .context("account name")?
                .to_string(),
            mode: mode.to_string(),
            admin_name: FIRST_ADMIN.to_string(),
            base: self.base.clone(),
            created,
            retire,
        })
    }
}

/// True for NOT_FOUND / PERMISSION_DENIED: an object of another account
/// (AC-TEN-01). The UC error code must agree when the body carries one.
pub fn hidden(status: u16, body: &Value) -> bool {
    let code_ok = match body["error_code"].as_str() {
        Some(code) => code == "NOT_FOUND" || code == "PERMISSION_DENIED",
        None => true,
    };
    (status == 403 || status == 404) && code_ok
}

/// Fails unless `(status, body)` is NOT_FOUND or PERMISSION_DENIED.
pub fn ensure_hidden(what: &str, reply: &(u16, Value)) -> Result<()> {
    ensure!(
        hidden(reply.0, &reply.1),
        "{what}: expected NOT_FOUND or PERMISSION_DENIED, got HTTP {} {}",
        reply.0,
        reply.1
    );
    Ok(())
}

/// Fails unless the reply has `status` and, when given, UC `error_code`.
pub fn ensure_error(what: &str, reply: &(u16, Value), status: u16, code: &str) -> Result<()> {
    let (s, v) = reply;
    ensure!(
        *s == status && (code.is_empty() || v["error_code"] == json!(code)),
        "{what}: expected HTTP {status} {code}, got HTTP {s} {v}"
    );
    Ok(())
}

/// The values of `key` in the objects of `items`, as strings.
pub fn field_values(items: &[Value], key: &str) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| i[key].as_str().map(String::from))
        .collect()
}
