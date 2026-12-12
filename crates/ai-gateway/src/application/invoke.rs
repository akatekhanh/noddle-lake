//! Calls to serving endpoints (queryServingEndpoint, createChatCompletion,
//! createEmbeddings). Each call: verify the data token; ask the control
//! plane for the endpoint (it checks CAN_QUERY); check CAN_QUERY with
//! OpenFGA here too (x-authz); pick the served entity by the traffic split;
//! apply the rate limits and the input guardrails; call the provider with
//! the data plane's key, the caller's body and the entity's provider model.
//! The key is redacted from whatever comes back; usage is reported and the
//! payload logged by `finish`.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::Deps;
use super::finish::{CallFacts, Finish};
use super::limiter::{LIMITED, Limiter};
use crate::domain::AiError;
use crate::domain::config::{ServedEntity, Task};
use crate::domain::guardrails::Blocked;
use crate::domain::redact::{StreamRedactor, redact_text};
use crate::domain::routing::pick;
use crate::domain::usage::{self, SseUsage};
use crate::ports::{ByteStream, EndpointSession, ProviderCall, ProviderStream};

/// openapi NO_HOSTING (business-spec ai, ADR-026).
pub const NO_HOSTING: &str = "FAILED_PRECONDITION: hosting models is not available; serve an external model through an OPENAI_COMPATIBLE connection.";
const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";
/// Most bytes of a streamed answer kept for the payload log.
const MAX_LOGGED_STREAM: usize = 1 << 20;

/// Which surface a call came in on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// queryServingEndpoint: the entity's task decides.
    Invocations,
    /// createChatCompletion.
    Chat,
    /// createEmbeddings.
    Embeddings,
}

/// One call. `token` is the caller's data token.
#[derive(Clone, Debug)]
pub struct InvokeRequest {
    pub token: String,
    pub endpoint: String,
    pub route: Route,
    pub body: Value,
}

/// The answer: a whole JSON body, or a byte stream (SSE).
pub enum Invoked {
    Json { status: u16, body: Value },
    Stream { status: u16, chunks: ByteStream },
}

/// Serves calls to serving endpoints.
pub struct InvokeService {
    deps: Deps,
    limiter: Arc<Limiter>,
}

/// An admitted call: where it goes and how it ends.
struct Admitted {
    finish: Finish,
    session: EndpointSession,
    /// The entity's provider model (replaces the caller's `model`).
    model: String,
    call: ProviderCall,
}

fn blocked(finish: &Finish, b: Blocked) -> AiError {
    finish.refused("guardrail_blocked");
    AiError::PermissionDenied(format!("PERMISSION_DENIED: {b}"))
}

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

impl InvokeService {
    pub fn new(deps: Deps) -> Self {
        Self {
            deps,
            limiter: Arc::new(Limiter::default()),
        }
    }

    /// Serve one call.
    pub async fn invoke(&self, req: InvokeRequest) -> Result<Invoked, AiError> {
        let mut admitted = self.admit(&req).await?;
        let mut body = req.body;
        if let Some(g) = admitted
            .session
            .config
            .guardrails
            .as_ref()
            .filter(|g| g.is_active())
        {
            g.apply_json(&mut body)
                .map_err(|b| blocked(&admitted.finish, b))?;
        }
        if let Some(map) = body.as_object_mut() {
            map.insert("model".into(), Value::String(admitted.model.clone()));
        }
        let stream = body.get("stream").and_then(Value::as_bool) == Some(true);
        admitted.call.body = body;
        if stream {
            self.streamed(admitted).await
        } else {
            self.whole(admitted).await
        }
    }

    /// Embed one text through endpoint `name`, as the token's caller.
    pub async fn embed(&self, token: &str, name: &str, text: &str) -> Result<Vec<f64>, AiError> {
        let req = InvokeRequest {
            token: token.to_string(),
            endpoint: name.to_string(),
            route: Route::Embeddings,
            body: serde_json::json!({ "model": name, "input": text }),
        };
        let unusable =
            || AiError::Unavailable(format!("the embedding endpoint {name} gave no vector"));
        match self.invoke(req).await? {
            Invoked::Json { status, body } if (200..300).contains(&status) => {
                body["data"][0]["embedding"]
                    .as_array()
                    .and_then(|a| a.iter().map(Value::as_f64).collect())
                    .ok_or_else(unusable)
            }
            Invoked::Json { status, .. } => Err(AiError::Unavailable(format!(
                "the embedding endpoint {name} answered {status}"
            ))),
            Invoked::Stream { .. } => Err(unusable()),
        }
    }

    /// Token, endpoint, CAN_QUERY, entity, limits, connection and key.
    async fn admit(&self, req: &InvokeRequest) -> Result<Admitted, AiError> {
        let d = &self.deps;
        let started = (d.clock)();
        let claims = d.gate.verify(&req.token, started / 1000)?;
        let store = d.gate.store(&claims)?;
        let session = d
            .control
            .endpoint_session(&req.token, &req.endpoint)
            .await?;
        let object = format!("serving_endpoint:{}", session.endpoint_id);
        let allowed = d
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_query", &object)
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        if !allowed {
            return Err(AiError::PermissionDenied(NO_QUERY.into()));
        }
        let entity = pick(&session.config, (d.roll)()).cloned().ok_or_else(|| {
            AiError::FailedPrecondition(
                "FAILED_PRECONDITION: no served entity takes this call.".into(),
            )
        })?;
        let finish = self.finish(req, &session, &entity, (claims.acc, claims.ws, started));
        if !self.limiter.admit(
            session.endpoint_id,
            &session.principal,
            &session.config.rate_limits,
            started,
        ) {
            finish.refused("rate_limited");
            return Err(AiError::ResourceExhausted(LIMITED.into()));
        }
        let (call, model) = self.provider_call(&session, &entity, req.route)?;
        Ok(Admitted {
            finish,
            session,
            model,
            call,
        })
    }

    fn finish(
        &self,
        req: &InvokeRequest,
        session: &EndpointSession,
        entity: &ServedEntity,
        (account_id, workspace_id, started): (Option<Uuid>, Uuid, i64),
    ) -> Finish {
        let d = &self.deps;
        Finish {
            control: d.control.clone(),
            payloads: d.payloads.clone(),
            limiter: self.limiter.clone(),
            clock: d.clock.clone(),
            token: req.token.clone(),
            call: CallFacts {
                request_id: Uuid::new_v4(),
                account_id,
                workspace_id,
                endpoint: session.name.clone(),
                endpoint_id: session.endpoint_id,
                principal: session.principal.clone(),
                served_entity: Some(entity.name.clone()),
                limits: session.config.rate_limits.clone(),
                usage_tracking: session.config.usage_tracking,
                payload_logging: session.config.payload_logging,
                started,
            },
        }
    }

    /// The provider call: base URL of the entity's connection and its key.
    fn provider_call(
        &self,
        session: &EndpointSession,
        entity: &ServedEntity,
        route: Route,
    ) -> Result<(ProviderCall, String), AiError> {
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
        let call = ProviderCall {
            base_url,
            path,
            key,
            body: Value::Null,
        };
        Ok((call, model))
    }

    /// A whole JSON answer: redacted, output guardrails, then bookkeeping.
    async fn whole(&self, a: Admitted) -> Result<Invoked, AiError> {
        let key = a.call.key.clone();
        let request = a.finish.call.payload_logging.then(|| a.call.body.clone());
        let reply = match self.deps.provider.call(a.call).await {
            Ok(r) => r,
            Err(e) => {
                a.finish.refused("provider_unavailable");
                return Err(AiError::Unavailable(redact_text(&e.to_string(), &key)));
            }
        };
        let mut body: Value = serde_json::from_str(&redact_text(&reply.body.to_string(), &key))
            .unwrap_or(Value::Null);
        let counts = usage::from_json(&body).unwrap_or_default();
        let guard = a
            .session
            .config
            .guardrails
            .as_ref()
            .filter(|g| g.is_active());
        if let Some(g) = guard.filter(|_| (200..300).contains(&reply.status))
            && let Err(b) = g.apply_json(&mut body)
        {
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
        let status = status_of(reply.status);
        let logged = (
            request.unwrap_or_default(),
            if a.finish.call.payload_logging {
                body.clone()
            } else {
                Value::Null
            },
        );
        a.finish.done(&status, counts, logged).await;
        Ok(Invoked::Json {
            status: reply.status,
            body,
        })
    }

    /// A streamed answer, passed through as it comes (key redacted, usage
    /// read from the SSE lines); bookkeeping runs when the stream ends.
    async fn streamed(&self, a: Admitted) -> Result<Invoked, AiError> {
        let key = a.call.key.clone();
        let request = a.finish.call.payload_logging.then(|| a.call.body.clone());
        let ProviderStream { status, chunks } = match self.deps.provider.stream(a.call).await {
            Ok(s) => s,
            Err(e) => {
                a.finish.refused("provider_unavailable");
                return Err(AiError::Unavailable(redact_text(&e.to_string(), &key)));
            }
        };
        let (tx, rx) = mpsc::channel(32);
        let finish = a.finish;
        tokio::spawn(relay(chunks, tx, (key, status), (finish, request)));
        Ok(Invoked::Stream { status, chunks: rx })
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
