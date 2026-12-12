//! The TenantRecords port over PgTenantRecords (purge.rs): what the
//! account holds, the ids its authorization tuples can carry, the
//! deleted-secrets tombstone and the account's own tombstone.

use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use uuid::Uuid;

use super::db_err;
use super::purge::{PgTenantRecords, ident};
use crate::domain::oltp::database_of;
use crate::domain::platform_ops::purge_plan::{ForeignKey, PurgePlan, TenantTable};
use crate::ports::purge::{Holdings, PurgeAccount, PurgeInstance, TenantRecords};
use lake_kernel::application::AppResult;

/// Managed storage the account may hold.
const MANAGED_STORAGE: &str = "\
    SELECT storage_root FROM catalogs WHERE account_id = $1 AND connection_id IS NULL \
        AND database_instance_id IS NULL AND storage_root <> '' \
    UNION ALL SELECT storage_location FROM tables \
        WHERE account_id = $1 AND table_type = 'MANAGED' AND storage_location <> '' \
    UNION ALL SELECT spec->>'storage_location' FROM uc_objects WHERE account_id = $1 \
        AND ((kind = 'volume' AND spec->>'volume_type' = 'MANAGED') OR kind = 'registered_model') \
        AND coalesce(spec->>'storage_location', '') <> '' \
    UNION ALL SELECT location FROM storage_orphans WHERE account_id = $1 AND removed_at IS NULL";

/// The customer's storage, never touched.
const EXTERNAL_STORAGE: &str = "\
    SELECT spec->>'url' FROM uc_objects WHERE account_id = $1 AND kind = 'external_location' \
        AND coalesce(spec->>'url', '') <> '' \
    UNION ALL SELECT storage_location FROM tables \
        WHERE account_id = $1 AND table_type <> 'MANAGED' AND storage_location <> '' \
    UNION ALL SELECT spec->>'storage_location' FROM uc_objects WHERE account_id = $1 \
        AND kind = 'volume' AND spec->>'volume_type' = 'EXTERNAL' \
        AND coalesce(spec->>'storage_location', '') <> ''";

#[async_trait]
impl TenantRecords for PgTenantRecords {
    async fn schema(&self) -> AppResult<(Vec<TenantTable>, Vec<ForeignKey>)> {
        Ok((self.tables().await?, self.keys().await?))
    }

    async fn account(&self, id: Uuid) -> AppResult<Option<PurgeAccount>> {
        let row: Option<(Uuid, String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, name, deployment_mode, status, fga_store FROM accounts WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(id, name, mode, status, fga_store)| PurgeAccount {
            id,
            name,
            mode,
            status,
            fga_store,
        }))
    }

    async fn store_users(&self, store: &str, except: Uuid) -> AppResult<i64> {
        sqlx::query_scalar(
            "SELECT count(*) FROM accounts WHERE fga_store = $1 AND id <> $2 AND status <> 'deleted'",
        )
        .bind(store)
        .bind(except)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)
    }

    async fn holdings(&self, account: Uuid) -> AppResult<Holdings> {
        let mut tx = self.tx(account).await?;
        let workspaces: Vec<Uuid> = sqlx::query_scalar(
            "SELECT w.id FROM workspaces w WHERE w.account_id = $1 \
             ORDER BY w.id = (SELECT default_workspace_id FROM accounts WHERE id = $1) DESC, w.id",
        )
        .bind(account)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let instances: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, workspace_id FROM database_instances WHERE account_id = $1 ORDER BY id",
        )
        .bind(account)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let storage: Vec<String> = sqlx::query_scalar(MANAGED_STORAGE)
            .bind(account)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
        let external: Vec<String> = sqlx::query_scalar(EXTERNAL_STORAGE)
            .bind(account)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        let instances = instances
            .into_iter()
            .map(|(id, workspace_id)| PurgeInstance {
                id,
                workspace_id,
                database: database_of(id),
            })
            .collect();
        Ok(Holdings {
            workspaces,
            instances,
            storage,
            external,
        })
    }

    async fn object_ids(&self, account: Uuid) -> AppResult<BTreeSet<Uuid>> {
        // Tenant tables with a uuid `id`, and the alternate id service
        // principals are named by.
        let columns: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.relname::text, a.attname::text FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
             WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition \
               AND a.atttypid = 'uuid'::regtype \
               AND (a.attname = 'id' OR (c.relname = 'service_principals' AND a.attname = 'application_id')) \
               AND EXISTS (SELECT 1 FROM pg_attribute x WHERE x.attrelid = c.oid \
                           AND x.attname = 'account_id' AND NOT x.attisdropped) \
             ORDER BY 1, 2",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let mut tx = self.tx(account).await?;
        let mut ids = BTreeSet::new();
        for (table, column) in columns {
            let sql = format!(
                "SELECT {} FROM {} WHERE account_id = $1",
                ident(&column),
                ident(&table)
            );
            let found: Vec<Uuid> = sqlx::query_scalar(&sql)
                .bind(account)
                .fetch_all(&mut *tx)
                .await
                .map_err(db_err)?;
            ids.extend(found);
        }
        tx.commit().await.map_err(db_err)?;
        Ok(ids)
    }

    async fn counts(&self, account: Uuid, tables: &[String]) -> AppResult<BTreeMap<String, i64>> {
        self.count_rows(account, tables).await
    }

    async fn freeze(&self, account: Uuid) -> AppResult<()> {
        self.freeze_account(account).await
    }

    async fn shred_tombstone(&self, account: Uuid) -> AppResult<i64> {
        let namespace = format!("account-{account}");
        let mut tx = self.tx(account).await?;
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT min(seq) FROM secret_namespace_deletions WHERE account_id = $1 AND namespace = $2",
        )
        .bind(account)
        .bind(&namespace)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let seq = match existing {
            Some(seq) => seq,
            None => sqlx::query_scalar(
                "INSERT INTO secret_namespace_deletions (account_id, namespace) VALUES ($1, $2) \
                 RETURNING seq",
            )
            .bind(account)
            .bind(&namespace)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?,
        };
        tx.commit().await.map_err(db_err)?;
        Ok(seq)
    }

    async fn job_states(&self, account: Uuid, jobs: &[Uuid]) -> AppResult<Vec<(Uuid, String)>> {
        let mut tx = self.tx(account).await?;
        let states: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, status FROM jobs WHERE account_id = $1 AND id = ANY($2) ORDER BY id",
        )
        .bind(account)
        .bind(jobs)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(states)
    }

    async fn delete(&self, account: Uuid, plan: &PurgePlan) -> AppResult<BTreeMap<String, u64>> {
        self.delete_plan(account, plan).await
    }

    async fn tombstone(&self, account: Uuid) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET status = 'deleted', display_name = NULL, first_admin = NULL, \
                    fga_store = NULL, default_workspace_id = NULL, deployment_token_hash = NULL, \
                    reported_usage = NULL, updated_at = now() \
             WHERE id = $1",
        )
        .bind(account)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
