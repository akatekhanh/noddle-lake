//! A data plane's gateways as a browser or an app calls them, with a data
//! token: warehouse statements, database credentials and secrets on the
//! query gateway; chat, embeddings and vector search on the AI gateway.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// One gateway (query or AI) and the caller's data token.
pub struct Gateway {
    pub base: String,
    pub token: String,
    http: reqwest::Client,
}

impl Gateway {
    pub fn new(base: &str, token: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            http: reqwest::Client::new(),
        }
    }

    /// `path` starts after `/api`; returns the status and the raw text.
    pub async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, String)> {
        let url = format!("{}/api{path}", self.base);
        let mut rb = self
            .http
            .request(method.parse()?, &url)
            .bearer_auth(&self.token);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let resp = rb.send().await.with_context(|| format!("{method} {url}"))?;
        let status = resp.status().as_u16();
        Ok((status, resp.text().await?))
    }

    /// Like `raw`, with the body parsed (a string when it is not JSON).
    pub async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value)> {
        let (s, text) = self.raw(method, path, body).await?;
        Ok((
            s,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        ))
    }

    // --- warehouse statements (query gateway) ---

    /// executeStatement: (status, body).
    pub async fn execute(
        &self,
        warehouse: &str,
        sql: &str,
        wait_seconds: u32,
    ) -> Result<(u16, Value)> {
        let body = json!({
            "warehouse_id": warehouse,
            "statement": sql,
            "wait_seconds": wait_seconds,
        });
        self.call("POST", "/1.0/lake/statements", Some(body)).await
    }

    pub async fn statement(&self, id: &str) -> Result<(u16, Value)> {
        self.call("GET", &format!("/1.0/lake/statements/{id}"), None)
            .await
    }

    pub async fn cancel(&self, id: &str) -> Result<(u16, Value)> {
        let path = format!("/1.0/lake/statements/{id}/cancel");
        self.call("POST", &path, None).await
    }

    pub async fn profile(&self, id: &str) -> Result<(u16, Value)> {
        let path = format!("/1.0/lake/statements/{id}/profile");
        self.call("GET", &path, None).await
    }

    /// Polls getStatement until it is no longer pending or running.
    pub async fn wait_statement(&self, id: &str, timeout: Duration) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        loop {
            let (s, v) = self.statement(id).await?;
            if s != 200 {
                bail!("getStatement {id}: HTTP {s} {v}");
            }
            if !matches!(v["status"].as_str(), Some("pending" | "running")) {
                return Ok(v);
            }
            if Instant::now() > deadline {
                bail!("statement {id} still {} after {timeout:?}", v["status"]);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// executeStatement that must be accepted, then polled to its end.
    pub async fn run(&self, warehouse: &str, sql: &str) -> Result<Value> {
        let (s, v) = self.execute(warehouse, sql, 0).await?;
        if s != 200 {
            bail!("executeStatement {sql}: HTTP {s} {v}");
        }
        let id = v["statement_id"].as_str().context("statement_id")?;
        self.wait_statement(id, Duration::from_secs(180)).await
    }

    // --- secrets and database credentials (query gateway) ---

    /// putSecret: (status, body).
    pub async fn put_secret(&self, scope_id: &str, key: &str, value: &str) -> Result<(u16, Value)> {
        let path = format!("/1.0/lake/secret-scopes/{scope_id}/secrets");
        let body = json!({ "key": key, "value": value });
        self.call("PUT", &path, Some(body)).await
    }

    /// putConnectionSecrets: (status, body).
    pub async fn put_connection_secrets(&self, name: &str, options: Value) -> Result<(u16, Value)> {
        let path = format!("/1.0/lake/connections/{name}/secret-options");
        self.call("PUT", &path, Some(json!({ "options": options })))
            .await
    }

    /// generateDatabaseCredential: (status, body).
    pub async fn database_credential(&self, instance: &str) -> Result<(u16, Value)> {
        let path = format!("/1.0/lake/database-instances/{instance}/credentials");
        self.call("POST", &path, Some(json!({}))).await
    }

    // --- AI gateway ---

    /// createChatCompletion: (status, raw text; SSE when `stream`).
    pub async fn chat(&self, model: &str, prompt: &str, stream: bool) -> Result<(u16, String)> {
        let body = json!({
            "model": model,
            "stream": stream,
            "messages": [{ "role": "user", "content": prompt }],
        });
        self.raw("POST", "/1.0/ai/v1/chat/completions", Some(body))
            .await
    }

    /// createEmbeddings: (status, body).
    pub async fn embeddings(&self, model: &str, input: &str) -> Result<(u16, Value)> {
        let body = json!({ "model": model, "input": input });
        self.call("POST", "/1.0/ai/v1/embeddings", Some(body)).await
    }

    /// queryVectorIndex by text: (status, body).
    pub async fn query_index(&self, index: &str, text: &str, k: u32) -> Result<(u16, Value)> {
        let path = format!("/1.0/ai/vector-search/indexes/{index}/query");
        let body = json!({ "query_text": text, "num_results": k });
        self.call("POST", &path, Some(body)).await
    }
}
