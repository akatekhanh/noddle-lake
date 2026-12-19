//! Scoring one evaluation example (phase 17, business-spec ai.evaluation,
//! AC-AI17-04; scoreEvaluationExample). As the caller: the candidate
//! endpoint answers the request through the invoke service (an agent
//! endpoint runs its loop, so its tools' output is the retrieved context),
//! then each scorer decides - assertions here, LLM judges on the judge
//! endpoint through `invoke_model` with the gateway's own prompts
//! (`domain::eval::judges`). Evaluation jobs call this with their run-as
//! principal's data token; nothing of it reaches the control plane.

use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};

use super::Clock;
use super::invoke::{InvokeRequest, InvokeService, Invoked, Route};
use crate::domain::AiError;
use crate::domain::agents::answer::retrieved_context;
use crate::domain::agents::{capped, content_text};
use crate::domain::eval::judges::{candidate_failed, judge_body, prompt, verdict};
use crate::domain::eval::{
    Answer, Example, MAX_TEXT, Scorer, ScorerType, Verdict, assertion, check,
};
use crate::domain::usage;

/// What the eval service is built from.
#[derive(Clone)]
pub struct EvalDeps {
    pub invoke: Arc<InvokeService>,
    pub clock: Clock,
}

/// scoreEvaluationExample, as received. `token` is the data token.
#[derive(Clone, Debug)]
pub struct ScoreRequest {
    pub token: String,
    pub candidate_endpoint: String,
    pub judge_endpoint: Option<String>,
    pub scorers: Vec<Scorer>,
    pub example: Example,
}

/// openapi EvaluationResult.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScoreResult {
    pub response: Option<String>,
    pub error: Option<String>,
    pub latency_ms: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub trace_id: Option<String>,
    pub scores: Vec<Verdict>,
}

/// Scores examples.
pub struct EvalService {
    deps: EvalDeps,
}

/// Failures that end the request rather than the example: the caller is
/// not who it says, or must wait (the job retries after Retry-After).
fn fatal(e: &AiError) -> bool {
    matches!(
        e,
        AiError::Unauthenticated(_) | AiError::Limited(..) | AiError::ResourceExhausted(_)
    )
}

fn skipped(s: &Scorer) -> Verdict {
    let why = match s.kind {
        ScorerType::Correctness => "skipped: the example has no expected answer or facts",
        ScorerType::Groundedness => "skipped: the candidate retrieved no context",
        ScorerType::Guidelines => "skipped: no guidelines",
        _ => "skipped",
    };
    Verdict::new(s, None, why)
}

impl EvalService {
    pub fn new(deps: EvalDeps) -> Self {
        Self { deps }
    }

    /// Call the candidate and score its answer.
    pub async fn score(&self, req: ScoreRequest) -> Result<ScoreResult, AiError> {
        let judge = req
            .judge_endpoint
            .as_deref()
            .map(str::trim)
            .filter(|j| !j.is_empty());
        check(&req.scorers, &req.example, judge)?;
        let (answer, trace_id) = self.candidate(&req).await?;
        let mut scores = Vec::with_capacity(req.scorers.len());
        for s in &req.scorers {
            if let Some(v) = assertion(s, &answer) {
                scores.push(v);
                continue;
            }
            let v = match (&answer.response, judge) {
                (None, _) => candidate_failed(s, &answer),
                (Some(_), None) => skipped(s),
                (Some(_), Some(j)) => match prompt(s, &req.example, &answer) {
                    None => skipped(s),
                    Some(task) => verdict(s, self.judge(&req.token, j, &task).await?),
                },
            };
            scores.push(v);
        }
        Ok(ScoreResult {
            response: answer.response,
            error: answer.error,
            latency_ms: answer.latency_ms,
            input_tokens: answer.input_tokens,
            output_tokens: answer.output_tokens,
            trace_id,
            scores,
        })
    }

    /// The candidate's answer as the caller (an agent runs its loop).
    async fn candidate(&self, req: &ScoreRequest) -> Result<(Answer, Option<String>), AiError> {
        let started = (self.deps.clock)();
        let call = InvokeRequest {
            token: req.token.clone(),
            endpoint: req.candidate_endpoint.clone(),
            route: Route::Chat,
            body: json!({"model": req.candidate_endpoint,
                "messages": [{"role": "user", "content": req.example.request}]}),
            traceparent: None,
        };
        let result = self.deps.invoke.invoke(call).await;
        let latency_ms = ((self.deps.clock)() - started).max(0);
        let mut a = Answer {
            latency_ms,
            ..Default::default()
        };
        let trace = match result {
            Ok(Invoked::Json { status, body, meta }) if (200..300).contains(&status) => {
                let counts = usage::from_json(&body).unwrap_or_default();
                a.input_tokens = counts.input;
                a.output_tokens = counts.output;
                let text = content_text(&body["choices"][0]["message"]["content"]);
                a.response = Some(capped(&text, MAX_TEXT));
                a.context = retrieved_context(&body);
                Some(meta.trace_id)
            }
            Ok(Invoked::Json { status, meta, .. }) => {
                a.error = Some(format!("the candidate answered HTTP {status}"));
                Some(meta.trace_id)
            }
            Ok(Invoked::Stream { meta, .. }) => {
                a.error = Some("the candidate streamed an answer that was not asked for".into());
                Some(meta.trace_id)
            }
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => {
                a.error = Some(match &e {
                    AiError::Unavailable(_) => "the candidate is temporarily unavailable".into(),
                    other => other.to_string(),
                });
                None
            }
        };
        Ok((a, trace.filter(|t| !t.is_empty())))
    }

    /// The judge's answer text, or why there is none.
    async fn judge(
        &self,
        token: &str,
        judge: &str,
        task: &str,
    ) -> Result<Result<String, String>, AiError> {
        let call = InvokeRequest {
            token: token.to_string(),
            endpoint: judge.to_string(),
            route: Route::Chat,
            body: judge_body(judge, task),
            traceparent: None,
        };
        Ok(match self.deps.invoke.invoke_model(call).await {
            Ok(Invoked::Json { status, body, .. }) if (200..300).contains(&status) => {
                Ok(content_text(&body["choices"][0]["message"]["content"]))
            }
            Ok(Invoked::Json { status, .. }) => Err(format!("the judge answered HTTP {status}")),
            Ok(Invoked::Stream { .. }) => Err("the judge streamed".into()),
            Err(e) if fatal(&e) => return Err(e),
            Err(AiError::Unavailable(_)) => Err("the judge is temporarily unavailable".into()),
            Err(e) => Err(e.to_string()),
        })
    }
}

/// The body of a ScoreResult (the HTTP answer).
pub fn result_json(r: &ScoreResult) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}
