//! `OnlineReader` (phase 17, P17c): reads online tables for feature
//! serving. One small pool per database, built from the server's admin
//! login; every connection switches to the database's read-only group role
//! (`<database>_ro`, ADR-037 default - the admin holds SET on it) and makes
//! read-only the default, and each lookup runs in a READ ONLY transaction.
//! Errors name the step and the SQLSTATE only (keys are request values).

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Executor, Row};
use tokio::sync::Mutex;

use super::pg_error;
use super::static_server::ServerConfig;
use crate::domain::lookup::{LookupQuery, key_columns};
use crate::domain::{DatabaseRoles, check_ident, quote_ident};
use crate::ports::OltpError;

/// Connections per database pool.
const POOL_SIZE: u32 = 4;
/// A lookup that takes longer is cut off by Postgres.
const STATEMENT_TIMEOUT: &str = "5s";

/// One looked-up row: the key's text forms, in key column order, and the
/// row as a JSON object (column -> value).
pub type FoundRow = (Vec<String>, Value);

fn refused(e: impl std::fmt::Display) -> OltpError {
    OltpError::Refused(e.to_string())
}

pub struct OnlineReader {
    config: ServerConfig,
    pools: Mutex<HashMap<String, PgPool>>,
}

impl OnlineReader {
    pub fn new(config: ServerConfig) -> Self {
        OnlineReader {
            config,
            pools: Mutex::new(HashMap::new()),
        }
    }

    /// The read-only pool of `database`, made on first use.
    async fn pool(&self, database: &str) -> Result<PgPool, OltpError> {
        check_ident(database).map_err(refused)?;
        let roles = DatabaseRoles::of(database).map_err(refused)?;
        let mut pools = self.pools.lock().await;
        if let Some(pool) = pools.get(database) {
            return Ok(pool.clone());
        }
        let set_role = format!("SET ROLE {}", quote_ident(&roles.read_only));
        let pool = PgPoolOptions::new()
            .max_connections(POOL_SIZE)
            .acquire_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(300))
            .after_connect(move |conn, _| {
                let set_role = set_role.clone();
                Box::pin(async move {
                    conn.execute(set_role.as_str()).await?;
                    conn.execute("SET default_transaction_read_only = on")
                        .await?;
                    conn.execute(format!("SET statement_timeout = '{STATEMENT_TIMEOUT}'").as_str())
                        .await?;
                    Ok(())
                })
            })
            .connect_lazy_with(self.config.options_for(database));
        pools.insert(database.to_string(), pool.clone());
        Ok(pool)
    }

    /// The rows of `q`'s table whose keys are among `keys` (each key's
    /// parts as text, in key column order). Keys not found are absent.
    pub async fn lookup(
        &self,
        database: &str,
        q: &LookupQuery,
        keys: &[Vec<String>],
    ) -> Result<Vec<FoundRow>, OltpError> {
        let sql = q.sql().map_err(refused)?;
        let arrays = key_columns(keys, q.key_columns.len()).map_err(refused)?;
        if keys.is_empty() {
            return Ok(vec![]);
        }
        let pool = self.pool(database).await?;
        let mut tx = pool.begin().await.map_err(pg_error("begin the lookup"))?;
        tx.execute("SET TRANSACTION READ ONLY")
            .await
            .map_err(pg_error("make the lookup read only"))?;
        let mut query = sqlx::query(&sql);
        for array in arrays {
            query = query.bind(array);
        }
        let rows = query
            .fetch_all(&mut *tx)
            .await
            .map_err(pg_error("read the online table"))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let key: Vec<String> = row
                .try_get("lookup_key")
                .map_err(pg_error("read a lookup key"))?;
            let value: Value = row
                .try_get("lookup_row")
                .map_err(pg_error("read a lookup row"))?;
            out.push((key, value));
        }
        tx.rollback().await.map_err(pg_error("end the lookup"))?;
        Ok(out)
    }
}
