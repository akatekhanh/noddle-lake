//! askQaSpace (phase 16). Before the stream starts - so a refusal is a
//! JSON error the console shows as an access cue: the question's rules,
//! the token, the space (CAN_RUN), the conversation (the asker's own) and,
//! unless a trusted query answers, the endpoint and its admission
//! (CAN_QUERY, rate limits). Then, on the stream: grounding as the asker,
//! the model call, the answer's SQL, the instruction for the browser to
//! run it (result), a chart suggestion and done; the message is kept with
//! the conversation in the data plane. Rows are never seen here.

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::generate::{body, generate, tables_used};
use super::grounding::ground;
use super::{Asker, QaDeps, QaService};
use crate::application::invoke::{Admission, InvokeRequest, Route};
use crate::domain::AiError;
use crate::domain::qa::prompt::{Reading, messages};
use crate::domain::qa::trusted::best_match;
use crate::domain::qa::{
    AskBody, Chart, Conversation, Message, MessageStatus, PREVIEW_ROWS, Parameter,
};
use lake_query_gateway::application::query::UNAVAILABLE_MESSAGE;

/// One request. `token` is the asker's data token.
#[derive(Clone, Debug)]
pub struct AskRequest {
    pub token: String,
    pub space_id: Uuid,
    pub conversation_id: Uuid,
    pub body: AskBody,
    pub traceparent: Option<String>,
}

/// What the asker is streamed (openapi QaEvent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QaEvent {
    Status(&'static str),
    Context {
        endpoint: Option<String>,
        grounded: Vec<String>,
        grounding: &'static str,
    },
    Sql {
        sql: String,
        trusted: bool,
        trusted_question: Option<String>,
        parameters: Vec<Parameter>,
        tables_used: Vec<String>,
    },
    /// The browser runs the SQL on the warehouse as the asker.
    Result {
        warehouse_id: Option<Uuid>,
    },
    Chart(Chart),
    Done {
        message_id: Uuid,
        status: MessageStatus,
        explanation: Option<String>,
    },
    Error {
        error_code: &'static str,
        message: String,
    },
}

impl QaEvent {
    /// The SSE event name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Status(_) => "status",
            Self::Context { .. } => "context",
            Self::Sql { .. } => "sql",
            Self::Result { .. } => "result",
            Self::Chart(_) => "chart",
            Self::Done { .. } => "done",
            Self::Error { .. } => "error",
        }
    }

    /// The SSE data.
    pub fn data(&self) -> Value {
        match self {
            Self::Status(state) => json!({ "state": state }),
            Self::Context {
                endpoint,
                grounded,
                grounding,
            } => json!({ "endpoint": endpoint, "grounded": grounded, "grounding": grounding }),
            Self::Sql {
                sql,
                trusted,
                trusted_question,
                parameters,
                tables_used,
            } => json!({
                "sql": sql, "trusted": trusted, "trusted_question": trusted_question,
                "parameters": parameters, "tables_used": tables_used,
            }),
            Self::Result { warehouse_id } => json!({
                "fetch": "browser", "warehouse_id": warehouse_id, "max_rows": PREVIEW_ROWS,
            }),
            Self::Chart(c) => serde_json::to_value(c).unwrap_or(Value::Null),
            Self::Done {
                message_id,
                status,
                explanation,
            } => json!({
                "message_id": message_id, "status": status.as_str(), "explanation": explanation,
            }),
            Self::Error {
                error_code,
                message,
            } => json!({ "error_code": error_code, "message": message }),
        }
    }
}

/// The error event of a failure on the stream (an outage's detail goes to
/// the log only).
fn failure(e: &AiError) -> QaEvent {
    let (error_code, message) = match e {
        AiError::Unauthenticated(m) => ("UNAUTHENTICATED", m.clone()),
        AiError::PermissionDenied(m) => ("PERMISSION_DENIED", m.clone()),
        AiError::Invalid(m) => ("INVALID_PARAMETER_VALUE", m.clone()),
        AiError::NotFound(m) => ("NOT_FOUND", m.clone()),
        AiError::FailedPrecondition(m) => ("FAILED_PRECONDITION", m.clone()),
        AiError::ResourceExhausted(m) | AiError::Limited(m, _) => ("RESOURCE_EXHAUSTED", m.clone()),
        AiError::Unavailable(detail) => {
            tracing::warn!(%detail, "Q&A answer failed: dependency unavailable");
            ("TEMPORARILY_UNAVAILABLE", UNAVAILABLE_MESSAGE.to_string())
        }
    };
    QaEvent::Error {
        error_code,
        message,
    }
}

/// The question's answer so far.
struct Draft {
    id: Uuid,
    question: String,
    at: i64,
}

impl Draft {
    fn message(
        &self,
        r: Reading,
        trusted: Option<(String, Vec<Parameter>)>,
        used: Vec<String>,
    ) -> Message {
        let (trusted_question, parameters) = trusted.map_or((None, vec![]), |(q, p)| (Some(q), p));
        Message {
            id: self.id,
            question: self.question.clone(),
            status: if r.sql.is_some() {
                MessageStatus::Answered
            } else {
                MessageStatus::NoSql
            },
            sql: r.sql,
            explanation: r.explanation,
            trusted: trusted_question.is_some(),
            trusted_question,
            parameters,
            chart: r.chart,
            tables_used: used,
            error_message: None,
            created_at: self.at,
            feedback: None,
        }
    }

    fn failed(&self, e: &AiError) -> Message {
        let mut m = self.message(Reading::default(), None, vec![]);
        m.status = MessageStatus::Failed;
        if let QaEvent::Error { message, .. } = failure(e) {
            m.error_message = Some(message);
        }
        m
    }
}

/// The events of an answered message, after its context.
fn answer_events(m: &Message, warehouse_id: Option<Uuid>) -> Vec<QaEvent> {
    let mut out = Vec::new();
    if let Some(sql) = &m.sql {
        out.push(QaEvent::Sql {
            sql: sql.clone(),
            trusted: m.trusted,
            trusted_question: m.trusted_question.clone(),
            parameters: m.parameters.clone(),
            tables_used: m.tables_used.clone(),
        });
        out.push(QaEvent::Result { warehouse_id });
        if let Some(c) = &m.chart {
            out.push(QaEvent::Chart(c.clone()));
        }
    }
    out.push(QaEvent::Done {
        message_id: m.id,
        status: m.status,
        explanation: m.explanation.clone(),
    });
    out
}

/// Keep `m` with the conversation (re-read first: another answer may have
/// landed meanwhile).
async fn keep(deps: &QaDeps, c: &Conversation, m: Message) {
    let store = &deps.store;
    let mut latest = match store.get(c.workspace_id, c.space_id, c.id).await {
        Ok(Some(found)) => found,
        _ => c.clone(),
    };
    latest.push(m);
    if let Err(e) = store.put(&latest).await {
        tracing::warn!("a Q&A answer was not kept: {e}");
    }
}

async fn send_all(tx: &mpsc::Sender<QaEvent>, events: Vec<QaEvent>) {
    for e in events {
        let _ = tx.send(e).await;
    }
}

/// What the stream's task needs.
struct Answering {
    deps: QaDeps,
    asker: Asker,
    conversation: Conversation,
    draft: Draft,
    endpoint: String,
}

impl Answering {
    /// Ground, call, read and keep; every step reported on `tx`.
    async fn run(self, admission: Admission, tx: mpsc::Sender<QaEvent>) {
        let _ = tx.send(QaEvent::Status("grounding")).await;
        let def = &self.asker.session.definition;
        let message = match self.answer(admission, &tx).await {
            Ok(m) => m,
            Err(e) => {
                let _ = tx.send(failure(&e)).await;
                keep(&self.deps, &self.conversation, self.draft.failed(&e)).await;
                return;
            }
        };
        keep(&self.deps, &self.conversation, message.clone()).await;
        send_all(&tx, answer_events(&message, def.warehouse_id)).await;
    }

    async fn answer(
        &self,
        admission: Admission,
        tx: &mpsc::Sender<QaEvent>,
    ) -> Result<Message, AiError> {
        let d = &self.deps;
        let def = &self.asker.session.definition;
        let (tables, grounding) = ground(
            d.defaults.as_ref(),
            &d.catalog,
            &self.asker.token,
            &def.assets,
        )
        .await?;
        let grounded: Vec<String> = tables.iter().map(|t| t.full_name.clone()).collect();
        let _ = tx
            .send(QaEvent::Context {
                endpoint: Some(self.endpoint.clone()),
                grounded: grounded.clone(),
                grounding,
            })
            .await;
        let _ = tx.send(QaEvent::Status("generating")).await;
        let prompt = messages(
            def,
            &tables,
            &self.conversation.messages,
            &self.draft.question,
        );
        let reading = generate(&d.invoke, admission, body(&self.endpoint, prompt)).await?;
        let used = reading
            .sql
            .as_deref()
            .map(|s| tables_used(s, &grounded))
            .unwrap_or_default();
        Ok(self.draft.message(reading, None, used))
    }
}

impl QaService {
    /// Answer one question as a stream of events.
    pub async fn ask(&self, req: AskRequest) -> Result<mpsc::Receiver<QaEvent>, AiError> {
        let question = req.body.question()?;
        let asker = self.asker(&req.token, req.space_id).await?;
        asker.session.may_ask()?;
        let conversation = self.own(&asker, req.conversation_id).await?;
        let draft = Draft {
            id: Uuid::new_v4(),
            question,
            at: self.now(),
        };
        let (tx, rx) = mpsc::channel(32);
        let def = &asker.session.definition;
        if let Some(i) = best_match(&draft.question, &def.trusted_queries) {
            let t = &def.trusted_queries[i];
            let reading = Reading {
                sql: Some(t.sql.trim().to_string()),
                explanation: Some(format!(
                    "Answered with the trusted query \"{}\".",
                    t.question
                )),
                chart: None,
            };
            let names: Vec<String> = def.assets.iter().map(|a| a.full_name.clone()).collect();
            let used = tables_used(&t.sql, &names);
            let trusted = Some((t.question.clone(), t.parameters.clone()));
            let m = draft.message(reading, trusted, used);
            keep(&self.deps, &conversation, m.clone()).await;
            let mut events = vec![
                QaEvent::Status("matching"),
                QaEvent::Context {
                    endpoint: None,
                    grounded: vec![],
                    grounding: "trusted",
                },
            ];
            events.extend(answer_events(&m, def.warehouse_id));
            send_all(&tx, events).await;
            return Ok(rx);
        }
        let endpoint = self.endpoint(&asker).await?;
        // CAN_QUERY and the rate limits first: a refused asker costs no
        // catalog read and no prompt.
        let call = InvokeRequest {
            token: req.token.clone(),
            endpoint: endpoint.clone(),
            route: Route::Chat,
            body: json!({ "model": endpoint, "stream": false }),
            traceparent: req.traceparent.clone(),
        };
        let admission = self.deps.invoke.admit_call(&call).await?;
        let task = Answering {
            deps: self.deps.clone(),
            asker,
            conversation,
            draft,
            endpoint,
        };
        tokio::spawn(task.run(admission, tx));
        Ok(rx)
    }
}
