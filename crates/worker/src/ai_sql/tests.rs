//! AI functions on a real in-memory DuckDB with a fake AI gateway.

use super::error::Code;
use super::transport::{AiTransport, VectorAnswer, about, gateway_error};
use super::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Answer = Box<dyn Fn(&str, &Value) -> Result<String, AiError> + Send + Sync>;

/// Records every call; `answer` decides chat answers.
struct Fake {
    calls: Mutex<Vec<(String, String, Value)>>,
    answer: Answer,
    rate_limited_once: Mutex<bool>,
}

impl Fake {
    fn new(
        answer: impl Fn(&str, &Value) -> Result<String, AiError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(vec![]),
            answer: Box::new(answer),
            rate_limited_once: Mutex::new(false),
        })
    }

    fn echo() -> Arc<Self> {
        Self::new(|_, body| Ok(user_text(body).to_uppercase()))
    }

    fn calls(&self) -> Vec<(String, String, Value)> {
        self.calls.lock().unwrap().clone()
    }
}

fn user_text(body: &Value) -> String {
    let m = body["messages"].as_array().unwrap();
    m.last().unwrap()["content"].as_str().unwrap().to_string()
}

fn denied(endpoint: &str) -> AiError {
    let body = json!({ "error_code": "PERMISSION_DENIED", "message": "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint." });
    about(gateway_error(403, &body), "serving endpoint", endpoint)
}

impl AiTransport for Fake {
    fn chat(&self, token: &str, endpoint: &str, body: &Value) -> Result<String, AiError> {
        self.calls
            .lock()
            .unwrap()
            .push((token.into(), endpoint.into(), body.clone()));
        if endpoint == "denied" {
            return Err(denied(endpoint));
        }
        if endpoint == "busy" {
            let mut once = self.rate_limited_once.lock().unwrap();
            if !*once {
                *once = true;
                let mut e = AiError::new(Code::ResourceExhausted, "ai", "rate limit reached");
                e.retry_after = Some(std::time::Duration::from_millis(1));
                return Err(e);
            }
        }
        (self.answer)(endpoint, body)
    }

    fn embed(
        &self,
        token: &str,
        endpoint: &str,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, AiError> {
        self.calls
            .lock()
            .unwrap()
            .push((token.into(), endpoint.into(), json!(inputs)));
        Ok(inputs
            .iter()
            .map(|t| {
                if t.starts_with('a') {
                    vec![1.0, 0.0]
                } else {
                    vec![0.0, 1.0]
                }
            })
            .collect())
    }

    fn vector_query(
        &self,
        token: &str,
        index: &str,
        body: &Value,
    ) -> Result<VectorAnswer, AiError> {
        self.calls
            .lock()
            .unwrap()
            .push((token.into(), index.into(), body.clone()));
        if index == "main.hr.private_idx" {
            let b = json!({ "error_code": "PERMISSION_DENIED", "message": "PERMISSION_DENIED: you do not have SELECT on this table." });
            return Err(about(gateway_error(403, &b), "vector index", index));
        }
        Ok(VectorAnswer {
            columns: vec!["id".into(), "body".into(), "score".into()],
            rows: vec![vec![json!(7), json!("rust docs"), json!(0.9)]],
        })
    }
}

fn defaults() -> AiDefaults {
    AiDefaults {
        chat_endpoint: Some("chat".into()),
        embedding_endpoint: Some("embed".into()),
        ..Default::default()
    }
}

fn engine(
    fake: &Arc<Fake>,
    limits: AiLimits,
    d: AiDefaults,
) -> (duckdb::Connection, Arc<AiRuntime>) {
    let rt = Arc::new(AiRuntime::new(fake.clone(), "data-token", d, limits));
    let conn = duckdb::Connection::open_in_memory().unwrap();
    register(&conn, rt.clone()).unwrap();
    conn.execute_batch(
        "CREATE TABLE t AS SELECT * FROM (VALUES ('a', 1), ('b', 2), ('a', 3), (NULL, 4), ('b', 5)) AS v(p, n)",
    )
    .unwrap();
    (conn, rt)
}

fn texts(
    conn: &duckdb::Connection,
    rt: &AiRuntime,
    sql: &str,
) -> Result<Vec<Option<String>>, String> {
    let sql = prepare(sql, rt).map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, Option<String>>(0))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

const LIMITS: AiLimits = AiLimits {
    max_rows: 100,
    concurrency: 4,
};

#[test]
fn ai_query_sends_each_distinct_prompt_once_with_the_callers_token() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let out = texts(&conn, &rt, "SELECT ai_query('chat', p) FROM t ORDER BY n").unwrap();
    assert_eq!(
        out,
        vec![
            Some("A".into()),
            Some("B".into()),
            Some("A".into()),
            None,
            Some("B".into())
        ]
    );
    let calls = fake.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls
            .iter()
            .all(|(token, endpoint, _)| token == "data-token" && endpoint == "chat")
    );
    assert_eq!(rt.progress().rows, 4);
}

// covers("AC-AI14-01")
#[test]
fn ai_query_without_can_query_fails_naming_the_endpoint_or_returns_row_errors() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let e = texts(&conn, &rt, "SELECT ai_query('denied', p) FROM t").unwrap_err();
    let (code, message) = public(&e).unwrap();
    assert_eq!(code, "PERMISSION_DENIED");
    assert!(
        message.starts_with("PERMISSION_DENIED: ai_query: serving endpoint \"denied\""),
        "{message}"
    );

    let sql = prepare(
        "SELECT r.response, r.error_message FROM (SELECT ai_query('denied', p, '{\"fail_on_error\": false}') AS r FROM t WHERE p IS NOT NULL) s",
        &rt,
    )
    .unwrap();
    assert!(sql.contains("ai_query_with_errors"), "{sql}");
    let mut stmt = conn.prepare(&sql).unwrap();
    let rows: Vec<(Option<String>, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), 4);
    for (response, error) in rows {
        assert_eq!(response, None);
        assert!(error.unwrap().contains("CAN_QUERY"));
    }
    assert_eq!(rt.progress().failed_rows, 4);
}

#[test]
fn a_non_constant_fail_on_error_is_refused() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let e = texts(
        &conn,
        &rt,
        "SELECT ai_query('chat', p, '{\"fail_on_error\": ' || 'false}') FROM t",
    )
    .unwrap_err();
    assert!(
        e.contains("INVALID_PARAMETER_VALUE: ai_query: fail_on_error false needs"),
        "{e}"
    );
}

// covers("AC-AI14-03")
#[test]
fn the_row_guard_stops_a_statement_before_its_rows_are_sent() {
    let fake = Fake::echo();
    let limits = AiLimits {
        max_rows: 3,
        concurrency: 4,
    };
    let (conn, rt) = engine(&fake, limits, defaults());
    let e = texts(&conn, &rt, "SELECT ai_query('chat', p) FROM t").unwrap_err();
    assert!(
        e.contains("INVALID_PARAMETER_VALUE: ai_query: this statement sends more than 3 rows"),
        "{e}"
    );
    assert!(fake.calls().is_empty());
    // An option lowers the guard, never raises it.
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let e = texts(
        &conn,
        &rt,
        "SELECT ai_query('chat', p, '{\"max_rows\": 2}') FROM t",
    )
    .unwrap_err();
    assert!(e.contains("more than 2 rows"), "{e}");
    // The next statement starts its own count.
    rt.begin_statement();
    let ok = texts(
        &conn,
        &rt,
        "SELECT ai_query('chat', p) FROM (SELECT p FROM t WHERE p IS NOT NULL LIMIT 1)",
    );
    assert_eq!(ok.unwrap().len(), 1);
}

#[test]
fn task_functions_call_the_workspace_default_and_shape_answers() {
    let fake = Fake::new(|endpoint, body| {
        let system = body["messages"][0]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        Ok(match endpoint {
            "labels" if system.contains("Classify the user's text") => "Feature.".into(),
            "chat" if system.contains("sentiment") => "Mixed".into(),
            "chat" if system.contains("at most 5 words") => "short".into(),
            "chat" if system.contains("\"es\"") => "hola".into(),
            "chat" if system.contains("Extract") => "{\"person\": \"Ada\"}".into(),
            _ => "unexpected".into(),
        })
    });
    let mut d = defaults();
    d.task_endpoints
        .insert("ai_classify".into(), "labels".into());
    let (conn, rt) = engine(&fake, LIMITS, d);
    let one = |sql: &str| texts(&conn, &rt, sql).unwrap().remove(0);
    assert_eq!(
        one("SELECT ai_classify('x', ['bug', 'feature'])"),
        Some("feature".into())
    );
    assert_eq!(
        one("SELECT ai_classify('x', 'bug, feature')"),
        Some("feature".into())
    );
    assert_eq!(
        one("SELECT ai_analyze_sentiment('meh')"),
        Some("mixed".into())
    );
    assert_eq!(
        one("SELECT ai_summarize('long text', 5)"),
        Some("short".into())
    );
    assert_eq!(
        one("SELECT ai_translate('hello', 'es')"),
        Some("hola".into())
    );
    assert_eq!(
        one("SELECT ai_extract('Ada wrote it', ['person', 'place'])"),
        Some("{\"person\":\"Ada\",\"place\":null}".into())
    );
    assert_eq!(one("SELECT ai_gen(NULL)"), None);
    let e = texts(&conn, &rt, "SELECT ai_classify('x', ['only'])").unwrap_err();
    assert!(
        e.contains("INVALID_PARAMETER_VALUE: ai_classify: labels"),
        "{e}"
    );
}

// covers("AC-AI14-02")
#[test]
fn a_task_function_without_a_default_endpoint_fails_naming_itself() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, AiDefaults::default());
    let e = texts(&conn, &rt, "SELECT ai_fix_grammar(p) FROM t").unwrap_err();
    assert!(e.contains("FAILED_PRECONDITION: ai_fix_grammar: this workspace has no default chat serving endpoint"), "{e}");
    let d = AiDefaults {
        chat_endpoint: Some("denied".into()),
        ..Default::default()
    };
    let (conn, rt) = engine(&fake, LIMITS, d);
    let e = texts(&conn, &rt, "SELECT ai_gen(p) FROM t").unwrap_err();
    assert!(
        e.contains("PERMISSION_DENIED: ai_gen: serving endpoint \"denied\""),
        "{e}"
    );
}

#[test]
fn ai_similarity_embeds_distinct_texts_in_one_batch() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let sql = "SELECT ai_similarity(p, 'apple') FROM t ORDER BY n";
    let mut stmt = conn.prepare(&prepare(sql, &rt).unwrap()).unwrap();
    let v: Vec<Option<f64>> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(v, vec![Some(1.0), Some(0.0), Some(1.0), None, Some(0.0)]);
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, "embed");
    assert_eq!(calls[0].2, json!(["a", "apple", "b"]));
}

#[test]
fn a_rate_limited_call_is_retried() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let out = texts(&conn, &rt, "SELECT ai_query('busy', 'x')").unwrap();
    assert_eq!(out, vec![Some("X".into())]);
    assert_eq!(fake.calls().len(), 2);
}

// covers("AC-AI14-04")
#[test]
fn vector_search_is_answered_as_the_caller_and_inlined() {
    let fake = Fake::echo();
    let (conn, rt) = engine(&fake, LIMITS, defaults());
    let sql = "SELECT id, body, score FROM vector_search(index => 'main.docs.idx', query_text => 'rust', num_results => 3) AS r";
    let prepared = prepare(sql, &rt).unwrap();
    assert!(!prepared.contains("vector_search("), "{prepared}");
    let mut stmt = conn.prepare(&prepared).unwrap();
    let rows: Vec<(i64, String, f64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows, vec![(7, "rust docs".to_string(), 0.9)]);
    let calls = fake.calls();
    assert_eq!(calls[0].0, "data-token");
    assert_eq!(calls[0].1, "main.docs.idx");
    assert_eq!(calls[0].2["num_results"], 3);
    let e = prepare(
        "SELECT * FROM vector_search(index => 'main.hr.private_idx', query_text => 'x')",
        &rt,
    )
    .unwrap_err();
    assert_eq!(
        e.to_string(),
        "PERMISSION_DENIED: vector_search: vector index \"main.hr.private_idx\": you do not have SELECT on this table."
    );
}

#[test]
fn statements_without_rewrites_are_returned_as_written() {
    let fake = Fake::echo();
    let (_conn, rt) = engine(&fake, LIMITS, defaults());
    let job = "INSERT INTO t BY NAME SELECT ai_gen(p) AS p FROM t";
    assert_eq!(prepare(job, &rt).unwrap(), job);
    assert!(mentions_ai(job));
    assert!(mentions_task_function(job));
    assert!(!mentions_ai("SELECT 1"));
}

#[test]
fn reads_job_settings_from_the_environment() {
    let env = |k: &str| match k {
        "LAKE_AI_GATEWAY_URL" => Some("http://ai".to_string()),
        "LAKE_AI_TOKEN" => Some("zz-secret-zz".to_string()),
        "LAKE_AI_DEFAULTS" => Some(r#"{"chat_endpoint": "chat"}"#.to_string()),
        "LAKE_AI_MAX_ROWS" => Some("50".to_string()),
        _ => None,
    };
    let c = AiConfig::from_env(env).unwrap();
    assert_eq!(c.defaults.chat_endpoint.as_deref(), Some("chat"));
    assert_eq!(c.limits.max_rows, 50);
    assert!(!format!("{c:?}").contains("zz-secret-zz"));
    assert!(c.runtime().is_ok());
    let bad = AiConfig::from_env(|k| (k == "LAKE_AI_MAX_ROWS").then(|| "0".to_string()));
    assert!(bad.is_err());
    let none = AiConfig::from_env(|_| None).unwrap();
    assert_eq!(none.limits, AiLimits::JOB);
}

#[test]
fn unconfigured_compute_refuses_with_failed_precondition() {
    let rt = Arc::new(AiRuntime::new(
        Arc::new(Unconfigured),
        "",
        defaults(),
        LIMITS,
    ));
    let conn = duckdb::Connection::open_in_memory().unwrap();
    register(&conn, rt.clone()).unwrap();
    let e = texts(&conn, &rt, "SELECT ai_gen('hi')").unwrap_err();
    assert!(
        e.contains("FAILED_PRECONDITION: ai_gen: AI functions are not available"),
        "{e}"
    );
}
