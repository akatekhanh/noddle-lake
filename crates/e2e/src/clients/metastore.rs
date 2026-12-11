//! The metastore HTTP API (UC + Iceberg REST) as one dev principal.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

pub struct Api {
    pub base: String,
    pub token: String,
    http: reqwest::Client,
}

impl Api {
    /// `token` is the full bearer value, e.g. `dev:alice` or `devjob:alice`.
    pub fn new(base: &str, token: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            http: reqwest::Client::new(),
        }
    }

    /// `path` starts after `/api`, e.g. `/2.1/unity-catalog/catalogs`.
    pub async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Value)> {
        let url = format!("{}/api{path}", self.base);
        let mut rb = self
            .http
            .request(method.parse()?, &url)
            .bearer_auth(&self.token);
        for (k, v) in headers {
            rb = rb.header(*k, *v);
        }
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let resp = rb.send().await.with_context(|| format!("{method} {url}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        Ok((
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        ))
    }

    async fn expect_ok(&self, method: &str, path: &str, body: Value) -> Result<Value> {
        let (s, v) = self.call(method, path, Some(body), &[]).await?;
        if !(200..300).contains(&s) {
            bail!("{method} {path}: HTTP {s} {v}");
        }
        Ok(v)
    }

    pub async fn create_catalog(&self, name: &str) -> Result<Value> {
        self.expect_ok(
            "POST",
            "/2.1/unity-catalog/catalogs",
            json!({ "name": name }),
        )
        .await
    }

    pub async fn create_schema(&self, catalog: &str, name: &str) -> Result<Value> {
        self.expect_ok(
            "POST",
            "/2.1/unity-catalog/schemas",
            json!({ "name": name, "catalog_name": catalog }),
        )
        .await
    }

    /// PATCH permissions, adding privileges (UC spelling, e.g. "USE CATALOG").
    pub async fn grant(
        &self,
        securable_type: &str,
        full_name: &str,
        principal: &str,
        privileges: &[&str],
    ) -> Result<Value> {
        let body = json!({ "changes": [{ "principal": principal, "add": privileges }] });
        self.expect_ok(
            "PATCH",
            &format!("/2.1/unity-catalog/permissions/{securable_type}/{full_name}"),
            body,
        )
        .await
    }

    pub async fn get_table(&self, full_name: &str) -> Result<(u16, Value)> {
        self.call(
            "GET",
            &format!("/2.1/unity-catalog/tables/{full_name}"),
            None,
            &[],
        )
        .await
    }

    /// POST temporary-table-credentials for a table id.
    pub async fn table_credentials(&self, table_id: &str, operation: &str) -> Result<(u16, Value)> {
        let body = json!({ "table_id": table_id, "operation": operation });
        self.call(
            "POST",
            "/2.1/unity-catalog/temporary-table-credentials",
            Some(body),
            &[],
        )
        .await
    }

    /// Iceberg REST loadTable with vended credentials.
    pub async fn load_table(
        &self,
        catalog: &str,
        schema: &str,
        table: &str,
    ) -> Result<(u16, Value)> {
        let path = format!(
            "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}"
        );
        self.call(
            "GET",
            &path,
            None,
            &[("X-Iceberg-Access-Delegation", "vended-credentials")],
        )
        .await
    }
}
