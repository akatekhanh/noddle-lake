//! The MCP server's reach into the platform (phase 16), over HTTP, always
//! with the caller's own token:
//!
//! - createDataToken on the metastore, as a personal access token's (or
//!   OAuth or platform token's) principal;
//! - the AI channel's catalog session (`catalog-session`, through the SQL
//!   assistant's channel);
//! - listFunctions / getFunction on the catalog API and listVectorIndexes,
//!   listComputes and getQaSpace on the metastore, with that catalog token
//!   (the catalog's and control plane's own trimming applies);
//! - executeStatement (then getStatement until it ends, cancelStatement
//!   past the deadline) on the query gateway with the data token;
//! - createQaConversation and askQaSpace on this AI gateway's own HTTP API
//!   with the data token (the Q&A spaces module is reached only that way).
//!
//! Only names and the tokens go to the control plane; statements, results,
//! questions and answers stay between the data plane's services.

use std::sync::Arc;
use std::time::Duration;

use reqwest::{RequestBuilder, Response, StatusCode, Url};
use serde_json::{Value, json};
use uuid::Uuid;

pub use super::mcp_config::McpConfig;
use super::mcp_wire::{outcome, space_answer};
use crate::domain::AiError;
use crate::ports::assistant::AssistantControl;
use crate::ports::mcp::{McpBackend, SpaceAnswer, StatementOutcome, StatementRequest};

/// Seconds executeStatement waits before answering a running statement.
const WAIT_SECONDS: u32 = 30;
/// How long a statement may run before it is cancelled.
const STATEMENT_DEADLINE: Duration = Duration::from_secs(120);
const POLL_EVERY: Duration = Duration::from_millis(500);
/// Most bytes of a Q&A answer's event stream read.
const MAX_EVENT_BYTES: usize = 1 << 20;
/// Most functions one listing reads.
const MAX_LISTED: u32 = 200;

pub struct HttpMcpBackend {
    http: reqwest::Client,
    config: McpConfig,
    /// The AI channel's catalog session (shared with the SQL assistant).
    sessions: Arc<dyn AssistantControl>,
}

fn unavailable(what: &str, e: reqwest::Error) -> AiError {
    AiError::Unavailable(format!("{what}: {}", e.without_url()))
}

/// An error answer as the gateway's error: the UC-style body's message,
/// by status.
async fn refusal(what: &str, response: Response) -> AiError {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    match status {
        StatusCode::UNAUTHORIZED => AiError::Unauthenticated(if message.is_empty() {
            "UNAUTHENTICATED: the token was refused".into()
        } else {
            message
        }),
        StatusCode::FORBIDDEN => AiError::PermissionDenied(message),
        StatusCode::NOT_FOUND => AiError::NotFound(message),
        StatusCode::TOO_MANY_REQUESTS => AiError::ResourceExhausted(message),
        StatusCode::BAD_REQUEST if message.starts_with("FAILED_PRECONDITION") => {
            AiError::FailedPrecondition(message)
        }
        StatusCode::BAD_REQUEST => AiError::Invalid(message),
        other => AiError::Unavailable(format!("{what} answered {other}")),
    }
}

impl HttpMcpBackend {
    pub fn new(
        http: reqwest::Client,
        config: McpConfig,
        sessions: Arc<dyn AssistantControl>,
    ) -> Self {
        Self {
            http,
            config,
            sessions,
        }
    }

    fn url(base: &str, segments: &[&str]) -> Result<Url, AiError> {
        let bad = || AiError::Unavailable(format!("the URL {base} is not valid"));
        let mut url = Url::parse(base).map_err(|_| bad())?;
        url.path_segments_mut()
            .map_err(|()| bad())?
            .extend(segments);
        Ok(url)
    }

    async fn send(&self, what: &str, req: RequestBuilder) -> Result<Response, AiError> {
        req.send().await.map_err(|e| unavailable(what, e))
    }

    /// A read as the caller: the JSON, or None when it may not see it.
    async fn read(&self, url: Url, token: &str) -> Result<Option<Value>, AiError> {
        let response = self
            .send("control plane", self.http.get(url).bearer_auth(token))
            .await?;
        match response.status() {
            s if s.is_success() => Ok(Some(
                response
                    .json()
                    .await
                    .map_err(|e| unavailable("control plane", e))?,
            )),
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::METHOD_NOT_ALLOWED => {
                Ok(None)
            }
            _ => Err(refusal("control plane", response).await),
        }
    }

    async fn list(&self, url: Url, token: &str, key: &str) -> Result<Vec<Value>, AiError> {
        Ok(self
            .read(url, token)
            .await?
            .and_then(|v| v.get(key).and_then(Value::as_array).cloned())
            .unwrap_or_default())
    }

    async fn post_json(
        &self,
        what: &str,
        url: Url,
        token: &str,
        body: &Value,
    ) -> Result<Value, AiError> {
        let response = self
            .send(what, self.http.post(url).bearer_auth(token).json(body))
            .await?;
        if !response.status().is_success() {
            return Err(refusal(what, response).await);
        }
        response.json().await.map_err(|e| unavailable(what, e))
    }

    async fn statement(&self, token: &str, id: &str, cancel: bool) -> Result<Value, AiError> {
        let base = &self.config.query_gateway_url;
        if cancel {
            let url = Self::url(base, &["api", "1.0", "lake", "statements", id, "cancel"])?;
            return self
                .post_json("query gateway", url, token, &json!({}))
                .await;
        }
        let url = Self::url(base, &["api", "1.0", "lake", "statements", id])?;
        let response = self
            .send("query gateway", self.http.get(url).bearer_auth(token))
            .await?;
        if !response.status().is_success() {
            return Err(refusal("query gateway", response).await);
        }
        response
            .json()
            .await
            .map_err(|e| unavailable("query gateway", e))
    }

    /// A Q&A call on this gateway: a refusal JSON maps as usual; a 404
    /// without one means the gateway has no Q&A spaces module.
    async fn qa_post(&self, url: Url, token: &str, body: &Value) -> Result<Response, AiError> {
        let response = self
            .send(
                "Q&A spaces",
                self.http.post(url).bearer_auth(token).json(body),
            )
            .await?;
        if response.status().is_success() {
            return Ok(response);
        }
        if response.status() == StatusCode::NOT_FOUND {
            let body: Value = response.json().await.unwrap_or(Value::Null);
            let message = body
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            return Err(if body.get("error_code").is_some() {
                AiError::NotFound(message.to_string())
            } else {
                AiError::FailedPrecondition(
                    "FAILED_PRECONDITION: this AI gateway does not serve Q&A spaces yet.".into(),
                )
            });
        }
        Err(refusal("Q&A spaces", response).await)
    }
}

#[async_trait::async_trait]
impl McpBackend for HttpMcpBackend {
    async fn data_token(&self, bearer: &str) -> Result<String, AiError> {
        let url = Self::url(
            &self.config.metastore_url,
            &["api", "1.0", "lake", "data-tokens"],
        )?;
        let body = self
            .post_json("control plane", url, bearer, &json!({ "ttl_seconds": 900 }))
            .await?;
        body.get("token")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| AiError::Unavailable("createDataToken answered no token".into()))
    }

    async fn catalog_token(&self, data_token: &str) -> Result<Option<String>, AiError> {
        self.sessions.catalog_token(data_token).await
    }

    async fn functions(
        &self,
        ct: &str,
        catalog: &str,
        schema: &str,
    ) -> Result<Vec<Value>, AiError> {
        let mut url = Self::url(&self.config.uc_url, &["functions"])?;
        url.query_pairs_mut()
            .append_pair("catalog_name", catalog)
            .append_pair("schema_name", schema)
            .append_pair("max_results", &MAX_LISTED.to_string());
        self.list(url, ct, "functions").await
    }

    async fn function(&self, ct: &str, full_name: &str) -> Result<Option<Value>, AiError> {
        let url = Self::url(&self.config.uc_url, &["functions", full_name])?;
        self.read(url, ct).await
    }

    async fn effective(
        &self,
        ct: &str,
        securable_type: &str,
        full_name: &str,
    ) -> Result<Option<Value>, AiError> {
        let segments = ["effective-permissions", securable_type, full_name];
        let url = Self::url(&self.config.uc_url, &segments)?;
        self.read(url, ct).await
    }

    async fn indexes(&self, ct: &str) -> Result<Vec<Value>, AiError> {
        let url = Self::url(
            &self.config.metastore_url,
            &["api", "1.0", "lake", "vector-search", "indexes"],
        )?;
        self.list(url, ct, "indexes").await
    }

    async fn warehouses(&self, ct: &str) -> Result<Vec<Value>, AiError> {
        let mut url = Self::url(
            &self.config.metastore_url,
            &["api", "1.0", "lake", "computes"],
        )?;
        url.query_pairs_mut().append_pair("kind", "sql_warehouse");
        self.list(url, ct, "computes").await
    }

    async fn space(&self, ct: &str, id: Uuid) -> Result<Option<Value>, AiError> {
        let id = id.to_string();
        let url = Self::url(
            &self.config.metastore_url,
            &["api", "1.0", "lake", "qa-spaces", &id],
        )?;
        self.read(url, ct).await
    }

    async fn execute(
        &self,
        token: &str,
        req: &StatementRequest,
    ) -> Result<StatementOutcome, AiError> {
        let url = Self::url(
            &self.config.query_gateway_url,
            &["api", "1.0", "lake", "statements"],
        )?;
        let parameters: Vec<Value> = req
            .parameters
            .iter()
            .map(|p| json!({ "name": p.name, "value": p.value, "type": p.type_text }))
            .collect();
        let mut body = json!({
            "warehouse_id": req.warehouse_id,
            "statement": req.statement,
            "parameters": parameters,
            "row_limit": req.row_limit,
            "wait_seconds": WAIT_SECONDS,
        });
        if let Some(c) = &req.catalog {
            body["catalog"] = json!(c);
        }
        if let Some(s) = &req.schema {
            body["schema"] = json!(s);
        }
        let mut statement = self.post_json("query gateway", url, token, &body).await?;
        let started = tokio::time::Instant::now();
        loop {
            if let Some(done) = outcome(&statement) {
                return Ok(done);
            }
            let id = statement
                .get("statement_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if started.elapsed() > STATEMENT_DEADLINE {
                let _ = self.statement(token, &id, true).await;
                return Ok(StatementOutcome::Failed {
                    error_code: "DEADLINE_EXCEEDED".into(),
                    message: format!(
                        "the statement ran longer than {} s and was cancelled",
                        STATEMENT_DEADLINE.as_secs()
                    ),
                });
            }
            tokio::time::sleep(POLL_EVERY).await;
            statement = self.statement(token, &id, false).await?;
        }
    }

    async fn ask_space(
        &self,
        token: &str,
        space: Uuid,
        conversation: Option<Uuid>,
        question: &str,
    ) -> Result<SpaceAnswer, AiError> {
        let space = space.to_string();
        let base = &self.config.self_url;
        let conversation = match conversation {
            Some(c) => c,
            None => {
                let url = Self::url(
                    base,
                    &["api", "1.0", "ai", "qa-spaces", &space, "conversations"],
                )?;
                let title: String = question.chars().take(200).collect();
                let created: Value = self
                    .qa_post(url, token, &json!({ "title": title }))
                    .await?
                    .json()
                    .await
                    .map_err(|e| unavailable("Q&A spaces", e))?;
                created
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|i| i.parse().ok())
                    .ok_or_else(|| {
                        AiError::Unavailable("createQaConversation answered no id".into())
                    })?
            }
        };
        let cid = conversation.to_string();
        let url = Self::url(
            base,
            &[
                "api",
                "1.0",
                "ai",
                "qa-spaces",
                &space,
                "conversations",
                &cid,
                "messages",
            ],
        )?;
        let mut response = self
            .qa_post(url, token, &json!({ "content": question }))
            .await?;
        let mut text = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| unavailable("Q&A spaces", e))?
        {
            text.extend_from_slice(&chunk);
            if text.len() > MAX_EVENT_BYTES {
                break;
            }
        }
        Ok(space_answer(conversation, &String::from_utf8_lossy(&text)))
    }
}
