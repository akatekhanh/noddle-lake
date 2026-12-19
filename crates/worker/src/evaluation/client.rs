//! The AI gateway's scoreEvaluationExample, called as the run-as principal
//! (LAKE_AI_TOKEN) with bounded concurrency. 429 waits for Retry-After and
//! 503 backs off (both bounded); 401 ends the run; any other failure is
//! that example's error. The token is never logged.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::{EvalSpec, Scored};

const SCORE: &str = "/api/1.0/ai/evaluations/score";
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// Most tries of one example (429 and 503 only).
const MAX_TRIES: u32 = 6;
/// Longest wait for a Retry-After.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// Why the whole run stops.
#[derive(Debug, PartialEq, Eq)]
pub struct Fatal(pub String);

pub struct ScoreClient {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl ScoreClient {
    pub fn new(base: &str, token: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(CALL_TIMEOUT)
            .build()
            .map_err(|e| e.without_url().to_string())?;
        Ok(Self {
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            http,
        })
    }

    /// One example's result, retried while the gateway asks to wait.
    async fn score(
        &self,
        spec: &EvalSpec,
        example: &Value,
    ) -> Result<Result<Value, String>, Fatal> {
        let body = json!({
            "candidate_endpoint": spec.candidate_endpoint,
            "judge_endpoint": spec.judge_endpoint,
            "scorers": spec.scorers,
            "example": example,
        });
        let mut tries = 0;
        loop {
            tries += 1;
            let sent = self
                .http
                .post(format!("{}{SCORE}", self.base))
                .bearer_auth(&self.token)
                .json(&body)
                .send()
                .await;
            let response = match sent {
                Ok(r) => r,
                Err(_) if tries < MAX_TRIES => {
                    tokio::time::sleep(backoff(tries)).await;
                    continue;
                }
                Err(_) => return Ok(Err("the AI gateway did not answer".into())),
            };
            let status = response.status().as_u16();
            let wait = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(|s| Duration::from_secs(s).min(MAX_WAIT));
            let answer: Value = response.json().await.unwrap_or(Value::Null);
            match status {
                200..=299 => return Ok(Ok(answer)),
                401 => {
                    return Err(Fatal("the AI gateway refused the job's data token".into()));
                }
                429 | 503 if tries < MAX_TRIES => {
                    tokio::time::sleep(wait.unwrap_or_else(|| backoff(tries))).await;
                }
                _ => {
                    let code = answer["error_code"].as_str().unwrap_or("ERROR");
                    let message = answer["message"].as_str().unwrap_or_default();
                    return Ok(Err(format!("{code}: {message} (HTTP {status})")));
                }
            }
        }
    }

    /// Score every example, at most `concurrency` at a time, in row order.
    pub async fn score_all(
        self: Arc<Self>,
        spec: Arc<EvalSpec>,
        examples: Vec<Value>,
        concurrency: usize,
    ) -> Result<Vec<Scored>, Fatal> {
        let gate = Arc::new(Semaphore::new(concurrency.max(1)));
        let mut tasks = tokio::task::JoinSet::new();
        for (i, example) in examples.into_iter().enumerate() {
            let (client, spec, gate) = (self.clone(), spec.clone(), gate.clone());
            tasks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                let result = client.score(&spec, &example).await;
                (i, example, result)
            });
        }
        let mut out: Vec<Scored> = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            let (i, example, result) =
                joined.map_err(|e| Fatal(format!("a scoring task failed: {e}")))?;
            let result = match result {
                Ok(r) => r,
                Err(fatal) => {
                    tasks.abort_all();
                    return Err(fatal);
                }
            };
            out.push(Scored {
                row_number: u64::try_from(i).unwrap_or(u64::MAX) + 1,
                example,
                result,
            });
        }
        out.sort_by_key(|s| s.row_number);
        Ok(out)
    }
}

fn backoff(tries: u32) -> Duration {
    Duration::from_millis(500u64.saturating_mul(1 << tries.min(6)))
}
