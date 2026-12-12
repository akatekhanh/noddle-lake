//! Startup backfill of tuple subjects (migration 0007). Rows written before
//! 0007 name a principal but not the subject their tuple was written with;
//! this resolves each one once, as the write did: a group's display name is
//! that group, any other name a user. A grant that predates the group of
//! the same name was a user grant, so grants compare creation times.
//!
//! Idempotent (only NULL subjects are filled) and safe to run while another
//! metastore serves: it never changes a subject that is set.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{db_err, tenant_tx};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;
use lake_kernel::domain::tuple::{group_members, user};

/// (table, principal column, subject column): account-level rows.
const ACCOUNT_ROWS: [(&str, &str, &str); 2] = [
    ("workspace_members", "principal", "subject"),
    ("catalogs", "owner", "owner_subject"),
];

/// Workspace-level rows: row-level security shows them one workspace at a time.
const WORKSPACE_ROWS: [(&str, &str, &str); 2] = [
    ("job_acl", "principal", "subject"),
    ("database_instance_acl", "principal", "subject"),
];

type Groups = HashMap<String, (Uuid, DateTime<Utc>)>;

/// Fill every NULL subject of every account; returns how many rows changed.
pub async fn backfill_subjects(pool: &PgPool) -> AppResult<u64> {
    let accounts: Vec<(Uuid,)> = sqlx::query_as("SELECT id FROM accounts")
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    let mut changed = 0;
    for (account,) in accounts {
        changed += backfill_account(pool, account).await?;
    }
    if changed > 0 {
        tracing::info!(rows = changed, "backfilled tuple subjects (migration 0007)");
    }
    Ok(changed)
}

async fn backfill_account(pool: &PgPool, account_id: Uuid) -> AppResult<u64> {
    let tenant = Tenant {
        account_id,
        workspace_id: Uuid::nil(),
    };
    let mut tx = tenant_tx(pool, tenant).await?;
    let groups = groups(&mut tx).await?;
    let mut changed = fill_grants(&mut tx, &groups).await?;
    for (table, name, subject) in ACCOUNT_ROWS {
        changed += fill(&mut tx, (table, name, subject), &groups).await?;
    }
    let workspaces: Vec<(Uuid,)> = sqlx::query_as("SELECT id FROM workspaces")
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    for (workspace_id,) in workspaces {
        let tenant = Tenant {
            account_id,
            workspace_id,
        };
        let mut tx = tenant_tx(pool, tenant).await?;
        for (table, name, subject) in WORKSPACE_ROWS {
            changed += fill(&mut tx, (table, name, subject), &groups).await?;
        }
        tx.commit().await.map_err(db_err)?;
    }
    Ok(changed)
}

async fn groups(tx: &mut Transaction<'static, Postgres>) -> AppResult<Groups> {
    let rows: Vec<(Uuid, String, DateTime<Utc>)> =
        sqlx::query_as("SELECT id, display_name, created_at FROM groups")
            .fetch_all(&mut **tx)
            .await
            .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(id, name, created)| (name, (id, created)))
        .collect())
}

/// Principals of `table` whose subject is still NULL.
async fn unresolved(
    tx: &mut Transaction<'static, Postgres>,
    (table, name, subject): (&str, &str, &str),
) -> AppResult<Vec<String>> {
    let sql = format!("SELECT DISTINCT {name} FROM {table} WHERE {subject} IS NULL");
    let rows: Vec<(String,)> = sqlx::query_as(&sql)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(|(n,)| n).collect())
}

async fn fill(
    tx: &mut Transaction<'static, Postgres>,
    columns: (&str, &str, &str),
    groups: &Groups,
) -> AppResult<u64> {
    let (table, name, subject) = columns;
    let sql = format!("UPDATE {table} SET {subject} = $1 WHERE {name} = $2 AND {subject} IS NULL");
    let mut changed = 0;
    for principal in unresolved(tx, columns).await? {
        let resolved = match groups.get(&principal) {
            Some((id, _)) => group_members(*id),
            None => user(&principal),
        };
        let done = sqlx::query(&sql)
            .bind(resolved)
            .bind(&principal)
            .execute(&mut **tx)
            .await
            .map_err(db_err)?;
        changed += done.rows_affected();
    }
    Ok(changed)
}

/// Grants made before a same-name group existed went to the user.
async fn fill_grants(tx: &mut Transaction<'static, Postgres>, groups: &Groups) -> AppResult<u64> {
    let mut changed = 0;
    for principal in unresolved(tx, ("grants", "principal", "subject")).await? {
        let as_user = user(&principal);
        let (as_group, since) = match groups.get(&principal) {
            Some((id, created)) => (group_members(*id), Some(*created)),
            None => (as_user.clone(), None),
        };
        let done = sqlx::query(
            "UPDATE grants SET subject = CASE WHEN $3::timestamptz IS NOT NULL AND created_at >= $3 \
             THEN $1 ELSE $4 END WHERE principal = $2 AND subject IS NULL",
        )
        .bind(as_group)
        .bind(&principal)
        .bind(since)
        .bind(as_user)
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
        changed += done.rows_affected();
    }
    Ok(changed)
}
