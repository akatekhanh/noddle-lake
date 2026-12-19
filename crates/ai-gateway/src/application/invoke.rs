//! Calls to serving endpoints (queryServingEndpoint, createChatCompletion,
//! createEmbeddings). Each call: verify the data token; ask the control
//! plane for the endpoint (it checks CAN_QUERY); check CAN_QUERY with
//! OpenFGA here too (x-authz); apply the rate limits (429 with Retry-After)
//! and the input guardrails; then try the served entity the traffic split
//! picks and, when it answers 429 or 5xx or cannot be reached, the
//! endpoint's fallback list in order (`attempt`). The key is redacted from
//! whatever comes back; usage, the payload log and the inference tables are
//! written by `finish`.

use std::sync::{Arc, OnceLock, Weak};

use serde_json::Value;
use uuid::Uuid;

use super::Deps;
use super::finish::{CallFacts, Finish, TraceIds};
use super::limiter::{Caller, LIMITED, Limiter};
use crate::domain::AiError;
use crate::domain::config::ServedEntity;
use crate::domain::guardrails::Blocked;
use crate::domain::otlp::traceparent;
use crate::domain::routing::candidates;
use crate::ports::{ByteStream, EndpointSession};

/// openapi NO_HOSTING (business-spec ai, ADR-026).
pub const NO_HOSTING: &str = "FAILED_PRECONDITION: hosting models is not available; serve an external model through an OPENAI_COMPATIBLE connection.";
const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";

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
    /// The caller's W3C `traceparent` header, if sent (phase 13).
    pub traceparent: Option<String>,
}

/// Which target answered and the trace the call is in (response headers).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallMeta {
    pub served_entity: Option<String>,
    pub fallback_from: Vec<String>,
    pub trace_id: String,
}

/// The answer: a whole JSON body, or a byte stream (SSE).
pub enum Invoked {
    Json {
        status: u16,
        body: Value,
        meta: CallMeta,
    },
    Stream {
        status: u16,
        chunks: ByteStream,
        meta: CallMeta,
    },
}

/// Serves calls to serving endpoints.
pub struct InvokeService {
    pub(super) deps: Deps,
    limiter: Arc<Limiter>,
    /// Phase 17: runs a call whose picked entity is an agent version.
    agents: OnceLock<Weak<dyn AgentRunner>>,
    /// Phase 17 (P17c): answers entities that serve a feature spec.
    pub(super) features: OnceLock<crate::ports::features::FeatureBackends>,
}

/// A call admitted by `admit_call`, waiting for its body.
pub struct Admission(Admitted);

impl Admission {
    /// The admitted call (phase 17: the agent runner finishes it itself).
    pub(super) fn into_admitted(self) -> Admitted {
        self.0
    }
}

/// Runs an admitted call whose picked served entity is an agent version
/// (phase 17, application::agents). Set once, after the service exists.
#[async_trait::async_trait]
pub trait AgentRunner: Send + Sync {
    async fn run(&self, admission: Admission, req: InvokeRequest) -> Result<Invoked, AiError>;
}

/// An admitted call: the entities to try and how it ends.
pub(super) struct Admitted {
    pub finish: Finish,
    pub session: EndpointSession,
    pub route: Route,
    /// The picked entity, then the fallback list.
    pub candidates: Vec<ServedEntity>,
}

fn blocked(finish: &mut Finish, b: Blocked, request: Value) -> AiError {
    finish.call.guardrail = Some("blocked_input".into());
    finish.refused("guardrail_blocked", request);
    AiError::PermissionDenied(format!("PERMISSION_DENIED: {b}"))
}

/// The endpoint's input guardrails on `body`: blocked is PERMISSION_DENIED
/// (and recorded), masked changes it in place.
pub(super) fn guard_input(admitted: &mut Admitted, body: &mut Value) -> Result<(), AiError> {
    let captured = |b: &Value, f: &Finish| f.call.captures().then(|| b.clone());
    if let Some(g) = admitted
        .session
        .config
        .guardrails
        .clone()
        .filter(|g| g.is_active())
    {
        let before = body.clone();
        if let Err(b) = g.apply_json(body) {
            let request = captured(&before, &admitted.finish).unwrap_or_default();
            return Err(blocked(&mut admitted.finish, b, request));
        }
        let outcome = if *body == before { "passed" } else { "masked" };
        admitted.finish.call.guardrail = Some(outcome.into());
    }
    Ok(())
}

/// A fresh trace (or the caller's, from `traceparent`) and the gateway's span id.
fn trace_ids(header: Option<&str>) -> TraceIds {
    let random = || Uuid::new_v4().simple().to_string();
    let (trace_id, parent) = match header.and_then(traceparent) {
        Some((t, p)) => (t, Some(p)),
        None => (random(), None),
    };
    TraceIds {
        trace_id,
        span_id: random()[..16].to_string(),
        parent,
    }
}

impl InvokeService {
    pub fn new(deps: Deps) -> Self {
        Self {
            deps,
            limiter: Arc::new(Limiter::default()),
            agents: OnceLock::new(),
            features: OnceLock::new(),
        }
    }

    /// Serve feature specs with `backends` (phase 17, P17c; set once).
    pub fn set_feature_backends(&self, backends: crate::ports::features::FeatureBackends) {
        let _ = self.features.set(backends);
    }

    /// Let `runner` serve calls whose picked entity is an agent (phase 17).
    pub fn set_agent_runner(&self, runner: Weak<dyn AgentRunner>) {
        let _ = self.agents.set(runner);
    }

    /// Serve one call; an agent entity goes to the agent runner.
    pub async fn invoke(&self, req: InvokeRequest) -> Result<Invoked, AiError> {
        let admitted = self.admit(&req).await?;
        let agent = admitted
            .candidates
            .first()
            .is_some_and(|e| e.agent.is_some());
        if agent && let Some(runner) = self.agents.get().and_then(Weak::upgrade) {
            return runner.run(Admission(admitted), req).await;
        }
        self.invoke_admitted(Admission(admitted), req.body).await
    }

    /// Serve one call on a model only, never through an agent (phase 17:
    /// an agent's own model turns and judges, so agents never nest).
    pub async fn invoke_model(&self, req: InvokeRequest) -> Result<Invoked, AiError> {
        let admitted = self.admit(&req).await?;
        self.invoke_admitted(Admission(admitted), req.body).await
    }

    /// Admit a call before its body is known (phase 15, the SQL assistant
    /// builds its prompt only for an admitted caller): token, endpoint,
    /// CAN_QUERY and rate limits, exactly as `invoke` checks them.
    /// `req.body` is only what a refused call records.
    pub async fn admit_call(&self, req: &InvokeRequest) -> Result<Admission, AiError> {
        self.admit(req).await.map(Admission)
    }

    /// Serve an admitted call with `body`: input guardrails, then the
    /// entities to try.
    pub async fn invoke_admitted(
        &self,
        admission: Admission,
        mut body: Value,
    ) -> Result<Invoked, AiError> {
        let Admission(mut admitted) = admission;
        guard_input(&mut admitted, &mut body)?;
        let stream = body.get("stream").and_then(Value::as_bool) == Some(true);
        self.attempts(admitted, body, stream).await
    }

    /// Embed one text through endpoint `name`, as the token's caller.
    pub async fn embed(&self, token: &str, name: &str, text: &str) -> Result<Vec<f64>, AiError> {
        let req = InvokeRequest {
            token: token.to_string(),
            endpoint: name.to_string(),
            route: Route::Embeddings,
            body: serde_json::json!({ "model": name, "input": text }),
            traceparent: None,
        };
        let unusable =
            || AiError::Unavailable(format!("the embedding endpoint {name} gave no vector"));
        match self.invoke(req).await? {
            Invoked::Json { status, body, .. } if (200..300).contains(&status) => {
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

    /// Token, endpoint, CAN_QUERY, limits and the entities to try.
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
        let candidates: Vec<ServedEntity> = candidates(&session.config, (d.roll)())
            .into_iter()
            .cloned()
            .collect();
        if candidates.is_empty() {
            return Err(AiError::FailedPrecondition(
                "FAILED_PRECONDITION: no served entity takes this call.".into(),
            ));
        }
        let finish = self.finish(req, &session, (claims.acc, claims.ws, started));
        let caller = Caller {
            principal: &session.principal,
            groups: &session.groups,
        };
        let limits = &session.config.rate_limits;
        if let Err(retry_after) = self
            .limiter
            .admit(session.endpoint_id, caller, limits, started)
        {
            let request = finish.call.captures().then(|| req.body.clone());
            finish.refused("rate_limited", request.unwrap_or_default());
            return Err(AiError::Limited(LIMITED.into(), retry_after));
        }
        Ok(Admitted {
            finish,
            session,
            route: req.route,
            candidates,
        })
    }

    fn finish(
        &self,
        req: &InvokeRequest,
        session: &EndpointSession,
        (account_id, workspace_id, started): (Option<Uuid>, Uuid, i64),
    ) -> Finish {
        let d = &self.deps;
        Finish {
            control: d.control.clone(),
            payloads: d.payloads.clone(),
            rows: d.rows.clone(),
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
                groups: session.groups.clone(),
                limits: session.config.rate_limits.clone(),
                usage_tracking: session.config.usage_tracking,
                payload_logging: session.config.payload_logging,
                started,
                served_entity: None,
                fallback_from: vec![],
                provider_model: None,
                operation: "chat",
                guardrail: None,
                inference: session.inference.clone(),
                trace: trace_ids(req.traceparent.as_deref()),
            },
        }
    }
}
