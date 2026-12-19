//! Feature serving's adapters (phase 17, P17c): the AI channel's
//! feature-session, the online tables through lake-oltp's `OnlineReader`
//! (the operational Postgres of this data plane, `LAKE_OLTP_*`, read with
//! each database's read-only role) and on-demand functions in an in-memory
//! DuckDB with external access and extension loading off.

use std::sync::Arc;

use serde_json::Value;

use super::control::AiChannel;
use crate::domain::AiError;
use crate::domain::features::{FeatureSession, FunctionSpec, Record, on_demand_sql};
use crate::ports::features::{FeatureBackends, FeatureControl, OnDemand, OnlineRead, OnlineStore};
use lake_oltp::adapters::{OnlineReader, ServerConfig};
use lake_oltp::domain::PgTable;
use lake_oltp::domain::lookup::LookupQuery;
use lake_oltp::ports::OltpError;

#[async_trait::async_trait]
impl FeatureControl for AiChannel {
    async fn feature_session(
        &self,
        data_token: &str,
        endpoint: &str,
        entity: &str,
    ) -> Result<FeatureSession, AiError> {
        let path = "feature-session";
        let body = serde_json::json!({ "endpoint": endpoint, "served_entity": entity });
        self.post(path, data_token, &body)
            .await?
            .ok_or_else(|| AiError::Unavailable(format!("control plane {path} answered no body")))
    }
}

/// Online tables in the operational Postgres of this data plane.
pub struct OltpStore(OnlineReader);

fn oltp_error(e: OltpError) -> AiError {
    match e {
        OltpError::Unavailable(m) => AiError::Unavailable(m),
        // Step and SQLSTATE only: never a value.
        OltpError::Refused(m) => AiError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: the online table could not be read ({m})"
        )),
    }
}

#[async_trait::async_trait]
impl OnlineStore for OltpStore {
    async fn lookup(&self, read: OnlineRead<'_>) -> Result<Vec<(Vec<String>, Record)>, AiError> {
        let table = PgTable::parse(read.table).map_err(|e| {
            AiError::FailedPrecondition(format!("FAILED_PRECONDITION: online table: {e}"))
        })?;
        let q = LookupQuery {
            table,
            key_columns: read.key_columns.to_vec(),
            columns: read.columns.to_vec(),
        };
        let rows = self
            .0
            .lookup(read.database, &q, read.keys)
            .await
            .map_err(oltp_error)?;
        Ok(rows
            .into_iter()
            .filter_map(|(k, v)| match v {
                Value::Object(m) => Some((k, m)),
                _ => None,
            })
            .collect())
    }
}

/// On-demand functions in a fresh in-memory DuckDB per call, with no
/// catalog attached and no file, network or extension access.
pub struct DuckDbOnDemand;

/// A result as JSON: numbers and booleans as they are, anything else
/// (dates, decimals, lists...) as DuckDB prints it.
fn json_of(value: duckdb::types::Value, text: Option<String>) -> Value {
    use duckdb::types::Value as Db;
    let number = |n: Option<serde_json::Number>| n.map_or(Value::Null, Value::Number);
    match value {
        Db::Null => Value::Null,
        Db::Boolean(b) => Value::Bool(b),
        Db::TinyInt(n) => Value::from(n),
        Db::SmallInt(n) => Value::from(n),
        Db::Int(n) => Value::from(n),
        Db::BigInt(n) => Value::from(n),
        Db::UTinyInt(n) => Value::from(n),
        Db::USmallInt(n) => Value::from(n),
        Db::UInt(n) => Value::from(n),
        Db::UBigInt(n) => Value::from(n),
        Db::Float(n) => number(serde_json::Number::from_f64(f64::from(n))),
        Db::Double(n) => number(serde_json::Number::from_f64(n)),
        Db::Text(t) => Value::String(t),
        _ => text.map_or(Value::Null, Value::String),
    }
}

fn evaluate_blocking(sql: &str, args: &[Vec<Option<String>>]) -> Result<Vec<Value>, String> {
    let config = duckdb::Config::default()
        .enable_external_access(false)
        .and_then(|c| c.enable_autoload_extension(false))
        .map_err(|e| e.to_string())?;
    let conn = duckdb::Connection::open_in_memory_with_flags(config).map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(args.len());
    for row in args {
        let value = stmt
            .query_row(duckdb::params_from_iter(row.iter()), |r| {
                Ok(json_of(r.get(0)?, r.get(1)?))
            })
            .map_err(|e| e.to_string())?;
        out.push(value);
    }
    Ok(out)
}

#[async_trait::async_trait]
impl OnDemand for DuckDbOnDemand {
    async fn evaluate(
        &self,
        f: &FunctionSpec,
        args: Vec<Vec<Option<String>>>,
    ) -> Result<Vec<Value>, AiError> {
        let sql = on_demand_sql(f)?;
        let result = tokio::task::spawn_blocking(move || evaluate_blocking(&sql, &args))
            .await
            .map_err(|e| AiError::Unavailable(format!("on-demand evaluation: {e}")))?;
        result.map_err(|e| {
            let first = e.lines().next().unwrap_or_default().to_string();
            AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: on-demand feature {} ({}) could not be evaluated: {first}",
                f.output_name, f.function
            ))
        })
    }
}

/// Feature serving's backends, when the environment names an operational
/// Postgres (`LAKE_OLTP_URL` or `LAKE_OLTP_HOST` / `_PORT` / `_USER` /
/// `_PASSWORD`, as the agent reads them); None otherwise.
pub fn backends(
    channel: Arc<AiChannel>,
    env: &dyn Fn(&str) -> Option<String>,
) -> anyhow::Result<Option<FeatureBackends>> {
    let Some(server) = ServerConfig::from_env(env)? else {
        return Ok(None);
    };
    Ok(Some(FeatureBackends {
        control: channel,
        store: Arc::new(OltpStore(OnlineReader::new(server))),
        on_demand: Arc::new(DuckDbOnDemand),
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn function(definition: &str, params: Value) -> FunctionSpec {
        serde_json::from_value(json!({
            "function": "c.s.f", "data_type": "DOUBLE", "definition": definition,
            "params": params, "bindings": {}, "output_name": "out"
        }))
        .unwrap()
    }

    // covers("AC-AI17-44")
    #[tokio::test]
    async fn on_demand_functions_compute_from_their_arguments() {
        let f = function(
            "CASE WHEN b = 0 THEN NULL ELSE a / b END",
            json!([{"name": "a", "type_text": "DOUBLE"}, {"name": "b", "type_text": "BIGINT"}]),
        );
        let args = vec![
            vec![Some("10".to_string()), Some("4".to_string())],
            vec![Some("1".to_string()), Some("0".to_string())],
            vec![None, Some("2".to_string())],
        ];
        let got = DuckDbOnDemand.evaluate(&f, args).await.unwrap();
        assert_eq!(got, vec![json!(2.5), Value::Null, Value::Null]);
        let bad = DuckDbOnDemand
            .evaluate(&f, vec![vec![Some("ten".into()), Some("1".into())]])
            .await
            .unwrap_err();
        assert!(
            matches!(&bad, AiError::Invalid(m) if m.contains("out")),
            "{bad:?}"
        );
    }

    // covers("AC-AI17-45")
    #[tokio::test]
    async fn on_demand_functions_reach_no_table_or_file() {
        for body in [
            "(SELECT count(*) FROM main.sales.orders)",
            "(SELECT count(*) FROM read_csv('/etc/hosts'))",
        ] {
            let f = function(body, json!([]));
            let err = DuckDbOnDemand.evaluate(&f, vec![vec![]]).await.unwrap_err();
            assert!(matches!(err, AiError::Invalid(_)), "{body}: {err:?}");
        }
        let f = function("1; SELECT 2", json!([]));
        assert!(DuckDbOnDemand.evaluate(&f, vec![vec![]]).await.is_err());
    }
}
