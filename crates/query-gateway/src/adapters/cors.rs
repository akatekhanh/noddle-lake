//! CORS for browsers that call the gateway directly (data_paths.dashboard_query).
//!
//! Only origins on an explicit allowlist (`LAKE_GATEWAY_ALLOWED_ORIGINS`) get
//! CORS headers; an empty list sends none. The gateway takes bearer data
//! tokens, never cookies, so it never answers in credentials mode and never
//! uses a wildcard. A preflight may ask for POST with Authorization and
//! Content-Type, nothing else.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use std::sync::Arc;

pub const ALLOWED_METHOD: &str = "POST";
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
    /// Parses a comma-separated list of `scheme://host[:port]` origins.
    pub fn parse(raw: &str) -> Result<Self, OriginError> {
        let mut origins = Vec::new();
        for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            origins.push(normalize(entry)?);
        }
        Ok(Self { origins })
    }

    pub fn is_enabled(&self) -> bool {
        !self.origins.is_empty()
    }

    pub fn allows(&self, origin: &str) -> bool {
        let origin = origin.to_ascii_lowercase();
        self.origins.contains(&origin)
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
            Some(o) if requested == ALLOWED_METHOD && headers_allowed(asked) => {
                Decision::PreflightAllowed(o)
            }
            _ => Decision::PreflightDenied,
        }
    }
}

/// `https://App.Example.com/` -> `https://app.example.com`; no wildcard,
/// no `null`, no path.
fn normalize(entry: &str) -> Result<String, OriginError> {
    let origin = entry.trim_end_matches('/').to_ascii_lowercase();
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    match rest {
        Some(host) if !host.is_empty() && !host.contains(['/', '*', '?', '#', '@', ' ']) => {
            Ok(origin)
        }
        _ => Err(OriginError(format!(
            "{entry:?} is not an origin (scheme://host[:port], no wildcard or path)"
        ))),
    }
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
        HeaderValue::from_static(ALLOWED_METHOD),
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
