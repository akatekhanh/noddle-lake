//! OpenFGA checks made by the data plane. Every check carries the calling
//! workspace as the contextual tuple `user:<p> caller workspace:<ws>`, as the
//! metastore's do (authz/model.fga).

use crate::ports::{Authorizer, AuthzError};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use uuid::Uuid;

pub struct OpenFga {
    http: reqwest::Client,
    base: String,
    store_name: String,
    store_id: OnceCell<String>,
}

impl OpenFga {
    pub fn new(http: reqwest::Client, base: &str, store_name: &str) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            store_name: store_name.to_string(),
            store_id: OnceCell::new(),
        }
    }

    /// The oldest store with our name (the metastore creates it).
    async fn store(&self) -> Result<&str, AuthzError> {
        let id = self
            .store_id
            .get_or_try_init(|| async {
                let stores = self
                    .get_json(&format!("{}/stores?page_size=100", self.base))
                    .await?;
                oldest_store(&stores, &self.store_name).ok_or_else(|| {
                    AuthzError(format!("no OpenFGA store named {}", self.store_name))
                })
            })
            .await?;
        Ok(id)
    }

    async fn get_json(&self, url: &str) -> Result<Value, AuthzError> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| AuthzError(e.to_string()))?;
        response.json().await.map_err(|e| AuthzError(e.to_string()))
    }

    async fn check(
        &self,
        principal: Uuid,
        relation: &str,
        object: &str,
        workspace: Uuid,
    ) -> Result<bool, AuthzError> {
        let store = self.store().await?;
        let user = format!("user:{principal}");
        let body = json!({
            "tuple_key": { "user": user, "relation": relation, "object": object },
            "contextual_tuples": { "tuple_keys": [
                { "user": user, "relation": "caller", "object": format!("workspace:{workspace}") }
            ]},
        });
        let response = self
            .http
            .post(format!("{}/stores/{store}/check", self.base))
            .json(&body)
            .send()
            .await
            .map_err(|e| AuthzError(e.to_string()))?;
        let status = response.status();
        let answer: Value = response
            .json()
            .await
            .map_err(|e| AuthzError(e.to_string()))?;
        if !status.is_success() {
            return Err(AuthzError(format!(
                "check {relation} {object}: {status} {answer}"
            )));
        }
        Ok(answer["allowed"].as_bool().unwrap_or(false))
    }
}

fn oldest_store(stores: &Value, name: &str) -> Option<String> {
    let mut found: Vec<(&str, &str)> = Vec::new();
    for store in stores["stores"].as_array()? {
        if store["name"] == name {
            found.push((store["created_at"].as_str()?, store["id"].as_str()?));
        }
    }
    found.sort();
    found.first().map(|(_, id)| id.to_string())
}

#[async_trait::async_trait]
impl Authorizer for OpenFga {
    async fn is_member(&self, principal: Uuid, workspace: Uuid) -> Result<bool, AuthzError> {
        let object = format!("workspace:{workspace}");
        self.check(principal, "can_member", &object, workspace)
            .await
    }

    async fn can_select(
        &self,
        principal: Uuid,
        workspace: Uuid,
        table_id: Uuid,
    ) -> Result<bool, AuthzError> {
        let object = format!("table:{table_id}");
        self.check(principal, "can_select", &object, workspace)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_oldest_store_of_that_name() {
        let stores = json!({"stores": [
            {"name": "noddle-lake", "id": "B", "created_at": "2026-02-01T00:00:00Z"},
            {"name": "other", "id": "C", "created_at": "2025-01-01T00:00:00Z"},
            {"name": "noddle-lake", "id": "A", "created_at": "2026-01-01T00:00:00Z"}
        ]});
        assert_eq!(oldest_store(&stores, "noddle-lake").as_deref(), Some("A"));
    }
}
