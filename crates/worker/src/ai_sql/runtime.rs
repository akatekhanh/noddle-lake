//! One statement's AI calls: who calls (the data token), which defaults,
//! the row guard, bounded concurrency, retries and counts.
//!
//! DuckDB hands a scalar function one vector (up to 2048 rows) at a time;
//! that vector is the batch. Within it identical requests are sent once, at
//! most `concurrency` calls are in flight (plain scoped threads, never a
//! runtime thread, so the HTTP adapter may block), RESOURCE_EXHAUSTED waits
//! for Retry-After and TEMPORARILY_UNAVAILABLE is retried, both bounded.

use super::error::{AiError, Code};
use super::spec::{AiDefaults, Task};
use super::transport::{AiTransport, VectorAnswer};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Texts one embeddings call carries.
pub const EMBED_BATCH: usize = 64;
/// Attempts of one call (first included).
const ATTEMPTS: u32 = 4;
/// Longest wait between two attempts.
const MAX_WAIT: Duration = Duration::from_secs(10);

/// Per-deployment limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiLimits {
    /// Rows one statement may send to AI functions.
    pub max_rows: u64,
    /// Calls in flight per function batch.
    pub concurrency: usize,
}

impl AiLimits {
    /// A SQL warehouse's defaults (interactive).
    pub const WAREHOUSE: AiLimits = AiLimits {
        max_rows: 1_000,
        concurrency: 8,
    };
    /// A job's defaults (batch inference).
    pub const JOB: AiLimits = AiLimits {
        max_rows: 100_000,
        concurrency: 8,
    };
}

/// Counts so far (rows sent, failed rows, calls made, tokens the gateway
/// reported). Counts only: a job's agent forwards them (agent.proto AiUsage).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Progress {
    pub rows: u64,
    pub failed_rows: u64,
    pub calls: u64,
    pub tokens: u64,
}

pub type ProgressFn = Box<dyn Fn(Progress) + Send + Sync>;

/// The statement's AI context. Its Debug never prints the token.
pub struct AiRuntime {
    transport: Arc<dyn AiTransport>,
    token: String,
    defaults: AiDefaults,
    limits: AiLimits,
    guard: AtomicU64,
    /// Rows the current statement sent (the guard's count).
    statement_rows: AtomicU64,
    rows: AtomicU64,
    failed: AtomicU64,
    calls: AtomicU64,
    cancelled: AtomicBool,
    progress: Option<ProgressFn>,
}

impl std::fmt::Debug for AiRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiRuntime")
            .field("defaults", &self.defaults)
            .field("limits", &self.limits)
            .field("progress", &self.progress())
            .finish_non_exhaustive()
    }
}

/// Run `f` over `items` on at most `n` scoped threads; results in order.
pub fn run_parallel<T: Sync, R: Send>(items: &[T], n: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..n.clamp(1, items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(item) = items.get(i) else { break };
                    let r = f(item);
                    out.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(r);
                }
            });
        }
    });
    out.into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .into_iter()
        .flatten()
        .collect()
}

impl AiRuntime {
    pub fn new(
        transport: Arc<dyn AiTransport>,
        token: &str,
        defaults: AiDefaults,
        limits: AiLimits,
    ) -> Self {
        Self {
            transport,
            token: token.to_string(),
            defaults,
            limits,
            guard: AtomicU64::new(limits.max_rows),
            statement_rows: AtomicU64::new(0),
            rows: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            progress: None,
        }
    }

    /// Called with the counts after every batch.
    pub fn on_progress(mut self, f: ProgressFn) -> Self {
        self.progress = Some(f);
        self
    }

    /// Stop: calls not yet sent are refused.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn progress(&self) -> Progress {
        Progress {
            rows: self.rows.load(Ordering::SeqCst),
            failed_rows: self.failed.load(Ordering::SeqCst),
            calls: self.calls.load(Ordering::SeqCst),
            tokens: self.transport.tokens(),
        }
    }

    fn report(&self) {
        if let Some(f) = &self.progress {
            f(self.progress());
        }
    }

    /// A new statement on the same connection (a job's next statement or
    /// attempt): its own guard, the totals carry on.
    pub fn begin_statement(&self) {
        self.statement_rows.store(0, Ordering::SeqCst);
        self.guard.store(self.limits.max_rows, Ordering::SeqCst);
    }

    /// Count `rows` against the statement's guard (lowered to `lower_to`
    /// when given) before they are sent.
    pub fn admit(&self, function: &str, rows: u64, lower_to: Option<u64>) -> Result<(), AiError> {
        if let Some(m) = lower_to {
            self.guard.fetch_min(m, Ordering::SeqCst);
        }
        let guard = self.guard.load(Ordering::SeqCst);
        let total = self.statement_rows.fetch_add(rows, Ordering::SeqCst) + rows;
        if total > guard {
            return Err(AiError::invalid(
                function,
                format!(
                    "this statement sends more than {guard} rows to AI functions; filter its input or LIMIT it in a subquery (FROM (SELECT ... LIMIT n)), or run it as a job"
                ),
            ));
        }
        self.rows.fetch_add(rows, Ordering::SeqCst);
        Ok(())
    }

    /// Record rows that ended with an error (fail_on_error false).
    pub fn failed(&self, rows: u64) {
        self.failed.fetch_add(rows, Ordering::SeqCst);
    }

    /// The default endpoint of a task function.
    pub fn endpoint_for(&self, task: Task) -> Result<String, AiError> {
        self.defaults
            .endpoint_for(task)
            .map(str::to_string)
            .ok_or_else(|| {
                let kind = if task.embeds() { "embedding" } else { "chat" };
                AiError::new(
                    Code::FailedPrecondition,
                    task.function(),
                    format!(
                        "this workspace has no default {kind} serving endpoint for {}; a workspace admin sets one under Settings, AI functions - or call ai_query with an endpoint",
                        task.function()
                    ),
                )
            })
    }

    fn with_retry<T>(
        &self,
        function: &str,
        call: impl Fn() -> Result<T, AiError>,
    ) -> Result<T, AiError> {
        let mut attempt = 1;
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(AiError::new(Code::Unavailable, function, "cancelled"));
            }
            self.calls.fetch_add(1, Ordering::SeqCst);
            match call() {
                Err(e) if e.is_transient() && attempt < ATTEMPTS => {
                    let wait = e
                        .retry_after
                        .unwrap_or(Duration::from_millis(250 * u64::from(attempt)));
                    std::thread::sleep(wait.min(MAX_WAIT));
                    attempt += 1;
                }
                r => return r.map_err(|e| e.in_function(function)),
            }
        }
    }

    /// Chat completions of `(endpoint, body)` requests; None rows send nothing.
    pub fn chat_many(
        &self,
        function: &str,
        requests: &[Option<(String, Value)>],
    ) -> Vec<Option<Result<String, AiError>>> {
        let mut unique: Vec<(String, Value)> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        let slots: Vec<Option<usize>> = requests
            .iter()
            .map(|r| {
                r.as_ref().map(|(endpoint, body)| {
                    let key = format!("{endpoint}\u{0}{body}");
                    *seen.entry(key).or_insert_with(|| {
                        unique.push((endpoint.clone(), body.clone()));
                        unique.len() - 1
                    })
                })
            })
            .collect();
        let answers = run_parallel(&unique, self.limits.concurrency, |(endpoint, body)| {
            self.with_retry(function, || {
                self.transport.chat(&self.token, endpoint, body)
            })
        });
        self.report();
        slots
            .into_iter()
            .map(|s| s.map(|i| answers[i].clone()))
            .collect()
    }

    /// Embeddings of the distinct `texts` of one endpoint, keyed by text.
    pub fn embed_many(
        &self,
        function: &str,
        endpoint: &str,
        texts: &[String],
    ) -> Result<HashMap<String, Vec<f64>>, AiError> {
        let mut distinct: Vec<String> = texts.to_vec();
        distinct.sort();
        distinct.dedup();
        let batches: Vec<Vec<String>> = distinct
            .chunks(EMBED_BATCH)
            .map(<[String]>::to_vec)
            .collect();
        let answers = run_parallel(&batches, self.limits.concurrency, |batch| {
            self.with_retry(function, || {
                self.transport.embed(&self.token, endpoint, batch)
            })
        });
        self.report();
        let mut out = HashMap::with_capacity(distinct.len());
        for (batch, answer) in batches.into_iter().zip(answers) {
            out.extend(batch.into_iter().zip(answer?));
        }
        Ok(out)
    }

    /// One vector index query (on a scoped thread, like every call).
    pub fn vector_query(&self, index: &str, body: &Value) -> Result<VectorAnswer, AiError> {
        let one = [()];
        let mut r = run_parallel(&one, 1, |_| {
            self.with_retry("vector_search", || {
                self.transport.vector_query(&self.token, index, body)
            })
        });
        r.pop().unwrap_or_else(|| {
            Err(AiError::new(
                Code::Unavailable,
                "vector_search",
                "no answer",
            ))
        })
    }
}
