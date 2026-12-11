//! Authentication at the edge (ADR-016 default: static development tokens).
//!
//! `Authorization: Bearer dev:<name>`    an external caller (identity.rules)
//! `Authorization: Bearer devjob:<name>` a platform job worker acting for <name> (internal)
//!
//! The tenant is resolved here, once, from the token - never from forwarded
//! headers (P-TENANT-01).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::Response;

use super::AppState;
use super::error::unauthenticated;
use crate::domain::{Name, Principal, Tenant};

/// Parse a bearer token into a principal (dev tokens only).
pub fn principal_from_token(header: Option<&str>) -> Result<Principal, &'static str> {
    let token = header
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .ok_or("missing bearer token")?
        .trim();
    let (external, name) = if let Some(n) = token.strip_prefix("dev:") {
        (true, n)
    } else if let Some(n) = token.strip_prefix("devjob:") {
        (false, n)
    } else {
        return Err("unrecognised token");
    };
    let name = Name::parse(name).map_err(|_| "invalid principal name in token")?;
    Ok(Principal::new(name.as_str(), Tenant::dev(), external))
}

fn extract(parts: &Parts, state: &AppState) -> Result<Principal, &'static str> {
    if !state.dev_auth {
        return Err("no authentication method is configured");
    }
    let header = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    principal_from_token(header)
}

/// The caller on the UC and lake surfaces.
pub struct Caller(pub Principal);

impl FromRequestParts<AppState> for Caller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        extract(parts, state)
            .map(Caller)
            .map_err(|m| unauthenticated(false, m))
    }
}

/// The caller on the Iceberg REST surface (Iceberg error model on rejection).
pub struct IcebergCaller(pub Principal);

impl FromRequestParts<AppState> for IcebergCaller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        extract(parts, state)
            .map(IcebergCaller)
            .map_err(|m| unauthenticated(true, m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_tokens() {
        let p = principal_from_token(Some("Bearer dev:alice")).unwrap();
        assert!(p.external);
        assert_eq!(p.name, "alice");
        let p = principal_from_token(Some("Bearer devjob:alice")).unwrap();
        assert!(!p.external);
        assert!(principal_from_token(Some("Bearer alice")).is_err());
        assert!(principal_from_token(None).is_err());
        assert!(principal_from_token(Some("Bearer dev:")).is_err());
    }
}
