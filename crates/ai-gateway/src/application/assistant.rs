//! The SQL assistant (askSqlAssistant, phase 15). One request: verify the
//! data token; pick the endpoint (the caller's, else the workspace's chat
//! default); admit the call (CAN_QUERY, rate limits) before anything else
//! is read; ground the prompt in catalog metadata read with a catalog
//! token for the caller, so a securable the caller may not browse is never
//! looked at past the catalog's NOT_FOUND; build the prompt here; call the
//! endpoint through the invoke service (guardrails, fallback, usage,
//! payload log, inference tables and traces as for any call) with
//! streaming on; and turn the provider's stream into the assistant's
//! events, ending with the SQL, the explanation and the tables it reads.
//! The assistant never runs SQL.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::Clock;
use super::invoke::{Admission, CallMeta, InvokeRequest, InvokeService, Invoked, Route};
use crate::domain::AiError;
use crate::domain::assistant::answer::{Deltas, Piece, parse};
use crate::domain::assistant::grounding::{
    MAX_LISTED, MAX_TABLES, TableMeta, lists_schema, metric_meta, table_meta, used_by, wanted,
};
use crate::domain::assistant::{AssistantBody, Mode, prompt};
use crate::ports::ByteStream;
use crate::ports::assistant::{AssistantControl, CatalogReader};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::application::query::UNAVAILABLE_MESSAGE;

/// Without an endpoint in the request or a workspace chat default.
pub const NO_DEFAULT: &str = "FAILED_PRECONDITION: this workspace has no chat default endpoint for the SQL assistant; a workspace admin sets one in Settings > AI functions.";

/// What the assistant service is built from.
#[derive(Clone)]
pub struct AssistantDeps {
    pub gate: TokenGate,
    pub control: Arc<dyn AssistantControl>,
    pub catalog: Arc<dyn CatalogReader>,
    pub invoke: Arc<InvokeService>,
    pub clock: Clock,
}

/// One request. `token` is the caller's data token.
#[derive(Clone, Debug)]
pub struct AssistantRequest {
    pub token: String,
    pub body: AssistantBody,
    pub traceparent: Option<String>,
}

/// What the caller is streamed, in order: one Context, Deltas, then Done
/// or Error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssistantEvent {
    /// The endpoint called and the tables the prompt is grounded in;
    /// `grounding` is ok, partial (a catalog read failed) or unavailable.
    Context {
        endpoint: String,
        grounded: Vec<String>,
        grounding: &'static str,
    },
    Delta(String),
    Done {
        sql: Option<String>,
        explanation: Option<String>,
        /// Grounded tables the answer's SQL reads.
        tables_used: Vec<String>,
    },
    Error {
        error_code: &'static str,
        message: String,
    },
}

impl AssistantEvent {
    /// The SSE event name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Context { .. } => "context",
            Self::Delta(_) => "delta",
            Self::Done { .. } => "done",
            Self::Error { .. } => "error",
        }
    }

    /// The SSE data.
    pub fn data(&self) -> Value {
        match self {
            Self::Context {
                endpoint,
                grounded,
                grounding,
            } => json!({ "endpoint": endpoint, "grounded": grounded, "grounding": grounding }),
            Self::Delta(text) => json!({ "text": text }),
            Self::Done {
                sql,
                explanation,
                tables_used,
            } => json!({ "sql": sql, "explanation": explanation, "tables_used": tables_used }),
            Self::Error {
                error_code,
                message,
            } => json!({ "error_code": error_code, "message": message }),
        }
    }
}

/// An answer on its way: the call's headers and its events.
pub struct AssistantStream {
    pub meta: CallMeta,
    pub events: mpsc::Receiver<AssistantEvent>,
}

/// Serves the SQL assistant.
pub struct AssistantService {
    deps: AssistantDeps,
}

/// What the end of a stream needs to read the answer.
struct Reading {
    body: AssistantBody,
    tables: Vec<TableMeta>,
}

fn provider_error(status: u16) -> AiError {
    match status {
        429 => AiError::ResourceExhausted(
            "RESOURCE_EXHAUSTED: the model provider is busy; try again shortly.".into(),
        ),
        400..=499 => AiError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: the serving endpoint refused the request (HTTP {status})."
        )),
        _ => AiError::Unavailable(format!("the serving endpoint answered {status}")),
    }
}

fn max_tokens(mode: Mode) -> u32 {
    if mode == Mode::Complete { 256 } else { 2048 }
}

/// Tables found so far, and whether a catalog read failed.
#[derive(Default)]
struct Found {
    tables: Vec<TableMeta>,
    partial: bool,
}

impl Found {
    /// Keeps a TableInfo's metadata, once per name, up to the cap.
    fn keep(&mut self, info: &Value) {
        if let Some(t) = table_meta(info)
            && self.tables.len() < MAX_TABLES
            && !self
                .tables
                .iter()
                .any(|k| k.full_name.eq_ignore_ascii_case(&t.full_name))
        {
            self.tables.push(t);
        }
    }

    /// Each lookup's answer. A securable the caller may not browse answers
    /// None: it is left out and never named, in the prompt or to the
    /// caller. A failed read makes the grounding partial.
    fn answers(&mut self, results: Vec<Result<Option<Value>, AiError>>) -> Vec<Option<Value>> {
        results
            .into_iter()
            .map(|r| {
                r.unwrap_or_else(|_| {
                    self.partial = true;
                    None
                })
            })
            .collect()
    }

    fn named(&self, metric: bool) -> Vec<String> {
        self.tables
            .iter()
            .filter(|t| t.is_metric_view() == metric && (metric || t.columns.is_empty()))
            .map(|t| t.full_name.clone())
            .collect()
    }

    fn table(&mut self, name: &str) -> Option<&mut TableMeta> {
        self.tables.iter_mut().find(|t| t.full_name == name)
    }
}

impl AssistantService {
    pub fn new(deps: AssistantDeps) -> Self {
        Self { deps }
    }

    /// Answer one request as a stream of events.
    pub async fn ask(&self, req: AssistantRequest) -> Result<AssistantStream, AiError> {
        req.body.validate()?;
        let d = &self.deps;
        d.gate.verify(&req.token, (d.clock)() / 1000)?;
        let endpoint = self.endpoint(&req).await?;
        // CAN_QUERY and the rate limits first: a refused caller costs no
        // catalog read and no prompt.
        let call = InvokeRequest {
            token: req.token.clone(),
            endpoint: endpoint.clone(),
            route: Route::Chat,
            body: json!({ "model": endpoint, "stream": true }),
            traceparent: req.traceparent.clone(),
        };
        let admission = d.invoke.admit_call(&call).await?;
        let (tables, grounding) = self.ground(&req.token, &req.body).await?;
        let body = json!({
            "model": endpoint,
            "messages": prompt::messages(&req.body, &tables),
            "stream": true,
            "temperature": 0.1,
            "max_tokens": max_tokens(req.body.mode),
        });
        let context = AssistantEvent::Context {
            endpoint,
            grounded: tables.iter().map(|t| t.full_name.clone()).collect(),
            grounding,
        };
        let reading = Reading {
            body: req.body,
            tables,
        };
        self.answer((admission, body), context, reading).await
    }

    /// The endpoint named in the request, else the workspace's chat default.
    async fn endpoint(&self, req: &AssistantRequest) -> Result<String, AiError> {
        match req.body.endpoint.as_deref().map(str::trim) {
            Some(e) if !e.is_empty() => Ok(e.to_string()),
            _ => self
                .deps
                .control
                .chat_default(&req.token)
                .await?
                .ok_or_else(|| AiError::FailedPrecondition(NO_DEFAULT.into())),
        }
    }

    /// Calls the endpoint and starts the events.
    async fn answer(
        &self,
        (admission, body): (Admission, Value),
        context: AssistantEvent,
        reading: Reading,
    ) -> Result<AssistantStream, AiError> {
        let (tx, rx) = mpsc::channel(64);
        let _ = tx.send(context).await;
        let meta = match self.deps.invoke.invoke_admitted(admission, body).await? {
            Invoked::Stream {
                status,
                chunks,
                meta,
            } if (200..300).contains(&status) => {
                tokio::spawn(relay(chunks, tx, reading));
                meta
            }
            Invoked::Json { status, body, meta } if (200..300).contains(&status) => {
                let text = body["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or_default();
                if !text.is_empty() {
                    let _ = tx.send(AssistantEvent::Delta(text.to_string())).await;
                }
                let _ = tx.send(done(&reading, text)).await;
                meta
            }
            Invoked::Stream { status, .. } | Invoked::Json { status, .. } => {
                return Err(provider_error(status));
            }
        };
        Ok(AssistantStream { meta, events: rx })
    }

    /// A catalog token for the caller; None when grounding is not possible.
    async fn catalog_token(&self, token: &str) -> Result<Option<String>, AiError> {
        match self.deps.control.catalog_token(token).await {
            Ok(found) => Ok(found),
            Err(AiError::Unauthenticated(m)) => Err(AiError::Unauthenticated(m)),
            Err(e) => {
                tracing::warn!("assistant grounding skipped: {e}");
                Ok(None)
            }
        }
    }

    /// The metadata the prompt is grounded in, as the caller sees it: the
    /// tables named and read, the editor's schema for questions, then the
    /// columns a listing left out and the metric views' definitions.
    async fn ground(
        &self,
        token: &str,
        body: &AssistantBody,
    ) -> Result<(Vec<TableMeta>, &'static str), AiError> {
        let Some(catalog_token) = self.catalog_token(token).await? else {
            return Ok((vec![], "unavailable"));
        };
        let mut found = Found::default();
        let named = self.lookups(&catalog_token, wanted(body), false).await;
        for info in found.answers(named).into_iter().flatten() {
            found.keep(&info);
        }
        self.list_schema(&catalog_token, body, &mut found).await;
        self.enrich(&catalog_token, &mut found).await;
        let status = if found.partial {
            tracing::warn!("assistant grounding is partial: a catalog read failed");
            "partial"
        } else {
            "ok"
        };
        Ok((found.tables, status))
    }

    /// The editor's schema, for questions that name few tables.
    async fn list_schema(&self, catalog_token: &str, body: &AssistantBody, found: &mut Found) {
        let Some((c, s)) = body.context.defaults() else {
            return;
        };
        if !lists_schema(body, found.tables.len()) {
            return;
        }
        match self
            .deps
            .catalog
            .tables(catalog_token, c, s, MAX_LISTED)
            .await
        {
            Ok(listed) => listed.iter().for_each(|info| found.keep(info)),
            Err(_) => found.partial = true,
        }
    }

    /// Columns of tables listed without them, and metric view definitions.
    async fn enrich(&self, catalog_token: &str, found: &mut Found) {
        let (bare, views) = (found.named(false), found.named(true));
        let (columns, definitions) = tokio::join!(
            self.lookups(catalog_token, bare.clone(), false),
            self.lookups(catalog_token, views.clone(), true)
        );
        let columns = found.answers(columns);
        for (name, info) in bare.iter().zip(columns) {
            let fresh = info.as_ref().and_then(table_meta);
            if let (Some(fresh), Some(t)) = (fresh, found.table(name)) {
                t.columns = fresh.columns;
            }
        }
        let definitions = found.answers(definitions);
        for (name, view) in views.iter().zip(definitions) {
            if let (Some(view), Some(t)) = (view, found.table(name)) {
                t.metric = metric_meta(&view);
            }
        }
    }

    /// getTable (or getMetricView) of each name, concurrently, in order.
    async fn lookups(
        &self,
        token: &str,
        names: Vec<String>,
        metric: bool,
    ) -> Vec<Result<Option<Value>, AiError>> {
        let mut set = JoinSet::new();
        for (i, name) in names.into_iter().enumerate() {
            let (catalog, token) = (self.deps.catalog.clone(), token.to_string());
            set.spawn(async move {
                let found = if metric {
                    catalog.metric_view(&token, &name).await
                } else {
                    catalog.table(&token, &name).await
                };
                (i, found)
            });
        }
        let mut all = set.join_all().await;
        all.sort_by_key(|(i, _)| *i);
        all.into_iter().map(|(_, found)| found).collect()
    }
}

/// The final event of an answer `text`.
fn done(r: &Reading, text: &str) -> AssistantEvent {
    let answer = parse(r.body.mode, text);
    let read = match (r.body.mode, &answer.sql) {
        (Mode::Complete, Some(sql)) => {
            let (before, after) = r.body.around_cursor();
            format!("{before}{sql}{after}")
        }
        (_, Some(sql)) => sql.clone(),
        (_, None) => r.body.sql.clone().unwrap_or_default(),
    };
    AssistantEvent::Done {
        tables_used: used_by(&read, &r.body, &r.tables),
        sql: answer.sql,
        explanation: answer.explanation,
    }
}

fn failed() -> AssistantEvent {
    AssistantEvent::Error {
        error_code: "TEMPORARILY_UNAVAILABLE",
        message: UNAVAILABLE_MESSAGE.into(),
    }
}

/// Sends text pieces on; false once the caller left or the provider
/// reported an error (sent as the final event).
async fn forward(pieces: Vec<Piece>, text: &mut String, tx: &mpsc::Sender<AssistantEvent>) -> bool {
    for piece in pieces {
        match piece {
            Piece::Text(t) => {
                text.push_str(&t);
                if tx.send(AssistantEvent::Delta(t)).await.is_err() {
                    return false;
                }
            }
            Piece::Failed => {
                let _ = tx.send(failed()).await;
                return false;
            }
        }
    }
    true
}

/// The provider's (already redacted) stream as deltas, then Done. A caller
/// that goes away ends the relay, which ends the call's bookkeeping.
async fn relay(mut chunks: ByteStream, tx: mpsc::Sender<AssistantEvent>, reading: Reading) {
    let mut deltas = Deltas::default();
    let mut text = String::new();
    while let Some(item) = chunks.recv().await {
        let Ok(bytes) = item else {
            let _ = tx.send(failed()).await;
            return;
        };
        if !forward(deltas.feed(&bytes), &mut text, &tx).await {
            return;
        }
    }
    if forward(deltas.finish().into_iter().collect(), &mut text, &tx).await {
        let _ = tx.send(done(&reading, &text)).await;
    }
}
