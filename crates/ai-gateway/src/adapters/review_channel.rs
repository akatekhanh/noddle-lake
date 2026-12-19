//! The AI channel's review and dataset sessions (phase 17, metastore
//! `/internal/ai/v1/review-session` and `dataset-session`): names and
//! tokens only - never a label or an example.

use serde::Deserialize;
use uuid::Uuid;

use super::control::AiChannel;
use crate::domain::AiError;
use crate::ports::agents::{DatasetSession, ReviewControl, ReviewSession};

#[derive(Deserialize)]
struct ReviewDto {
    principal: String,
    endpoint: String,
    assessments_table: Option<String>,
    assessments_table_id: Option<Uuid>,
    writer_token: Option<String>,
    reader_token: String,
}

#[derive(Deserialize)]
struct DatasetDto {
    principal: String,
    table: String,
    table_id: Uuid,
    columns: Vec<String>,
    catalog_token: String,
}

fn missing(path: &str) -> AiError {
    AiError::Unavailable(format!("control plane {path} answered no body"))
}

#[async_trait::async_trait]
impl ReviewControl for AiChannel {
    async fn review_session(
        &self,
        data_token: &str,
        endpoint: &str,
        create: bool,
    ) -> Result<ReviewSession, AiError> {
        let path = "review-session";
        let body = serde_json::json!({ "name": endpoint, "create": create });
        let d: ReviewDto = self
            .post(path, data_token, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(ReviewSession {
            principal: d.principal,
            endpoint: d.endpoint,
            assessments_table: d.assessments_table,
            assessments_table_id: d.assessments_table_id,
            writer_token: d.writer_token,
            reader_token: d.reader_token,
        })
    }

    async fn dataset_session(
        &self,
        data_token: &str,
        table: &str,
    ) -> Result<DatasetSession, AiError> {
        let path = "dataset-session";
        let body = serde_json::json!({ "table": table });
        let d: DatasetDto = self
            .post(path, data_token, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(DatasetSession {
            principal: d.principal,
            table: d.table,
            table_id: d.table_id,
            columns: d.columns,
            catalog_token: d.catalog_token,
        })
    }
}
