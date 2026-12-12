//! queryVectorIndex: verify the data token, ask the control plane for the
//! index (it checks SELECT and mints a catalog token for the caller), check
//! SELECT on the index table with OpenFGA here too (x-authz), embed
//! `query_text` through the index's embedding endpoint as the caller, read
//! the index table through the catalog with DuckDB, rank by cosine.

use std::sync::Arc;

use serde_json::{Map, Value};

use super::invoke::InvokeService;
use crate::domain::AiError;
use crate::domain::vector::{IndexRead, MAX_RESULTS, parse_embedding, select_sql, top_k};
use crate::ports::{Authorizer, Cancel, ControlPlane, EngineRun, IndexSession, WarehouseEngine};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::ports::warehouse::EngineFailure;

/// Most rows one brute-force query scans.
pub const MAX_SCAN_ROWS: u32 = 200_000;
const NO_SELECT: &str = "PERMISSION_DENIED: you do not have SELECT on this table.";

/// One queryVectorIndex call. `token` is the caller's data token.
#[derive(Clone, Debug, Default)]
pub struct VectorQuery {
    pub token: String,
    pub index: String,
    pub query_text: Option<String>,
    pub query_vector: Option<Vec<f64>>,
    /// Empty: the key and text columns.
    pub columns: Vec<String>,
    pub num_results: u32,
    pub filters: Option<Map<String, Value>>,
}

/// The nearest rows: the asked columns plus `score`.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorAnswer {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

/// What the vector service is built from.
#[derive(Clone)]
pub struct VectorDeps {
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ControlPlane>,
    pub engine: Arc<dyn WarehouseEngine>,
    /// Embeds query texts through serving endpoints.
    pub invoke: Arc<InvokeService>,
    pub clock: super::Clock,
}

/// Serves vector index queries.
pub struct VectorService {
    deps: VectorDeps,
}

fn engine_error(e: EngineFailure) -> AiError {
    match e {
        EngineFailure::PermissionDenied(m) => AiError::PermissionDenied(m),
        EngineFailure::Query(m) => AiError::Invalid(m),
        other => AiError::Unavailable(other.to_string()),
    }
}

impl VectorService {
    pub fn new(deps: VectorDeps) -> Self {
        Self { deps }
    }

    /// The `num_results` rows nearest to the query.
    pub async fn query(&self, q: VectorQuery) -> Result<VectorAnswer, AiError> {
        if q.num_results == 0 || q.num_results > MAX_RESULTS {
            return Err(AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: num_results is 1 to {MAX_RESULTS}"
            )));
        }
        let session = self.session(&q).await?;
        let vector = self.query_vector(&q, &session).await?;
        let allowed: Vec<String> = std::iter::once(session.primary_key.clone())
            .chain(session.text_column.clone())
            .collect();
        let columns = if q.columns.is_empty() {
            allowed.clone()
        } else {
            q.columns.clone()
        };
        let sql = select_sql(&IndexRead {
            table: &session.table,
            allowed: &allowed,
            columns: &columns,
            filters: q.filters.as_ref(),
        })?;
        let run = EngineRun {
            sql,
            catalogs: vec![session.catalog.clone()],
            foreign: vec![],
            catalog_token: session.catalog_token.clone(),
            row_limit: MAX_SCAN_ROWS,
            threads: None,
            memory_gb: None,
        };
        let out = self
            .deps
            .engine
            .run(run, Cancel::default())
            .await
            .map_err(engine_error)?;
        if out.rows.truncated {
            return Err(AiError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: the index holds more than {MAX_SCAN_ROWS} rows; add filters."
            )));
        }
        Ok(rank(&vector, out.rows.rows, columns, q.num_results))
    }

    /// The token, the control plane's index session and the FGA check.
    async fn session(&self, q: &VectorQuery) -> Result<IndexSession, AiError> {
        let d = &self.deps;
        let claims = d.gate.verify(&q.token, (d.clock)() / 1000)?;
        let store = d.gate.store(&claims)?;
        let session = d.control.index_session(&q.token, &q.index).await?;
        let object = format!("table:{}", session.table_id);
        let allowed = d
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_select", &object)
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        if !allowed {
            return Err(AiError::PermissionDenied(NO_SELECT.into()));
        }
        Ok(session)
    }

    async fn query_vector(&self, q: &VectorQuery, s: &IndexSession) -> Result<Vec<f64>, AiError> {
        let vector = match (&q.query_vector, &q.query_text, &s.embedding_endpoint) {
            (Some(v), None, _) => v.clone(),
            (None, Some(text), Some(endpoint)) => {
                self.deps.invoke.embed(&q.token, endpoint, text).await?
            }
            (None, Some(_), None) => {
                return Err(AiError::Invalid(
                    "INVALID_PARAMETER_VALUE: this index holds vectors; send query_vector".into(),
                ));
            }
            _ => {
                return Err(AiError::Invalid(
                    "INVALID_PARAMETER_VALUE: send exactly one of query_text and query_vector"
                        .into(),
                ));
            }
        };
        let expected = s.embedding_dimension.map(|d| d as usize);
        if vector.is_empty() || expected.is_some_and(|d| d != vector.len()) {
            return Err(AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: the query vector has {} dimensions",
                vector.len()
            )));
        }
        Ok(vector)
    }
}

/// Rank rows (asked columns, then the embedding) and keep the best `k`.
fn rank(query: &[f64], rows: Vec<Vec<Value>>, mut columns: Vec<String>, k: u32) -> VectorAnswer {
    let vectors: Vec<Option<Vec<f64>>> = rows
        .iter()
        .map(|r| r.last().and_then(parse_embedding))
        .collect();
    let best = top_k(query, &vectors, k as usize);
    let width = columns.len();
    let rows = best
        .into_iter()
        .filter_map(|(i, score)| {
            let mut row: Vec<Value> = rows.get(i)?.iter().take(width).cloned().collect();
            row.push(serde_json::json!(score));
            Some(row)
        })
        .collect();
    columns.push("score".into());
    VectorAnswer { columns, rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ranks_rows_and_drops_the_embedding_column() {
        let rows = vec![
            vec![json!(1), json!("far"), json!("[0, 1]")],
            vec![json!(2), json!("near"), json!("[1, 0]")],
            vec![json!(3), json!("broken"), json!("nope")],
        ];
        let a = rank(&[1.0, 0.0], rows, vec!["id".into(), "body".into()], 5);
        assert_eq!(a.columns, vec!["id", "body", "score"]);
        assert_eq!(a.rows.len(), 2);
        assert_eq!(a.rows[0], vec![json!(2), json!("near"), json!(1.0)]);
    }
}
