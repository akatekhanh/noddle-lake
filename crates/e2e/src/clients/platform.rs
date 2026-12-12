//! Phase-5 operations (business-spec tenancy, openapi x-planned-operations
//! phase-5 block): the platform API (`devplatform:<name>`), the account
//! summary and data-plane registrations (account admins), and a byoc
//! deployment's record pull and report push (`deployment:<token>`).

use super::metastore::Api;
use anyhow::{Result, bail};
use serde_json::{Value, json};

/// Path of listAccounts / createAccount.
pub const ACCOUNTS: &str = "/1.0/platform/accounts";
/// Path of getAccountSummary.
pub const ACCOUNT_SUMMARY: &str = "/1.0/lake/account";
/// Path of listDataPlaneRegistrations / registerDataPlane.
pub const REGISTRATIONS: &str = "/1.0/lake/account/data-planes/registrations";

/// Path of getAccount / updateAccount.
pub fn account(id: &str) -> String {
    format!("{ACCOUNTS}/{id}")
}

/// Path of updateDataPlaneAgents.
pub fn plane_agents(id: &str) -> String {
    format!("{REGISTRATIONS}/{id}/agents")
}

/// Path of getDeploymentRecord.
pub fn deployment_record(account_id: &str) -> String {
    format!("/1.0/platform/deployments/{account_id}/record")
}

/// Path of reportDeploymentHealth.
pub fn deployment_reports(account_id: &str) -> String {
    format!("/1.0/platform/deployments/{account_id}/reports")
}

/// A body of a DeploymentReport: health and usage only.
pub fn report_body(version: &str, workspace_count: i64) -> Value {
    json!({
        "version": version,
        "healthy": true,
        "workspace_count": workspace_count,
        "connected_agents": 0,
        "usage": { "job_seconds": 0 },
    })
}

impl Api {
    /// GET `path`, failing unless 200.
    pub async fn get_ok(&self, path: &str) -> Result<Value> {
        let (s, v) = self.call("GET", path, None, &[]).await?;
        if s != 200 {
            bail!("GET {path}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// createAccount: (status, body) so refusals can be asserted.
    pub async fn create_account(&self, body: Value) -> Result<(u16, Value)> {
        self.call("POST", ACCOUNTS, Some(body), &[]).await
    }

    /// getAccount (platform admins).
    pub async fn get_account(&self, id: &str) -> Result<Value> {
        self.get_ok(&account(id)).await
    }

    /// updateAccount: (status, body).
    pub async fn update_account(&self, id: &str, body: Value) -> Result<(u16, Value)> {
        self.call("PATCH", &account(id), Some(body), &[]).await
    }

    /// updateAccount that must succeed.
    pub async fn update_account_ok(&self, id: &str, body: Value) -> Result<Value> {
        let (s, v) = self.update_account(id, body).await?;
        if s != 200 {
            bail!("updateAccount {id}: HTTP {s} {v}");
        }
        Ok(v)
    }

    /// Every account listAccounts returns (all pages), optionally by status.
    pub async fn all_accounts(&self, status: Option<&str>) -> Result<Vec<Value>> {
        let mut accounts = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..1000 {
            let mut query: Vec<(&str, String)> = Vec::new();
            if let Some(s) = status {
                query.push(("status", s.to_string()));
            }
            if let Some(t) = &token {
                query.push(("page_token", t.clone()));
            }
            let (s, page) = self.get_with(ACCOUNTS, &query).await?;
            if s != 200 {
                bail!("listAccounts: HTTP {s} {page}");
            }
            if let Some(batch) = page["accounts"].as_array() {
                accounts.extend(batch.iter().cloned());
            }
            token = page["next_page_token"].as_str().map(String::from);
            if token.is_none() {
                return Ok(accounts);
            }
        }
        bail!("listAccounts returned more than 1000 pages")
    }

    /// getAccountSummary (the calling account, for its admins).
    pub async fn account_summary(&self) -> Result<Value> {
        self.get_ok(ACCOUNT_SUMMARY).await
    }

    /// registerDataPlane: (status, body).
    pub async fn register_data_plane(
        &self,
        name: &str,
        agent_identity: &str,
    ) -> Result<(u16, Value)> {
        let body = json!({ "name": name, "agent_identity": agent_identity });
        self.call("POST", REGISTRATIONS, Some(body), &[]).await
    }

    /// listDataPlaneRegistrations: the `data_planes` array.
    pub async fn data_plane_registrations(&self) -> Result<Vec<Value>> {
        let v = self.get_ok(REGISTRATIONS).await?;
        Ok(v["data_planes"].as_array().cloned().unwrap_or_default())
    }

    /// updateDataPlaneAgents: (status, body).
    pub async fn update_plane_agents(
        &self,
        plane_id: &str,
        add: &[&str],
        revoke: &[&str],
    ) -> Result<(u16, Value)> {
        let body = json!({ "add": add, "revoke": revoke });
        self.call("POST", &plane_agents(plane_id), Some(body), &[])
            .await
    }

    /// createWorkspace with a body of the caller's choice: (status, body).
    pub async fn try_create_workspace(&self, body: Value) -> Result<(u16, Value)> {
        self.call("POST", "/1.0/lake/workspaces", Some(body), &[])
            .await
    }

    /// listAccountWorkspaces: the `workspaces` array.
    pub async fn account_workspaces(&self) -> Result<Vec<Value>> {
        let v = self.get_ok("/1.0/lake/account/workspaces").await?;
        Ok(v["workspaces"].as_array().cloned().unwrap_or_default())
    }
}
