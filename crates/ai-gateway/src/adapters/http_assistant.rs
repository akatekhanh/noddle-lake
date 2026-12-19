//! HTTP of askSqlAssistant (phase 15): a JSON body in, Server-Sent Events
//! out (`event: context|delta|done|error`, `data: <json>`). Refusals found
//! before the answer starts (token, body, endpoint, CAN_QUERY, rate limits,
//! guardrails) are ordinary JSON error responses, so the console shows them
//! as access cues; a failure mid-answer is the stream's `error` event.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use super::http::{JsonBody, Services, bearer, error, object, traceparent, with_meta};
use crate::application::assistant::{AssistantEvent, AssistantRequest};
use crate::domain::AiError;
use crate::domain::assistant::AssistantBody;

/// One SSE frame.
pub fn frame(event: &AssistantEvent) -> Vec<u8> {
    format!("event: {}\ndata: {}\n\n", event.name(), event.data()).into_bytes()
}

fn request(headers: &HeaderMap, body: JsonBody) -> Result<AssistantRequest, AiError> {
    let token = bearer(headers)?;
    let body: AssistantBody = serde_json::from_value(object(body)?).map_err(|e| {
        AiError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: the body must be {{mode: chat|generate|explain|fix|optimize|complete, sql?, error_message?, cursor?, question?, context?, endpoint?, history?}} ({e})"
        ))
    })?;
    Ok(AssistantRequest {
        token,
        body,
        traceparent: traceparent(headers),
    })
}

pub(super) async fn ask(State(s): State<Services>, headers: HeaderMap, body: JsonBody) -> Response {
    let req = match request(&headers, body) {
        Ok(r) => r,
        Err(e) => return error(e),
    };
    let stream = match s.assistant.ask(req).await {
        Ok(stream) => stream,
        Err(e) => return error(e),
    };
    let frames = ReceiverStream::new(stream.events).map(|e| Ok::<_, std::io::Error>(frame(&e)));
    let mut response = Body::from_stream(frames).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    with_meta(response, &stream.meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_named_sse_events() {
        let done = AssistantEvent::Done {
            sql: Some("select 1".into()),
            explanation: None,
            tables_used: vec!["a.b.c".into()],
        };
        let text = String::from_utf8(frame(&done)).unwrap();
        let data = text
            .strip_prefix("event: done\ndata: ")
            .and_then(|d| d.strip_suffix("\n\n"))
            .unwrap();
        let data: serde_json::Value = serde_json::from_str(data).unwrap();
        assert_eq!(
            data,
            serde_json::json!({"sql": "select 1", "explanation": null, "tables_used": ["a.b.c"]})
        );
        let delta = AssistantEvent::Delta("a\nb".into());
        assert_eq!(
            String::from_utf8(frame(&delta)).unwrap(),
            "event: delta\ndata: {\"text\":\"a\\nb\"}\n\n"
        );
    }
}
