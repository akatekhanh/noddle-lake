//! Authorization stores (ADR-005, ADR-024): the bootstrap store found or
//! created at startup, one new store per provisioned account, and the model
//! each store answers with.

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde_json::{Value, json};

use super::{MODEL_JSON, OpenFga, STORE_NAME, Store, normalise};
use crate::ports::AuthzStores;
use lake_kernel::application::AppResult;

/// Find (the oldest) or create the bootstrap store, with our model.
pub(super) async fn bootstrap(http: &reqwest::Client, base: &str) -> Result<Store> {
    let id = match find_store(http, base).await? {
        Some(id) => id,
        None => create_store(http, base, STORE_NAME).await?,
    };
    let model_id = ensure_model(http, base, &id).await?;
    Ok(Store { id, model_id })
}

/// The oldest store named STORE_NAME, if any.
pub(super) async fn find_store(http: &reqwest::Client, base: &str) -> Result<Option<String>> {
    let stores: Value = http
        .get(format!("{base}/stores"))
        .query(&[("name", STORE_NAME), ("page_size", "100")])
        .send()
        .await
        .context("OpenFGA unreachable")?
        .error_for_status()?
        .json()
        .await?;
    let mut found: Vec<(String, String)> = stores["stores"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["name"] == STORE_NAME)
        .map(|s| {
            (
                s["created_at"].as_str().unwrap_or("").to_string(),
                s["id"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    found.sort();
    Ok(found.into_iter().next().map(|(_, id)| id))
}

async fn create_store(http: &reqwest::Client, base: &str, name: &str) -> Result<String> {
    let created: Value = http
        .post(format!("{base}/stores"))
        .json(&json!({ "name": name }))
        .send()
        .await
        .context("OpenFGA unreachable")?
        .error_for_status()?
        .json()
        .await?;
    Ok(created["id"].as_str().context("store id")?.to_string())
}

/// Reuse the latest model when it equals authz/model.json, else write ours.
pub(super) async fn ensure_model(
    http: &reqwest::Client,
    base: &str,
    store_id: &str,
) -> Result<String> {
    let ours: Value = serde_json::from_str(MODEL_JSON).context("authz/model.json")?;
    let latest: Value = http
        .get(format!("{base}/stores/{store_id}/authorization-models"))
        .query(&[("page_size", "1")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if let Some(model) = latest["authorization_models"].get(0)
        && normalise(&model["type_definitions"]) == normalise(&ours["type_definitions"])
        && model["schema_version"] == ours["schema_version"]
    {
        return Ok(model["id"].as_str().context("model id")?.to_string());
    }
    let written: Value = http
        .post(format!("{base}/stores/{store_id}/authorization-models"))
        .json(&ours)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(written["authorization_model_id"]
        .as_str()
        .context("model id")?
        .to_string())
}

#[async_trait]
impl AuthzStores for OpenFga {
    async fn create_store(&self, account_name: &str) -> AppResult<String> {
        let name = format!("{STORE_NAME}-{account_name}");
        let id = create_store(&self.http, &self.base, &name).await?;
        ensure_model(&self.http, &self.base, &id).await?;
        Ok(id)
    }
}
