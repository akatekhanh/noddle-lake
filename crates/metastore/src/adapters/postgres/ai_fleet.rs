//! AiFleet over `vector_indexes` as lake_scheduler (migration 0017's
//! scheduler policy): which continuous indexes to look at, across tenants.

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::ports::AiFleet;
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

pub struct PgAiFleet {
    pool: PgPool,
}

impl PgAiFleet {
    pub fn new(pool: PgPool) -> Self {
        PgAiFleet { pool }
    }
}

#[async_trait]
impl AiFleet for PgAiFleet {
    async fn continuous_indexes(&self, limit: usize) -> AppResult<Vec<(Tenant, Uuid)>> {
        let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
            "SELECT account_id, workspace_id, id FROM vector_indexes \
             WHERE sync_mode = 'continuous' ORDER BY synced_at NULLS FIRST, id LIMIT $1",
        )
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(account_id, workspace_id, id)| {
                let tenant = Tenant {
                    account_id,
                    workspace_id,
                };
                (tenant, id)
            })
            .collect())
    }
}
