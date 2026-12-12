//! OpenFGA checks made by the data plane, in the store of the caller's
//! account (one store per account, ADR-024; its id comes from the signed
//! data token). Every check carries the calling workspace as the contextual
//! tuple `user:<p> caller workspace:<ws>`, as the metastore's do
//! (authz/model.fga). Table SELECT comes from resolvePolicies, which the
//! metastore answers with the same check. Tokens without account claims
//! (before the phase-5 metastore) use the bootstrap account's store, found
//! by its configured name (LAKE_OPENFGA_STORE).

use crate::ports::{Authorizer, AuthzError, StoreRef};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use uuid::Uuid;

pub struct OpenFga {
    http: reqwest::Client,
    base: String,
    /// Name of the bootstrap account's store, when configured.
    bootstrap_name: Option<String>,
    bootstrap_id: OnceCell<String>,
}

/// One check: who, what, on which object, from which workspace.
struct Check<'a> {
    principal: Uuid,
    relation: &'a str,
    object: &'a str,
    workspace: Uuid,
}

impl OpenFga {
    pub fn new(http: reqwest::Client, base: &str, bootstrap_store: Option<&str>) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            bootstrap_name: bootstrap_store.map(str::to_string),
            bootstrap_id: OnceCell::new(),
        }
    }

    /// The store id a check runs in.
    async fn store_id<'a>(&'a self, store: StoreRef<'a>) -> Result<&'a str, AuthzError> {
        match store {
            StoreRef::Id(id) => Ok(id),
            StoreRef::Bootstrap => self.bootstrap_store().await,
        }
    }

    /// The oldest store with the configured name (the metastore creates it).
    async fn bootstrap_store(&self) -> Result<&str, AuthzError> {
        let name = self
            .bootstrap_name
            .as_deref()
            .ok_or_else(|| AuthzError("no bootstrap store configured".into()))?;
        let id = self
            .bootstrap_id
            .get_or_try_init(|| async {
                let stores = self
                    .get_json(&format!("{}/stores?page_size=100", self.base))
                    .await?;
                oldest_store(&stores, name)
                    .ok_or_else(|| AuthzError(format!("no OpenFGA store named {name}")))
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

    async fn check(&self, store: &str, check: Check<'_>) -> Result<bool, AuthzError> {
        let Check {
            principal,
            relation,
            object,
            workspace,
        } = check;
        let user = format!("user:{principal}");
        let body = json!({
            "tuple_key": { "user": user, "relation": relation, "object": object },
            "contextual_tuples": { "tuple_keys": [
                { "user": user, "relation": "caller", "object": format!("workspace:{workspace}") }
            ]},
            // The gateway never sees the metastore's tuple changes, so it
            // skips OpenFGA's check cache: a revoke counts on the next query.
            "consistency": "HIGHER_CONSISTENCY",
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
    async fn is_member(
        &self,
        store: StoreRef<'_>,
        principal: Uuid,
        workspace: Uuid,
    ) -> Result<bool, AuthzError> {
        let object = format!("workspace:{workspace}");
        let check = Check {
            principal,
            relation: "can_member",
            object: &object,
            workspace,
        };
        let store = self.store_id(store).await?;
        self.check(store, check).await
    }

    async fn holds(
        &self,
        store: StoreRef<'_>,
        (principal, workspace): (Uuid, Uuid),
        relation: &str,
        object: &str,
    ) -> Result<bool, AuthzError> {
        let check = Check {
            principal,
            relation,
            object,
            workspace,
        };
        let store = self.store_id(store).await?;
        self.check(store, check).await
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
