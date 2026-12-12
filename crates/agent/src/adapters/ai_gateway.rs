//! The AI gateway's OpenAI-compatible embeddings (`POST
//! /api/1.0/ai/v1/embeddings`), called with the job's data token so the
//! gateway checks CAN_QUERY on the endpoint as the run-as principal. Errors
//! name the HTTP status only: never a text, a vector or the token.

use crate::domain::vector::DataToken;
use crate::ports::{EmbedError, Embedder};
use serde_json::{Value, json};

pub struct AiGateway {
    http: reqwest::Client,
    base: String,
}

impl AiGateway {
    pub fn new(http: reqwest::Client, base: &str) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
        }
    }
}

fn failed(retryable: bool, message: impl Into<String>) -> EmbedError {
    EmbedError {
        retryable,
        message: message.into(),
    }
}

/// The vectors of an OpenAI embeddings response, ordered by `index`.
pub fn vectors_from(body: &Value, inputs: usize) -> Result<Vec<Vec<f64>>, EmbedError> {
    let bad = || failed(false, "the gateway answered an unexpected embeddings shape");
    let data = body.get("data").and_then(Value::as_array).ok_or_else(bad)?;
    let mut out: Vec<Option<Vec<f64>>> = vec![None; inputs];
    for (position, item) in data.iter().enumerate() {
        let index = item
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .unwrap_or(position);
        let vector = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or_else(bad)?
            .iter()
            .map(Value::as_f64)
            .collect::<Option<Vec<f64>>>()
            .ok_or_else(bad)?;
        *out.get_mut(index).ok_or_else(bad)? = Some(vector);
    }
    out.into_iter().collect::<Option<Vec<_>>>().ok_or_else(bad)
}

/// What a refused call means for the job: retry on rate limits and outages.
fn status_error(status: reqwest::StatusCode) -> EmbedError {
    let retryable = status.as_u16() == 429 || status.is_server_error();
    let why = match status.as_u16() {
        401 | 403 => "the run-as principal may not query the embedding endpoint",
        404 => "the embedding endpoint does not exist",
        429 => "the embedding endpoint is rate limited",
        _ => "the embeddings call failed",
    };
    failed(retryable, format!("{why} ({status})"))
}

#[async_trait::async_trait]
impl Embedder for AiGateway {
    async fn embed(
        &self,
        endpoint: &str,
        token: &DataToken,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, EmbedError> {
        let url = format!("{}/api/1.0/ai/v1/embeddings", self.base);
        let response = self
            .http
            .post(&url)
            .bearer_auth(token.expose())
            .json(&json!({ "model": endpoint, "input": inputs }))
            .send()
            .await
            .map_err(|_| failed(true, "the AI gateway is unreachable"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(status_error(status));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|_| failed(true, "the gateway's answer was cut short"))?;
        vectors_from(&body, inputs.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vectors_in_index_order() {
        let body = json!({"data": [
            {"index": 1, "embedding": [3.0, 4.0]},
            {"index": 0, "embedding": [1.0, 2.0]},
        ]});
        assert_eq!(
            vectors_from(&body, 2).unwrap(),
            vec![vec![1.0, 2.0], vec![3.0, 4.0]]
        );
        assert!(vectors_from(&body, 3).is_err(), "one vector per input");
        assert!(vectors_from(&json!({"data": [{"index": 5, "embedding": []}]}), 1).is_err());
        assert!(vectors_from(&json!({"error": "x"}), 1).is_err());
    }

    #[test]
    fn statuses_say_whether_to_retry() {
        assert!(status_error(reqwest::StatusCode::TOO_MANY_REQUESTS).retryable);
        assert!(status_error(reqwest::StatusCode::BAD_GATEWAY).retryable);
        let denied = status_error(reqwest::StatusCode::FORBIDDEN);
        assert!(!denied.retryable);
        assert!(denied.message.contains("may not query"));
    }

    #[test]
    fn tokens_never_print() {
        assert!(!format!("{:?}", DataToken::new("tok-secret")).contains("secret"));
    }
}
