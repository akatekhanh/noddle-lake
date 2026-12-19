//! One model call of a Q&A space, already admitted (CAN_QUERY and rate
//! limits checked as the asker): the prompt goes through the invoke
//! service (guardrails, fallback, usage, payload log, inference tables
//! and traces as for any call), non-streaming, and the answer is read back
//! into SQL, chart and explanation.

use serde_json::{Value, json};

use crate::application::invoke::{Admission, InvokeService, Invoked};
use crate::domain::AiError;
use crate::domain::assistant::answer::{Deltas, Piece};
use crate::domain::assistant::refs::{qualify, table_refs};
use crate::domain::qa::prompt::{Reading, read};

/// Most tokens of an answer.
const MAX_TOKENS: u32 = 1_500;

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

/// The chat body for `messages`.
pub fn body(endpoint: &str, messages: Vec<Value>) -> Value {
    json!({
        "model": endpoint,
        "messages": messages,
        "stream": false,
        "temperature": 0.1,
        "max_tokens": MAX_TOKENS,
    })
}

/// The text of an answer that came back as an SSE stream anyway.
async fn streamed(mut chunks: crate::ports::ByteStream) -> Result<String, AiError> {
    let mut deltas = Deltas::default();
    let mut text = String::new();
    let mut take = |pieces: Vec<Piece>| -> Result<(), AiError> {
        for p in pieces {
            match p {
                Piece::Text(t) => text.push_str(&t),
                Piece::Failed => {
                    return Err(AiError::Unavailable("the provider's stream failed".into()));
                }
            }
        }
        Ok(())
    };
    while let Some(item) = chunks.recv().await {
        let bytes = item.map_err(|_| AiError::Unavailable("the provider's stream broke".into()))?;
        take(deltas.feed(&bytes))?;
    }
    take(deltas.finish().into_iter().collect())?;
    Ok(text)
}

/// Call the endpoint with `body` and read the answer.
pub async fn generate(
    invoke: &InvokeService,
    admission: Admission,
    body: Value,
) -> Result<Reading, AiError> {
    let text = match invoke.invoke_admitted(admission, body).await? {
        Invoked::Json { status, body, .. } if (200..300).contains(&status) => {
            body["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        }
        Invoked::Stream { status, chunks, .. } if (200..300).contains(&status) => {
            streamed(chunks).await?
        }
        Invoked::Json { status, .. } | Invoked::Stream { status, .. } => {
            return Err(provider_error(status));
        }
    };
    Ok(read(&text))
}

/// The names among `known` that `sql` reads (as `known` spells them).
pub fn tables_used(sql: &str, known: &[String]) -> Vec<String> {
    let mut used: Vec<String> = Vec::new();
    for parts in table_refs(sql) {
        let Some(name) = qualify(&parts, None) else {
            continue;
        };
        if let Some(k) = known.iter().find(|k| k.eq_ignore_ascii_case(&name))
            && !used.contains(k)
        {
            used.push(k.clone());
        }
    }
    used
}
