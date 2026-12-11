//! ClickHouse over HTTP as the workspace's read-only user. Its password is
//! read from the data plane's local secret store (written by the agent) and
//! never appears in a response or a log.

use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::ports::{EngineError, QueryResult, ServingEngine};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Server-side limits on every serving query.
const MAX_EXECUTION_SECONDS: &str = "30";

/// Sent with every query so a policy rewrite is a barrier (R-04): no outer
/// predicate is pushed into the derived table or moved to PREWHERE, where
/// it would run on rows the row filter hides and leak them through an
/// error or a delay. The agent pins the same values as CONST constraints in
/// the reader users' settings profile; sending an equal value is allowed.
pub const BARRIER_SETTINGS: [(&str, &str); 4] = [
    ("enable_optimize_predicate_expression", "0"),
    ("query_plan_filter_push_down", "0"),
    ("optimize_move_to_prewhere", "0"),
    ("short_circuit_function_evaluation", "force_enable"),
];

pub struct ClickHouse {
    http: reqwest::Client,
    url: String,
    secret_dir: PathBuf,
}

/// The read-only user's credentials for one call.
struct Reader {
    user: String,
    password: String,
}

impl ClickHouse {
    pub fn new(http: reqwest::Client, url: &str, secret_dir: PathBuf) -> Self {
        Self {
            http,
            url: url.to_string(),
            secret_dir,
        }
    }

    fn reader(&self, workspace: &WorkspaceDatabase) -> Result<Reader, EngineError> {
        let path = self.secret_dir.join(&workspace.reader);
        let password = std::fs::read_to_string(&path).map_err(|_| EngineError::NoReader)?;
        Ok(Reader {
            user: workspace.reader.clone(),
            password: password.trim().to_string(),
        })
    }

    async fn query(
        &self,
        workspace: &WorkspaceDatabase,
        sql: &str,
        settings: &[(&str, String)],
    ) -> Result<Value, EngineError> {
        let reader = self.reader(workspace)?;
        let mut params: Vec<(&str, String)> = vec![
            ("database", workspace.database.clone()),
            ("default_format", "JSONCompact".into()),
            ("max_execution_time", MAX_EXECUTION_SECONDS.into()),
        ];
        for (name, value) in BARRIER_SETTINGS {
            params.push((name, value.to_string()));
        }
        params.extend(settings.iter().cloned());
        let response = self
            .http
            .post(&self.url)
            .query(&params)
            .header("X-ClickHouse-User", &reader.user)
            .header("X-ClickHouse-Key", &reader.password)
            .body(sql.to_string())
            .send()
            .await
            .map_err(|e| EngineError::Unavailable(e.to_string()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(EngineError::Query(engine_message(&text, &reader.password)));
        }
        serde_json::from_str(&text).map_err(|e| EngineError::Unavailable(e.to_string()))
    }
}

/// First line of a ClickHouse error, with the password removed in case the
/// engine ever echoes it.
fn engine_message(text: &str, password: &str) -> String {
    let first = text.lines().next().unwrap_or("query failed").trim();
    let clean = if password.is_empty() {
        first.to_string()
    } else {
        first.replace(password, "<redacted>")
    };
    format!("query failed: {clean}")
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn parse_result(body: &Value, max_rows: u32) -> QueryResult {
    let mut columns = Vec::new();
    for meta in body["meta"].as_array().into_iter().flatten() {
        let name = meta["name"].as_str().unwrap_or_default().to_string();
        let column_type = meta["type"].as_str().unwrap_or_default().to_string();
        columns.push((name, column_type));
    }
    let mut rows: Vec<Vec<Value>> = Vec::new();
    for row in body["data"].as_array().into_iter().flatten() {
        rows.push(row.as_array().cloned().unwrap_or_default());
    }
    let limit = max_rows as usize;
    let truncated = rows.len() > limit;
    rows.truncate(limit);
    QueryResult {
        columns,
        rows,
        truncated,
    }
}

#[async_trait::async_trait]
impl ServingEngine for ClickHouse {
    async fn mart_sources(
        &self,
        workspace: &WorkspaceDatabase,
        tables: &[String],
    ) -> Result<BTreeMap<String, MartSource>, EngineError> {
        if tables.is_empty() {
            return Ok(BTreeMap::new());
        }
        let names: Vec<String> = tables.iter().map(|t| quote(t)).collect();
        let sql = format!(
            "SELECT name, comment FROM system.tables WHERE database = {} AND name IN ({})",
            quote(&workspace.database),
            names.join(", ")
        );
        let body = self.query(workspace, &sql, &[]).await?;
        let mut marts = BTreeMap::new();
        for row in body["data"].as_array().into_iter().flatten() {
            let (Some(name), Some(comment)) = (row[0].as_str(), row[1].as_str()) else {
                continue;
            };
            if let Some(source) = MartSource::from_comment(comment) {
                marts.insert(name.to_string(), source);
            }
        }
        Ok(marts)
    }

    async fn mart_columns(
        &self,
        workspace: &WorkspaceDatabase,
        marts: &[String],
    ) -> Result<BTreeMap<String, Vec<String>>, EngineError> {
        if marts.is_empty() {
            return Ok(BTreeMap::new());
        }
        let names: Vec<String> = marts.iter().map(|t| quote(t)).collect();
        let sql = format!(
            "SELECT table, name FROM system.columns WHERE database = {} AND table IN ({}) \
             ORDER BY table, position",
            quote(&workspace.database),
            names.join(", ")
        );
        let body = self.query(workspace, &sql, &[]).await?;
        let mut columns: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in body["data"].as_array().into_iter().flatten() {
            let (Some(table), Some(name)) = (row[0].as_str(), row[1].as_str()) else {
                continue;
            };
            columns
                .entry(table.to_string())
                .or_default()
                .push(name.to_string());
        }
        Ok(columns)
    }

    async fn run(
        &self,
        workspace: &WorkspaceDatabase,
        sql: &str,
        max_rows: u32,
    ) -> Result<QueryResult, EngineError> {
        // One row past the limit tells whether the result was cut.
        let settings = [
            ("max_result_rows", (u64::from(max_rows) + 1).to_string()),
            ("result_overflow_mode", "break".to_string()),
        ];
        let body = self.query(workspace, sql, &settings).await?;
        Ok(parse_result(&body, max_rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_never_echo_the_password() {
        let msg = engine_message("Code: 516. DB::Exception: pw123 wrong\nstack", "pw123");
        assert_eq!(
            msg,
            "query failed: Code: 516. DB::Exception: <redacted> wrong"
        );
    }

    #[test]
    fn cuts_rows_at_the_limit() {
        let body = json!({"meta": [{"name": "n", "type": "UInt64"}], "data": [[1], [2], [3]]});
        let r = parse_result(&body, 2);
        assert_eq!(r.rows.len(), 2);
        assert!(r.truncated);
        assert_eq!(r.columns, vec![("n".to_string(), "UInt64".to_string())]);
    }
}
