//! One evaluation run in the worker: read the dataset (one statement,
//! retried like any job), score every example through the AI gateway,
//! create the result table and insert it in batches (each INSERT its own
//! commit, retried alone so a conflict never doubles rows), then print the
//! counts. Row values go only to the lake table, never to stdout.

use std::sync::Arc;

use serde_json::Value;

use super::client::ScoreClient;
use super::{BATCH, EvalSpec, create_sql, example, insert_sql, select_sql, summary};
use crate::output::{Memory, ResultSink};
use crate::retry::RetryStrategy;
use crate::runner::{Job, JobError, run_with_retry};
use crate::session::{Session, SessionError};

/// What the run needs from the worker's configuration.
pub struct EvalRun<'a, F: Fn() -> Result<Session, SessionError>> {
    pub build: F,
    pub alias: &'a str,
    pub strategy: &'a dyn RetryStrategy,
    pub gateway_url: Option<String>,
    pub token: Option<String>,
    pub concurrency: usize,
}

fn one(statement: String) -> Job {
    Job {
        statements: vec![statement],
        transaction: false,
    }
}

impl<F: Fn() -> Result<Session, SessionError>> EvalRun<'_, F> {
    fn exec(&self, sql: String, sink: &mut dyn ResultSink) -> Result<u32, JobError> {
        run_with_retry(&self.build, &one(sql), self.strategy, sink, None)
    }

    /// Run `raw_spec`; the counts line goes to `out`.
    pub fn run(&self, raw_spec: &str, out: &mut dyn ResultSink) -> Result<(), JobError> {
        let spec = EvalSpec::parse(raw_spec).map_err(JobError::Failed)?;
        let (Some(url), Some(token)) = (&self.gateway_url, &self.token) else {
            return Err(JobError::Failed(
                "evaluation needs the AI gateway (LAKE_AI_GATEWAY_URL and LAKE_AI_TOKEN)".into(),
            ));
        };
        let mut rows = Memory::default();
        self.exec(
            select_sql(self.alias, &spec).map_err(JobError::Failed)?,
            &mut rows,
        )?;
        let examples: Vec<Value> = rows.rows.iter().filter_map(|(_, r)| example(r)).collect();
        let client = Arc::new(ScoreClient::new(url, token).map_err(JobError::Transient)?);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| JobError::Transient(e.to_string()))?;
        let spec = Arc::new(spec);
        let scored = runtime
            .block_on(client.score_all(spec.clone(), examples, self.concurrency))
            .map_err(|f| JobError::Failed(f.0))?;
        let mut sink = Memory::default();
        self.exec(
            create_sql(self.alias, &spec).map_err(JobError::Failed)?,
            &mut sink,
        )?;
        for batch in scored.chunks(BATCH) {
            let sql = insert_sql(self.alias, &spec, batch).map_err(JobError::Failed)?;
            self.exec(sql, &mut sink)?;
        }
        out.event("evaluation", strip_event(summary(&spec, &scored)));
        Ok(())
    }
}

/// The summary without its `event` key (the sink adds the name).
fn strip_event(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.remove("event");
    }
    v
}
