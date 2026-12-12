//! CORS for browsers that call the gateway directly (data_paths.dashboard_query).
//!
//! Only origins on an explicit allowlist (`LAKE_GATEWAY_ALLOWED_ORIGINS`) get
//! CORS headers; an empty list sends none. An entry is an exact origin or a
//! workspace-host pattern `scheme://*.<domain>[:port]`
//! (architecture.yaml#web_app.hosts), where `*` stands for exactly one DNS
//! label; the answer always names the caller's own origin. The gateway takes
//! bearer data tokens, never cookies, so it never answers in credentials mode
//! and never sends a wildcard. A preflight may ask for POST, GET (getStatement), PUT
//! (putSecret) or DELETE (deleteSecret) with Authorization and
//! Content-Type, nothing else.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use std::sync::Arc;

pub const ALLOWED_METHODS: &[&str] = &["POST", "GET", "PUT", "DELETE"];
pub const ALLOWED_HEADERS: &[&str] = &["authorization", "content-type"];
/// How long a browser may cache a preflight answer, in seconds.
pub const MAX_AGE_SECS: &str = "600";
const PREFLIGHT_VARY: &str =
    "Origin, Access-Control-Request-Method, Access-Control-Request-Headers";

/// Why an allowlist entry was refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("LAKE_GATEWAY_ALLOWED_ORIGINS: {0}")]
pub struct OriginError(String);

/// The origins allowed to call the gateway from a browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CorsPolicy {
    origins: Vec<String>,
    patterns: Vec<HostPattern>,
}

/// `scheme://*.<rest>`: any origin with that scheme whose host is one DNS
/// label followed by `.<rest>` (the port, when given, is part of `rest`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct HostPattern {
    /// `http://` or `https://`.
    scheme: String,
    /// `.<domain>[:port]`, lowercase.
    suffix: String,
}

impl HostPattern {
    fn matches(&self, origin: &str) -> bool {
        origin
            .strip_prefix(self.scheme.as_str())
            .and_then(|o| o.strip_suffix(self.suffix.as_str()))
            .is_some_and(is_dns_label)
    }
}

/// One DNS label: 1 to 63 lowercase letters, digits or hyphens, no hyphen
/// first or last.
fn is_dns_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

/// What to do with one request.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Not a CORS request, or CORS is off: pass through untouched.
    PassThrough,
    /// A preflight from an allowed origin asking for what we allow.
    PreflightAllowed(String),
    /// A preflight we refuse: answered here with no CORS headers.
    PreflightDenied,
    /// A cross-origin request: pass through, then add CORS headers for `Some(origin)`.
    Simple(Option<String>),
}

impl CorsPolicy {
    /// Parses a comma-separated list of `scheme://host[:port]` origins and
    /// `scheme://*.<domain>[:port]` workspace-host patterns.
    pub fn parse(raw: &str) -> Result<Self, OriginError> {
        let mut policy = Self::default();
        for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let origin = normalize(entry)?;
            match pattern_of(&origin) {
                Some(p) => policy.patterns.push(p),
                None => policy.origins.push(origin),
            }
        }
        Ok(policy)
    }

    pub fn is_enabled(&self) -> bool {
        !self.origins.is_empty() || !self.patterns.is_empty()
    }

    pub fn allows(&self, origin: &str) -> bool {
        let origin = origin.to_ascii_lowercase();
        self.origins.contains(&origin) || self.patterns.iter().any(|p| p.matches(&origin))
    }

    pub fn decide(&self, method: &Method, headers: &HeaderMap) -> Decision {
        if !self.is_enabled() {
            return Decision::PassThrough;
        }
        let Some(origin) = text(headers, header::ORIGIN) else {
            return Decision::PassThrough;
        };
        let allowed = self.allows(origin).then(|| origin.to_string());
        let requested = text(headers, header::ACCESS_CONTROL_REQUEST_METHOD);
        let Some(requested) = requested.filter(|_| *method == Method::OPTIONS) else {
            return Decision::Simple(allowed);
        };
        let asked = text(headers, header::ACCESS_CONTROL_REQUEST_HEADERS).unwrap_or_default();
        match allowed {
            Some(o) if ALLOWED_METHODS.contains(&requested) && headers_allowed(asked) => {
                Decision::PreflightAllowed(o)
            }
            _ => Decision::PreflightDenied,
        }
    }
}

/// `https://App.Example.com/` -> `https://app.example.com`; no `null`, no
/// path, and a wildcard only as the whole first label (`*.example.com`).
fn normalize(entry: &str) -> Result<String, OriginError> {
    let origin = entry.trim_end_matches('/').to_ascii_lowercase();
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    let host_ok = |host: &str| !host.is_empty() && !host.contains(['/', '*', '?', '#', '@', ' ']);
    match rest {
        Some(host) if host_ok(host) => Ok(origin),
        Some(host)
            if host
                .strip_prefix("*.")
                .is_some_and(|d| host_ok(d) && !d.starts_with('.')) =>
        {
            Ok(origin)
        }
        _ => Err(OriginError(format!(
            "{entry:?} is not an origin (scheme://host[:port], or scheme://*.domain[:port]; no path)"
        ))),
    }
}

/// The pattern of a normalized `scheme://*.<domain>[:port]` entry.
fn pattern_of(origin: &str) -> Option<HostPattern> {
    let (scheme, host) = origin.split_once("://")?;
    let suffix = host.strip_prefix('*')?;
    Some(HostPattern {
        scheme: format!("{scheme}://"),
        suffix: suffix.to_string(),
    })
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn headers_allowed(asked: &str) -> bool {
    asked
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .all(|h| ALLOWED_HEADERS.contains(&h.as_str()))
}

fn value(s: &str) -> HeaderValue {
    HeaderValue::from_str(s).unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn preflight(origin: Option<&str>) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = match origin {
        Some(_) => StatusCode::NO_CONTENT,
        None => StatusCode::FORBIDDEN,
    };
    let h = response.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static(PREFLIGHT_VARY));
    let Some(origin) = origin else {
        return response;
    };
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value(origin));
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("POST, GET, PUT, DELETE"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization, Content-Type"),
    );
    h.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static(MAX_AGE_SECS),
    );
    response
}

/// axum middleware: answers preflights, decorates cross-origin responses.
pub async fn apply(State(policy): State<Arc<CorsPolicy>>, req: Request, next: Next) -> Response {
    match policy.decide(req.method(), req.headers()) {
        Decision::PassThrough => next.run(req).await,
        Decision::PreflightAllowed(origin) => preflight(Some(&origin)),
        Decision::PreflightDenied => preflight(None),
        Decision::Simple(origin) => {
            let mut response = next.run(req).await;
            let h = response.headers_mut();
            h.append(header::VARY, HeaderValue::from_static("Origin"));
            if let Some(origin) = origin {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value(&origin));
            }
            response
        }
    }
}

#[cfg(test)]
#[path = "cors_tests.rs"]
mod tests;
