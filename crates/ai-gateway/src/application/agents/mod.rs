//! Agents (phase 17, business-spec ai.agents): a call whose picked served
//! entity is an agent version runs here (InvokeService hands it over through
//! `AgentRunner`). The call was admitted as any call to the agent endpoint -
//! CAN_QUERY, rate limits - and its input guardrails run first; then:
//!
//! - tools: each configured tool's managed MCP server is listed as the
//!   caller, so only tools the caller may run are offered (AC-AI17-02);
//! - each model turn is a chat completion on the agent's chat endpoint
//!   through the invoke service as the caller (`invoke_model`: CAN_QUERY,
//!   its own limits, guardrails, usage and traces; never another agent);
//! - each tool call runs as the caller through the MCP service, governed by
//!   the agent endpoint; a refusal or a failure is the tool's error for the
//!   model;
//! - the run ends with an answer or after max_steps turns; output
//!   guardrails apply to the answer; usage, the payload row and the run's
//!   gateway span (the trace's root, `invoke_agent`) are written by
//!   `finish`, the turn, tool and respond spans here (`run`).
//!
//! With stream true the answer is SSE: a step event per step, then the
//! completion. Nothing of a run reaches the control plane.

mod run;

use std::sync::{Arc, Weak};

use serde_json::Value;
use tokio::sync::mpsc;

use super::Clock;
use super::invoke::{
    Admission, AgentRunner, CallMeta, InvokeRequest, InvokeService, Invoked, Route, guard_input,
};
use crate::domain::AiError;
use crate::domain::agents::Conversation;
use crate::domain::agents::answer::{done, error_event, event};
use crate::ports::LakeRows;
use crate::ports::agents::AgentTools;
use run::Run;

/// What the agent service is built from.
#[derive(Clone)]
pub struct AgentDeps {
    pub invoke: Arc<InvokeService>,
    pub tools: Arc<dyn AgentTools>,
    /// The agent endpoint's traces table rows (turn, tool, respond spans).
    pub rows: Arc<dyn LakeRows>,
    pub clock: Clock,
}

/// Runs agents.
pub struct AgentService {
    deps: AgentDeps,
}

impl AgentService {
    /// The service, registered as the invoke service's agent runner.
    pub fn new(deps: AgentDeps) -> Arc<Self> {
        let service = Arc::new(Self { deps });
        let runner: Arc<dyn AgentRunner> = service.clone();
        let weak: Weak<dyn AgentRunner> = Arc::downgrade(&runner);
        service.deps.invoke.set_agent_runner(weak);
        service
    }

    /// The invoke service agents call through (and callers of agents).
    pub fn invoke(&self) -> &Arc<InvokeService> {
        &self.deps.invoke
    }
}

#[async_trait::async_trait]
impl AgentRunner for AgentService {
    async fn run(&self, admission: Admission, req: InvokeRequest) -> Result<Invoked, AiError> {
        let mut a = admission.into_admitted();
        let Some(entity) = a.candidates.first().cloned() else {
            return Err(AiError::FailedPrecondition(
                "FAILED_PRECONDITION: no served entity takes this call.".into(),
            ));
        };
        let Some(spec) = entity.agent.clone() else {
            return Err(AiError::FailedPrecondition(
                "FAILED_PRECONDITION: the served entity is not an agent.".into(),
            ));
        };
        if a.route == Route::Embeddings {
            return Err(AiError::Invalid(
                "INVALID_PARAMETER_VALUE: an agent answers chat messages, not embeddings".into(),
            ));
        }
        let mut body = req.body;
        guard_input(&mut a, &mut body)?;
        let conversation = Conversation::start(&spec, &body)?;
        a.finish.call.served_entity = Some(entity.name.clone());
        a.finish.call.operation = "invoke_agent";
        a.finish.call.provider_model = Some(format!("{}/{}", spec.model, spec.version));
        let request = a.finish.call.captures().then(|| body.clone());
        let stream = body.get("stream").and_then(Value::as_bool) == Some(true);
        let meta = CallMeta {
            served_entity: Some(entity.name),
            fallback_from: vec![],
            trace_id: a.finish.call.trace.trace_id.clone(),
        };
        let run = Run::new(
            self.deps.clone(),
            a,
            spec,
            conversation,
            (req.token, request),
        );
        if !stream {
            let body = run.execute(None).await?;
            return Ok(Invoked::Json {
                status: 200,
                body,
                meta,
            });
        }
        Ok(Invoked::Stream {
            status: 200,
            chunks: streamed(run),
            meta,
        })
    }
}

/// Run in the background, sending step events, then the completion (or
/// the error), then `[DONE]`.
fn streamed(run: Run) -> crate::ports::ByteStream {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let events = tx.clone();
        match run.execute(Some(events)).await {
            Ok(completion) => {
                let _ = tx.send(Ok(event("completion", &completion))).await;
            }
            Err(e) => {
                let (code, message) = public(&e);
                let _ = tx.send(Ok(error_event(code, &message))).await;
            }
        }
        let _ = tx.send(Ok(done())).await;
    });
    rx
}

/// The code and message of a failure as a stream's error event carries it
/// (an outage's detail goes to the log only, as for JSON errors).
fn public(e: &AiError) -> (&'static str, String) {
    match e {
        AiError::Unauthenticated(m) => ("UNAUTHENTICATED", m.clone()),
        AiError::PermissionDenied(m) => ("PERMISSION_DENIED", m.clone()),
        AiError::Invalid(m) => ("INVALID_PARAMETER_VALUE", m.clone()),
        AiError::NotFound(m) => ("NOT_FOUND", m.clone()),
        AiError::FailedPrecondition(m) => ("FAILED_PRECONDITION", m.clone()),
        AiError::ResourceExhausted(m) | AiError::Limited(m, _) => ("RESOURCE_EXHAUSTED", m.clone()),
        AiError::Unavailable(detail) => {
            tracing::warn!(%detail, "agent run failed: dependency unavailable");
            (
                "TEMPORARILY_UNAVAILABLE",
                lake_query_gateway::application::query::UNAVAILABLE_MESSAGE.to_string(),
            )
        }
    }
}

#[cfg(test)]
mod tests;
