//! OpenFGA adapter over its HTTP API (ADR-005): implements the Authorizer,
//! TupleWriter and AuthzStores ports. Every account has its own store
//! (ADR-024): "noddle-lake" is found or created at startup for the bootstrap
//! account, a new account's store is created at provisioning, and each
//! store's model from authz/model.json is written when its latest differs.
//! Lists use BatchCheck, never ListObjects (R-09); checks and batches are
//! in `checks`, with the per-process budget that keeps list checks from
//! starving single checks. A call OpenFGA does not answer in time is a
//! dependency outage (503 TEMPORARILY_UNAVAILABLE), never an internal error.

#[cfg(test)]
mod budget_tests;
mod checks;
mod purge;
mod stores;

pub use purge::OpenFgaPurge;

use std::collections::{HashMap, HashSet};
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use checks::{Call, LIST_PERMITS, ListBudget};

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use lake_kernel::application::AppResult;
use lake_kernel::domain::RelationTuple;
use lake_kernel::ports::{Authorizer, Consistency, NoAuthzStore, TupleWriter, TuplesRejected};

pub const STORE_NAME: &str = "noddle-lake";
pub const MODEL_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../authz/model.json"
));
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

/// One account's authorization store and the model checks are made against.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    pub(crate) id: String,
    pub(crate) model_id: String,
}

pub struct OpenFga {
    http: reqwest::Client,
    base: String,
    /// Reads `accounts.fga_store` for an account not cached yet.
    pool: sqlx::PgPool,
    /// The `noddle-lake` store found or created at startup: the bootstrap
    /// account's (phases 1-4 kept their tuples there).
    bootstrap: Store,
    /// account id -> its store; a store never changes once provisioned.
    stores: RwLock<HashMap<Uuid, Store>>,
    /// (type, relation) pairs the model defines.
    relations: HashSet<(String, String)>,
    /// List checks of every caller share it; single checks never wait.
    lists: ListBudget,
}

impl OpenFga {
    /// Find or create the bootstrap store and make sure its latest model is
    /// ours. A Postgres advisory lock serialises store creation across
    /// processes.
    pub async fn connect(base: &str, pool: &sqlx::PgPool) -> Result<Self> {
        // OpenFGA gives up on a request after its own 3 s deadline
        // (request-timeout); these bound a hung connection, not a slow check.
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(8))
            .build()?;
        let base = base.trim_end_matches('/').to_string();
        // Transaction-level: no session state survives on a pooled login
        // (ADR-036). The bootstrap's HTTP calls run inside the transaction,
        // so its timeouts are lifted locally above the role's.
        let mut tx = pool.begin().await?;
        sqlx::query(
            "SELECT set_config('statement_timeout', '120s', true), \
                    set_config('idle_in_transaction_session_timeout', '120s', true)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('noddle-lake:fga-bootstrap'))")
            .execute(&mut *tx)
            .await?;
        let result = stores::bootstrap(&http, &base).await;
        tx.commit().await?;
        let bootstrap = result?;
        Ok(OpenFga {
            http,
            base,
            pool: pool.clone(),
            bootstrap,
            stores: RwLock::new(HashMap::new()),
            relations: model_relations()?,
            lists: ListBudget::new(LIST_PERMITS),
        })
    }

    /// The bootstrap store's id (the bootstrap account's store).
    pub fn store_id(&self) -> &str {
        &self.bootstrap.id
    }

    pub fn model_id(&self) -> &str {
        &self.bootstrap.model_id
    }

    /// The store of `account`: cached, else read from its account row.
    async fn store(&self, account: Uuid) -> Result<Store> {
        if let Some(s) = self
            .stores
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&account)
        {
            return Ok(s.clone());
        }
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT fga_store FROM accounts WHERE id = $1")
                .bind(account)
                .fetch_optional(&self.pool)
                .await?;
        let Some((Some(id),)) = row else {
            return Err(NoAuthzStore(account).into());
        };
        let store = if id == self.bootstrap.id {
            self.bootstrap.clone()
        } else {
            let model_id = stores::ensure_model(&self.http, &self.base, &id).await?;
            Store { id, model_id }
        };
        self.stores
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account, store.clone());
        Ok(store)
    }

    /// The checks of one call in `store`.
    fn call<'a>(
        &'a self,
        store: &'a Store,
        context: &'a [RelationTuple],
        consistency: Consistency,
    ) -> Call<'a> {
        Call {
            http: &self.http,
            base: &self.base,
            store,
            context,
            consistency,
            lists: &self.lists,
        }
    }

    /// Apply writes and deletes; each request is atomic in OpenFGA. Idempotent
    /// (duplicates and missing tuples are ignored) so the relay may retry.
    async fn write(
        &self,
        store: &Store,
        writes: &[RelationTuple],
        deletes: &[RelationTuple],
    ) -> Result<()> {
        if writes.len() + deletes.len() > WRITE_LIMIT {
            // Larger batches are split; each part stays idempotent.
            for w in writes.chunks(WRITE_LIMIT) {
                Box::pin(self.write(store, w, &[])).await?;
            }
            for d in deletes.chunks(WRITE_LIMIT) {
                Box::pin(self.write(store, &[], d)).await?;
            }
            return Ok(());
        }
        let mut body = json!({ "authorization_model_id": store.model_id });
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
            .post(format!("{}/stores/{}/write", self.base, store.id))
            .json(&body)
            .send()
            .await
            .map_err(|e| checks::transport("write", e))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            if is_validation_error(status, &text) {
                return Err(TuplesRejected(text).into());
            }
            return Err(checks::refusal("write", status, &text));
        }
        Ok(())
    }
}

#[async_trait]
impl Authorizer for OpenFga {
    async fn check(
        &self,
        account: Uuid,
        tuple: &RelationTuple,
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<bool> {
        let store = self.store(account).await?;
        let call = self.call(&store, context, consistency);
        Ok(call.check(tuple).await?)
    }

    async fn batch_check(
        &self,
        account: Uuid,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<Vec<bool>> {
        let store = self.store(account).await?;
        let call = self.call(&store, context, consistency);
        Ok(call.check_many(tuples).await?)
    }

    /// One HIGHER_CONSISTENCY check per tuple: OpenFGA skips its caches to
    /// answer and stores the answer in its check cache, under the same key
    /// the sub-problem has inside later checks with these contextual tuples.
    /// Single checks: never behind the list budget.
    async fn refresh(
        &self,
        account: Uuid,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
    ) -> AppResult<bool> {
        let store = self.store(account).await?;
        let call = self.call(&store, context, Consistency::HigherConsistency);
        for t in tuples {
            call.check(t).await?;
        }
        Ok(true)
    }

    fn has_relation(&self, object_type: &str, relation: &str) -> bool {
        self.relations
            .contains(&(object_type.to_string(), relation.to_string()))
    }
}

#[async_trait]
impl TupleWriter for OpenFga {
    async fn apply(
        &self,
        account: Uuid,
        writes: &[RelationTuple],
        deletes: &[RelationTuple],
    ) -> Result<()> {
        let store = self.store(account).await?;
        self.write(&store, writes, deletes).await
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
