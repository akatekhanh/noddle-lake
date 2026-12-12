//! AuthzPurge over OpenFGA's HTTP API (ADR-039, R-21): read a store's
//! tuples page by page, delete them WRITE_LIMIT per call, and delete the
//! account's own store. A store another account (or the bootstrap account)
//! uses is never deleted: only the tuples naming one of the purged
//! account's ids go. OpenFGA's DeleteStore is a soft delete; removing the
//! rows physically is a maintenance step pinned to the OpenFGA version
//! (R-21), not done here.

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::Context;
use async_trait::async_trait;
use serde_json::{Value, json};
use uuid::Uuid;

use super::checks::{refusal, transport};
use super::{WRITE_LIMIT, stores};
use crate::ports::purge::AuthzPurge;
use lake_kernel::application::{AppError, AppResult};

/// Tuples read per page (OpenFGA's maximum).
const PAGE: u32 = 100;

/// A tuple key as read and as deleted.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
struct Key {
    user: String,
    relation: String,
    object: String,
}

/// OpenFGA for the purge only (no model, no bootstrap store creation).
pub struct OpenFgaPurge {
    http: reqwest::Client,
    base: String,
}

fn outage(e: anyhow::Error) -> AppError {
    AppError::Unavailable(e)
}

/// The uuid after `type:` (and before `#relation`), if it is one.
fn id_of(name: &str) -> Option<Uuid> {
    let (_, rest) = name.split_once(':')?;
    let id = rest.split_once('#').map_or(rest, |(id, _)| id);
    Uuid::parse_str(id).ok()
}

/// Whether the tuple's object or user names one of `ids`.
fn names_any(key: &Key, ids: &BTreeSet<Uuid>) -> bool {
    [&key.object, &key.user]
        .into_iter()
        .filter_map(|n| id_of(n))
        .any(|id| ids.contains(&id))
}

impl OpenFgaPurge {
    pub fn new(base: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(OpenFgaPurge {
            http,
            base: base.trim_end_matches('/').to_string(),
        })
    }

    async fn post(&self, store: &str, path: &str, body: Value) -> AppResult<Value> {
        let resp = self
            .http
            .post(format!("{}/stores/{store}/{path}", self.base))
            .json(&body)
            .send()
            .await
            .map_err(|e| outage(transport(path, e)))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(outage(refusal(path, status, &text)));
        }
        serde_json::from_str(&text)
            .context("OpenFGA answer")
            .map_err(AppError::Internal)
    }

    /// Every tuple of the store (read fully before anything is deleted, so
    /// deletions never shift the pages).
    async fn all_tuples(&self, store: &str) -> AppResult<Vec<Key>> {
        let mut keys = Vec::new();
        let mut token = String::new();
        loop {
            let mut body = json!({ "page_size": PAGE });
            if !token.is_empty() {
                body["continuation_token"] = json!(token);
            }
            let page = self.post(store, "read", body).await?;
            for t in page["tuples"].as_array().into_iter().flatten() {
                let k = &t["key"];
                keys.push(Key {
                    user: k["user"].as_str().unwrap_or_default().to_string(),
                    relation: k["relation"].as_str().unwrap_or_default().to_string(),
                    object: k["object"].as_str().unwrap_or_default().to_string(),
                });
            }
            token = page["continuation_token"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            if token.is_empty() {
                return Ok(keys);
            }
        }
    }

    async fn delete_keys(&self, store: &str, keys: &[Key]) -> AppResult<u64> {
        for chunk in keys.chunks(WRITE_LIMIT) {
            let body = json!({ "deletes": { "tuple_keys": chunk, "on_missing": "ignore" } });
            self.post(store, "write", body).await?;
        }
        Ok(u64::try_from(keys.len()).unwrap_or(u64::MAX))
    }
}

#[async_trait]
impl AuthzPurge for OpenFgaPurge {
    async fn bootstrap_store(&self) -> AppResult<Option<String>> {
        stores::find_store(&self.http, &self.base)
            .await
            .map_err(outage)
    }

    async fn delete_tuples_of(&self, store: &str, ids: &BTreeSet<Uuid>) -> AppResult<u64> {
        let mine: Vec<Key> = self
            .all_tuples(store)
            .await?
            .into_iter()
            .filter(|k| names_any(k, ids))
            .collect();
        self.delete_keys(store, &mine).await
    }

    async fn delete_store(&self, store: &str) -> AppResult<u64> {
        let resp = self
            .http
            .get(format!("{}/stores/{store}", self.base))
            .send()
            .await
            .map_err(|e| outage(transport("get store", e)))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(0);
        }
        let n = self
            .delete_keys(store, &self.all_tuples(store).await?)
            .await?;
        let resp = self
            .http
            .delete(format!("{}/stores/{store}", self.base))
            .send()
            .await
            .map_err(|e| outage(transport("delete store", e)))?;
        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::NOT_FOUND {
            let text = resp.text().await.unwrap_or_default();
            return Err(outage(refusal("delete store", status, &text)));
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuples_naming_an_id_of_the_account_are_selected() {
        let mine = Uuid::from_u128(1);
        let ids = BTreeSet::from([mine]);
        let key = |user: &str, object: &str| Key {
            user: user.into(),
            relation: "r".into(),
            object: object.into(),
        };
        assert!(names_any(
            &key("user:alice", &format!("catalog:{mine}")),
            &ids
        ));
        assert!(names_any(
            &key(&format!("group:{mine}#member"), "catalog:x"),
            &ids
        ));
        assert!(!names_any(
            &key("user:alice", &format!("catalog:{}", Uuid::from_u128(2))),
            &ids
        ));
        assert!(!names_any(&key("user:*", "catalog:not-a-uuid"), &ids));
    }
}
