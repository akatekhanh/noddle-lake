//! The AI gateway as AI functions see it (a port), and its HTTP adapter.
//!
//! Calls are synchronous: DuckDB runs scalar functions on its own threads.
//! The HTTP adapter drives an async client on one process-wide runtime from
//! plain threads (`batch` never calls it from a runtime thread). Every call
//! carries the statement principal's data token as the bearer; the gateway
//! checks CAN_QUERY (or SELECT on an index) as that principal.

use super::error::{AiError, Code};
use serde_json::Value;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Placeholder function name; callers name the SQL function (`in_function`).
const AI: &str = "ai";
const CHAT: &str = "/api/1.0/ai/v1/chat/completions";
const EMBEDDINGS: &str = "/api/1.0/ai/v1/embeddings";
/// How long one call may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// queryVectorIndex's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorAnswer {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

/// The AI gateway's OpenAI-compatible surface, called as `token`'s principal.
pub trait AiTransport: Send + Sync {
    /// One chat completion; the answer's text. `body` has no `model`.
    fn chat(&self, token: &str, endpoint: &str, body: &Value) -> Result<String, AiError>;
    /// Embeddings of `inputs`, in order.
    fn embed(
        &self,
        token: &str,
        endpoint: &str,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, AiError>;
    /// queryVectorIndex.
    fn vector_query(&self, token: &str, index: &str, body: &Value)
    -> Result<VectorAnswer, AiError>;
    /// Tokens the gateway reported so far (answers' `usage`); 0 when the
    /// transport does not count them.
    fn tokens(&self) -> u64 {
        0
    }
}

/// A transport for a data plane without an AI gateway configured.
pub struct Unconfigured;

impl Unconfigured {
    fn refuse<T>() -> Result<T, AiError> {
        Err(AiError::new(
            Code::FailedPrecondition,
            AI,
            "AI functions are not available on this compute: its data plane has no AI gateway configured",
        ))
    }
}

impl AiTransport for Unconfigured {
    fn chat(&self, _: &str, _: &str, _: &Value) -> Result<String, AiError> {
        Self::refuse()
    }
    fn embed(&self, _: &str, _: &str, _: &[String]) -> Result<Vec<Vec<f64>>, AiError> {
        Self::refuse()
    }
    fn vector_query(&self, _: &str, _: &str, _: &Value) -> Result<VectorAnswer, AiError> {
        Self::refuse()
    }
}

/// The text of a chat completion (`choices[0].message.content`).
pub fn chat_text(body: &Value) -> Option<String> {
    let content = &body["choices"][0]["message"]["content"];
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => Some(
            parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join(""),
        ),
        _ => None,
    }
}

/// Embeddings of an OpenAI embeddings answer, by `index`.
pub fn embeddings(body: &Value, expected: usize) -> Option<Vec<Vec<f64>>> {
    let data = body["data"].as_array()?;
    let mut out: Vec<Option<Vec<f64>>> = vec![None; expected];
    for (i, item) in data.iter().enumerate() {
        let at = item["index"].as_u64().map_or(i, |n| n as usize);
        let v: Vec<f64> = item["embedding"]
            .as_array()?
            .iter()
            .map(Value::as_f64)
            .collect::<Option<_>>()?;
        *out.get_mut(at)? = Some(v);
    }
    out.into_iter().collect()
}

/// Tokens of an OpenAI-style answer's `usage`: total_tokens, else
/// prompt_tokens + completion_tokens (0 when absent).
pub fn usage_tokens(body: &Value) -> u64 {
    let usage = &body["usage"];
    usage["total_tokens"].as_u64().unwrap_or_else(|| {
        usage["prompt_tokens"].as_u64().unwrap_or(0)
            + usage["completion_tokens"].as_u64().unwrap_or(0)
    })
}

/// The AI gateway over HTTP.
pub struct HttpTransport {
    base: String,
    client: reqwest::Client,
    /// Tokens the gateway's answers reported (counts only, M1).
    tokens: AtomicU64,
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, AiError> {
    static RUNTIME: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("lake-ai-sql")
                .enable_all()
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(|| AiError::new(Code::Unavailable, AI, "the AI client could not start"))
}

impl HttpTransport {
    /// `base` is the AI gateway's base URL (without `/api`).
    pub fn new(base: &str) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(CALL_TIMEOUT)
            .build()
            .map_err(|e| e.without_url().to_string())?;
        Ok(Self {
            base: base.trim_end_matches('/').to_string(),
            client,
            tokens: AtomicU64::new(0),
        })
    }

    fn post(&self, token: &str, path: &str, body: &Value) -> Result<Value, AiError> {
        let request = self
            .client
            .post(format!("{}{path}", self.base))
            .bearer_auth(token)
            .json(body);
        runtime()?.block_on(async move {
            let unreachable = |_| {
                AiError::new(
                    Code::Unavailable,
                    AI,
                    "the AI gateway did not answer; retry shortly",
                )
            };
            let response = request.send().await.map_err(unreachable)?;
            let status = response.status().as_u16();
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            let value: Value = response.json().await.unwrap_or(Value::Null);
            if (200..300).contains(&status) {
                self.tokens
                    .fetch_add(usage_tokens(&value), Ordering::Relaxed);
                return Ok(value);
            }
            let mut e = gateway_error(status, &value);
            e.retry_after = retry_after;
            Err(e)
        })
    }
}

/// The failure of an AI gateway answer (UC-style ErrorResponse).
pub fn gateway_error(status: u16, body: &Value) -> AiError {
    let error_code = body["error_code"].as_str().unwrap_or_default();
    let code = Code::of_gateway(error_code, status);
    let message = body["message"]
        .as_str()
        .or_else(|| body["error"]["message"].as_str())
        .unwrap_or_default();
    // The gateway's text repeats its code; keep what follows it.
    let message = message
        .strip_prefix(&format!("{}: ", code.as_str()))
        .unwrap_or(message)
        .trim();
    let detail = match (code, message.is_empty()) {
        (Code::Unavailable, _) | (_, true) => match code {
            Code::ResourceExhausted => "rate limit reached".to_string(),
            Code::Unavailable => {
                "the AI gateway or the model provider did not answer; retry shortly".to_string()
            }
            _ => format!("the AI gateway answered {status}"),
        },
        _ => message.to_string(),
    };
    AiError::new(code, AI, detail)
}

/// Name the endpoint in a refusal about it.
pub fn about(mut e: AiError, kind: &str, name: &str) -> AiError {
    if matches!(
        e.code,
        Code::PermissionDenied | Code::NotFound | Code::Invalid | Code::FailedPrecondition
    ) {
        e.detail = format!("{kind} {}: {}", Value::from(name), e.detail);
    }
    e
}

impl AiTransport for HttpTransport {
    fn chat(&self, token: &str, endpoint: &str, body: &Value) -> Result<String, AiError> {
        let mut body = body.clone();
        body["model"] = Value::from(endpoint);
        let answer = self
            .post(token, CHAT, &body)
            .map_err(|e| about(e, "serving endpoint", endpoint))?;
        chat_text(&answer).ok_or_else(|| {
            AiError::invalid(
                AI,
                format!(
                    "serving endpoint {}: the answer has no message",
                    Value::from(endpoint)
                ),
            )
        })
    }

    fn embed(
        &self,
        token: &str,
        endpoint: &str,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, AiError> {
        let body = serde_json::json!({ "model": endpoint, "input": inputs });
        let answer = self
            .post(token, EMBEDDINGS, &body)
            .map_err(|e| about(e, "serving endpoint", endpoint))?;
        embeddings(&answer, inputs.len()).ok_or_else(|| {
            AiError::invalid(
                AI,
                format!(
                    "serving endpoint {}: the answer has no embeddings",
                    Value::from(endpoint)
                ),
            )
        })
    }

    fn vector_query(
        &self,
        token: &str,
        index: &str,
        body: &Value,
    ) -> Result<VectorAnswer, AiError> {
        let path = format!(
            "/api/1.0/ai/vector-search/indexes/{}/query",
            super::vector::path_name(index)
        );
        let answer = self
            .post(token, &path, body)
            .map_err(|e| about(e, "vector index", index))?;
        let columns = answer["columns"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let rows = answer["rows"]
            .as_array()
            .map(|r| r.iter().filter_map(|row| row.as_array().cloned()).collect())
            .unwrap_or_default();
        Ok(VectorAnswer { columns, rows })
    }

    fn tokens(&self) -> u64 {
        self.tokens.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_chat_and_embedding_answers() {
        let chat = json!({ "choices": [{ "message": { "content": "hi" } }] });
        assert_eq!(chat_text(&chat).as_deref(), Some("hi"));
        let parts =
            json!({ "choices": [{ "message": { "content": [{"text": "a"}, {"text": "b"}] } }] });
        assert_eq!(chat_text(&parts).as_deref(), Some("ab"));
        let emb = json!({ "data": [
            { "index": 1, "embedding": [0.0, 1.0] },
            { "index": 0, "embedding": [1.0, 0.0] }
        ] });
        assert_eq!(
            embeddings(&emb, 2),
            Some(vec![vec![1.0, 0.0], vec![0.0, 1.0]])
        );
        assert_eq!(embeddings(&emb, 3), None);
    }

    #[test]
    fn names_the_endpoint_in_refusals_and_hides_outages() {
        let body = json!({ "error_code": "PERMISSION_DENIED", "message": "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint." });
        let e =
            about(gateway_error(403, &body), "serving endpoint", "chat").in_function("ai_query");
        assert_eq!(
            e.to_string(),
            "PERMISSION_DENIED: ai_query: serving endpoint \"chat\": you do not have CAN_QUERY on this serving_endpoint."
        );
        let down = gateway_error(
            503,
            &json!({ "error_code": "TEMPORARILY_UNAVAILABLE", "message": "http://10.0.0.1 refused" }),
        );
        assert_eq!(down.code, Code::Unavailable);
        assert!(!down.detail.contains("10.0.0.1"));
        assert_eq!(
            gateway_error(429, &Value::Null).code,
            Code::ResourceExhausted
        );
    }

    #[test]
    fn counts_reported_tokens() {
        assert_eq!(
            usage_tokens(&json!({ "usage": { "total_tokens": 30 } })),
            30
        );
        let split = json!({ "usage": { "prompt_tokens": 11, "completion_tokens": 7 } });
        assert_eq!(usage_tokens(&split), 18);
        assert_eq!(usage_tokens(&json!({ "data": [] })), 0);
    }

    #[test]
    fn an_unreachable_gateway_is_temporarily_unavailable() {
        let t = HttpTransport::new("http://127.0.0.1:9").unwrap();
        let e = std::thread::spawn(move || t.chat("tok", "chat", &json!({})))
            .join()
            .unwrap()
            .unwrap_err();
        assert_eq!(e.code, Code::Unavailable);
        assert!(!e.to_string().contains("127.0.0.1"));
    }
}
