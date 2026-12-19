//! LakeRows over the worker's table-writing path (phase 13): rows queue in
//! memory per table and are written in batches - one Iceberg commit per
//! batch - by a DuckDB session built with lake-worker's session plan
//! (lockdown, connection-scoped catalog secret, Iceberg REST ATTACH with
//! vended credentials) and its retrying runner, exactly as a job worker
//! writes. The catalog token acts for the endpoint's creator, who owns the
//! tables, so the catalog decides MODIFY. Payloads never reach the tracing
//! log: a failed write logs its table, row count and the error's first line.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use crate::domain::rows::{Cell, Row};
use crate::ports::{LakeRow, LakeRows};
use lake_worker::catalog::AttachSpec;
use lake_worker::output::Memory;
use lake_worker::retry::BoundedBackoff;
use lake_worker::runner::{Job, run_with_retry};
use lake_worker::session::SessionBuilder;
use lake_worker::sql::{ident, literal};

/// The alias the target catalog is attached as.
const ALIAS: &str = "lake_out";

/// Where and how the writer writes.
#[derive(Clone, Debug)]
pub struct WriterConfig {
    /// Iceberg REST base of the catalog.
    pub endpoint: String,
    /// Storage prefix reachable once external access is off (`s3://`).
    pub storage_prefix: String,
    pub extension_dir: Option<String>,
    /// One temp directory per write lives under it.
    pub scratch: PathBuf,
    /// A batch is written once it holds this many rows ...
    pub batch_rows: usize,
    /// ... or this many bytes of SQL values ...
    pub batch_bytes: usize,
    /// ... or this long after the last write.
    pub flush_every: Duration,
    /// Rows waiting beyond this are dropped (the call never waits).
    pub queue: usize,
}

impl WriterConfig {
    /// Defaults around the gateway's catalog and scratch settings.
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
            batch_rows: 200,
            batch_bytes: 8 << 20,
            flush_every: Duration::from_secs(2),
            queue: 10_000,
        }
    }
}

/// The background writer; `push` only queues.
pub struct LakeWriter {
    tx: mpsc::Sender<LakeRow>,
}

impl LakeWriter {
    /// Start the writer task (needs a tokio runtime).
    pub fn spawn(config: WriterConfig) -> Self {
        let (tx, rx) = mpsc::channel(config.queue.max(1));
        tokio::spawn(run(config, rx));
        Self { tx }
    }
}

impl LakeRows for LakeWriter {
    fn push(&self, row: LakeRow) {
        if self.tx.try_send(row).is_err() {
            tracing::warn!("inference rows: queue full or closed, one row dropped");
        }
    }
}

/// Rows waiting for one table.
struct Batch {
    columns: Vec<&'static str>,
    /// The newest token pushed (the freshest).
    token: String,
    values: Vec<String>,
    bytes: usize,
}

/// A timestamptz literal of epoch microseconds.
fn timestamp(us: i64) -> String {
    let at = DateTime::<Utc>::from_timestamp_micros(us).unwrap_or_default();
    format!(
        "TIMESTAMPTZ {}",
        literal(&at.format("%Y-%m-%d %H:%M:%S%.6f+00").to_string())
    )
}

fn cell_sql(c: &Cell) -> String {
    match c {
        Cell::Text(Some(s)) => literal(s),
        Cell::Int(Some(n)) => n.to_string(),
        Cell::Bool(Some(b)) => b.to_string(),
        Cell::TimeUs(us) => timestamp(*us),
        Cell::Text(None) | Cell::Int(None) | Cell::Bool(None) => "NULL".into(),
    }
}

/// One row as a VALUES tuple.
pub fn values_sql(row: &Row) -> String {
    let cells: Vec<String> = row.iter().map(|(_, c)| cell_sql(c)).collect();
    format!("({})", cells.join(", "))
}

/// The INSERT of a batch into `catalog.schema.table` (attached as ALIAS);
/// None when the name is malformed.
pub fn insert_sql(table: &str, columns: &[&str], values: &[String]) -> Option<(String, String)> {
    let mut parts = table.splitn(3, '.');
    let (catalog, schema, name) = (parts.next()?, parts.next()?, parts.next()?);
    let cols: Vec<String> = columns.iter().map(|c| ident(c)).collect();
    let sql = format!(
        "INSERT INTO {}.{}.{} ({}) VALUES {}",
        ident(ALIAS),
        ident(schema),
        ident(name),
        cols.join(", "),
        values.join(", ")
    );
    Some((catalog.to_string(), sql))
}

/// The first line of an error, short (DuckDB may echo the statement after it).
fn first_line(message: &str) -> String {
    let line = message.split(['\n', '\r']).next().unwrap_or_default();
    let line = line.split(" LINE ").next().unwrap_or_default();
    line.chars().take(200).collect()
}

async fn run(config: WriterConfig, mut rx: mpsc::Receiver<LakeRow>) {
    let mut batches: HashMap<String, Batch> = HashMap::new();
    let mut tick = tokio::time::interval(config.flush_every);
    loop {
        tokio::select! {
            row = rx.recv() => {
                let Some(row) = row else {
                    flush_all(&config, &mut batches).await;
                    return;
                };
                let table = row.table.clone();
                let b = batches.entry(table.clone()).or_insert_with(|| Batch {
                    columns: row.cells.iter().map(|(c, _)| *c).collect(),
                    token: String::new(),
                    values: Vec::new(),
                    bytes: 0,
                });
                let values = values_sql(&row.cells);
                b.bytes += values.len();
                b.values.push(values);
                b.token = row.token;
                let full = b.values.len() >= config.batch_rows || b.bytes >= config.batch_bytes;
                if full && let Some(batch) = batches.remove(&table) {
                    write(&config, &table, batch).await;
                }
            }
            _ = tick.tick() => flush_all(&config, &mut batches).await,
        }
    }
}

async fn flush_all(config: &WriterConfig, batches: &mut HashMap<String, Batch>) {
    for (table, batch) in batches.drain() {
        write(config, &table, batch).await;
    }
}

/// One batch, one INSERT, on a blocking thread.
async fn write(config: &WriterConfig, table: &str, batch: Batch) {
    let rows = batch.values.len();
    let Some((catalog, sql)) = insert_sql(table, &batch.columns, &batch.values) else {
        log_write(table, rows, Err("malformed table name".into()));
        return;
    };
    let config = config.clone();
    let token = batch.token;
    let result =
        tokio::task::spawn_blocking(move || blocking_write(&config, &catalog, &token, sql)).await;
    log_write(table, rows, result.unwrap_or_else(|e| Err(e.to_string())));
}

/// A write's outcome in the log: table, row count, the error's first line.
fn log_write(table: &str, rows: usize, result: Result<(), String>) {
    if let Err(e) = result {
        tracing::warn!(table, rows, error = %e, "inference rows dropped");
    }
}

fn blocking_write(
    config: &WriterConfig,
    catalog: &str,
    token: &str,
    sql: String,
) -> Result<(), String> {
    let dir = config
        .scratch
        .join(format!("inference-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let spec = AttachSpec::new(&config.endpoint, catalog, ALIAS, token);
    let redact = AttachSpec::new(&config.endpoint, catalog, ALIAS, token);
    let builder = SessionBuilder::new(spec, &config.storage_prefix)
        .extension_dir(config.extension_dir.clone())
        .temp_dir(Some(dir.display().to_string()))
        .limits(Some(2), Some("1GB".into()));
    let job = Job {
        statements: vec![sql],
        transaction: false,
    };
    let strategy = BoundedBackoff::new(5, Duration::from_millis(200));
    let mut sink = Memory::default();
    let result = run_with_retry(|| builder.build(), &job, &strategy, &mut sink, None);
    let _ = std::fs::remove_dir_all(&dir);
    result
        .map(drop)
        .map_err(|e| first_line(&redact.redact(&e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::rows::Cell;

    #[test]
    fn renders_quoted_values_and_names() {
        let row: Row = vec![
            ("request_id", Cell::Text(Some("it's".into()))),
            ("status_code", Cell::Int(Some(200))),
            ("truncated", Cell::Bool(Some(false))),
            ("served_entity", Cell::Text(None)),
            ("event_time", Cell::TimeUs(1_000_001)),
        ];
        let values = values_sql(&row);
        assert_eq!(
            values,
            "('it''s', 200, false, NULL, TIMESTAMPTZ '1970-01-01 00:00:01.000001+00')"
        );
        let (catalog, sql) = insert_sql("main.ai.chat_payload", &["a", "b"], &[values]).unwrap();
        assert_eq!(catalog, "main");
        assert!(
            sql.starts_with(
                "INSERT INTO \"lake_out\".\"ai\".\"chat_payload\" (\"a\", \"b\") VALUES ("
            ),
            "{sql}"
        );
        assert!(insert_sql("nodots", &[], &[]).is_none());
    }

    #[test]
    fn logs_keep_only_the_first_line() {
        let m = "Parser Error: syntax error at or near \"x\" LINE 1: INSERT INTO t VALUES ('secret prompt')\nmore";
        assert_eq!(first_line(m), "Parser Error: syntax error at or near \"x\"");
    }
}
