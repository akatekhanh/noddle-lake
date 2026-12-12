//! The shared test fixture. `Storage` needs only the dev stack; `Stack`
//! adds a running metastore and hands out API clients and workers.

pub mod agent;
pub mod audit;
pub mod build;
pub mod byoc;
pub mod contract_ops;
pub mod database;
pub mod env;
pub mod gateway;
pub mod keys;
pub mod leaks;
pub mod metastore;
pub mod oltp_cleanup;
pub mod phase5;
pub mod plane;
pub mod process;
pub mod site;
pub mod sockets;
pub mod system;
pub mod tenancy;
pub mod worker;

use crate::clients::clickhouse::ClickHouseAdmin;
use crate::clients::metastore::Api;
use crate::clients::s3::Client;
use crate::clients::sigv4::Creds;
pub use agent::{AgentProcess, AgentSpec, AgentTarget, Plane};
use anyhow::Result;
pub use env::Env;
pub use worker::{Worker, WorkerOutput};

/// Principal id of a dev name (shared interface with the metastore).
pub fn principal_id(name: &str) -> uuid::Uuid {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("noddle-lake:user:{name}").as_bytes(),
    )
}

/// Tests in one binary that start agents run one at a time: every agent
/// of a data plane is offered every pending job of that plane, and one
/// identity holds one stream at a time.
pub async fn exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    LOCK.lock().await
}

/// The first non-empty name of a comma-separated list.
fn first_of(list: &str) -> String {
    list.split(',')
        .map(str::trim)
        .find(|name| !name.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// A name unique to this run, for securables and object prefixes.
pub fn unique(prefix: &str) -> String {
    format!(
        "{prefix}_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    )
}

/// RustFS as root and as the STS parent identity.
pub struct Storage {
    pub env: Env,
    pub bucket: String,
    pub root: Client,
    pub sts: Client,
    pub role_arn: String,
}

impl Storage {
    pub fn new() -> Result<Self> {
        let env = Env::load();
        let root = Client::new(
            &env.s3_endpoint(),
            &env.region(),
            Creds::new(env.get("RUSTFS_ACCESS_KEY")?, env.get("RUSTFS_SECRET_KEY")?),
        );
        let sts = Client::new(
            &env.opt("LAKE_STS_ENDPOINT")
                .unwrap_or_else(|| env.s3_endpoint()),
            &env.region(),
            Creds::new(
                env.get("LAKE_STS_ACCESS_KEY")?,
                env.get("LAKE_STS_SECRET_KEY")?,
            ),
        );
        Ok(Self {
            bucket: env.bucket(),
            role_arn: env.or("LAKE_STS_ROLE_ARN", "arn:aws:iam::rustfs:role/lake-sts"),
            root,
            sts,
            env,
        })
    }

    /// An S3 client using the given (temporary) credentials.
    pub fn as_creds(&self, creds: Creds) -> Client {
        self.root.with_creds(creds)
    }
}

/// A catalog + schema made by the metastore admin for one test.
pub struct Sandbox {
    pub catalog: String,
    pub schema: String,
}

/// Storage + a metastore.
pub struct Stack {
    pub storage: Storage,
    pub base: String,
}

impl Stack {
    pub fn up() -> Result<Self> {
        Ok(Self {
            storage: Storage::new()?,
            base: metastore::url()?,
        })
    }

    /// `dev:<name>`: an external caller.
    pub fn user(&self, name: &str) -> Api {
        Api::new(&self.base, &format!("dev:{name}"))
    }

    /// `devjob:<name>`: a platform worker acting for <name> (internal).
    pub fn job(&self, name: &str) -> Api {
        Api::new(&self.base, &format!("devjob:{name}"))
    }

    /// Name of the first metastore admin (LAKE_METASTORE_ADMINS).
    pub fn admin_name(&self) -> String {
        first_of(&self.storage.env.or("LAKE_METASTORE_ADMINS", "admin"))
    }

    pub fn admin(&self) -> Api {
        self.user(&self.admin_name())
    }

    /// Name of the first account admin: LAKE_ACCOUNT_ADMINS, which defaults
    /// to the metastore admins (the metastore's own rule).
    pub fn account_admin_name(&self) -> String {
        match self.storage.env.opt("LAKE_ACCOUNT_ADMINS") {
            Some(list) if !first_of(&list).is_empty() => first_of(&list),
            _ => self.admin_name(),
        }
    }

    /// `dev:<first account admin>`.
    pub fn account_admin(&self) -> Api {
        self.user(&self.account_admin_name())
    }

    /// ClickHouse as the dev stack's admin (reads only).
    pub fn clickhouse(&self) -> Result<ClickHouseAdmin> {
        let env = &self.storage.env;
        Ok(ClickHouseAdmin::new(
            &env.clickhouse_url(),
            &env.clickhouse_user(),
            &env.clickhouse_password()?,
        ))
    }

    /// Base URL of the query gateway under test.
    pub fn gateway(&self) -> Result<String> {
        gateway::url()
    }

    pub fn iceberg_endpoint(&self) -> String {
        format!("{}/api/2.1/unity-catalog/iceberg", self.base)
    }

    /// A worker attached to `catalog` as the platform job for `name`.
    pub fn worker(&self, catalog: &str, name: &str) -> Result<Worker> {
        Worker::new(&self.iceberg_endpoint(), catalog, &format!("devjob:{name}"))
    }

    /// New catalog + schema `s1`; `user` gets what a job needs on the catalog
    /// (USE CATALOG, USE SCHEMA, CREATE TABLE, SELECT, MODIFY) plus `extra`.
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
}
