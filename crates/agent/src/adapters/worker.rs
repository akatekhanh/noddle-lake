//! lake-worker processes. The environment is cleared, so the only storage
//! access a worker has is what the catalog vends for the job's principal
//! (R-02, P-CRED-01); the token travels in LAKE_TOKEN, never on argv. Job
//! SQL goes in on stdin (`--sql-stdin`): it may carry row values (change
//! feeds, system exports), which do not belong on argv and can exceed its
//! per-argument limit.
//!
//! Output is read line by line and reduced to counts and the export schema;
//! row values are dropped as they arrive.
//!
//! A sql job calling AI functions (phase 14) also gets LAKE_AI_GATEWAY_URL
//! (this plane's AI gateway - the one address its sandbox's egress opens),
//! LAKE_AI_TOKEN (the run-as principal's data token) and LAKE_AI_DEFAULTS;
//! its `ai_progress` lines (stderr) and `ai_usage` line (stdout) are read
//! as counts and nothing else of stderr is kept.

use crate::domain::ai::AiUsage;
use crate::domain::job::WorkerLimits;
use crate::domain::serving::SourceColumn;
use crate::ports::{
    AiRun, CancelSignal, DescribeRun, ExportReport, ExportRun, SqlReport, SqlRun, TargetState,
    Worker, WorkerError, WorkerErrorKind,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::UnboundedSender;

#[path = "worker_ai.rs"]
mod ai_io;

/// Variables a worker may inherit; everything else is dropped.
const INHERITED: &[&str] = &["PATH", "HOME", "TMPDIR", "RUST_LOG"];

pub struct ProcessWorker {
    bin: PathBuf,
    /// Iceberg REST base of the metastore.
    endpoint: String,
    extension_dir: Option<PathBuf>,
    /// This data plane's AI gateway (LAKE_AI_GATEWAY_URL), for sql jobs
    /// calling AI functions; None: their functions say it is missing.
    ai_gateway_url: Option<String>,
}

/// One worker process to start.
struct Launch {
    cmd: Command,
    /// Written to the worker's stdin, which is then closed.
    input: Option<Vec<u8>>,
    /// Read schema and metadata rows (export and describe runs).
    export: bool,
    /// Where the worker's AI counts go (sql jobs calling AI functions).
    ai_events: Option<UnboundedSender<AiUsage>>,
}

/// What one worker run printed, reduced.
#[derive(Default, Debug)]
struct Reduced {
    /// Read schema and metadata rows (export and describe runs only).
    export: bool,
    row_counts: BTreeMap<u64, u64>,
    schema: Vec<SourceColumn>,
    exported_rows: Option<u64>,
    /// Table properties (describe runs: statement 1 is key, value).
    properties: BTreeMap<String, String>,
    attempts: u32,
    error: Option<(String, String)>,
    /// The counts of the worker's final `ai_usage` line.
    ai_final: Option<AiUsage>,
    /// The counts of an evaluation run's last line (phase 17).
    evaluation: Option<Value>,
}

impl Reduced {
    fn absorb(&mut self, line: &str) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if let Some(stmt) = value["stmt"].as_u64() {
            *self.row_counts.entry(stmt).or_default() += 1;
            if self.export {
                self.absorb_export_row(stmt, &value["row"]);
            }
            return;
        }
        match value["event"].as_str() {
            Some("done") => self.attempts = value["attempts"].as_u64().unwrap_or(1) as u32,
            Some("error") => {
                let kind = value["kind"].as_str().unwrap_or("failed").to_string();
                let message = value["message"].as_str().unwrap_or_default();
                self.error = Some((kind, error_category(message)));
            }
            Some(crate::domain::ai::USAGE_EVENT) => self.ai_final = AiUsage::from_line(&value),
            Some(crate::domain::evaluation::EVALUATION_EVENT) => {
                self.evaluation = crate::domain::evaluation::summary(&value);
            }
            _ => {}
        }
    }

    /// Statement 0 = DESCRIBE; statement 1 = the row count (worker
    /// `export`) or table properties (`domain::feed::describe_statements`).
    fn absorb_export_row(&mut self, stmt: u64, row: &Value) {
        match stmt {
            0 => self.schema.push(SourceColumn {
                name: row["column_name"].as_str().unwrap_or_default().to_string(),
                duckdb_type: row["column_type"].as_str().unwrap_or_default().to_string(),
                nullable: row["null"].as_str() != Some("NO"),
            }),
            1 if row.get("row_count").is_some() => self.exported_rows = row["row_count"].as_u64(),
            1 => {
                if let (Some(key), Some(value)) = (row["key"].as_str(), row["value"].as_str()) {
                    self.properties.insert(key.to_string(), value.to_string());
                }
            }
            _ => {}
        }
    }

    fn failure(&self) -> WorkerError {
        let Some((kind, category)) = &self.error else {
            return crashed("worker exited without a result");
        };
        let kind = match kind.as_str() {
            "commit_conflict" => WorkerErrorKind::CommitConflict,
            "transient" => WorkerErrorKind::Transient,
            "session" => WorkerErrorKind::Session,
            _ => WorkerErrorKind::Failed,
        };
        WorkerError {
            kind,
            category: category.clone(),
        }
    }
}

/// The class of an engine error ("Catalog Error", "session step lake failed"),
/// never the rest of the message, which may quote row values.
pub fn error_category(message: &str) -> String {
    let rest = message
        .strip_prefix("job failed: ")
        .or_else(|| message.strip_prefix("commit conflict: "))
        .unwrap_or(message);
    let head = rest.split(':').next().unwrap_or_default().trim();
    let is_class = head.ends_with("Error") || head.ends_with("Exception");
    let is_session = head.starts_with("session step ");
    if (is_class || is_session) && head.len() <= 60 {
        head.to_string()
    } else {
        "error".to_string()
    }
}

fn crashed(category: &str) -> WorkerError {
    WorkerError {
        kind: WorkerErrorKind::Crashed,
        category: category.to_string(),
    }
}

impl ProcessWorker {
    pub fn new(bin: PathBuf, endpoint: String, extension_dir: Option<PathBuf>) -> Self {
        Self {
            bin,
            endpoint,
            extension_dir,
            ai_gateway_url: None,
        }
    }

    /// The AI gateway sql jobs calling AI functions reach (phase 14).
    pub fn with_ai_gateway(mut self, url: &str) -> Self {
        self.ai_gateway_url = Some(url.trim_end_matches('/').to_string()).filter(|u| !u.is_empty());
        self
    }

    /// One worker process for one job, with its compute's limits and tag.
    fn limited(
        &self,
        (catalog, token, work_dir): (&str, &str, &Path),
        limits: &WorkerLimits,
    ) -> Command {
        let mut cmd = self.command(catalog, token, work_dir);
        if let Some(threads) = limits.threads {
            cmd.args(["--threads", &threads.to_string()]);
        }
        if let Some(gb) = limits.memory_gb {
            cmd.args(["--memory-limit", &format!("{gb}GB")]);
        }
        if let Some(label) = &limits.label {
            cmd.args(["--label", label]);
        }
        cmd
    }

    fn command(&self, catalog: &str, token: &str, work_dir: &Path) -> Command {
        let mut cmd = Command::new(&self.bin);
        cmd.env_clear();
        for key in INHERITED {
            if let Ok(value) = std::env::var(key) {
                cmd.env(key, value);
            }
        }
        if let Some(dir) = &self.extension_dir {
            cmd.env("LAKE_WORKER_EXTENSION_DIR", dir);
        }
        cmd.env("LAKE_TOKEN", token)
            .args(["--endpoint", &self.endpoint, "--catalog", catalog])
            .arg("--temp-dir")
            .arg(work_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        cmd
    }

    async fn run(
        &self,
        launch: Launch,
        work_dir: &Path,
        cancel: CancelSignal,
    ) -> Result<Reduced, WorkerError> {
        tokio::fs::create_dir_all(work_dir)
            .await
            .map_err(|_| crashed("cannot create the job's work directory"))?;
        let Launch {
            mut cmd,
            input,
            export,
            ai_events,
        } = launch;
        if input.is_some() {
            cmd.stdin(Stdio::piped());
        }
        if ai_events.is_some() {
            cmd.stderr(Stdio::piped());
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| crashed("cannot start lake-worker"))?;
        if let Some(input) = input {
            feed_stdin(&mut child, input)?;
        }
        let progress = match (child.stderr.take(), &ai_events) {
            (Some(stderr), Some(tx)) => {
                Some(tokio::spawn(ai_io::read_progress(stderr, tx.clone())))
            }
            _ => None,
        };
        let reduced = read_until_exit(&mut child, cancel, export).await?;
        let status = child
            .wait()
            .await
            .map_err(|_| crashed("lost the worker process"))?;
        // Progress lines first, then the final counts: they go out last.
        if let Some(task) = progress {
            let _ = task.await;
        }
        if let (Some(tx), Some(usage)) = (&ai_events, reduced.ai_final) {
            let _ = tx.send(usage);
        }
        if status.success() {
            Ok(reduced)
        } else {
            Err(reduced.failure())
        }
    }
}

/// Writes `input` to the worker's stdin in the background, then closes it;
/// the worker reads all of it before it starts, while stdout is drained here.
fn feed_stdin(child: &mut Child, input: Vec<u8>) -> Result<(), WorkerError> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| crashed("worker has no stdin"))?;
    tokio::spawn(async move {
        // A worker that died early closes the pipe; its exit status reports it.
        let _ = stdin.write_all(&input).await;
        let _ = stdin.shutdown().await;
    });
    Ok(())
}

/// The statements as lake-worker's `--sql-stdin` reads them: a JSON array.
fn statements_input(statements: &[String]) -> Vec<u8> {
    serde_json::Value::from(statements.to_vec())
        .to_string()
        .into_bytes()
}

/// Reads stdout to the end, or kills the worker when the job is cancelled.
async fn read_until_exit(
    child: &mut Child,
    mut cancel: CancelSignal,
    export: bool,
) -> Result<Reduced, WorkerError> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| crashed("worker has no stdout"))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut reduced = Reduced {
        export,
        ..Reduced::default()
    };
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => reduced.absorb(&line),
                Ok(None) | Err(_) => return Ok(reduced),
            },
            changed = cancel.changed() => {
                if changed.is_ok() && *cancel.borrow() {
                    let _ = child.kill().await;
                    return Err(WorkerError { kind: WorkerErrorKind::Cancelled, category: "cancelled".into() });
                }
            }
        }
    }
}

impl ProcessWorker {
    /// One sql run; with `ai`, the worker reaches the AI gateway and its
    /// counts go to `ai.events`.
    async fn sql(
        &self,
        run: &SqlRun,
        ai: Option<&AiRun>,
        cancel: CancelSignal,
    ) -> Result<SqlReport, WorkerError> {
        let target = (
            run.catalog.as_str(),
            run.token.expose(),
            run.work_dir.as_path(),
        );
        let mut cmd = self.limited(target, &run.limits);
        cmd.arg("--sql-stdin");
        if run.transaction {
            cmd.arg("--transaction");
        }
        if let Some(ai) = ai {
            ai_io::env(&mut cmd, self.ai_gateway_url.as_deref(), ai);
        }
        let launch = Launch {
            cmd,
            input: Some(statements_input(&run.statements)),
            export: false,
            ai_events: ai.map(|a| a.events.clone()),
        };
        let reduced = self.run(launch, &run.work_dir, cancel).await?;
        // One count per statement, 0 for one that returned no rows.
        let emitted = reduced.row_counts.keys().max().map_or(0, |last| last + 1);
        let statements = u64::try_from(run.statements.len())
            .unwrap_or(u64::MAX)
            .max(emitted);
        let mut row_counts = Vec::new();
        for stmt in 0..statements {
            row_counts.push(reduced.row_counts.get(&stmt).copied().unwrap_or(0));
        }
        Ok(SqlReport {
            attempts: reduced.attempts.max(1),
            row_counts,
        })
    }
}

#[async_trait::async_trait]
impl Worker for ProcessWorker {
    async fn run_sql(&self, run: &SqlRun, cancel: CancelSignal) -> Result<SqlReport, WorkerError> {
        self.sql(run, None, cancel).await
    }

    async fn run_sql_ai(
        &self,
        run: &SqlRun,
        ai: &AiRun,
        cancel: CancelSignal,
    ) -> Result<SqlReport, WorkerError> {
        self.sql(run, Some(ai), cancel).await
    }

    async fn run_evaluation(
        &self,
        run: &SqlRun,
        ai: &AiRun,
        cancel: CancelSignal,
    ) -> Result<Value, WorkerError> {
        let target = (
            run.catalog.as_str(),
            run.token.expose(),
            run.work_dir.as_path(),
        );
        let mut cmd = self.limited(target, &run.limits);
        cmd.arg("--sql-stdin")
            .env(crate::domain::evaluation::EVALUATION_ENV, "1");
        ai_io::env(&mut cmd, self.ai_gateway_url.as_deref(), ai);
        let launch = Launch {
            cmd,
            input: Some(statements_input(&run.statements)),
            export: false,
            ai_events: None,
        };
        let reduced = self.run(launch, &run.work_dir, cancel).await?;
        reduced
            .evaluation
            .ok_or_else(|| crashed("the evaluation reported no counts"))
    }

    async fn export(
        &self,
        run: &ExportRun,
        cancel: CancelSignal,
    ) -> Result<ExportReport, WorkerError> {
        let target = (
            run.catalog.as_str(),
            run.token.expose(),
            run.work_dir.as_path(),
        );
        let mut cmd = self.limited(target, &run.limits);
        cmd.args(["--export-table", &run.source_table])
            .args(["--snapshot-id", &run.snapshot_id.to_string()])
            .arg("--export-path")
            .arg(&run.path);
        let launch = Launch {
            cmd,
            input: None,
            export: true,
            ai_events: None,
        };
        let reduced = self.run(launch, &run.work_dir, cancel).await?;
        let row_count = reduced
            .exported_rows
            .ok_or_else(|| crashed("export reported no row count"))?;
        Ok(ExportReport {
            columns: reduced.schema,
            row_count,
        })
    }
    async fn describe(
        &self,
        run: &DescribeRun,
        cancel: CancelSignal,
    ) -> Result<TargetState, WorkerError> {
        let mut cmd = self.command(&run.catalog, run.token.expose(), &run.work_dir);
        for sql in &run.statements {
            cmd.args(["--sql", sql]);
        }
        let launch = Launch {
            cmd,
            input: None,
            export: true,
            ai_events: None,
        };
        let reduced = self.run(launch, &run.work_dir, cancel).await?;
        Ok(TargetState {
            columns: reduced.schema,
            properties: reduced.properties,
        })
    }

    async fn discard(&self, work_dir: &Path) {
        let _ = tokio::fs::remove_dir_all(work_dir).await;
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
