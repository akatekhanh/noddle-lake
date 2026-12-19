//! The warehouse engine: DuckDB in the gateway process, one locked-down
//! in-memory connection per statement, built with lake-worker's session plan
//! (R-08 lockdown, a connection-scoped catalog secret, Iceberg REST ATTACH
//! with vended credentials, R-02). Each catalog the statement names is
//! attached as `lake_<catalog>` with the caller's catalog token, so every
//! table load is the catalog's decision for the caller. Size limits of the
//! warehouse (threads, memory) and profiling are set before the
//! configuration is locked; the profile comes from DuckDB's profiling API.
//!
//! The statement runs on a blocking thread; cancelling interrupts it.
//!
//! Phase 14: with an AI gateway configured (`with_ai`), a statement that
//! calls AI functions gets them registered on its connection (lake-worker's
//! ai_sql) with the caller's data token, and runs `ai_sql::prepare`d.

use super::duckdb_value::{to_json, type_name};
use crate::domain::statement::alias;
use crate::domain::statements::Rows;
use crate::ports::warehouse::AiSession;
use crate::ports::warehouse::{Cancel, EngineFailure, EngineOutput, EngineRun, WarehouseEngine};
use duckdb::profiling::ProfilingInfo;
use lake_worker::ai_sql::{self, AiLimits, AiRuntime, AiTransport};
use lake_worker::catalog::AttachSpec;
use lake_worker::federation::{self, ForeignAttach};
use lake_worker::session::SessionBuilder;
use lake_worker::session::lockdown::ALLOWED_DIRECTORIES;
use lake_worker::session::plan::{Step, StepKind};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

pub struct DuckDbEngine {
    /// Iceberg REST base the catalogs are attached from.
    endpoint: String,
    /// Storage prefix reachable once external access is off (`s3://`).
    storage_prefix: String,
    extension_dir: Option<String>,
    /// One spill directory per statement lives under it.
    scratch: PathBuf,
    /// The AI gateway the AI functions call, and their limits.
    ai: Option<(Arc<dyn AiTransport>, AiLimits)>,
}

impl DuckDbEngine {
    pub fn new(
        endpoint: &str,
        storage_prefix: &str,
        extension_dir: Option<String>,
        scratch: PathBuf,
    ) -> Self {
        Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            storage_prefix: storage_prefix.to_string(),
            extension_dir,
            scratch,
            ai: None,
        }
    }

    /// Run AI functions through `transport` (the data plane's AI gateway).
    pub fn with_ai(mut self, transport: Arc<dyn AiTransport>, limits: AiLimits) -> Self {
        self.ai = Some((transport, limits));
        self
    }

    /// A statement's AI runtime; without a gateway the functions refuse.
    fn ai_runtime(&self, session: AiSession) -> Arc<AiRuntime> {
        let (transport, limits) = self.ai.clone().unwrap_or_else(|| {
            let none: Arc<dyn AiTransport> = Arc::new(ai_sql::Unconfigured);
            (none, AiLimits::WAREHOUSE)
        });
        Arc::new(AiRuntime::new(
            transport,
            &session.data_token,
            session.defaults,
            limits,
        ))
    }

    /// The session plan: the worker's, with one ATTACH per catalog and the
    /// statement's settings inserted before the after-attach lockdown.
    fn steps(&self, run: &EngineRun, temp_dir: &str) -> Vec<Step> {
        let first = run.catalogs.first().cloned().unwrap_or_default();
        let spec = AttachSpec::new(&self.endpoint, &first, &alias(&first), &run.catalog_token);
        let builder = SessionBuilder::new(spec, &self.storage_prefix)
            .extension_dir(self.extension_dir.clone())
            .temp_dir(Some(temp_dir.to_string()))
            .limits(run.threads, run.memory_gb.map(|gb| format!("{gb}GB")));
        let mut steps = builder.steps();
        if run.catalogs.is_empty() {
            // Nothing to read from the lake: no extension, secret or ATTACH.
            steps.retain(|s| {
                !matches!(
                    s.kind,
                    StepKind::Secret
                        | StepKind::Attach
                        | StepKind::Extension
                        | StepKind::ExtensionDir
                )
            });
        }
        // Before the after-attach lockdown, which ends with the lock:
        // foreign catalogs (ADR-032), more lake catalogs, profiling.
        let at = steps
            .iter()
            .position(|s| s.label == ALLOWED_DIRECTORIES)
            .unwrap_or(steps.len());
        let mut extra = federation::steps(&run.foreign, self.extension_dir.as_deref());
        extra.extend(extra_steps(&self.endpoint, run));
        steps.splice(at..at, extra);
        steps
    }
}

fn optional(label: &str, sql: String) -> Step {
    Step {
        kind: StepKind::Lockdown { required: false },
        label: label.to_string(),
        sql,
    }
}

/// More catalogs and profiling (the warehouse's limits are the plan's).
fn extra_steps(endpoint: &str, run: &EngineRun) -> Vec<Step> {
    let mut steps: Vec<Step> = run
        .catalogs
        .iter()
        .skip(1)
        .map(|c| {
            let spec = AttachSpec::new(endpoint, c, &alias(c), &run.catalog_token);
            Step {
                kind: StepKind::Attach,
                label: alias(c),
                sql: spec.attach_sql(),
            }
        })
        .collect();
    steps.push(optional(
        "enable_profiling",
        "PRAGMA enable_profiling = 'no_output'".into(),
    ));
    steps.push(optional(
        "profiling_mode",
        "PRAGMA profiling_mode = 'standard'".into(),
    ));
    steps
}

/// Map a DuckDB error to a statement failure; the token never appears.
fn classify(message: String) -> EngineFailure {
    let m = message.to_ascii_lowercase();
    if m.contains("interrupt") {
        EngineFailure::Cancelled
    } else if m.contains("permission_denied") || m.contains("forbidden") || m.contains("403") {
        EngineFailure::PermissionDenied(message)
    } else {
        EngineFailure::Query(message)
    }
}

/// A profiling tree as the JSON shape `domain::profile` reads.
fn profile_json(info: &ProfilingInfo) -> Value {
    let mut node: Map<String, Value> = info
        .metrics
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), Value::String(v.clone())))
        .collect();
    let children: Vec<Value> = info.children.iter().map(profile_json).collect();
    node.insert("children".into(), Value::Array(children));
    Value::Object(node)
}

struct Blocking {
    steps: Vec<Step>,
    sql: String,
    row_limit: u32,
    redact: AttachSpec,
    /// Foreign attachments, whose passwords are removed from errors too.
    foreign: Vec<ForeignAttach>,
    /// The AI functions' runtime when the statement calls them.
    ai: Option<Arc<AiRuntime>>,
}

impl Blocking {
    /// A DuckDB message without the catalog token or any password.
    fn redacted(&self, message: &str) -> String {
        federation::redact_all(&self.foreign, &self.redact.redact(message))
    }
}

/// The statement as the engine runs it: AI rewrites applied (phase 14).
fn engine_sql(job: &Blocking) -> Result<String, EngineFailure> {
    let Some(rt) = &job.ai else {
        return Ok(job.sql.clone());
    };
    ai_sql::prepare(&job.sql, rt).map_err(|e| match e.code {
        ai_sql::Code::PermissionDenied => EngineFailure::PermissionDenied(e.to_string()),
        _ => EngineFailure::Query(e.to_string()),
    })
}

fn execute(
    job: Blocking,
    handle: mpsc::Sender<std::sync::Arc<duckdb::InterruptHandle>>,
) -> Result<EngineOutput, EngineFailure> {
    let fail = |e: duckdb::Error| classify(job.redacted(&e.to_string()));
    let conn = duckdb::Connection::open_in_memory()
        .map_err(|e| EngineFailure::Unavailable(e.to_string()))?;
    let _ = handle.send(conn.interrupt_handle());
    if let Some(rt) = &job.ai {
        ai_sql::register(&conn, rt.clone())
            .map_err(|e| EngineFailure::Unavailable(format!("AI functions: {e}")))?;
    }
    for step in &job.steps {
        if let Err(e) = conn.execute_batch(&step.sql) {
            if step.kind == (StepKind::Lockdown { required: false }) {
                continue;
            }
            let message = job.redacted(&e.to_string());
            return Err(match step.kind {
                StepKind::Attach => classify(message),
                _ => EngineFailure::Unavailable(format!("session step {}: {message}", step.label)),
            });
        }
    }
    let sql = engine_sql(&job)?;
    let limited = format!(
        "SELECT * FROM ({sql}) AS noddle_statement LIMIT {}",
        u64::from(job.row_limit) + 1
    );
    let mut stmt = conn.prepare(&limited).map_err(fail)?;
    let mut out = Rows::default();
    {
        let mut rows = stmt.query([]).map_err(fail)?;
        if let Some(s) = rows.as_ref() {
            let names = s.column_names();
            out.columns = names
                .into_iter()
                .enumerate()
                .map(|(i, n)| (n, type_name(&s.column_type(i))))
                .collect();
        }
        let width = out.columns.len();
        while let Some(row) = rows.next().map_err(fail)? {
            if out.rows.len() >= job.row_limit as usize {
                out.truncated = true;
                break;
            }
            let mut values = Vec::with_capacity(width);
            for i in 0..width {
                values.push(to_json(
                    row.get::<_, duckdb::types::Value>(i).map_err(fail)?,
                ));
            }
            out.rows.push(values);
        }
    }
    drop(stmt);
    let profile = conn.get_profiling_info().map(|p| profile_json(&p));
    Ok(EngineOutput { rows: out, profile })
}

#[async_trait::async_trait]
impl WarehouseEngine for DuckDbEngine {
    async fn run(&self, run: EngineRun, cancel: Cancel) -> Result<EngineOutput, EngineFailure> {
        self.run_engine(run, None, cancel).await
    }

    async fn run_with_ai(
        &self,
        run: EngineRun,
        ai: Option<AiSession>,
        cancel: Cancel,
    ) -> Result<EngineOutput, EngineFailure> {
        self.run_engine(run, ai, cancel).await
    }
}

impl DuckDbEngine {
    async fn run_engine(
        &self,
        run: EngineRun,
        ai: Option<AiSession>,
        cancel: Cancel,
    ) -> Result<EngineOutput, EngineFailure> {
        let ai = ai.map(|s| self.ai_runtime(s));
        let dir = self
            .scratch
            .join(format!("statement-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| EngineFailure::Unavailable(e.to_string()))?;
        let job = Blocking {
            steps: self.steps(&run, &dir.display().to_string()),
            sql: run.sql.clone(),
            row_limit: run.row_limit,
            redact: AttachSpec::new(&self.endpoint, "", "", &run.catalog_token),
            foreign: run.foreign.clone(),
            ai: ai.clone(),
        };
        for e in federation::egress(&run.foreign) {
            tracing::debug!(egress = %e, "statement reads a foreign catalog");
        }
        let (tx, rx) = mpsc::channel();
        let mut task = tokio::task::spawn_blocking(move || execute(job, tx));
        let result = tokio::select! {
            r = &mut task => r,
            () = cancel.cancelled() => {
                ai.iter().for_each(|rt| rt.cancel());
                if let Ok(handle) = rx.recv_timeout(std::time::Duration::from_secs(5)) {
                    handle.interrupt();
                }
                task.await
            }
        };
        let _ = std::fs::remove_dir_all(&dir);
        if cancel.is_cancelled() {
            return Err(EngineFailure::Cancelled);
        }
        result.map_err(|e| EngineFailure::Unavailable(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(catalogs: &[&str]) -> EngineRun {
        EngineRun {
            sql: "SELECT 1".into(),
            catalogs: catalogs.iter().map(|c| c.to_string()).collect(),
            foreign: vec![],
            catalog_token: "job:zz-secret-zz".into(),
            row_limit: 10,
            threads: Some(4),
            memory_gb: Some(8),
        }
    }

    fn engine() -> DuckDbEngine {
        DuckDbEngine::new(
            "http://m/api/2.1/unity-catalog/iceberg",
            "s3://",
            None,
            "/tmp".into(),
        )
    }

    #[test]
    fn attaches_every_catalog_and_sets_limits_before_the_lock() {
        let steps = engine().steps(&run(&["main", "system"]), "/spill");
        let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
        let pos = |l: &str| {
            labels
                .iter()
                .position(|x| *x == l)
                .unwrap_or_else(|| panic!("{l}: {labels:?}"))
        };
        assert!(pos("lake_main") < pos("lake_system"));
        assert!(pos("threads") < pos("lock_configuration"));
        assert!(pos("lake_system") < pos("enable_profiling"));
        assert!(pos("enable_profiling") < pos("lock_configuration"));
        assert!(pos("memory_limit") < pos("enable_external_access"));
        assert_eq!(labels.last(), Some(&"lock_configuration"));
        assert!(!format!("{steps:?}").contains("zz-secret-zz"));
    }

    #[test]
    fn a_statement_without_tables_attaches_nothing() {
        let steps = engine().steps(&run(&[]), "/spill");
        assert!(steps.iter().all(|s| !matches!(
            s.kind,
            StepKind::Attach | StepKind::Secret | StepKind::Extension
        )));
        assert_eq!(
            steps.last().map(|s| s.label.as_str()),
            Some("lock_configuration")
        );
    }

    #[test]
    fn classifies_errors() {
        assert_eq!(
            classify("INTERRUPT Error: Interrupted!".into()),
            EngineFailure::Cancelled
        );
        assert!(matches!(
            classify("HTTP 403: PERMISSION_DENIED: you do not have SELECT".into()),
            EngineFailure::PermissionDenied(_)
        ));
        assert!(matches!(
            classify("Catalog Error: Table x does not exist".into()),
            EngineFailure::Query(_)
        ));
    }

    #[tokio::test]
    async fn runs_a_statement_without_tables_and_truncates() {
        let mut r = run(&[]);
        r.sql = "SELECT range AS n FROM range(5)".into();
        r.row_limit = 3;
        let engine = DuckDbEngine::new(
            "http://127.0.0.1:9/iceberg",
            "s3://",
            None,
            std::env::temp_dir(),
        );
        let out = engine.run(r, Cancel::default()).await.unwrap();
        assert_eq!(
            out.rows.columns,
            vec![("n".to_string(), "BIGINT".to_string())]
        );
        assert_eq!(out.rows.rows.len(), 3);
        assert!(out.rows.truncated);
        let profile = crate::domain::profile::map(&out.profile.unwrap());
        assert!(!profile.operators.is_empty());
    }

    struct Gateway;

    impl AiTransport for Gateway {
        fn chat(
            &self,
            token: &str,
            endpoint: &str,
            body: &Value,
        ) -> Result<String, ai_sql::AiError> {
            if endpoint == "denied" {
                return Err(ai_sql::AiError::new(
                    ai_sql::Code::PermissionDenied,
                    "ai",
                    "serving endpoint \"denied\": you do not have CAN_QUERY on this serving_endpoint.",
                ));
            }
            Ok(format!(
                "{token}:{}",
                body["messages"][0]["content"].as_str().unwrap_or_default()
            ))
        }
        fn embed(&self, _: &str, _: &str, _: &[String]) -> Result<Vec<Vec<f64>>, ai_sql::AiError> {
            Ok(vec![])
        }
        fn vector_query(
            &self,
            _: &str,
            _: &str,
            _: &Value,
        ) -> Result<ai_sql::transport::VectorAnswer, ai_sql::AiError> {
            Ok(ai_sql::transport::VectorAnswer::default())
        }
    }

    #[tokio::test]
    async fn runs_ai_functions_as_the_caller() {
        let engine = DuckDbEngine::new(
            "http://127.0.0.1:9/iceberg",
            "s3://",
            None,
            std::env::temp_dir(),
        )
        .with_ai(Arc::new(Gateway), AiLimits::WAREHOUSE);
        let session = || AiSession {
            data_token: "tok".into(),
            defaults: ai_sql::AiDefaults::default(),
        };
        let mut r = run(&[]);
        r.sql = "SELECT ai_query('chat', 'hi') AS a".into();
        let out = engine
            .run_with_ai(r.clone(), Some(session()), Cancel::default())
            .await
            .unwrap();
        assert_eq!(out.rows.rows, vec![vec![Value::String("tok:hi".into())]]);
        r.sql = "SELECT ai_query('denied', 'hi') AS a".into();
        let e = engine
            .run_with_ai(r.clone(), Some(session()), Cancel::default())
            .await
            .unwrap_err();
        assert!(
            matches!(&e, EngineFailure::PermissionDenied(m) if m.contains("PERMISSION_DENIED: ai_query: serving endpoint")),
            "{e:?}"
        );
        // Without the session the functions are not there at all.
        r.sql = "SELECT ai_gen('hi')".into();
        assert!(matches!(
            engine.run(r, Cancel::default()).await,
            Err(EngineFailure::Query(_))
        ));
    }
}
