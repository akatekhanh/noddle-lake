//! Operational Postgres for the OLTP exit tests: the oltp operations of the
//! metastore API, and a direct connection to an instance's database on the
//! dev OLTP server (LAKE_OLTP_*), as its admin, to write source rows and
//! read synced ones.

use anyhow::{Result, bail};
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgRow};
use sqlx::{Connection, PgConnection, Row};

use super::metastore::Api;
use crate::harness::Env;

impl Api {
    /// createDatabaseInstance (202): the instance, PROVISIONING.
    pub async fn create_instance(&self, name: &str) -> Result<Value> {
        self.expect_ok(
            "POST",
            "/1.0/lake/database-instances",
            json!({ "name": name }),
        )
        .await
    }

    pub async fn get_instance(&self, name: &str) -> Result<Value> {
        let path = format!("/1.0/lake/database-instances/{name}");
        let (s, v) = self.call("GET", &path, None, &[]).await?;
        if s != 200 {
            bail!("getDatabaseInstance {name}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// createSyncedTable: (status, body), so refusals can be asserted.
    pub async fn create_synced_table(
        &self,
        instance: &str,
        source: &str,
        target: &str,
        mode: &str,
    ) -> Result<(u16, Value)> {
        let body = json!({
            "database_instance": instance,
            "source_table": source,
            "target_table": target,
            "mode": mode,
        });
        self.call("POST", "/1.0/lake/synced-tables", Some(body), &[])
            .await
    }

    pub async fn refresh_synced_table(&self, id: &str) -> Result<Value> {
        let path = format!("/1.0/lake/synced-tables/{id}/refresh");
        self.expect_ok("POST", &path, json!({})).await
    }

    pub async fn create_change_feed(
        &self,
        instance: &str,
        source: &str,
        target: &str,
    ) -> Result<Value> {
        let body = json!({
            "database_instance": instance,
            "source_table": source,
            "target_table": target,
        });
        self.expect_ok("POST", "/1.0/lake/change-feeds", body).await
    }

    pub async fn refresh_change_feed(&self, id: &str) -> Result<Value> {
        let path = format!("/1.0/lake/change-feeds/{id}/refresh");
        self.expect_ok("POST", &path, json!({})).await
    }

    /// DELETE of an OLTP resource (instance, synced table, change feed):
    /// the 200 body (`cleanup_job_id` for a synced table or feed).
    pub async fn delete_oltp(&self, path: &str) -> Result<Value> {
        let (s, v) = self.call("DELETE", path, None, &[]).await?;
        if s != 200 {
            bail!("DELETE {path}: HTTP {s} {v}");
        }
        Ok(v)
    }

    pub async fn get_change_feed(&self, id: &str) -> Result<Value> {
        let path = format!("/1.0/lake/change-feeds/{id}");
        let (s, v) = self.call("GET", &path, None, &[]).await?;
        if s != 200 {
            bail!("getChangeFeed {id}: HTTP {s} {v}");
        }
        Ok(v)
    }
}

/// The admin login of the dev OLTP server, for one database.
pub fn oltp_options(env: &Env, database: &str) -> Result<PgConnectOptions> {
    let port: u16 = env.or("LAKE_OLTP_PORT", "5443").parse()?;
    Ok(PgConnectOptions::new()
        .host(&env.or("LAKE_OLTP_HOST", "127.0.0.1"))
        .port(port)
        .username(&env.or("LAKE_OLTP_USER", "lake_oltp_admin"))
        .password(&env.get("LAKE_OLTP_PASSWORD")?)
        .database(database))
}

/// One connection to an instance's database.
pub struct OltpDb {
    conn: PgConnection,
}

impl OltpDb {
    pub async fn connect(env: &Env, database: &str) -> Result<Self> {
        let conn = PgConnection::connect_with(&oltp_options(env, database)?).await?;
        Ok(Self { conn })
    }

    /// Runs statements (no parameters), each in its own implicit transaction
    /// unless they include BEGIN / COMMIT.
    pub async fn exec(&mut self, sql: &str) -> Result<()> {
        sqlx::raw_sql(sql).execute(&mut self.conn).await?;
        Ok(())
    }

    /// Rows of `sql` with every column cast to text by the query itself.
    pub async fn text_rows(&mut self, sql: &str) -> Result<Vec<Vec<Option<String>>>> {
        let rows: Vec<PgRow> = sqlx::query(sql).fetch_all(&mut self.conn).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let mut cells = Vec::with_capacity(row.len());
            for i in 0..row.len() {
                cells.push(row.try_get::<Option<String>, _>(i)?);
            }
            out.push(cells);
        }
        Ok(out)
    }

    /// Whether a one-row, one-column boolean query answers true.
    pub async fn holds(&mut self, sql: &str) -> Result<bool> {
        let value: bool = sqlx::query_scalar(sql).fetch_one(&mut self.conn).await?;
        Ok(value)
    }

    /// `obj_description` of a table: the synced table's source and snapshot.
    pub async fn comment(&mut self, table: &str) -> Result<Value> {
        let row = sqlx::query("SELECT obj_description($1::regclass, 'pg_class')")
            .bind(table)
            .fetch_one(&mut self.conn)
            .await?;
        let text: Option<String> = row.try_get(0)?;
        Ok(serde_json::from_str(&text.unwrap_or_default())?)
    }
}
