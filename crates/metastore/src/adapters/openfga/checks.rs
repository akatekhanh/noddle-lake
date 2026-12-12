//! Check and BatchCheck calls (R-09: lists are search-then-BatchCheck).
//!
//! A list sends its candidates in chunks of LIST_CHUNK after a one-item
//! probe: the probe resolves the sub-problems every candidate shares (the
//! caller's workspace membership through the metastore) so OpenFGA's check
//! cache answers them for the rest instead of every item walking every
//! attached workspace. Items OpenFGA could not answer in time are asked
//! again one by one. A check that still gets no answer is a dependency
//! outage (DependencyUnavailable: 503 TEMPORARILY_UNAVAILABLE), never a deny
//! and never an allow.
//!
//! Lists share one budget per process (ListBudget): every list request
//! (BatchCheck or a retried item) of every caller holds one of LIST_PERMITS
//! while OpenFGA works on it; single checks - the write path - never wait
//! for it. OpenFGA's cold check throughput does not grow with concurrency
//! (measured 2026-12-12 against the dev store, 985 attached workspaces,
//! R-15: 1000 cold checks took 5.3-6 s at 1, 2 or 4 requests of 50 in
//! flight), but a single check next to them took 1.3 s at 50 concurrent
//! items and hit OpenFGA's 3 s deadline at 100 or more; at 25 it took
//! 0.6 s. So the budget keeps list throughput and leaves the write path
//! its latency. A list that cannot get a permit within QUEUE_WAIT is
//! TEMPORARILY_UNAVAILABLE (safe to retry), not queued without end.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use lake_kernel::application::DependencyUnavailable;
use lake_kernel::domain::RelationTuple;
use lake_kernel::ports::Consistency;

use super::{Store, consistency, contextual, key};

/// OpenFGA's default per-request BatchCheck limit (max-checks-per-batch-check).
pub(super) const BATCH_LIMIT: usize = 50;
/// Candidates per BatchCheck request of a list: OpenFGA resolves a batch's
/// items concurrently, so this is the list's load on it.
const LIST_CHUNK: usize = 25;
/// List requests (BatchCheck or retried items) in flight per process, over
/// every caller.
pub(super) const LIST_PERMITS: usize = 1;
/// How long a list request may wait for a permit.
const QUEUE_WAIT: Duration = Duration::from_secs(15);
/// Requests one list keeps queued for permits at once.
const IN_FLIGHT: usize = 4;
/// Attempts of a single check before it counts as unanswered.
const ATTEMPTS: u32 = 2;
/// Pause before the second attempt.
const BACKOFF: Duration = Duration::from_millis(150);
/// Time the item-by-item retries of one list may take in all.
const RETRY_BUDGET: Duration = Duration::from_secs(6);

/// The per-process budget of list requests (LIST_PERMITS).
#[derive(Clone)]
pub(super) struct ListBudget(Arc<Semaphore>);

impl ListBudget {
    pub(super) fn new(permits: usize) -> Self {
        ListBudget(Arc::new(Semaphore::new(permits.max(1))))
    }

    /// A permit, or an outage after QUEUE_WAIT.
    async fn acquire(&self) -> Result<OwnedSemaphorePermit> {
        let waited = tokio::time::timeout(QUEUE_WAIT, self.0.clone().acquire_owned()).await;
        match waited {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(anyhow!("the list-check budget is closed")),
            Err(_) => Err(DependencyUnavailable::error(
                "OpenFGA list checks queued too long behind other lists",
            )),
        }
    }
}

/// What every check of one call shares.
pub(super) struct Call<'a> {
    pub(super) http: &'a reqwest::Client,
    pub(super) base: &'a str,
    pub(super) store: &'a Store,
    pub(super) context: &'a [RelationTuple],
    pub(super) consistency: Consistency,
    pub(super) lists: &'a ListBudget,
}

impl Call<'_> {
    fn url(&self, op: &str) -> String {
        format!("{}/stores/{}/{op}", self.base, self.store.id)
    }

    fn check_body(&self, t: &RelationTuple) -> Value {
        json!({
            "tuple_key": key(t),
            "contextual_tuples": contextual(self.context),
            "authorization_model_id": self.store.model_id,
            "consistency": consistency(self.consistency),
        })
    }

    fn batch_body(&self, keys: &[RelationTuple]) -> Value {
        let checks: Vec<Value> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| {
                json!({
                    "tuple_key": key(k),
                    "contextual_tuples": contextual(self.context),
                    "correlation_id": i.to_string(),
                })
            })
            .collect();
        json!({
            "checks": checks,
            "authorization_model_id": self.store.model_id,
            "consistency": consistency(self.consistency),
        })
    }

    /// One check, asked again once when OpenFGA does not answer in time.
    pub(super) async fn check(&self, t: &RelationTuple) -> Result<bool> {
        check_with_retry(self.http.clone(), self.url("check"), self.check_body(t)).await
    }

    /// Results in input order.
    pub(super) async fn check_many(&self, keys: &[RelationTuple]) -> Result<Vec<bool>> {
        let mut out: Vec<Option<bool>> = vec![None; keys.len()];
        let mut unanswered = Vec::new();
        let ranges = plan(keys.len());
        // The probe goes alone; the rest IN_FLIGHT at a time.
        let (probe, rest) = ranges.split_at(ranges.len().min(1));
        for wave in std::iter::once(probe).chain(rest.chunks(IN_FLIGHT)) {
            self.batch_wave(keys, wave, &mut out, &mut unanswered)
                .await?;
        }
        let retried = self.retry_items(keys, &unanswered, &mut out);
        tokio::time::timeout(RETRY_BUDGET, retried)
            .await
            .map_err(|_| {
                DependencyUnavailable::error("OpenFGA did not answer the retried checks in time")
            })??;
        out.into_iter()
            .map(|o| o.ok_or_else(|| anyhow!("OpenFGA batch-check left an item without an answer")))
            .collect()
    }

    /// Send the chunks of one wave together; record answers, and the items
    /// OpenFGA could not answer in time.
    async fn batch_wave(
        &self,
        keys: &[RelationTuple],
        wave: &[Range<usize>],
        out: &mut [Option<bool>],
        unanswered: &mut Vec<usize>,
    ) -> Result<()> {
        let mut set = JoinSet::new();
        for range in wave.iter().filter(|r| !r.is_empty()) {
            let (http, url) = (self.http.clone(), self.url("batch-check"));
            let body = self.batch_body(&keys[range.clone()]);
            let (range, lists) = (range.clone(), self.lists.clone());
            set.spawn(async move {
                let answer = match lists.acquire().await {
                    Ok(_permit) => post(&http, &url, &body, "batch-check").await,
                    Err(e) => Err(e),
                };
                (range, answer)
            });
        }
        while let Some(joined) = set.join_next().await {
            let (range, answer) = joined.context("OpenFGA batch-check task")?;
            match answer {
                Ok(v) => absorb(&v, range, out, unanswered)?,
                Err(e) if DependencyUnavailable::is_in(&e) => {
                    tracing::warn!(error = %e, "OpenFGA batch-check failed; asking item by item");
                    unanswered.extend(range);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Ask the unanswered items one by one, IN_FLIGHT at a time; the first
    /// item that still gets no answer fails the call.
    async fn retry_items(
        &self,
        keys: &[RelationTuple],
        items: &[usize],
        out: &mut [Option<bool>],
    ) -> Result<()> {
        for wave in items.chunks(IN_FLIGHT) {
            let mut set = JoinSet::new();
            for &i in wave {
                let (http, url) = (self.http.clone(), self.url("check"));
                let body = self.check_body(&keys[i]);
                let lists = self.lists.clone();
                set.spawn(async move {
                    let allowed = match lists.acquire().await {
                        Ok(_permit) => check_with_retry(http, url, body).await,
                        Err(e) => Err(e),
                    };
                    (i, allowed)
                });
            }
            while let Some(joined) = set.join_next().await {
                let (i, allowed) = joined.context("OpenFGA check task")?;
                out[i] = Some(allowed?);
            }
        }
        Ok(())
    }
}

/// Chunk ranges for `n` candidates: a one-item probe, then LIST_CHUNK each.
fn plan(n: usize) -> Vec<Range<usize>> {
    const _: () = assert!(LIST_CHUNK <= BATCH_LIMIT);
    if n == 0 {
        return vec![];
    }
    let mut ranges = Vec::with_capacity(1 + (n - 1).div_ceil(LIST_CHUNK));
    ranges.push(0..1);
    let mut start = 1;
    while start < n {
        let end = (start + LIST_CHUNK).min(n);
        ranges.push(start..end);
        start = end;
    }
    ranges
}

/// Record one BatchCheck answer for the candidates in `range`.
fn absorb(
    v: &Value,
    range: Range<usize>,
    out: &mut [Option<bool>],
    unanswered: &mut Vec<usize>,
) -> Result<()> {
    let result = v["result"].as_object();
    for (n, i) in range.enumerate() {
        let item = result.and_then(|r| r.get(&n.to_string()));
        match item_answer(item) {
            Ok(allowed) => out[i] = Some(allowed),
            Err(e) if DependencyUnavailable::is_in(&e) => unanswered.push(i),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One BatchCheck item: its answer, an outage (`internal_error`, such as
/// `deadline_exceeded`, or no entry at all), or a refused input (our bug).
fn item_answer(item: Option<&Value>) -> Result<bool> {
    let Some(item) = item else {
        return Err(DependencyUnavailable::error(
            "OpenFGA batch-check returned no result for an item",
        ));
    };
    match item.get("error").filter(|e| !e.is_null()) {
        None => Ok(item["allowed"].as_bool().unwrap_or(false)),
        Some(err) if err.get("input_error").is_some() => {
            Err(anyhow!("OpenFGA batch-check item refused: {err}"))
        }
        Some(err) => Err(DependencyUnavailable::error(format!(
            "OpenFGA batch-check item failed: {err}"
        ))),
    }
}

async fn check_with_retry(http: reqwest::Client, url: String, body: Value) -> Result<bool> {
    let mut attempt = 1;
    loop {
        match post(&http, &url, &body, "check").await {
            Ok(v) => return Ok(v["allowed"].as_bool().unwrap_or(false)),
            Err(e) if attempt < ATTEMPTS && DependencyUnavailable::is_in(&e) => {
                tracing::debug!(error = %e, "OpenFGA check failed; asking again");
                tokio::time::sleep(BACKOFF).await;
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// POST `body` and read the JSON answer. Transport failures (timeouts,
/// refused connections) and OpenFGA's own failures (5xx, 429) are outages;
/// any other refusal is an internal error.
pub(super) async fn post(
    http: &reqwest::Client,
    url: &str,
    body: &Value,
    what: &str,
) -> Result<Value> {
    let resp = http
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|e| transport(what, e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| transport(what, e))?;
    if !status.is_success() {
        return Err(refusal(what, status, &text));
    }
    serde_json::from_str(&text).with_context(|| format!("OpenFGA {what} answered no JSON"))
}

/// A request that got no answer: unreachable or timed out.
pub(super) fn transport(what: &str, e: reqwest::Error) -> anyhow::Error {
    DependencyUnavailable::error(format!("OpenFGA {what}: {}", e.without_url()))
}

/// A non-success answer: OpenFGA's own failures are outages, the rest ours.
pub(super) fn refusal(what: &str, status: StatusCode, body: &str) -> anyhow::Error {
    let detail = format!("OpenFGA {what} failed ({status}): {body}");
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        DependencyUnavailable::error(detail)
    } else {
        anyhow!(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_a_probe_then_full_chunks() {
        assert!(plan(0).is_empty());
        let one = plan(1);
        assert_eq!((one.len(), one[0].clone()), (1, 0..1));
        let two = plan(2);
        assert_eq!((two[0].clone(), two[1].clone()), (0..1, 1..2));
        let p = plan(1 + LIST_CHUNK * 2 + 3);
        assert_eq!(p.len(), 4);
        assert_eq!(p[1], 1..1 + LIST_CHUNK);
        assert_eq!(p[3].end, 1 + LIST_CHUNK * 2 + 3);
    }

    #[test]
    fn timed_out_items_are_retried_and_refused_inputs_fail() {
        let v = json!({"result": {
            "0": {"allowed": true},
            "1": {"error": {"internal_error": "deadline_exceeded"}},
            "2": {"allowed": false, "error": null}
        }});
        let (mut out, mut unanswered) = (vec![None; 4], vec![]);
        absorb(&v, 0..4, &mut out, &mut unanswered).unwrap();
        assert_eq!(out, vec![Some(true), None, Some(false), None]);
        // "3" is missing from the answer: asked again too.
        assert_eq!(unanswered, vec![1, 3]);

        let bad = json!({"result": {"0": {"error": {"input_error": "validation_error"}}}});
        let err = absorb(&bad, 0..1, &mut out, &mut unanswered).unwrap_err();
        assert!(!DependencyUnavailable::is_in(&err));
    }

    #[test]
    fn server_failures_are_outages_and_client_errors_are_not() {
        for s in [
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::GATEWAY_TIMEOUT,
            StatusCode::TOO_MANY_REQUESTS,
        ] {
            let e = refusal("check", s, r#"{"code":"deadline_exceeded"}"#);
            assert!(DependencyUnavailable::is_in(&e), "{s}");
        }
        let e = refusal(
            "check",
            StatusCode::BAD_REQUEST,
            r#"{"code":"validation_error"}"#,
        );
        assert!(!DependencyUnavailable::is_in(&e));
    }

    /// A fake OpenFGA: batch items on objects named `slow*` time out; single
    /// checks on `down*` always time out; everything else is allowed.
    async fn fake_openfga() -> String {
        use axum::{Json, Router, routing::post};
        fn object(check: &Value) -> &str {
            check["tuple_key"]["object"].as_str().unwrap_or_default()
        }
        let batch = |Json(b): Json<Value>| async move {
            let mut result = serde_json::Map::new();
            for c in b["checks"].as_array().unwrap() {
                let answer =
                    if object(c).starts_with("doc:slow") || object(c).starts_with("doc:down") {
                        json!({"error": {"internal_error": "deadline_exceeded"}})
                    } else {
                        json!({"allowed": true})
                    };
                result.insert(c["correlation_id"].as_str().unwrap().to_string(), answer);
            }
            Json(json!({ "result": result }))
        };
        let check = |Json(b): Json<Value>| async move {
            if object(&b).starts_with("doc:down") {
                let body = json!({"code": "deadline_exceeded"});
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(body));
            }
            (StatusCode::OK, Json(json!({"allowed": true})))
        };
        let app = Router::new()
            .route("/stores/s/batch-check", post(batch))
            .route("/stores/s/check", post(check));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn tuples(names: &[String]) -> Vec<RelationTuple> {
        names
            .iter()
            .map(|n| RelationTuple::new("user:u", "can_browse", format!("doc:{n}")))
            .collect()
    }

    #[tokio::test]
    async fn a_timed_out_item_is_asked_again_and_a_dead_one_is_an_outage() {
        let base = fake_openfga().await;
        let http = reqwest::Client::new();
        let store = Store {
            id: "s".into(),
            model_id: "m".into(),
        };
        let lists = ListBudget::new(LIST_PERMITS);
        let call = Call {
            http: &http,
            base: &base,
            store: &store,
            context: &[],
            consistency: Consistency::MinimizeLatency,
            lists: &lists,
        };
        let mut names: Vec<String> = (0..120).map(|i| format!("ok{i}")).collect();
        names[7] = "slow-a".into();
        names[90] = "slow-b".into();
        let answers = call.check_many(&tuples(&names)).await.unwrap();
        assert_eq!(answers, vec![true; 120]);

        names[60] = "down".into();
        let err = call.check_many(&tuples(&names)).await.unwrap_err();
        assert!(DependencyUnavailable::is_in(&err), "{err:#}");
        let app = lake_kernel::application::AppError::from(err);
        assert!(matches!(
            app,
            lake_kernel::application::AppError::Unavailable(_)
        ));
    }
}
