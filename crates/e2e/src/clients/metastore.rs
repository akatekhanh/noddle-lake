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

    pub async fn expect_ok(&self, method: &str, path: &str, body: Value) -> Result<Value> {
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

    /// submitJob for a `sql` job: the agent runs `sql` in `catalog` as the caller.
    pub async fn submit_sql_job(
        &self,
        catalog: &str,
        sql: &str,
        max_attempts: u32,
    ) -> Result<Value> {
        let body = json!({
            "kind": "sql",
            "max_attempts": max_attempts,
            "payload": { "catalog": catalog, "sql": sql },
        });
        self.expect_ok("POST", "/1.0/lake/jobs", body).await
    }

    pub async fn get_job(&self, id: &str) -> Result<Value> {
        let (s, v) = self
            .call("GET", &format!("/1.0/lake/jobs/{id}"), None, &[])
            .await?;
        if s != 200 {
            bail!("getJob {id}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// Polls getJob until `done` holds for it or `timeout` passes.
    pub async fn wait_job(
        &self,
        id: &str,
        timeout: std::time::Duration,
        done: impl Fn(&Value) -> bool,
    ) -> Result<Value> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let job = self.get_job(id).await?;
            if done(&job) {
                return Ok(job);
            }
            if std::time::Instant::now() > deadline {
                bail!("job {id} did not get there in {timeout:?}: {job}");
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    /// Waits for a terminal status.
    pub async fn wait_job_done(&self, id: &str, timeout: std::time::Duration) -> Result<Value> {
        self.wait_job(id, timeout, |j| {
            matches!(
                j["status"].as_str(),
                Some("succeeded" | "failed" | "cancelled")
            )
        })
        .await
    }

    /// createMart (202): records the mart and queues its first serve copy.
    pub async fn create_mart(&self, name: &str, source_table: &str) -> Result<Value> {
        let body = json!({ "name": name, "source_table": source_table });
        self.expect_ok("POST", "/1.0/lake/serving/marts", body)
            .await
    }

    pub async fn refresh_mart(&self, id: &str) -> Result<Value> {
        let path = format!("/1.0/lake/serving/marts/{id}/refresh");
        self.expect_ok("POST", &path, json!({})).await
    }

    /// createDataToken: {token, expires_at, gateway_url}.
    pub async fn data_token(&self) -> Result<Value> {
        self.expect_ok("POST", "/1.0/lake/data-tokens", json!({}))
            .await
    }

    /// setRowFilter on `full_name`.
    pub async fn set_row_filter(&self, full_name: &str, expression: &str) -> Result<Value> {
        let path = format!("/1.0/lake/tables/{full_name}/row-filter");
        self.expect_ok("PUT", &path, json!({ "expression": expression }))
            .await
    }

    pub async fn remove_row_filter(&self, full_name: &str) -> Result<Value> {
        let path = format!("/1.0/lake/tables/{full_name}/row-filter");
        let (s, v) = self.call("DELETE", &path, None, &[]).await?;
        if s != 200 {
            bail!("removeRowFilter {full_name}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// setColumnMask on one column of `full_name`.
    pub async fn set_column_mask(
        &self,
        full_name: &str,
        column: &str,
        expression: &str,
    ) -> Result<Value> {
        let path = format!("/1.0/lake/tables/{full_name}/column-masks/{column}");
        self.expect_ok("PUT", &path, json!({ "expression": expression }))
            .await
    }

    pub async fn remove_column_mask(&self, full_name: &str, column: &str) -> Result<Value> {
        let path = format!("/1.0/lake/tables/{full_name}/column-masks/{column}");
        let (s, v) = self.call("DELETE", &path, None, &[]).await?;
        if s != 200 {
            bail!("removeColumnMask {full_name}.{column}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// SCIM createGroup with `members` (principal names); admins only.
    pub async fn create_group(&self, name: &str, members: &[&str]) -> Result<Value> {
        let members: Vec<Value> = members.iter().map(|m| json!({ "value": m })).collect();
        let body = json!({ "displayName": name, "members": members });
        self.expect_ok("POST", "/2.0/preview/scim/v2/Groups", body)
            .await
    }
}
