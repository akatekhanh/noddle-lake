//! The control plane's AI channel (metastore `/internal/ai/v1`): every call
//! carries a fresh service token (`X-Lake-Gateway-Token`, signed with the
//! data-token key) and the caller's data token as the bearer. Nothing but
//! names and usage counts is sent: never a prompt, an answer or a key.
//! (Phase 13: the endpoint session also names inference tables with a
//! write token, and `trace-session` a traces table with a read token.)

use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::config::ServingConfig;
use crate::ports::{
    ConnectionInfo, ControlPlane, EndpointSession, IndexSession, InferenceTarget, TraceSession,
    UsageReport,
};
use lake_query_gateway::domain::token::sign_service;

/// Header that carries the gateway's service token.
pub const SERVICE_HEADER: &str = "x-lake-gateway-token";

pub struct AiChannel {
    http: reqwest::Client,
    base: String,
    key: Vec<u8>,
}

#[derive(Deserialize)]
struct ConnectionDto {
    id: Uuid,
    name: String,
    base_url: Option<String>,
}

#[derive(Deserialize)]
struct EndpointDto {
    principal: String,
    endpoint_id: Uuid,
    name: String,
    config: ServingConfig,
    connections: Vec<ConnectionDto>,
    #[serde(default)]
    groups: Vec<String>,
    #[serde(default)]
    inference: Option<InferenceDto>,
    /// Phase 17: the agent versions the endpoint serves.
    #[serde(default)]
    agents: Vec<ServedAgentDto>,
}

#[derive(Deserialize)]
struct ServedAgentDto {
    served_entity: String,
    model: String,
    version: i64,
    config: crate::domain::agents::AgentSpec,
}

/// The configuration with each served agent's definition on its entity.
fn with_agents(mut config: ServingConfig, agents: Vec<ServedAgentDto>) -> ServingConfig {
    for a in agents {
        if let Some(e) = config
            .served_entities
            .iter_mut()
            .find(|e| e.name == a.served_entity)
        {
            let mut spec = a.config;
            spec.model = a.model;
            spec.version = a.version;
            e.agent = Some(spec);
        }
    }
    config
}

#[derive(Deserialize)]
struct InferenceDto {
    payload_table: Option<String>,
    traces_table: Option<String>,
    catalog_token: String,
}

#[derive(Deserialize)]
struct TraceSessionDto {
    principal: String,
    endpoint_id: Uuid,
    traces_table: String,
    traces_table_id: Uuid,
    catalog_token: String,
}

#[derive(Deserialize)]
struct IndexDto {
    principal: String,
    index_id: Uuid,
    table_id: Uuid,
    table: String,
    catalog: String,
    primary_key: String,
    text_column: Option<String>,
    embedding_endpoint: Option<String>,
    embedding_dimension: Option<u32>,
    catalog_token: String,
}

#[derive(Serialize)]
struct UsageDto<'a> {
    endpoint: &'a str,
    request_id: Uuid,
    served_entity: Option<&'a str>,
    at: i64,
    input_tokens: i64,
    output_tokens: i64,
    latency_ms: i64,
    status: &'a str,
}

#[derive(Deserialize)]
struct ErrorDto {
    #[serde(default)]
    message: String,
}

fn unavailable(e: reqwest::Error) -> AiError {
    AiError::Unavailable(format!("control plane: {}", e.without_url()))
}

impl AiChannel {
    /// `base` is the metastore's base URL; `key` the data-token key.
    pub fn new(http: reqwest::Client, base: &str, key: Vec<u8>) -> Self {
        Self {
            http,
            base: format!("{}/internal/ai/v1", base.trim_end_matches('/')),
            key,
        }
    }

    pub(super) async fn post<B: Serialize + Sync, A: DeserializeOwned>(
        &self,
        path: &str,
        data_token: &str,
        body: &B,
    ) -> Result<Option<A>, AiError> {
        let now = chrono::Utc::now().timestamp();
        let service = sign_service(&self.key, now)
            .map_err(|_| AiError::Unavailable("cannot sign the service token".into()))?;
        let response = self
            .http
            .post(format!("{}/{path}", self.base))
            .header(SERVICE_HEADER, service)
            .bearer_auth(data_token)
            .json(body)
            .send()
            .await
            .map_err(unavailable)?;
        let status = response.status();
        if status == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if status.is_success() {
            return Ok(Some(response.json().await.map_err(unavailable)?));
        }
        let message = response
            .json::<ErrorDto>()
            .await
            .map(|e| e.message)
            .unwrap_or_default();
        Err(match status {
            StatusCode::UNAUTHORIZED => AiError::Unauthenticated(message),
            StatusCode::FORBIDDEN => AiError::PermissionDenied(message),
            StatusCode::NOT_FOUND => AiError::NotFound(message),
            StatusCode::BAD_REQUEST if message.starts_with("FAILED_PRECONDITION") => {
                AiError::FailedPrecondition(message)
            }
            StatusCode::BAD_REQUEST => AiError::Invalid(message),
            other => AiError::Unavailable(format!("control plane {path} answered {other}")),
        })
    }
}

fn missing(path: &str) -> AiError {
    AiError::Unavailable(format!("control plane {path} answered no body"))
}

#[async_trait::async_trait]
impl ControlPlane for AiChannel {
    async fn endpoint_session(
        &self,
        data_token: &str,
        name: &str,
    ) -> Result<EndpointSession, AiError> {
        let path = "endpoint-session";
        let body = serde_json::json!({ "name": name });
        let d: EndpointDto = self
            .post(path, data_token, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(EndpointSession {
            principal: d.principal,
            endpoint_id: d.endpoint_id,
            name: d.name,
            config: with_agents(d.config, d.agents),
            connections: d
                .connections
                .into_iter()
                .map(|c| ConnectionInfo {
                    id: c.id,
                    name: c.name,
                    base_url: c.base_url,
                })
                .collect(),
            groups: d.groups,
            inference: d.inference.map(|i| InferenceTarget {
                payload_table: i.payload_table,
                traces_table: i.traces_table,
                catalog_token: i.catalog_token,
            }),
        })
    }

    async fn trace_session(&self, data_token: &str, name: &str) -> Result<TraceSession, AiError> {
        let path = "trace-session";
        let body = serde_json::json!({ "name": name });
        let d: TraceSessionDto = self
            .post(path, data_token, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(TraceSession {
            principal: d.principal,
            endpoint_id: d.endpoint_id,
            traces_table: d.traces_table,
            traces_table_id: d.traces_table_id,
            catalog_token: d.catalog_token,
        })
    }

    async fn index_session(&self, data_token: &str, name: &str) -> Result<IndexSession, AiError> {
        let path = "index-session";
        let body = serde_json::json!({ "name": name });
        let d: IndexDto = self
            .post(path, data_token, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(IndexSession {
            principal: d.principal,
            index_id: d.index_id,
            table_id: d.table_id,
            table: d.table,
            catalog: d.catalog,
            primary_key: d.primary_key,
            text_column: d.text_column,
            embedding_endpoint: d.embedding_endpoint,
            embedding_dimension: d.embedding_dimension,
            catalog_token: d.catalog_token,
        })
    }

    async fn report_usage(&self, data_token: &str, r: &UsageReport) -> Result<(), AiError> {
        let body = UsageDto {
            endpoint: &r.endpoint,
            request_id: r.request_id,
            served_entity: r.served_entity.as_deref(),
            at: r.at,
            input_tokens: r.input_tokens,
            output_tokens: r.output_tokens,
            latency_ms: r.latency_ms,
            status: &r.status,
        };
        let _: Option<serde_json::Value> = self.post("usage", data_token, &body).await?;
        Ok(())
    }
}
