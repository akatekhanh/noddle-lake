//! Phase-4 operations of the metastore API: the audit log
//! (listAuditEvents, listWorkspaceAuditEvents), the system tables
//! (listSystemTables) and the workspace calls the audit tests set up with.

use super::metastore::Api;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// Path of listAuditEvents.
pub const ACCOUNT_EVENTS: &str = "/1.0/lake/audit-events";

/// Path of listWorkspaceAuditEvents for workspace `id`.
pub fn workspace_events(id: &str) -> String {
    format!("/1.0/lake/workspaces/{id}/audit-events")
}

/// `pairs` as a URL query string (percent-encoded), without the `?`.
pub fn query_string(pairs: &[(&str, String)]) -> Result<String> {
    let mut url = reqwest::Url::parse("http://query.invalid/")?;
    url.query_pairs_mut()
        .extend_pairs(pairs.iter().map(|(k, v)| (*k, v.as_str())));
    Ok(url.query().unwrap_or_default().to_string())
}

/// Most pages one listing may take before the test gives up on it.
const MAX_PAGES: usize = 1000;

impl Api {
    /// GET `path` with query parameters.
    pub async fn get_with(&self, path: &str, query: &[(&str, String)]) -> Result<(u16, Value)> {
        let full = if query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{}", query_string(query)?)
        };
        self.call("GET", &full, None, &[]).await
    }

    /// One page of audit events from `path` (account or workspace listing).
    pub async fn audit_page(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let (status, body) = self.get_with(path, query).await?;
        if status != 200 {
            bail!("GET {path}: HTTP {status} {body}");
        }
        Ok(body)
    }

    /// Every audit event `path` returns for `filters`, over all pages, in
    /// the order the server returns them (newest first).
    pub async fn all_audit_events(
        &self,
        path: &str,
        filters: &[(&str, String)],
    ) -> Result<Vec<Value>> {
        let mut events = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut query = filters.to_vec();
            if let Some(t) = &token {
                query.push(("page_token", t.clone()));
            }
            let page = self.audit_page(path, &query).await?;
            let batch = page["events"]
                .as_array()
                .with_context(|| format!("no events in {page}"))?;
            events.extend(batch.iter().cloned());
            token = page["next_page_token"].as_str().map(String::from);
            if token.is_none() {
                return Ok(events);
            }
        }
        bail!("{path} returned more than {MAX_PAGES} pages")
    }

    /// listSystemTables (account admins only).
    pub async fn system_tables(&self) -> Result<Value> {
        let (status, body) = self
            .call("GET", "/1.0/lake/system-tables", None, &[])
            .await?;
        if status != 200 {
            bail!("listSystemTables: HTTP {status} {body}");
        }
        Ok(body)
    }

    /// getCatalog.
    pub async fn get_catalog(&self, name: &str) -> Result<(u16, Value)> {
        let path = format!("/2.1/unity-catalog/catalogs/{name}");
        self.call("GET", &path, None, &[]).await
    }

    /// createWorkspace (account admins); the creator becomes its WORKSPACE_ADMIN.
    pub async fn create_workspace(&self, name: &str) -> Result<Value> {
        self.expect_ok("POST", "/1.0/lake/workspaces", json!({ "name": name }))
            .await
    }

    /// updateWorkspaceMembers: adds `roles` (MEMBER, WORKSPACE_ADMIN) to `principal`.
    pub async fn add_workspace_roles(
        &self,
        id: &str,
        principal: &str,
        roles: &[&str],
    ) -> Result<Value> {
        let body = json!({ "changes": [{ "principal": principal, "add": roles }] });
        let path = format!("/1.0/lake/workspaces/{id}/members");
        self.expect_ok("PATCH", &path, body).await
    }
}
