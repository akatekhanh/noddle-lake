//! AI functions in sql jobs (phase 14, P14c; agent.proto AiAccess and
//! AiUsage): what the worker needs to call this data plane's AI gateway as
//! the job's run-as principal, what it reports back, and the one network
//! address that opens for it. Counts only travel back (M1); prompts,
//! answers and row values stay in the worker (M2).

use serde_json::Value;

/// agent.proto AiAccess. The data token is secret: Debug never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct AiAccess {
    data_token: String,
    /// The workspace's AI function defaults as JSON (endpoint names, M1).
    pub defaults_json: String,
}

impl AiAccess {
    pub fn new(data_token: impl Into<String>, defaults_json: impl Into<String>) -> Self {
        Self {
            data_token: data_token.into(),
            defaults_json: defaults_json.into(),
        }
    }

    pub fn expose_token(&self) -> &str {
        &self.data_token
    }
}

impl std::fmt::Debug for AiAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiAccess")
            .field("defaults_json", &self.defaults_json)
            .finish_non_exhaustive()
    }
}

/// agent.proto AiUsage: one attempt's AI counts so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiUsage {
    pub rows: u64,
    pub failed_rows: u64,
    pub calls: u64,
    pub tokens: u64,
}

/// lake-worker's progress line (stderr) and its final line (stdout).
pub const PROGRESS_EVENT: &str = "ai_progress";
pub const USAGE_EVENT: &str = "ai_usage";

impl AiUsage {
    /// The counts of a worker line whose `event` is `ai_progress` or
    /// `ai_usage`; None for any other line. Only the four counts are read.
    pub fn from_line(line: &Value) -> Option<Self> {
        let event = line["event"].as_str()?;
        if event != PROGRESS_EVENT && event != USAGE_EVENT {
            return None;
        }
        let n = |k: &str| line[k].as_u64().unwrap_or(0);
        Some(Self {
            rows: n("rows"),
            failed_rows: n("failed_rows"),
            calls: n("calls"),
            tokens: n("tokens"),
        })
    }

    /// The `ai` object of a sql job's CompleteJob summary.
    pub fn to_json(self) -> Value {
        serde_json::json!({
            "rows": self.rows,
            "failed_rows": self.failed_rows,
            "calls": self.calls,
            "tokens": self.tokens,
        })
    }
}

/// `host:port` of the AI gateway's base URL: the one address a job
/// worker's sandbox opens for AI functions (ADR-020 egress, as
/// federation's `Egress`). None for a URL without a host.
pub fn egress(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    if authority.is_empty() {
        return None;
    }
    let has_port = match authority.rfind(']') {
        Some(end) => authority[end..].contains(':'),
        None => authority.contains(':'),
    };
    if has_port {
        return Some(authority.to_string());
    }
    let port = if scheme.eq_ignore_ascii_case("https") {
        443
    } else {
        80
    };
    Some(format!("{authority}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_counts_only_from_ai_lines() {
        let line = json!({ "event": "ai_progress", "rows": 4, "failed_rows": 1, "calls": 2, "tokens": 30, "prompt": "x" });
        assert_eq!(
            AiUsage::from_line(&line),
            Some(AiUsage {
                rows: 4,
                failed_rows: 1,
                calls: 2,
                tokens: 30
            })
        );
        let done = json!({ "event": "ai_usage", "rows": 4 });
        assert_eq!(AiUsage::from_line(&done).map(|u| u.rows), Some(4));
        assert_eq!(AiUsage::from_line(&json!({ "event": "done" })), None);
        assert!(!AiUsage::default().to_json().to_string().contains("prompt"));
    }

    #[test]
    fn the_gateway_url_gives_one_address() {
        assert_eq!(
            egress("http://127.0.0.1:8487").as_deref(),
            Some("127.0.0.1:8487")
        );
        assert_eq!(
            egress("https://ai.plane.internal/base").as_deref(),
            Some("ai.plane.internal:443")
        );
        assert_eq!(egress("http://[::1]").as_deref(), Some("[::1]:80"));
        assert_eq!(egress("not a url"), None);
    }

    #[test]
    fn the_token_never_prints() {
        let a = AiAccess::new("tok-secret", "{}");
        assert!(!format!("{a:?}").contains("secret"));
        assert_eq!(a.expose_token(), "tok-secret");
    }
}
