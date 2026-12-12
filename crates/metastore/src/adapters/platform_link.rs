//! A byoc deployment's link to the platform plane (offerings.byoc): it
//! pulls its account record (getDeploymentRecord) and pushes health
//! (reportDeploymentHealth) with `deployment:<token>`, the token read from
//! LAKE_DEPLOYMENT_TOKEN_FILE. Outbound only: the platform never connects
//! to a deployment.

use std::time::Duration;

use anyhow::Context;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::domain::tenancy::{Engine, Product, Quotas};
use crate::domain::{Account, AccountStatus, DeploymentMode};
use crate::ports::{HealthReport, PlatformLink};
use lake_kernel::application::{AppError, AppResult};

pub struct HttpPlatformLink {
    http: reqwest::Client,
    /// `<LAKE_PLATFORM_URL>/api/1.0/platform/deployments/<account id>`.
    base: String,
    token: String,
}

impl HttpPlatformLink {
    /// Reads the bare token from `token_file` (never logged).
    pub fn new(platform_url: &str, account: Uuid, token_file: &str) -> anyhow::Result<Self> {
        let token = std::fs::read_to_string(token_file)
            .with_context(|| format!("reading LAKE_DEPLOYMENT_TOKEN_FILE {token_file}"))?
            .trim()
            .to_string();
        anyhow::ensure!(!token.is_empty(), "LAKE_DEPLOYMENT_TOKEN_FILE is empty");
        let root = platform_url.trim_end_matches('/');
        let api = if root.ends_with("/api") {
            root.to_string()
        } else {
            format!("{root}/api")
        };
        Ok(HttpPlatformLink {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()?,
            base: format!("{api}/1.0/platform/deployments/{account}"),
            token,
        })
    }

    fn bearer(&self) -> String {
        format!("Bearer deployment:{}", self.token)
    }
}

fn refused(status: reqwest::StatusCode) -> AppError {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        AppError::Unauthenticated("the platform refused this deployment's token".into())
    } else {
        AppError::internal(format!("the platform answered HTTP {status}"))
    }
}

fn millis(v: &Value) -> Option<DateTime<Utc>> {
    v.as_i64().and_then(DateTime::from_timestamp_millis)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(String::from)
}

/// The openapi Account a deployment receives.
pub fn parse_account(v: &Value) -> AppResult<Account> {
    let field = |k: &str| {
        v[k].as_str()
            .ok_or_else(|| AppError::internal(format!("the account record has no {k}")))
    };
    let id = Uuid::parse_str(field("id")?).map_err(|e| AppError::Internal(e.into()))?;
    let q = &v["quotas"];
    let quotas = Quotas::default()
        .with(
            q["max_workspaces"].as_i64(),
            q["workspace_creations_per_day"].as_i64(),
        )?
        .with_workers(q["max_running_workers"].as_i64())?;
    Ok(Account {
        id,
        name: field("name")?.to_string(),
        display_name: text(&v["display_name"]),
        status: AccountStatus::parse(field("status")?)?,
        suspended_at: millis(&v["suspended_at"]),
        mode: DeploymentMode::parse(field("deployment_mode")?)?,
        region: text(&v["region"]),
        first_admin: text(&v["first_admin"]),
        quotas,
        products: strings(&v["products"])
            .iter()
            .map(|p| Product::parse(p))
            .collect::<Result<_, _>>()?,
        engines: strings(&v["engines"])
            .iter()
            .map(|e| Engine::parse(e))
            .collect::<Result<_, _>>()?,
        fga_store: None,
        default_workspace_id: None,
        created_at: millis(&v["created_at"]).unwrap_or_else(Utc::now),
        deployment: None,
    })
}

#[async_trait]
impl PlatformLink for HttpPlatformLink {
    async fn record(&self) -> AppResult<Account> {
        let resp = self
            .http
            .get(format!("{}/record", self.base))
            .header("Authorization", self.bearer())
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("platform unreachable: {e}")))?;
        if !resp.status().is_success() {
            return Err(refused(resp.status()));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        parse_account(&body)
    }

    async fn report(&self, r: &HealthReport) -> AppResult<()> {
        let mut body = json!({ "version": r.version, "healthy": r.healthy });
        if let Some(n) = r.workspace_count {
            body["workspace_count"] = json!(n);
        }
        if let Some(n) = r.connected_agents {
            body["connected_agents"] = json!(n);
        }
        if let Some(u) = &r.usage {
            body["usage"] = u.clone();
        }
        let resp = self
            .http
            .post(format!("{}/reports", self.base))
            .header("Authorization", self.bearer())
            .json(&body)
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("platform unreachable: {e}")))?;
        if !resp.status().is_success() {
            return Err(refused(resp.status()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_record_a_platform_sends() {
        let v = json!({
            "id": "5f0c3b4e-8f53-4b0b-9a43-1d6f7b8a9c10",
            "name": "acme",
            "status": "suspended",
            "deployment_mode": "byoc",
            "created_at": 1_700_000_000_000_i64,
            "suspended_at": 1_700_000_100_000_i64,
            "first_admin": "ada",
            "quotas": { "max_workspaces": 3, "workspace_creations_per_day": 1 },
            "products": ["lakehouse"],
            "engines": ["spark"],
            "workspace_count": 0
        });
        let a = parse_account(&v).unwrap();
        assert_eq!(a.status, AccountStatus::Suspended);
        assert_eq!(a.quotas.max_workspaces, 3);
        assert_eq!(a.products, vec![Product::Lakehouse]);
        assert_eq!(a.engines, vec![Engine::Spark]);
        assert_eq!(a.first_admin.as_deref(), Some("ada"));
    }
}
