//! Token counts of a call (M1), from an OpenAI-compatible answer or from
//! the `data:` lines of its SSE stream (the last `usage` object wins).

use serde_json::Value;

/// Input and output tokens of one call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenCounts {
    pub input: i64,
    pub output: i64,
}

impl TokenCounts {
    pub fn total(self) -> u64 {
        u64::try_from(self.input.max(0) + self.output.max(0)).unwrap_or(0)
    }
}

/// The `usage` object of an answer, if any.
pub fn from_json(body: &Value) -> Option<TokenCounts> {
    let usage = body.get("usage")?;
    let input = usage
        .get("prompt_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let output = usage
        .get("completion_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    Some(TokenCounts { input, output })
}

/// Scans SSE bytes line by line for usage.
#[derive(Default)]
pub struct SseUsage {
    line: Vec<u8>,
    counts: Option<TokenCounts>,
}

impl SseUsage {
    pub fn feed(&mut self, chunk: &[u8]) {
        for b in chunk {
            if *b == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.line_done(&line);
            } else {
                self.line.push(*b);
            }
        }
    }

    fn line_done(&mut self, line: &[u8]) {
        let Ok(text) = std::str::from_utf8(line) else {
            return;
        };
        let Some(data) = text.trim().strip_prefix("data:") else {
            return;
        };
        if let Ok(v) = serde_json::from_str::<Value>(data.trim())
            && let Some(c) = from_json(&v)
        {
            self.counts = Some(c);
        }
    }

    /// The counts seen (zero when the stream carried none).
    pub fn finish(mut self) -> TokenCounts {
        let line = std::mem::take(&mut self.line);
        self.line_done(&line);
        self.counts.unwrap_or_default()
    }
}

/// The HTTP status the gateway answered a logged call with, from its usage
/// status (`ok`, `provider_<code>`, `guardrail_blocked`, `stream_failed`).
pub fn status_code(status: &str) -> u16 {
    match status {
        "ok" => 200,
        "guardrail_blocked" => 403,
        "rate_limited" => 429,
        "stream_failed" => 502,
        "provider_unavailable" => 503,
        other => other
            .strip_prefix("provider_")
            .and_then(|c| c.parse().ok())
            .unwrap_or(500),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_usage_from_an_answer() {
        let body = json!({"usage": {"prompt_tokens": 7, "completion_tokens": 3}});
        assert_eq!(
            from_json(&body),
            Some(TokenCounts {
                input: 7,
                output: 3
            })
        );
        assert_eq!(from_json(&json!({})), None);
        assert_eq!(
            from_json(&json!({"usage": {"prompt_tokens": 4}}))
                .unwrap()
                .total(),
            4
        );
    }

    #[test]
    fn reads_usage_from_split_sse_lines() {
        let mut s = SseUsage::default();
        s.feed(b"data: {\"choices\":[]}\n\ndata: {\"usage\":{\"prompt_");
        s.feed(b"tokens\":5,\"completion_tokens\":9}}\n\ndata: [DONE]\n\n");
        assert_eq!(
            s.finish(),
            TokenCounts {
                input: 5,
                output: 9
            }
        );
        assert_eq!(SseUsage::default().finish(), TokenCounts::default());
    }

    #[test]
    fn logged_statuses_map_to_http_codes() {
        assert_eq!(status_code("ok"), 200);
        assert_eq!(status_code("provider_404"), 404);
        assert_eq!(status_code("guardrail_blocked"), 403);
        assert_eq!(status_code("stream_failed"), 502);
        assert_eq!(status_code("odd"), 500);
    }
}
