//! AiFunctionRepository: workspace_ai_function_settings (migration 0038),
//! one row per workspace under the tenant's row-level security.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;

use super::{PgUnitOfWork, db_err};
use crate::domain::ai_functions::{AiFunctionDefaults, AiFunctionSettings};
use crate::ports::AiFunctionRepository;
use lake_kernel::application::AppResult;

type Row = (
    Option<String>,
    Option<String>,
    Json<BTreeMap<String, String>>,
    Option<String>,
    Option<DateTime<Utc>>,
);

#[async_trait]
impl AiFunctionRepository for PgUnitOfWork {
    async fn ai_function_settings(&mut self) -> AppResult<Option<AiFunctionSettings>> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT chat_endpoint, embedding_endpoint, task_endpoints, updated_by, updated_at \
             FROM workspace_ai_function_settings WHERE workspace_id = $1",
        )
        .bind(self.tenant.workspace_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(
            |(chat, embedding, Json(tasks), by, at)| AiFunctionSettings {
                defaults: AiFunctionDefaults {
                    chat_endpoint: chat,
                    embedding_endpoint: embedding,
                    task_endpoints: tasks,
                },
                updated_by: by,
                updated_at: at,
            },
        ))
    }

    async fn put_ai_function_settings(&mut self, s: &AiFunctionSettings) -> AppResult<()> {
        let d = &s.defaults;
        sqlx::query(
            "INSERT INTO workspace_ai_function_settings (account_id, workspace_id, \
                 chat_endpoint, embedding_endpoint, task_endpoints, updated_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (workspace_id) DO UPDATE SET chat_endpoint = EXCLUDED.chat_endpoint, \
                 embedding_endpoint = EXCLUDED.embedding_endpoint, \
                 task_endpoints = EXCLUDED.task_endpoints, \
                 updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(d.chat_endpoint.as_deref())
        .bind(d.embedding_endpoint.as_deref())
        .bind(Json(&d.task_endpoints))
        .bind(s.updated_by.as_deref())
        .bind(s.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
