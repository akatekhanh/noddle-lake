//! HTTP of Q&A spaces (phase 16): conversations, askQaSpace (JSON in,
//! Server-Sent Events out - `event: status|context|sql|result|chart|done|
//! error`), feedback and benchmarks. Refusals found before the stream
//! starts are ordinary JSON errors, so the console shows them as access
//! cues; a failure while answering is the stream's `error` event.

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;
use uuid::Uuid;

use super::http::{JsonBody, Services, bearer, error, object, traceparent};
use crate::application::qa::ask::{AskRequest, QaEvent};
use crate::application::qa::{BenchmarkAnswer, FeedbackItem};
use crate::domain::AiError;
use crate::domain::qa::{Conversation, Message, NewConversation};

/// One SSE frame.
pub fn frame(event: &QaEvent) -> Vec<u8> {
    format!("event: {}\ndata: {}\n\n", event.name(), event.data()).into_bytes()
}

fn id(raw: &str, what: &str) -> Result<Uuid, AiError> {
    Uuid::parse_str(raw).map_err(|_| AiError::NotFound(format!("NOT_FOUND: no such {what}.")))
}

fn parsed<T: DeserializeOwned>(body: JsonBody, shape: &str) -> Result<T, AiError> {
    serde_json::from_value(object(body)?).map_err(|e| {
        AiError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: the body must be {shape} ({e})"
        ))
    })
}

fn json_or_error<T>(
    r: Result<T, AiError>,
    ok: impl FnOnce(T) -> Value,
    status: StatusCode,
) -> Response {
    match r {
        Ok(v) => (status, Json(ok(v))).into_response(),
        Err(e) => error(e),
    }
}

fn message_json(m: &Message) -> Value {
    serde_json::to_value(m).unwrap_or(Value::Null)
}

/// openapi QaConversation (messages only when asked for).
fn conversation_json(c: &Conversation, with_messages: bool) -> Value {
    let mut v = json!({
        "id": c.id, "space_id": c.space_id, "title": c.title,
        "created_at": c.created_at, "updated_at": c.updated_at,
    });
    if with_messages {
        v["messages"] = c.messages.iter().map(message_json).collect();
    }
    v
}

fn feedback_json(f: &FeedbackItem) -> Value {
    json!({
        "conversation_id": f.conversation_id, "message_id": f.message_id, "asker": f.asker,
        "question": f.question, "sql": f.sql, "trusted": f.trusted, "rating": f.rating,
        "comment": f.comment, "at": f.at,
    })
}

fn benchmark_json(b: &BenchmarkAnswer) -> Value {
    json!({
        "index": b.index, "question": b.question, "expected_sql": b.expected_sql,
        "generated_sql": b.generated_sql, "trusted": b.trusted, "parameters": b.parameters,
        "error_message": b.error_message,
    })
}

pub(super) async fn create_conversation(
    State(s): State<Services>,
    Path(space): Path<String>,
    headers: HeaderMap,
    body: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let space = id(&space, "Q&A space")?;
        // The body is optional: none, or {title}.
        let new: NewConversation = match body {
            Ok(Json(Value::Null)) | Err(_) => NewConversation::default(),
            ok => parsed(ok, "{title?}")?,
        };
        s.qa.create_conversation(&token, space, &new).await
    };
    json_or_error(
        run.await,
        |c| conversation_json(&c, false),
        StatusCode::CREATED,
    )
}

pub(super) async fn list_conversations(
    State(s): State<Services>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        s.qa.conversations(&token, id(&space, "Q&A space")?).await
    };
    json_or_error(
        run.await,
        |all| json!({ "conversations": all.iter().map(|c| conversation_json(c, false)).collect::<Vec<_>>() }),
        StatusCode::OK,
    )
}

pub(super) async fn get_conversation(
    State(s): State<Services>,
    Path((space, conversation)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let (space, c) = (id(&space, "Q&A space")?, id(&conversation, "conversation")?);
        s.qa.conversation(&token, space, c).await
    };
    json_or_error(run.await, |c| conversation_json(&c, true), StatusCode::OK)
}

pub(super) async fn ask(
    State(s): State<Services>,
    Path((space, conversation)): Path<(String, String)>,
    headers: HeaderMap,
    body: JsonBody,
) -> Response {
    let request = || -> Result<AskRequest, AiError> {
        Ok(AskRequest {
            token: bearer(&headers)?,
            space_id: id(&space, "Q&A space")?,
            conversation_id: id(&conversation, "conversation")?,
            body: parsed(body, "{content}")?,
            traceparent: traceparent(&headers),
        })
    };
    let req = match request() {
        Ok(r) => r,
        Err(e) => return error(e),
    };
    let events = match s.qa.ask(req).await {
        Ok(rx) => rx,
        Err(e) => return error(e),
    };
    let frames = ReceiverStream::new(events).map(|e| Ok::<_, std::io::Error>(frame(&e)));
    let mut response = Body::from_stream(frames).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(super) async fn rate(
    State(s): State<Services>,
    Path((space, conversation, message)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: JsonBody,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let ids = (
            id(&space, "Q&A space")?,
            id(&conversation, "conversation")?,
            id(&message, "message")?,
        );
        let body = parsed(body, "{rating: up|down, comment?}")?;
        s.qa.rate(&token, ids, &body).await
    };
    json_or_error(run.await, |m| message_json(&m), StatusCode::OK)
}

pub(super) async fn feedback(
    State(s): State<Services>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        s.qa.feedback(&token, id(&space, "Q&A space")?).await
    };
    json_or_error(
        run.await,
        |all| json!({ "feedback": all.iter().map(feedback_json).collect::<Vec<_>>() }),
        StatusCode::OK,
    )
}

pub(super) async fn benchmarks(
    State(s): State<Services>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let space = id(&space, "Q&A space")?;
        s.qa.run_benchmarks(&token, space, traceparent(&headers))
            .await
    };
    json_or_error(
        run.await,
        |all| json!({ "results": all.iter().map(benchmark_json).collect::<Vec<_>>() }),
        StatusCode::OK,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_named_sse_frames() {
        let e = QaEvent::Result { warehouse_id: None };
        let text = String::from_utf8(frame(&e)).unwrap();
        let data = text
            .strip_prefix("event: result\ndata: ")
            .and_then(|d| d.strip_suffix("\n\n"))
            .unwrap();
        let data: Value = serde_json::from_str(data).unwrap();
        assert_eq!(
            data,
            json!({"fetch": "browser", "max_rows": 100, "warehouse_id": null})
        );
    }
}
