//! ClickHouse over HTTP as the dev stack's admin (tests only read with it).

use anyhow::{Context, Result, bail};
use serde_json::Value;

pub struct ClickHouseAdmin {
    url: String,
    user: String,
    password: String,
    http: reqwest::Client,
}

impl ClickHouseAdmin {
    pub fn new(url: &str, user: &str, password: &str) -> Self {
        Self {
            url: url.to_string(),
            user: user.to_string(),
            password: password.to_string(),
            http: reqwest::Client::new(),
        }
    }

    /// Runs `sql` and returns the `data` rows of FORMAT JSON (objects).
    pub async fn rows(&self, sql: &str) -> Result<Vec<Value>> {
        let text = self.text(&format!("{sql} FORMAT JSON")).await?;
        let body: Value = serde_json::from_str(&text).context("ClickHouse JSON")?;
        Ok(body["data"].as_array().cloned().unwrap_or_default())
    }

    pub async fn text(&self, sql: &str) -> Result<String> {
        let response = self
            .http
            .post(&self.url)
            // 64-bit integers as numbers, so rows compare with DuckDB's JSON.
            .query(&[("output_format_json_quote_64bit_integers", "0")])
            .header("X-ClickHouse-User", &self.user)
            .header("X-ClickHouse-Key", &self.password)
            .body(sql.to_string())
            .send()
            .await
            .context("ClickHouse unreachable")?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            bail!("ClickHouse {status}: {text}");
        }
        Ok(text)
    }
}
