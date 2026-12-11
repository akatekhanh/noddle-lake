//! ClickHouse's `DataLakeCatalog` database engine (catalog_type `rest`)
//! pointed at the metastore, in the dev stack's ClickHouse container.
//!
//! The container reaches the host-side metastore at `host.docker.internal`
//! (`LAKE_E2E_CLICKHOUSE_HOST_ALIAS`) and RustFS at its compose service name
//! (`LAKE_E2E_CLICKHOUSE_STORAGE_ENDPOINT`, default `http://rustfs:9000`): the
//! endpoint in loadTable's config is the host's, which the container cannot
//! dial, so `storage_endpoint` replaces it (R-02: out of band).

use super::{SharedTable, sql_string};
use crate::harness::{Stack, unique};
use anyhow::{Context, Result};
use serde_json::Value;

pub struct DataLakeDatabase {
    url: String,
    user: String,
    password: String,
    pub name: String,
    http: reqwest::Client,
}

/// One statement's outcome: (succeeded, body).
pub type Outcome = (bool, String);

impl DataLakeDatabase {
    /// `CREATE DATABASE` over the catalog of `table`, as the bearer `token`.
    pub async fn create(stack: &Stack, table: &SharedTable, token: &str) -> Result<Self> {
        let env = &stack.storage.env;
        let alias = env.or("LAKE_E2E_CLICKHOUSE_HOST_ALIAS", "host.docker.internal");
        let storage = env.or("LAKE_E2E_CLICKHOUSE_STORAGE_ENDPOINT", "http://rustfs:9000");
        let uri = stack
            .iceberg_endpoint()
            .replace("://127.0.0.1", &format!("://{alias}"))
            .replace("://localhost", &format!("://{alias}"));
        let db = Self {
            url: env.clickhouse_url(),
            user: env.clickhouse_user(),
            password: env.clickhouse_password()?,
            name: unique("lake_rest"),
            http: reqwest::Client::new(),
        };
        let create = format!(
            "CREATE DATABASE {} ENGINE = DataLakeCatalog({}) SETTINGS catalog_type = 'rest', \
             warehouse = {}, auth_header = {}, vended_credentials = true, storage_endpoint = {}",
            db.name,
            sql_string(&uri),
            sql_string(&table.catalog),
            sql_string(&format!("Authorization: Bearer {token}")),
            sql_string(&storage),
        );
        let (ok, body) = db.run(&create).await?;
        anyhow::ensure!(ok, "{create}\n{body}");
        Ok(db)
    }

    /// Runs `sql` with the DataLakeCatalog engine enabled.
    pub async fn run(&self, sql: &str) -> Result<Outcome> {
        let response = self
            .http
            .post(&self.url)
            .query(&[
                ("allow_database_iceberg", "1"),
                ("output_format_json_quote_64bit_integers", "0"),
            ])
            .header("X-ClickHouse-User", &self.user)
            .header("X-ClickHouse-Key", &self.password)
            .body(sql.to_string())
            .send()
            .await
            .context("ClickHouse unreachable")?;
        let ok = response.status().is_success();
        Ok((ok, response.text().await?))
    }

    /// Table names the catalog lists (`schema.table`).
    pub async fn tables(&self) -> Result<Vec<String>> {
        let (ok, body) = self.run(&format!("SHOW TABLES FROM {}", self.name)).await?;
        anyhow::ensure!(ok, "SHOW TABLES: {body}");
        Ok(body.lines().map(String::from).collect())
    }

    /// `SELECT id, v ... ORDER BY id` as JSON rows, or the error body.
    pub async fn select(&self, table: &SharedTable) -> Result<Result<Value, String>> {
        let sql = format!(
            "SELECT id, v FROM {}.`{}.{}` ORDER BY id FORMAT JSON",
            self.name, table.schema, table.table
        );
        let (ok, body) = self.run(&sql).await?;
        if !ok {
            return Ok(Err(body));
        }
        let parsed: Value = serde_json::from_str(&body).context("ClickHouse JSON")?;
        Ok(Ok(parsed["data"].clone()))
    }

    pub async fn drop(self) -> Result<()> {
        self.run(&format!("DROP DATABASE IF EXISTS {}", self.name))
            .await?;
        Ok(())
    }
}
