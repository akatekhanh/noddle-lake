//! An agent run's answer (phase 17): an OpenAI-compatible chat.completion
//! with the run's steps, and, when streamed, the SSE events - `step` per
//! step as it ends, one `completion`, then `data: [DONE]`; a failure is an
//! `error` event. Pure.

use serde_json::{Value, json};

use super::Step;
use crate::domain::usage::TokenCounts;

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    /// The model answered without asking for a tool.
    Stop,
    /// The step limit was reached.
    MaxSteps,
}

impl Finish {
    pub fn as_str(self) -> &'static str {
        match self {
            Finish::Stop => "stop",
            Finish::MaxSteps => "max_steps",
        }
    }
}

/// The chat.completion of a run.
pub fn completion(
    (id, created_secs): (&str, i64),
    endpoint: &str,
    (answer, finish): (&str, Finish),
    usage: TokenCounts,
    steps: &[Step],
) -> Value {
    json!({
        "id": id,
        "object": "chat.completion",
        "created": created_secs,
        "model": endpoint,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": answer},
            "finish_reason": finish.as_str(),
        }],
        "usage": {
            "prompt_tokens": usage.input,
            "completion_tokens": usage.output,
            "total_tokens": usage.input + usage.output,
        },
        "steps": steps,
    })
}

/// One SSE event (`event:` and one `data:` line).
pub fn event(name: &str, data: &Value) -> Vec<u8> {
    format!("event: {name}\ndata: {data}\n\n").into_bytes()
}

/// The stream's last line.
pub fn done() -> Vec<u8> {
    b"data: [DONE]\n\n".to_vec()
}

/// An `error` event (UC-style code and message).
pub fn error_event(code: &str, message: &str) -> Vec<u8> {
    event("error", &json!({"error_code": code, "message": message}))
}

/// The context the agent's tools retrieved, from an answer's steps: each
/// successful tool step's output, in order (judges read it).
pub fn retrieved_context(answer: &Value) -> String {
    answer
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .filter(|s| s["type"] == "tool" && s["status"] == "ok")
                .filter_map(|s| s["output"].as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_a_chat_completion_with_steps() {
        let steps = vec![
            Step {
                index: 1,
                kind: "model",
                name: "chat".into(),
                status: "ok",
                tool_calls: 1,
                ..Default::default()
            },
            Step {
                index: 2,
                kind: "tool",
                name: "revenue".into(),
                status: "ok",
                output: Some("[42]".into()),
                ..Default::default()
            },
        ];
        let usage = TokenCounts {
            input: 3,
            output: 4,
        };
        let c = completion(
            ("run-1", 7),
            "agent",
            ("42", Finish::MaxSteps),
            usage,
            &steps,
        );
        assert_eq!(c["choices"][0]["finish_reason"], "max_steps");
        assert_eq!(c["usage"]["total_tokens"], 7);
        assert_eq!(c["steps"][1]["type"], "tool");
        assert_eq!(retrieved_context(&c), "[42]");
        let e = String::from_utf8(event("step", &json!({"index": 1}))).unwrap();
        assert_eq!(e, "event: step\ndata: {\"index\":1}\n\n");
        assert!(
            String::from_utf8(error_event("X", "y"))
                .unwrap()
                .starts_with("event: error\n")
        );
    }
}
