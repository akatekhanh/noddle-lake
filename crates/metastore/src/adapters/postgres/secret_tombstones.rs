//! SecretTombstones over `secret_namespace_deletions` as lake_scheduler
//! (migration 0021's scheduler policy): the deleted scopes and connections
//! of every account, for the query gateways' sweep.

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::ports::{SecretTombstone, SecretTombstones};
use lake_kernel::application::AppResult;

pub struct PgSecretTombstones {
    pool: PgPool,
}

impl PgSecretTombstones {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgSecretTombstones { pool }
    }
}

#[async_trait]
impl SecretTombstones for PgSecretTombstones {
    async fn after(
        &self,
        after: i64,
        account: Option<Uuid>,
        limit: usize,
    ) -> AppResult<Vec<SecretTombstone>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT seq, namespace FROM secret_namespace_deletions \
             WHERE seq > $1 AND ($2::uuid IS NULL OR account_id = $2) ORDER BY seq LIMIT $3",
        )
        .bind(after)
        .bind(account)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(seq, namespace)| SecretTombstone { seq, namespace })
            .collect())
    }
}
