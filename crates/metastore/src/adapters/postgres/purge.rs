//! TenantRecords as lake_purger (migration account_purge, ADR-039): every
//! statement runs in a transaction with lake.account_id set, so the
//! purger's own policy (`account_id = lake_account()`, any workspace) is
//! what scopes it - the purge cannot reach another account's rows even
//! through a bug in the plan. The tenant tables and foreign keys are read
//! from the catalog, never listed by hand (domain purge_plan).
//!
//! Deletion runs in batches of BATCH rows, one transaction each, so a
//! large account never holds long locks; a crash between batches leaves a
//! consistent state that the next run continues from.

use std::collections::BTreeMap;

use anyhow::Context;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::db_err;
use crate::domain::platform_ops::purge_plan::{
    CREDENTIALS, ForeignKey, OnDelete, PurgePlan, TenantTable,
};
use lake_kernel::application::AppResult;

/// Rows per delete statement.
const BATCH: i64 = 5000;

/// The purger's pool: LAKE_DATABASE_URL_PURGER (login lake_purger), else
/// the superuser fallback LAKE_DATABASE_URL with SET ROLE lake_purger, else
/// none (the purge is off).
pub async fn open_purger() -> anyhow::Result<Option<PgPool>> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(url) = get("LAKE_DATABASE_URL_PURGER") {
        let opts: PgConnectOptions = url
            .parse()
            .context("LAKE_DATABASE_URL_PURGER is not a postgres URL")?;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.application_name("lake-metastore:purger"))
            .await
            .context("connecting with LAKE_DATABASE_URL_PURGER")?;
        let (role, privileged): (String, bool) = sqlx::query_as(
            "SELECT rolname::text, rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user",
        )
        .fetch_one(&pool)
        .await?;
        anyhow::ensure!(
            role == "lake_purger" && !privileged,
            "LAKE_DATABASE_URL_PURGER must log in as lake_purger (not {role})"
        );
        return Ok(Some(pool));
    }
    let Some(url) = get("LAKE_DATABASE_URL") else {
        return Ok(None);
    };
    let opts: PgConnectOptions = url.parse().context("LAKE_DATABASE_URL")?;
    // Only a superuser can SET ROLE lake_purger, and only once
    // dev/db-roles.sh made it; otherwise the purge is off rather than the
    // process failing to start.
    let mut conn = sqlx::PgConnection::connect_with(&opts).await?;
    let (exists, superuser): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_purger'), \
                current_setting('is_superuser') = 'on'",
    )
    .fetch_one(&mut conn)
    .await?;
    conn.close().await?;
    if !exists || !superuser {
        return Ok(None);
    }
    Ok(Some(
        super::logins::set_role_pool(opts, "SET ROLE lake_purger", 2).await?,
    ))
}

/// A catalog name, quoted.
pub(super) fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub struct PgTenantRecords {
    pub(super) pool: PgPool,
}

impl PgTenantRecords {
    /// `pool` must run as lake_purger (`open_purger`).
    pub fn new(pool: PgPool) -> Self {
        PgTenantRecords { pool }
    }

    /// A transaction scoped to `account` by the purger's policy.
    pub(super) async fn tx(&self, account: Uuid) -> AppResult<Transaction<'static, Postgres>> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        sqlx::query("SELECT set_config('lake.account_id', $1, true)")
            .bind(account.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        Ok(tx)
    }

    pub(super) async fn tables(&self) -> AppResult<Vec<TenantTable>> {
        let rows: Vec<(String, bool, bool, bool)> = sqlx::query_as(
            "SELECT c.relname::text, \
                    bool_or(a.attname = 'account_id'), bool_or(a.attname = 'workspace_id'), \
                    c.relrowsecurity AND c.relforcerowsecurity \
                    AND has_table_privilege('lake_purger', c.oid, 'SELECT, UPDATE, DELETE') \
                    AND EXISTS (SELECT 1 FROM pg_policy p WHERE p.polrelid = c.oid \
                                AND p.polname = 'purger' \
                                AND 'lake_purger'::regrole = ANY (p.polroles)) \
             FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
                  AND a.attname IN ('account_id', 'workspace_id') \
             WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition \
             GROUP BY c.oid, c.relname ORDER BY 1",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(name, account, workspace, covered)| TenantTable {
                name,
                has_account_id: account,
                has_workspace_id: workspace,
                purger_covered: covered,
            })
            .collect())
    }

    /// Foreign keys whose referenced table is in schema public; a child
    /// outside it is named `<schema>.<table>`.
    pub(super) async fn keys(&self) -> AppResult<Vec<ForeignKey>> {
        let rows: Vec<(String, String, String, Vec<String>, bool)> = sqlx::query_as(
            "SELECT CASE WHEN chn.nspname = 'public' THEN ch.relname::text \
                         ELSE chn.nspname || '.' || ch.relname END, \
                    pa.relname::text, con.confdeltype::text, \
                    array_agg(a.attname::text ORDER BY k.ord), bool_and(NOT a.attnotnull) \
             FROM pg_constraint con \
             JOIN pg_class ch ON ch.oid = con.conrelid \
             JOIN pg_namespace chn ON chn.oid = ch.relnamespace \
             JOIN pg_class pa ON pa.oid = con.confrelid \
             JOIN pg_namespace pn ON pn.oid = pa.relnamespace \
             CROSS JOIN LATERAL unnest(con.conkey) WITH ORDINALITY AS k(attnum, ord) \
             JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum \
             WHERE con.contype = 'f' AND pn.nspname = 'public' AND con.conparentid = 0 \
             GROUP BY con.oid, chn.nspname, ch.relname, pa.relname, con.confdeltype \
             ORDER BY 1, 2",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let mut keys = Vec::with_capacity(rows.len());
        for (child, parent, action, columns, nullable) in rows {
            let on_delete = match action.as_str() {
                "c" => OnDelete::Cascades,
                "n" => OnDelete::SetsNull,
                _ => OnDelete::Blocks,
            };
            keys.push(ForeignKey {
                child,
                columns,
                parent,
                nullable,
                on_delete,
            });
        }
        Ok(keys)
    }

    pub(super) async fn count_rows(
        &self,
        account: Uuid,
        tables: &[String],
    ) -> AppResult<BTreeMap<String, i64>> {
        let mut tx = self.tx(account).await?;
        let mut counts = BTreeMap::new();
        for table in tables {
            let sql = format!(
                "SELECT count(*) FROM {} WHERE account_id = $1",
                ident(table)
            );
            let n: i64 = sqlx::query_scalar(&sql)
                .bind(account)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
            counts.insert(table.clone(), n);
        }
        tx.commit().await.map_err(db_err)?;
        Ok(counts)
    }

    /// Set the plan's detached key columns to NULL, in one transaction.
    async fn detach(&self, account: Uuid, plan: &PurgePlan) -> AppResult<()> {
        let mut tx = self.tx(account).await?;
        for d in &plan.detach {
            let set: Vec<String> = d
                .columns
                .iter()
                .map(|c| format!("{} = NULL", ident(c)))
                .collect();
            let any: Vec<String> = d
                .columns
                .iter()
                .map(|c| format!("{} IS NOT NULL", ident(c)))
                .collect();
            let sql = format!(
                "UPDATE {} SET {} WHERE account_id = $1 AND ({})",
                ident(&d.table),
                set.join(", "),
                any.join(" OR ")
            );
            sqlx::query(&sql)
                .bind(account)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)
    }

    /// Delete the account's rows of one table, BATCH at a time.
    pub(super) async fn delete_table(&self, account: Uuid, table: &str) -> AppResult<u64> {
        let t = ident(table);
        let sql = format!(
            "DELETE FROM {t} WHERE account_id = $1 AND (tableoid, ctid) IN \
             (SELECT tableoid, ctid FROM {t} WHERE account_id = $1 LIMIT {BATCH})"
        );
        let mut total = 0;
        loop {
            let mut tx = self.tx(account).await?;
            let done = sqlx::query(&sql)
                .bind(account)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?
                .rows_affected();
            tx.commit().await.map_err(db_err)?;
            total += done;
            if done == 0 {
                return Ok(total);
            }
        }
    }

    pub(super) async fn delete_plan(
        &self,
        account: Uuid,
        plan: &PurgePlan,
    ) -> AppResult<BTreeMap<String, u64>> {
        self.detach(account, plan).await?;
        let mut deleted = BTreeMap::new();
        for table in &plan.order {
            let n = self.delete_table(account, table).await?;
            deleted.insert(table.clone(), n);
        }
        Ok(deleted)
    }

    /// Credentials first, then read-only, then pending jobs cancelled.
    pub(super) async fn freeze_account(&self, account: Uuid) -> AppResult<()> {
        for table in CREDENTIALS {
            self.delete_table(account, table).await?;
        }
        let mut tx = self.tx(account).await?;
        sqlx::query(
            "UPDATE accounts SET status = 'closing', updated_at = now() \
             WHERE id = $1 AND status IN ('trial', 'active', 'suspended')",
        )
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "UPDATE jobs SET status = 'cancelled', finished_at = now(), \
                    error = 'cancelled: the account is being deleted' \
             WHERE account_id = $1 AND status = 'pending'",
        )
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)
    }
}
