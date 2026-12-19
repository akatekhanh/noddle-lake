//! One agent run (phase 17): offer the caller's tools, then model turns
//! and tool calls until an answer or max_steps; spans per turn and tool
//! and a respond span go to the agent endpoint's traces table; the call
//! ends with `finish` (usage, payload row, the root span).

use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::AgentDeps;
use crate::application::invoke::{Admitted, InvokeRequest, Invoked, Route};
use crate::domain::AiError;
use crate::domain::agents::answer::{Finish, completion, event};
use crate::domain::agents::spans::{self, RespondSpan, SpanAt, ToolSpan, TurnSpan};
use crate::domain::agents::{
    AgentSpec, Conversation, MAX_TOOL_OUTPUT, OfferedTool, Step, ToolCallRequest, ToolNames, Turn,
    capped, read_turn,
};
use crate::domain::otlp::SpanRow;
use crate::domain::rows::{TableKind, span_cells};
use crate::domain::usage::{self, TokenCounts};
use crate::ports::LakeRow;
use crate::ports::agents::{ToolInvocation, ToolOutput};

/// Where step events go when the answer is streamed.
type Events = Option<mpsc::Sender<Result<Vec<u8>, String>>>;

pub(super) struct Run {
    deps: AgentDeps,
    a: Admitted,
    spec: AgentSpec,
    conversation: Conversation,
    /// The caller's data token.
    token: String,
    /// The request as the payload table keeps it, when it keeps payloads.
    request: Option<Value>,
    steps: Vec<Step>,
    counts: TokenCounts,
}

fn span_id() -> String {
    Uuid::new_v4().simple().to_string()[..16].to_string()
}

/// The status a failed run is recorded with (usage, payload, root span).
fn failed_status(e: &AiError) -> &'static str {
    match e {
        AiError::PermissionDenied(_) => "provider_403",
        AiError::Limited(..) | AiError::ResourceExhausted(_) => "provider_429",
        AiError::Invalid(_) => "provider_400",
        AiError::NotFound(_) => "provider_404",
        _ => "provider_unavailable",
    }
}

/// A tool's error as the model reads it (an outage stays generic).
fn tool_error(e: &AiError) -> String {
    match e {
        AiError::Unavailable(_) => "the tool is temporarily unavailable".into(),
        other => other.to_string(),
    }
}

impl Run {
    pub(super) fn new(
        deps: AgentDeps,
        a: Admitted,
        spec: AgentSpec,
        conversation: Conversation,
        (token, request): (String, Option<Value>),
    ) -> Self {
        Self {
            deps,
            a,
            spec,
            conversation,
            token,
            request,
            steps: Vec::new(),
            counts: TokenCounts::default(),
        }
    }

    fn now(&self) -> i64 {
        (self.deps.clock)()
    }

    /// A new span under the run's root span.
    fn child(&self) -> SpanAt {
        let t = &self.a.finish.call.trace;
        SpanAt {
            trace_id: t.trace_id.clone(),
            span_id: span_id(),
            parent: t.span_id.clone(),
        }
    }

    /// Queue a span for the agent endpoint's traces table (when it has one).
    fn write(&self, span: SpanRow) {
        let Some(target) = &self.a.session.inference else {
            return;
        };
        let Some(table) = &target.traces_table else {
            return;
        };
        self.deps.rows.push(LakeRow {
            table: table.clone(),
            kind: TableKind::Traces,
            token: target.catalog_token.clone(),
            cells: span_cells(&span, &self.a.session.name, Some(&self.a.session.principal)),
        });
    }

    async fn record(&mut self, step: Step, events: &Events) {
        if let Some(tx) = events {
            let _ = tx.send(Ok(event("step", &json!(step)))).await;
        }
        self.steps.push(step);
    }

    fn index(&self) -> u32 {
        u32::try_from(self.steps.len() + 1).unwrap_or(u32::MAX)
    }

    /// The tools the caller may run, by the model's names.
    async fn offer_tools(&self) -> ToolNames {
        let mut names = ToolNames::default();
        for tool in &self.spec.tools {
            let Ok(server) = tool.server() else { continue };
            let listed = self
                .deps
                .tools
                .list(
                    &self.token,
                    &server.path,
                    &self.a.session.name,
                    self.spec.warehouse_id,
                )
                .await;
            match listed {
                Ok(listed) => names.offer(&server, listed, tool.description.as_deref()),
                // Not offered: the caller may not reach it (or it is gone).
                Err(e) => tracing::debug!(server = %server.path, "agent tool not offered: {e}"),
            }
        }
        names
    }

    /// The chat endpoint's next turn and its tokens, as the caller.
    async fn ask_model(
        &self,
        tools: &ToolNames,
        at: &SpanAt,
    ) -> Result<(Turn, TokenCounts), AiError> {
        let req = InvokeRequest {
            token: self.token.clone(),
            endpoint: self.spec.chat_endpoint.clone(),
            route: Route::Chat,
            body: self.conversation.body(&self.spec, tools),
            traceparent: Some(at.traceparent()),
        };
        match self.deps.invoke.invoke_model(req).await {
            Ok(Invoked::Json { status, body, .. }) if (200..300).contains(&status) => {
                read_turn(&body)
                    .map(|t| (t, usage::from_json(&body).unwrap_or_default()))
                    .ok_or_else(|| {
                        AiError::Unavailable("the chat endpoint's answer has no message".into())
                    })
            }
            Ok(Invoked::Json { status, .. }) => Err(AiError::Unavailable(format!(
                "the chat endpoint {} answered {status}",
                self.spec.chat_endpoint
            ))),
            Ok(Invoked::Stream { .. }) => Err(AiError::Unavailable(
                "the chat endpoint streamed an answer that was not asked for".into(),
            )),
            Err(e) => Err(e),
        }
    }

    /// One model turn as the caller.
    async fn turn(
        &mut self,
        tools: &ToolNames,
        step: u32,
        events: &Events,
    ) -> Result<Turn, AiError> {
        let at = self.child();
        let started = self.now();
        let answer = self.ask_model(tools, &at).await;
        let ended = self.now();
        let (outcome, calls, tokens) = match &answer {
            Ok((t, c)) => (Ok(()), t.calls.len(), *c),
            Err(e) => (Err(e.to_string()), 0, TokenCounts::default()),
        };
        let calls = u32::try_from(calls).unwrap_or(u32::MAX);
        self.counts.input += tokens.input;
        self.counts.output += tokens.output;
        let ok = outcome.is_ok();
        self.write(spans::turn(
            &at,
            TurnSpan {
                chat_endpoint: &self.spec.chat_endpoint,
                step,
                input_tokens: tokens.input,
                output_tokens: tokens.output,
                tool_calls: calls,
                outcome,
            },
            (started, ended),
        ));
        let s = Step {
            index: self.index(),
            kind: "model",
            name: self.spec.chat_endpoint.clone(),
            status: if ok { "ok" } else { "error" },
            tool_calls: calls,
            input_tokens: tokens.input,
            output_tokens: tokens.output,
            duration_ms: (ended - started).max(0),
            span_id: at.span_id.clone(),
            ..Default::default()
        };
        self.record(s, events).await;
        answer.map(|(t, _)| t)
    }

    /// The tool's output as the caller gets it; a refusal or a failure is
    /// the tool's error.
    async fn run_tool(
        &self,
        offered: Option<&OfferedTool>,
        call: &ToolCallRequest,
        at: &SpanAt,
    ) -> ToolOutput {
        let failed = |text: String| ToolOutput {
            text,
            is_error: true,
        };
        let (o, args) = match (offered, &call.arguments) {
            (None, _) => {
                return failed(format!(
                    "unknown tool {}: it is not offered to this agent",
                    call.name
                ));
            }
            (Some(_), Err(why)) => return failed(why.clone()),
            (Some(o), Ok(args)) => (o, args),
        };
        let invocation = ToolInvocation {
            server: o.server.clone(),
            governing: self.a.session.name.clone(),
            warehouse: self.spec.warehouse_id,
            tool: o.tool.clone(),
            arguments: args.clone(),
            traceparent: Some(at.traceparent()),
        };
        match self.deps.tools.call(&self.token, invocation).await {
            Ok(out) => out,
            Err(e) => failed(tool_error(&e)),
        }
    }

    /// One tool call as the caller; its output goes back to the model.
    async fn tool(&mut self, tools: &ToolNames, call: ToolCallRequest, step: u32, events: &Events) {
        let at = self.child();
        let started = self.now();
        let offered = tools.find(&call.name).cloned();
        let output = self.run_tool(offered.as_ref(), &call, &at).await;
        let ended = self.now();
        let text = capped(&output.text, MAX_TOOL_OUTPUT);
        self.conversation.tool_result(&call.id, &text);
        self.write(spans::tool(
            &at,
            ToolSpan {
                tool: &call.name,
                call_id: &call.id,
                server: offered.as_ref().map_or("", |o| o.server.as_str()),
                step,
                result_bytes: output.text.len(),
                is_error: output.is_error,
            },
            (started, ended),
        ));
        let arguments = call.arguments.as_ref().ok().cloned().map(Value::Object);
        let s = Step {
            index: self.index(),
            kind: "tool",
            name: call.name.clone(),
            status: if output.is_error { "error" } else { "ok" },
            arguments: Some(arguments.unwrap_or_else(|| Value::Object(Map::new()))),
            output: Some(text),
            duration_ms: (ended - started).max(0),
            span_id: at.span_id.clone(),
            ..Default::default()
        };
        self.record(s, events).await;
    }

    /// The loop; the answer and why it ended.
    async fn steps(&mut self, events: &Events) -> Result<(String, Finish), AiError> {
        let tools = self.offer_tools().await;
        let max = self.spec.max_steps.clamp(1, 20);
        for step in 1..=max {
            let turn = self.turn(&tools, step, events).await?;
            self.conversation.push(turn.message.clone());
            if turn.calls.is_empty() {
                return Ok((turn.content, Finish::Stop));
            }
            if step == max {
                return Ok((turn.content, Finish::MaxSteps));
            }
            for call in turn.calls {
                self.tool(&tools, call, step, events).await;
            }
        }
        Ok((String::new(), Finish::MaxSteps))
    }

    /// Run to the end: the chat.completion, or the failure (recorded).
    pub(super) async fn execute(mut self, events: Events) -> Result<Value, AiError> {
        let started = self.now();
        let result = self.steps(&events).await;
        let request_text = self.conversation.request_text();
        let at = self.child();
        let (answer, finish) = match result {
            Ok(r) => r,
            Err(e) => {
                let why = Err(e.to_string());
                self.respond(&at, (&request_text, ""), ("error", why), started);
                let request = self.request.take().unwrap_or_default();
                let done = (request, Value::Null);
                self.a
                    .finish
                    .done(failed_status(&e), self.counts, done)
                    .await;
                return Err(e);
            }
        };
        let answer = match self.guard_output(answer).await {
            Ok(a) => a,
            Err(e) => {
                let why = Err("guardrail_blocked".into());
                self.respond(&at, (&request_text, ""), ("guardrail", why), started);
                return Err(e);
            }
        };
        let reason = (finish.as_str(), Ok(()));
        self.respond(&at, (&request_text, &answer), reason, started);
        Ok(self.answered(&answer, finish).await)
    }

    /// The chat.completion of a run that answered, recorded as ok.
    async fn answered(&mut self, answer: &str, finish: Finish) -> Value {
        let id = format!("agentrun-{}", self.a.finish.call.request_id.simple());
        let created = self.now() / 1000;
        let endpoint = &self.a.session.name;
        let body = completion(
            (&id, created),
            endpoint,
            (answer, finish),
            self.counts,
            &self.steps,
        );
        let request = self.request.take().unwrap_or_default();
        let response = if self.a.finish.call.captures() {
            body.clone()
        } else {
            Value::Null
        };
        self.a
            .finish
            .done("ok", self.counts, (request, response))
            .await;
        body
    }

    fn respond(
        &self,
        at: &SpanAt,
        (request, response): (&str, &str),
        (reason, outcome): (&str, Result<(), String>),
        started: i64,
    ) {
        let span = spans::respond(
            at,
            RespondSpan {
                endpoint: &self.a.session.name,
                request,
                response,
                finish_reason: reason,
                steps: self.steps.len(),
                outcome,
            },
            (started, self.now()),
        );
        self.write(span);
    }

    /// The endpoint's output guardrails on the answer: masked in place, or
    /// blocked (recorded, PERMISSION_DENIED).
    async fn guard_output(&mut self, answer: String) -> Result<String, AiError> {
        let Some(g) = self
            .a
            .session
            .config
            .guardrails
            .clone()
            .filter(|g| g.is_active())
        else {
            return Ok(answer);
        };
        match g.apply(&answer) {
            Ok(masked) => {
                if masked != answer {
                    self.a.finish.call.guardrail = Some("masked".into());
                }
                Ok(masked)
            }
            Err(b) => {
                self.a.finish.call.guardrail = Some("blocked_output".into());
                let request = self.request.take().unwrap_or_default();
                self.a
                    .finish
                    .done("guardrail_blocked", self.counts, (request, Value::Null))
                    .await;
                Err(AiError::PermissionDenied(format!(
                    "PERMISSION_DENIED: the answer was {b}"
                )))
            }
        }
    }
}
