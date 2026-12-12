//! stream_ingest jobs (business-spec streaming, ADR-031): append the
//! records of Kafka-protocol topics to one bronze table, exactly once.
//!
//! One run:
//! 1. read the table's columns and offsets through a worker (`describe`);
//!    a missing table is created with the bronze columns (its own commit);
//! 2. dial the broker from the agent (the worker has no network), with the
//!    SASL password from the data plane's secret store;
//! 3. plan each partition: from the table's cursor (or starting_offsets
//!    when the table holds nothing of it) to the high watermark seen now;
//! 4. fetch round-robin over the partitions, up to max_records and a byte
//!    budget, never past a partition's planned high watermark;
//! 5. append records and next offsets in one worker transaction - one
//!    Iceberg commit. A crash before the commit appends nothing; a retry
//!    plans again from what the table holds.
//!
//! What leaves through the outcome is counts and offsets only (M1).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use super::executor::{StepFailure, fatal, transient};
use crate::domain::feed::LakeTable;
use crate::domain::job::{ClaimedJob, JobOutcome};
use crate::domain::stream::sql::{append_statements, check_columns, create_statement, cursors};
use crate::domain::stream::{
    BrokerPassword, BrokerSettings, Checked, PartitionKey, PartitionPlan, SASL_PASSWORD, Start,
    StreamRecord, plan_partition,
};
use crate::ports::{
    Broker, BrokerError, BrokerSession, CancelSignal, ConnectionSecrets, DescribeRun, ProgressSink,
    SqlRun, Worker, WorkerErrorKind,
};

/// The alias lake-worker attaches the job's catalog as.
const ALIAS: &str = "lake";
/// Bytes asked for per fetch.
const FETCH_BYTES: i32 = 1024 * 1024;
/// Bytes of keys and values one run holds; the rest waits for the next run.
const MAX_RUN_BYTES: u64 = 256 * 1024 * 1024;

/// What a stream_ingest job runs against.
pub(super) struct StreamJobs<'a> {
    pub(super) worker: &'a dyn Worker,
    pub(super) broker: &'a dyn Broker,
    pub(super) secrets: &'a dyn ConnectionSecrets,
}

fn broker_failure(e: BrokerError) -> StepFailure {
    StepFailure(JobOutcome::failed(e.to_string(), e.retryable))
}

/// What one run fetched.
#[derive(Default)]
struct Fetched {
    batches: BTreeMap<PartitionKey, Vec<StreamRecord>>,
    records: u64,
    bytes: u64,
    /// Stopped by max_records or the byte budget before every watermark.
    capped: bool,
}

/// One run of one job: its spec and the table it appends to.
struct Run<'a> {
    job: &'a ClaimedJob,
    work_dir: &'a Path,
    cancel: CancelSignal,
    table: LakeTable,
    checked: Checked,
}

impl Run<'_> {
    fn sql(&self, statements: Vec<String>, transaction: bool) -> SqlRun {
        SqlRun {
            catalog: self.job.spec.catalog.clone(),
            statements,
            transaction,
            token: self.job.spec.catalog_token.clone(),
            work_dir: self.work_dir.to_path_buf(),
            limits: self.job.spec.limits(),
        }
    }

    fn cancelled(&self) -> bool {
        *self.cancel.borrow()
    }
}

impl StreamJobs<'_> {
    pub(super) async fn run(
        &self,
        job: &ClaimedJob,
        work_dir: &Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<Value, StepFailure> {
        let spec = job
            .spec
            .stream_ingest
            .as_ref()
            .ok_or_else(|| fatal("stream_ingest job carries no StreamIngestSpec"))?;
        let run = Run {
            job,
            work_dir,
            cancel,
            table: LakeTable::parse(&spec.target_table, &job.spec.catalog).map_err(fatal)?,
            checked: spec.checked().map_err(fatal)?,
        };
        let password = self.password(&run.checked.settings)?;
        let held = self.prepare_table(&run).await?;
        progress.report(&job.job_id, "table ready", 0.1);
        let session = self
            .broker
            .connect(&run.checked.settings, password.as_ref())
            .await
            .map_err(broker_failure)?;
        let plans = plan(session.as_ref(), &run.checked, &held).await?;
        let fetched = fetch_all(session.as_ref(), &run, &plans).await?;
        drop(session);
        progress.report(&job.job_id, "fetched", 0.6);
        let next = next_offsets(&plans, &fetched, &held, run.checked.start);
        let statements = append_statements(
            ALIAS,
            &run.table,
            run.checked.format,
            &fetched.batches,
            &next,
        );
        if !statements.is_empty() {
            self.worker
                .run_sql(&run.sql(statements, true), run.cancel.clone())
                .await?;
        }
        Ok(summary(spec.target_table.as_str(), &plans, &fetched))
    }

    /// The SASL password from this data plane's secret store; None without SASL.
    fn password(&self, settings: &BrokerSettings) -> Result<Option<BrokerPassword>, StepFailure> {
        if settings.sasl.is_none() {
            return Ok(None);
        }
        match self.secrets.get(&settings.connection_id, SASL_PASSWORD) {
            Ok(Some(p)) if !p.is_empty() => Ok(Some(BrokerPassword::new(p))),
            Ok(_) => Err(fatal(
                "the connection's sasl_password is not stored in this data plane (putConnectionSecrets)",
            )),
            Err(e) => Err(transient(format!("secret store: {e}"))),
        }
    }

    /// The next offset per partition the table holds; a missing table is
    /// created first (it then holds nothing).
    async fn prepare_table(
        &self,
        run: &Run<'_>,
    ) -> Result<BTreeMap<PartitionKey, i64>, StepFailure> {
        let describe = DescribeRun {
            catalog: run.job.spec.catalog.clone(),
            statements: crate::domain::stream::sql::describe_statements(ALIAS, &run.table),
            token: run.job.spec.catalog_token.clone(),
            work_dir: run.work_dir.to_path_buf(),
        };
        match self.worker.describe(&describe, run.cancel.clone()).await {
            Ok(state) => {
                let columns: Vec<(String, String)> = state
                    .columns
                    .iter()
                    .map(|c| (c.name.clone(), c.duckdb_type.clone()))
                    .collect();
                check_columns(&columns, run.checked.format).map_err(fatal)?;
                Ok(cursors(&state.properties))
            }
            // No such table: create it (CREATE TABLE as the run-as principal).
            Err(e) if e.kind == WorkerErrorKind::Failed && e.category == "Catalog Error" => {
                let ddl = create_statement(ALIAS, &run.table, run.checked.format);
                self.worker
                    .run_sql(&run.sql(vec![ddl], false), run.cancel.clone())
                    .await?;
                Ok(BTreeMap::new())
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// Every partition of every topic, planned from the table's cursors.
async fn plan(
    session: &dyn BrokerSession,
    checked: &Checked,
    held: &BTreeMap<PartitionKey, i64>,
) -> Result<Vec<PartitionPlan>, StepFailure> {
    let mut plans = Vec::new();
    for topic in &checked.topics {
        let mut partitions = session
            .partitions(topic)
            .await
            .map_err(broker_failure)?
            .ok_or_else(|| fatal(format!("topic {topic} does not exist on the broker")))?;
        partitions.sort_unstable();
        for partition in partitions {
            let marks = session
                .watermarks(topic, partition)
                .await
                .map_err(broker_failure)?;
            let key = PartitionKey::new(topic, partition);
            let cursor = held.get(&key).copied();
            plans.push(plan_partition(key, cursor, marks, checked.start));
        }
    }
    Ok(plans)
}

/// Round-robin over the partitions with something to read, one fetch each
/// per round, until every planned watermark, max_records or the byte
/// budget. A partition whose fetch returns nothing in range is done for
/// this run (a later run reads on from the table's cursor).
async fn fetch_all(
    session: &dyn BrokerSession,
    run: &Run<'_>,
    plans: &[PartitionPlan],
) -> Result<Fetched, StepFailure> {
    let max = run.checked.max_records;
    let mut out = Fetched::default();
    let mut open: Vec<(&PartitionPlan, i64)> = plans
        .iter()
        .filter(|p| p.from < p.to)
        .map(|p| (p, p.from))
        .collect();
    while !open.is_empty() {
        if out.records >= max || out.bytes >= MAX_RUN_BYTES {
            out.capped = true;
            break;
        }
        if run.cancelled() {
            return Err(StepFailure(JobOutcome::Cancelled));
        }
        let mut still = Vec::with_capacity(open.len());
        for (p, position) in open {
            let got = session
                .fetch(&p.key.topic, p.key.partition, position, FETCH_BYTES)
                .await
                .map_err(broker_failure)?;
            let mut at = position;
            for r in got {
                if r.offset < at || r.offset >= p.to || out.records >= max {
                    continue;
                }
                at = r.offset + 1;
                out.records += 1;
                out.bytes += r.bytes();
                out.batches.entry(p.key.clone()).or_default().push(r);
            }
            if at > position && at < p.to {
                still.push((p, at));
            }
        }
        open = still;
    }
    Ok(out)
}

/// The next-offset property of each partition whose cursor moves: past its
/// last appended record, or to where a partition with nothing appended was
/// planned to start when that is not what the table already says (a
/// `latest` start, or offsets lost to retention).
fn next_offsets(
    plans: &[PartitionPlan],
    fetched: &Fetched,
    held: &BTreeMap<PartitionKey, i64>,
    start: Start,
) -> BTreeMap<PartitionKey, i64> {
    let mut next = BTreeMap::new();
    for p in plans {
        let last = fetched
            .batches
            .get(&p.key)
            .and_then(|b| b.last())
            .map(|r| r.offset + 1);
        let new = last.unwrap_or(p.from);
        let old = held.get(&p.key).copied();
        let nothing_to_keep = last.is_none() && old.is_none() && start == Start::Earliest;
        if old != Some(new) && !nothing_to_keep {
            next.insert(p.key.clone(), new);
        }
    }
    next
}

/// M1: counts, partitions and offsets; no key or value.
fn summary(table: &str, plans: &[PartitionPlan], fetched: &Fetched) -> Value {
    let offsets: serde_json::Map<String, Value> = fetched
        .batches
        .iter()
        .filter_map(|(k, b)| Some((k.label(), json!(b.last()?.offset))))
        .collect();
    let lost: i64 = plans.iter().map(|p| p.lost).sum();
    json!({
        "kind": "stream_ingest",
        "table": table,
        "records": fetched.records,
        "bytes": fetched.bytes,
        "partitions": plans.len(),
        "partitions_read": fetched.batches.len(),
        "last_offsets": offsets,
        "lost_offsets": lost,
        "capped": fetched.capped,
    })
}
