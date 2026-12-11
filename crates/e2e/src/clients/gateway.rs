//! The query gateway as a browser calls it: a data token and a SQL string.

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// POST /api/1.0/lake/query; returns the status and the raw body text, so
/// tests can also scan what a browser would receive.
pub async fn query(base: &str, token: &str, sql: &str) -> Result<(u16, String)> {
    let response = reqwest::Client::new()
        .post(format!("{}/api/1.0/lake/query", base.trim_end_matches('/')))
        .bearer_auth(token)
        .json(&json!({ "sql": sql }))
        .send()
        .await
        .context("query gateway unreachable")?;
    let status = response.status().as_u16();
    Ok((status, response.text().await?))
}

/// The body as JSON (Null when it is not JSON).
pub fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}
