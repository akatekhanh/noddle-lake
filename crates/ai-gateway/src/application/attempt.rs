//! Trying the admitted call's entities in order (phase 13): the one the
//! traffic split picked, then the fallback list. An entity that answers 429
//! or 5xx, cannot be reached or cannot be called here (no key, no base URL)
//! hands the call to the next; the last one's answer is the caller's. Each
//! provider call carries the caller's body with the entity's provider model
//! and the data plane's key, which is redacted from whatever comes back.

use serde_json::Value;
use tokio::sync::mpsc;

use super::finish::Finish;
use super::invoke::{Admitted, CallMeta, InvokeService, Invoked, NO_HOSTING, Route};
use crate::domain::AiError;
use crate::domain::config::{ServedEntity, Task};
use crate::domain::redact::{StreamRedactor, redact_text};
use crate::domain::routing::falls_back;
use crate::domain::usage::{self, SseUsage};
use crate::ports::{ByteStream, EndpointSession, ProviderCall, ProviderReply, ProviderStream};

/// Most bytes of a streamed answer kept for the payload log and table.
const MAX_LOGGED_STREAM: usize = 1 << 20;

fn status_of(status: u16) -> String {
    if (200..300).contains(&status) {
        "ok".into()
    } else {
        format!("provider_{status}")
    }
}

/// The provider path and model of the served entity.
fn target(entity: &ServedEntity, route: Route) -> Result<(&'static str, String), AiError> {
    let model = entity
        .external_model
        .as_ref()
        .ok_or_else(|| AiError::FailedPrecondition(NO_HOSTING.into()))?;
    let path = match route {
        Route::Invocations => model.task.path(),
        Route::Chat => Task::Chat.path(),
        Route::Embeddings => Task::Embeddings.path(),
    };
    Ok((path, model.provider_model.clone()))
}

/// The GenAI operation name of a provider path.
fn operation(path: &str) -> &'static str {
    match path {
        "completions" => "text_completion",
        "embeddings" => "embeddings",
        _ => "chat",
    }
}

fn meta(f: &Finish) -> CallMeta {
    CallMeta {
        served_entity: f.call.served_entity.clone(),
        fallback_from: f.call.fallback_from.clone(),
        trace_id: f.call.trace.trace_id.clone(),
    }
}

/// What one entity's provider answered.
enum Outcome {
    Whole(ProviderReply),
    Stream(ProviderStream),
}

/// The provider's status, None when it could not be reached.
fn status_of_answer(answer: &Result<Outcome, AiError>) -> Option<u16> {
    match answer {
        Ok(Outcome::Whole(r)) => Some(r.status),
        Ok(Outcome::Stream(s)) => Some(s.status),
        Err(_) => None,
    }
}

impl InvokeService {
    /// Try each candidate until one answers for good.
    pub(super) async fn attempts(
        &self,
        mut a: Admitted,
        body: Value,
        stream: bool,
    ) -> Result<Invoked, AiError> {
        let request = a.finish.call.captures().then(|| body.clone());
        let entities = std::mem::take(&mut a.candidates);
        let count = entities.len();
        for (i, entity) in entities.iter().enumerate() {
            if entity.is_feature_spec() {
                return self.serve_features(a, entity, body).await;
            }
            let last = i + 1 == count;
            let call = match self.provider_call(&a.session, entity, a.route, &body) {
                Ok(c) => c,
                Err(e) if last => return Err(e),
                Err(e) => {
                    tracing::info!(entity = %entity.name, "falling back: {e}");
                    a.finish.call.fallback_from.push(entity.name.clone());
                    continue;
                }
            };
            a.finish.call.served_entity = Some(entity.name.clone());
            a.finish.call.operation = operation(call.path);
            a.finish.call.provider_model = call.body["model"].as_str().map(String::from);
            let key = call.key.clone();
            let answer = self.send(call, stream).await;
            if !last && status_of_answer(&answer).is_none_or(falls_back) {
                a.finish.call.fallback_from.push(entity.name.clone());
                continue;
            }
            return self.conclude(a, answer, key, request).await;
        }
        Err(AiError::FailedPrecondition(
            "FAILED_PRECONDITION: no served entity takes this call.".into(),
        ))
    }

    async fn send(&self, call: ProviderCall, stream: bool) -> Result<Outcome, AiError> {
        if stream {
            self.deps.provider.stream(call).await.map(Outcome::Stream)
        } else {
            self.deps.provider.call(call).await.map(Outcome::Whole)
        }
    }

    /// The caller's answer from the entity that answered last.
    async fn conclude(
        &self,
        a: Admitted,
        answer: Result<Outcome, AiError>,
        key: String,
        request: Option<Value>,
    ) -> Result<Invoked, AiError> {
        match answer {
            Ok(Outcome::Whole(reply)) => self.whole(a, reply, &key, request).await,
            Ok(Outcome::Stream(s)) => Ok(relayed(a.finish, s, key, request)),
            Err(e) => {
                a.finish
                    .refused("provider_unavailable", request.unwrap_or_default());
                Err(AiError::Unavailable(redact_text(&e.to_string(), &key)))
            }
        }
    }

    /// The provider call of `entity`: its connection's base URL and key,
    /// and the caller's body with the entity's provider model.
    fn provider_call(
        &self,
        session: &EndpointSession,
        entity: &ServedEntity,
        route: Route,
        body: &Value,
    ) -> Result<ProviderCall, AiError> {
        let (path, model) = target(entity, route)?;
        let name = entity.connection().unwrap_or_default();
        let connection = session
            .connections
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| {
                AiError::FailedPrecondition(format!(
                    "FAILED_PRECONDITION: connection {name} is not available to this endpoint."
                ))
            })?;
        let base_url = connection.base_url.clone().ok_or_else(|| {
            AiError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: connection {name} has no base_url option."
            ))
        })?;
        let key = self.deps.keys.key(connection.id)?.ok_or_else(|| {
            AiError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: this data plane holds no provider key for connection {name}."
            ))
        })?;
        let mut body = body.clone();
        if let Some(map) = body.as_object_mut() {
            map.insert("model".into(), Value::String(model));
        }
        Ok(ProviderCall {
            base_url,
            path,
            key,
            body,
        })
    }

    /// A whole JSON answer: redacted, output guardrails, then bookkeeping.
    pub(super) async fn whole(
        &self,
        mut a: Admitted,
        reply: ProviderReply,
        key: &str,
        request: Option<Value>,
    ) -> Result<Invoked, AiError> {
        let mut body: Value =
            serde_json::from_str(&redact_text(&reply.body.to_string(), key)).unwrap_or(Value::Null);
        let counts = usage::from_json(&body).unwrap_or_default();
        let guard = a
            .session
            .config
            .guardrails
            .clone()
            .filter(|g| g.is_active() && (200..300).contains(&reply.status));
        if let Some(g) = guard {
            let before = body.clone();
            if let Err(b) = g.apply_json(&mut body) {
                a.finish.call.guardrail = Some("blocked_output".into());
                a.finish
                    .done(
                        "guardrail_blocked",
                        counts,
                        (request.unwrap_or_default(), Value::Null),
                    )
                    .await;
                return Err(AiError::PermissionDenied(format!(
                    "PERMISSION_DENIED: the answer was {b}"
                )));
            }
            if body != before {
                a.finish.call.guardrail = Some("masked".into());
            }
        }
        let status = status_of(reply.status);
        let response = if a.finish.call.captures() {
            body.clone()
        } else {
            Value::Null
        };
        a.finish
            .done(&status, counts, (request.unwrap_or_default(), response))
            .await;
        Ok(Invoked::Json {
            status: reply.status,
            body,
            meta: meta(&a.finish),
        })
    }
}

/// A streamed answer, passed through as it comes (key redacted, usage read
/// from the SSE lines); bookkeeping runs when the stream ends.
fn relayed(finish: Finish, s: ProviderStream, key: String, request: Option<Value>) -> Invoked {
    let ProviderStream { status, chunks } = s;
    let (tx, rx) = mpsc::channel(32);
    let meta = meta(&finish);
    tokio::spawn(relay(chunks, tx, (key, status), (finish, request)));
    Invoked::Stream {
        status,
        chunks: rx,
        meta,
    }
}

/// Forward the provider's bytes, redacted, and finish the call at the end.
async fn relay(
    mut from: ByteStream,
    to: mpsc::Sender<Result<Vec<u8>, String>>,
    (key, status): (String, u16),
    (finish, request): (Finish, Option<Value>),
) {
    let mut redactor = StreamRedactor::new(&key);
    let mut usage = SseUsage::default();
    let mut logged = Vec::new();
    let mut failed = false;
    while let Some(item) = from.recv().await {
        let bytes = match item {
            Ok(chunk) => redactor.feed(&chunk),
            Err(e) => {
                failed = true;
                let _ = to.send(Err(redact_text(&e, &key))).await;
                break;
            }
        };
        usage.feed(&bytes);
        if request.is_some() && logged.len() < MAX_LOGGED_STREAM {
            logged.extend_from_slice(&bytes);
        }
        if to.send(Ok(bytes)).await.is_err() {
            break;
        }
    }
    let rest = redactor.finish();
    usage.feed(&rest);
    if !rest.is_empty() && !failed {
        let _ = to.send(Ok(rest)).await;
    }
    let state = if failed {
        "stream_failed".to_string()
    } else {
        status_of(status)
    };
    let response = Value::String(String::from_utf8_lossy(&logged).into_owned());
    finish
        .done(
            &state,
            usage.finish(),
            (request.unwrap_or_default(), response),
        )
        .await;
}
