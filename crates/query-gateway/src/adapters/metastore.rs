//! resolvePolicies on the metastore, called with the caller's own data
//! token (the gateway holds no credential of its own for it).

use crate::domain::policy::PolicyExpr;
use crate::ports::{PolicyError, PolicySource, ResolvedTable};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub struct Metastore {
    http: reqwest::Client,
    url: String,
}

impl Metastore {
    pub fn new(http: reqwest::Client, url: &str) -> Self {
        Self {
            http,
            url: format!(
                "{}/api/1.0/lake/policies/resolve",
                url.trim_end_matches('/')
            ),
        }
    }
}

#[derive(Serialize)]
struct ResolveBody<'a> {
    table_ids: &'a [Uuid],
}

#[derive(Deserialize)]
struct ResolvedDto {
    table_id: Uuid,
    select: bool,
    row_filter: Option<PolicyExpr>,
    #[serde(default)]
    column_masks: BTreeMap<String, PolicyExpr>,
}

#[derive(Deserialize)]
struct ResolveAnswer {
    tables: Vec<ResolvedDto>,
}

#[derive(Deserialize)]
struct ErrorDto {
    #[serde(default)]
    message: String,
}

#[async_trait::async_trait]
impl PolicySource for Metastore {
    async fn resolve(
        &self,
        data_token: &str,
        table_ids: &[Uuid],
    ) -> Result<Vec<ResolvedTable>, PolicyError> {
        let unavailable = |e: reqwest::Error| PolicyError::Unavailable(e.without_url().to_string());
        let response = self
            .http
            .post(&self.url)
            .bearer_auth(data_token)
            .json(&ResolveBody { table_ids })
            .send()
            .await
            .map_err(unavailable)?;
        let status = response.status();
        if !status.is_success() {
            let message = response
                .json::<ErrorDto>()
                .await
                .map(|e| e.message)
                .unwrap_or_default();
            return Err(match status {
                StatusCode::UNAUTHORIZED => PolicyError::Unauthenticated(message),
                StatusCode::FORBIDDEN => PolicyError::PermissionDenied(message),
                other => PolicyError::Unavailable(format!("resolvePolicies answered {other}")),
            });
        }
        let answer: ResolveAnswer = response.json().await.map_err(unavailable)?;
        Ok(answer
            .tables
            .into_iter()
            .map(|t| ResolvedTable {
                table_id: t.table_id,
                select: t.select,
                row_filter: t.row_filter,
                column_masks: t.column_masks,
            })
            .collect())
    }
}
