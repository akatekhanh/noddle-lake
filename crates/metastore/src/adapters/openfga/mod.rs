//! OpenFGA adapter over its HTTP API (ADR-005): implements the Authorizer and
//! TupleWriter ports. Store "noddle-lake" is found or created at startup and
//! the model from authz/model.json is written when the latest one differs.
//! Lists use BatchCheck, never ListObjects (R-09).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Value, json};

use crate::application::AppResult;
use crate::domain::RelationTuple;
use crate::ports::{Authorizer, Consistency, TupleWriter, TuplesRejected};

pub const STORE_NAME: &str = "noddle-lake";
pub const MODEL_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../authz/model.json"
));
/// OpenFGA's default per-request BatchCheck limit.
const BATCH_LIMIT: usize = 50;
/// OpenFGA's default per-request tuple write limit.
const WRITE_LIMIT: usize = 100;

#[derive(Clone, Debug, Serialize)]
struct TupleKey<'a> {
    user: &'a str,
    relation: &'a str,
    object: &'a str,
}

fn key(t: &RelationTuple) -> TupleKey<'_> {
    TupleKey {
        user: &t.subject,
        relation: &t.relation,
        object: &t.object,
    }
}

/// `{"tuple_keys": [...]}` of the contextual tuples sent with a check.
fn contextual(context: &[RelationTuple]) -> Value {
    let keys: Vec<_> = context.iter().map(key).collect();
    json!({ "tuple_keys": keys })
}

fn consistency(c: Consistency) -> &'static str {
    match c {
        Consistency::MinimizeLatency => "MINIMIZE_LATENCY",
        Consistency::HigherConsistency => "HIGHER_CONSISTENCY",
    }
}

pub struct OpenFga {
    http: reqwest::Client,
    base: String,
    store_id: String,
    model_id: String,
    /// (type, relation) pairs the model defines.
    relations: HashSet<(String, String)>,
}

impl OpenFga {
    /// Find or create the store and make sure the latest model is ours.
    /// A Postgres advisory lock serialises store creation across processes.
    pub async fn connect(base: &str, pool: &sqlx::PgPool) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?;
        let base = base.trim_end_matches('/').to_string();
        let mut conn = pool.acquire().await?;
        sqlx::query("SELECT pg_advisory_lock(hashtext('noddle-lake:fga-bootstrap'))")
            .execute(&mut *conn)
            .await?;
        let result = Self::bootstrap(&http, &base).await;
        sqlx::query("SELECT pg_advisory_unlock(hashtext('noddle-lake:fga-bootstrap'))")
            .execute(&mut *conn)
            .await?;
        let (store_id, model_id) = result?;
        Ok(OpenFga {
            http,
            base,
            store_id,
            model_id,
            relations: model_relations()?,
        })
    }

    async fn bootstrap(http: &reqwest::Client, base: &str) -> Result<(String, String)> {
        let store_id = match Self::find_store(http, base).await? {
            Some(id) => id,
            None => Self::create_store(http, base).await?,
        };
        let model_id = Self::ensure_model(http, base, &store_id).await?;
        Ok((store_id, model_id))
    }

    /// The oldest store named STORE_NAME, if any.
    async fn find_store(http: &reqwest::Client, base: &str) -> Result<Option<String>> {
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

    async fn create_store(http: &reqwest::Client, base: &str) -> Result<String> {
        let created: Value = http
            .post(format!("{base}/stores"))
            .json(&json!({ "name": STORE_NAME }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(created["id"].as_str().context("store id")?.to_string())
    }

    /// Reuse the latest model when it equals authz/model.json, else write ours.
    async fn ensure_model(http: &reqwest::Client, base: &str, store_id: &str) -> Result<String> {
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

    pub fn store_id(&self) -> &str {
        &self.store_id
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    async fn check_one(
        &self,
        t: &RelationTuple,
        context: &[RelationTuple],
        c: Consistency,
    ) -> Result<bool> {
        let body = json!({
            "tuple_key": key(t),
            "contextual_tuples": contextual(context),
            "authorization_model_id": self.model_id,
            "consistency": consistency(c),
        });
        let resp = self
            .http
            .post(format!("{}/stores/{}/check", self.base, self.store_id))
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let v: Value = resp.json().await?;
        if !status.is_success() {
            bail!("OpenFGA check failed ({status}): {v}");
        }
        Ok(v["allowed"].as_bool().unwrap_or(false))
    }

    async fn check_many(
        &self,
        keys: &[RelationTuple],
        context: &[RelationTuple],
        c: Consistency,
    ) -> Result<Vec<bool>> {
        let mut out = Vec::with_capacity(keys.len());
        for chunk in keys.chunks(BATCH_LIMIT) {
            let checks: Vec<Value> = chunk
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    json!({
                        "tuple_key": key(k),
                        "contextual_tuples": contextual(context),
                        "correlation_id": i.to_string(),
                    })
                })
                .collect();
            let body = json!({
                "checks": checks,
                "authorization_model_id": self.model_id,
                "consistency": consistency(c),
            });
            let resp = self
                .http
                .post(format!(
                    "{}/stores/{}/batch-check",
                    self.base, self.store_id
                ))
                .json(&body)
                .send()
                .await?;
            let status = resp.status();
            let v: Value = resp.json().await?;
            if !status.is_success() {
                bail!("OpenFGA batch-check failed ({status}): {v}");
            }
            let result: HashMap<String, Value> =
                serde_json::from_value(v["result"].clone()).unwrap_or_default();
            for i in 0..chunk.len() {
                let r = result.get(&i.to_string());
                if let Some(err) = r.and_then(|r| r.get("error")).filter(|e| !e.is_null()) {
                    bail!("OpenFGA batch-check item failed: {err}");
                }
                out.push(r.and_then(|r| r["allowed"].as_bool()).unwrap_or(false));
            }
        }
        Ok(out)
    }

    /// Apply writes and deletes; each request is atomic in OpenFGA. Idempotent
    /// (duplicates and missing tuples are ignored) so the relay may retry.
    async fn write(&self, writes: &[RelationTuple], deletes: &[RelationTuple]) -> Result<()> {
        if writes.len() + deletes.len() > WRITE_LIMIT {
            // Larger batches are split; each part stays idempotent.
            for w in writes.chunks(WRITE_LIMIT) {
                Box::pin(self.write(w, &[])).await?;
            }
            for d in deletes.chunks(WRITE_LIMIT) {
                Box::pin(self.write(&[], d)).await?;
            }
            return Ok(());
        }
        let mut body = json!({ "authorization_model_id": self.model_id });
        if !writes.is_empty() {
            let keys: Vec<_> = writes.iter().map(key).collect();
            body["writes"] = json!({ "tuple_keys": keys, "on_duplicate": "ignore" });
        }
        if !deletes.is_empty() {
            let keys: Vec<_> = deletes.iter().map(key).collect();
            body["deletes"] = json!({ "tuple_keys": keys, "on_missing": "ignore" });
        }
        if writes.is_empty() && deletes.is_empty() {
            return Ok(());
        }
        let resp = self
            .http
            .post(format!("{}/stores/{}/write", self.base, self.store_id))
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            if is_validation_error(status, &text) {
                return Err(TuplesRejected(text).into());
            }
            bail!("OpenFGA write failed ({status}): {text}");
        }
        Ok(())
    }
}

#[async_trait]
impl Authorizer for OpenFga {
    async fn check(
        &self,
        tuple: &RelationTuple,
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<bool> {
        Ok(self.check_one(tuple, context, consistency).await?)
    }

    async fn batch_check(
        &self,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<Vec<bool>> {
        Ok(self.check_many(tuples, context, consistency).await?)
    }

    fn has_relation(&self, object_type: &str, relation: &str) -> bool {
        self.relations
            .contains(&(object_type.to_string(), relation.to_string()))
    }
}

#[async_trait]
impl TupleWriter for OpenFga {
    async fn apply(&self, writes: &[RelationTuple], deletes: &[RelationTuple]) -> Result<()> {
        self.write(writes, deletes).await
    }
}

/// OpenFGA refused the tuples themselves (a malformed id, a type or wildcard
/// the model does not allow): 400 with code `validation_error`. Other 400s
/// (an unknown model or store) are configuration errors and keep retrying.
fn is_validation_error(status: reqwest::StatusCode, body: &str) -> bool {
    status == reqwest::StatusCode::BAD_REQUEST
        && serde_json::from_str::<Value>(body)
            .ok()
            .is_some_and(|v| v["code"] == "validation_error")
}

/// Every (type, relation) the model defines.
pub fn model_relations() -> Result<HashSet<(String, String)>> {
    let model: Value = serde_json::from_str(MODEL_JSON).context("authz/model.json")?;
    let mut out = HashSet::new();
    for td in model["type_definitions"]
        .as_array()
        .context("type_definitions")?
    {
        let ty = td["type"].as_str().context("type")?;
        if let Some(rels) = td["relations"].as_object() {
            for r in rels.keys() {
                out.insert((ty.to_string(), r.clone()));
            }
        }
    }
    Ok(out)
}

/// Drop empty and null fields so a model read back from OpenFGA compares
/// equal to the file it was written from.
fn normalise(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(_, v)| !is_empty(v))
                .map(|(k, v)| (k.clone(), normalise(v)))
                .filter(|(_, v)| !is_empty(v))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(normalise).collect()),
        other => other.clone(),
    }
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Object(m) => m.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;

    #[test]
    fn only_validation_errors_are_final() {
        let invalid = r#"{"code":"validation_error","message":"the 'user' field is malformed"}"#;
        assert!(is_validation_error(StatusCode::BAD_REQUEST, invalid));
        let model = r#"{"code":"authorization_model_not_found","message":"not found"}"#;
        assert!(!is_validation_error(StatusCode::BAD_REQUEST, model));
        assert!(!is_validation_error(
            StatusCode::SERVICE_UNAVAILABLE,
            invalid
        ));
        assert!(!is_validation_error(StatusCode::BAD_REQUEST, "not json"));
    }
}
