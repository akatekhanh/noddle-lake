//! The SQL assistant's control plane and catalog adapter (phase 15).
//!
//! - Chat default: the query gateway channel's `POST ai-functions {}`
//!   (`/internal/gateway/v1`, service token + the caller's data token; the
//!   workspace's endpoint names only). A metastore without it has none.
//! - Catalog token: the AI channel's `POST catalog-session {}`
//!   (`/internal/ai/v1`): a short-lived catalog token for the data token's
//!   principal and workspace. A metastore without the route (404) mints
//!   none, and the assistant answers ungrounded.
//! - Metadata: the catalog's own getTable, listTables and getMetricView
//!   with that token, so its browse rules apply; NOT_FOUND and
//!   PERMISSION_DENIED both mean "not visible".
//!
//! Nothing but names and the tokens is sent; never a prompt or an answer.

use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde_json::Value;

use super::control::SERVICE_HEADER;
use crate::domain::AiError;
use crate::ports::assistant::{AssistantControl, CatalogReader};
use lake_query_gateway::domain::token::sign_service;

pub struct CatalogChannel {
    http: reqwest::Client,
    /// The metastore's base URL.
    metastore: String,
    /// The catalog API base (`…/api/2.1/unity-catalog`).
    catalog: String,
    key: Vec<u8>,
}

#[derive(Deserialize)]
struct DefaultsDto {
    #[serde(default)]
    chat_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct ErrorDto {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct SessionDto {
    catalog_token: String,
}

fn unavailable(what: &str, e: reqwest::Error) -> AiError {
    AiError::Unavailable(format!("{what}: {}", e.without_url()))
}

impl CatalogChannel {
    /// `metastore` is the metastore's base URL, `catalog` the catalog API
    /// base and `key` the data-token key (it signs the service token).
    pub fn new(http: reqwest::Client, metastore: &str, catalog: &str, key: Vec<u8>) -> Self {
        Self {
            http,
            metastore: metastore.trim_end_matches('/').to_string(),
            catalog: catalog.trim_end_matches('/').to_string(),
            key,
        }
    }

    /// An internal channel call; None when the metastore has no such route.
    async fn internal<A: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        data_token: &str,
    ) -> Result<Option<A>, AiError> {
        let now = chrono::Utc::now().timestamp();
        let service = sign_service(&self.key, now)
            .map_err(|_| AiError::Unavailable("cannot sign the service token".into()))?;
        let response = self
            .http
            .post(format!("{}{path}", self.metastore))
            .header(SERVICE_HEADER, service)
            .bearer_auth(data_token)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|e| unavailable("control plane", e))?;
        let status = response.status();
        if status.is_success() {
            let found = response
                .json()
                .await
                .map_err(|e| unavailable("control plane", e))?;
            return Ok(Some(found));
        }
        if matches!(
            status,
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
        ) {
            return Ok(None);
        }
        let message = response
            .json::<ErrorDto>()
            .await
            .map(|e| e.message)
            .unwrap_or_default();
        Err(match status {
            StatusCode::UNAUTHORIZED => AiError::Unauthenticated(message),
            StatusCode::FORBIDDEN => AiError::PermissionDenied(message),
            StatusCode::BAD_REQUEST if message.starts_with("FAILED_PRECONDITION") => {
                AiError::FailedPrecondition(message)
            }
            other => AiError::Unavailable(format!("control plane {path} answered {other}")),
        })
    }

    fn url(&self, segments: &[&str]) -> Result<Url, AiError> {
        let mut url = Url::parse(&self.catalog)
            .map_err(|_| AiError::Unavailable("the catalog URL is not valid".into()))?;
        url.path_segments_mut()
            .map_err(|()| AiError::Unavailable("the catalog URL is not valid".into()))?
            .extend(segments);
        Ok(url)
    }

    /// A catalog read: the JSON, or None when the caller may not see it.
    async fn read(&self, url: Url, token: &str) -> Result<Option<Value>, AiError> {
        let response = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| unavailable("catalog", e))?;
        match response.status() {
            s if s.is_success() => Ok(Some(
                response
                    .json()
                    .await
                    .map_err(|e| unavailable("catalog", e))?,
            )),
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::METHOD_NOT_ALLOWED => {
                Ok(None)
            }
            StatusCode::UNAUTHORIZED => Err(AiError::Unauthenticated(
                "UNAUTHENTICATED: the catalog token was refused".into(),
            )),
            other => Err(AiError::Unavailable(format!("catalog answered {other}"))),
        }
    }
}

#[async_trait::async_trait]
impl AssistantControl for CatalogChannel {
    async fn chat_default(&self, data_token: &str) -> Result<Option<String>, AiError> {
        let found: Option<DefaultsDto> = self
            .internal("/internal/gateway/v1/ai-functions", data_token)
            .await?;
        Ok(found
            .and_then(|d| d.chat_endpoint)
            .filter(|e| !e.is_empty()))
    }

    async fn catalog_token(&self, data_token: &str) -> Result<Option<String>, AiError> {
        let found: Option<SessionDto> = self
            .internal("/internal/ai/v1/catalog-session", data_token)
            .await?;
        Ok(found.map(|s| s.catalog_token))
    }
}

#[async_trait::async_trait]
impl CatalogReader for CatalogChannel {
    async fn table(&self, catalog_token: &str, full_name: &str) -> Result<Option<Value>, AiError> {
        self.read(self.url(&["tables", full_name])?, catalog_token)
            .await
    }

    async fn tables(
        &self,
        catalog_token: &str,
        catalog: &str,
        schema: &str,
        max: u32,
    ) -> Result<Vec<Value>, AiError> {
        let mut url = self.url(&["tables"])?;
        url.query_pairs_mut()
            .append_pair("catalog_name", catalog)
            .append_pair("schema_name", schema)
            .append_pair("max_results", &max.to_string());
        let found = self.read(url, catalog_token).await?;
        Ok(found
            .and_then(|v| v.get("tables").and_then(Value::as_array).cloned())
            .unwrap_or_default())
    }

    async fn metric_view(
        &self,
        catalog_token: &str,
        full_name: &str,
    ) -> Result<Option<Value>, AiError> {
        self.read(self.url(&["metric-views", full_name])?, catalog_token)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_escaped_path_segment() {
        let c = CatalogChannel::new(
            reqwest::Client::new(),
            "http://m/",
            "http://m/api/2.1/unity-catalog/",
            vec![],
        );
        let url = c.url(&["tables", "main.odd name/x.t"]).unwrap();
        assert_eq!(
            url.as_str(),
            "http://m/api/2.1/unity-catalog/tables/main.odd%20name%2Fx.t"
        );
    }
}
