//! Authentication at the edge. Tokens identify a principal and its calling
//! workspace; they never carry authorization (P-AUTHZ-03).
//!
//! ADR-016 default, static development tokens (loopback listener only):
//!   `dev:<name>`                    an external engine, default workspace
//!   `dev:<name>@<workspace-name>`   an external engine in that workspace
//!   `devjob:<name>[@<workspace>]`   a platform worker acting for <name> (internal)
//! Signed tokens:
//!   `<data token>`                  resolvePolicies only (DataCaller): the
//!                                   query gateway forwarding a browser's token
//!   `job:<token>`                   a worker running a claimed job, acting for
//!                                   its run-as principal in the job's workspace
//!                                   (internal; HMAC, see adapters::tokens)
//!
//! The tenant is resolved here, once, from the token - never from forwarded
//! headers (P-TENANT-01). A token without a workspace acts in the account's
//! default workspace, which every principal is a member of.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::Response;

use super::AppState;
use super::error::{internal_response, unauthenticated};
use crate::application::AppError;
use crate::domain::{Name, Principal, PrincipalName, Tenant};

/// A bearer token, parsed but not yet resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Dev {
        name: String,
        workspace: Option<String>,
        external: bool,
    },
    Job(String),
}

/// Parse an Authorization header value.
pub fn parse_token(header: Option<&str>) -> Result<Token, &'static str> {
    let token = header
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .ok_or("missing bearer token")?
        .trim();
    if let Some(signed) = token.strip_prefix("job:") {
        return Ok(Token::Job(signed.to_string()));
    }
    let (external, rest) = if let Some(r) = token.strip_prefix("dev:") {
        (true, r)
    } else if let Some(r) = token.strip_prefix("devjob:") {
        (false, r)
    } else {
        return Err("unrecognised token");
    };
    let (name, workspace) = match rest.split_once('@') {
        Some((n, w)) => (n, Some(w)),
        None => (rest, None),
    };
    let name = PrincipalName::parse(name).map_err(|_| "invalid principal name in token")?;
    let workspace = workspace
        .map(|w| Name::parse(w).map(|w| w.to_string()))
        .transpose()
        .map_err(|_| "invalid workspace name in token")?;
    Ok(Token::Dev {
        name: name.to_string(),
        workspace,
        external,
    })
}

/// Resolve a token to a principal and its tenant.
async fn resolve(state: &AppState, token: Token) -> Result<Principal, AppError> {
    let account = Tenant::dev().account_id;
    match token {
        Token::Job(signed) => {
            let now = chrono::Utc::now();
            let c = state.tokens.verify_job(&signed, now)?;
            let tenant = Tenant {
                account_id: c.acc,
                workspace_id: c.ws,
            };
            Ok(Principal::new(c.sub, tenant, false))
        }
        Token::Dev { .. } if !state.dev_auth => Err(AppError::Unauthenticated(
            "development tokens are disabled".into(),
        )),
        Token::Dev {
            name,
            workspace,
            external,
        } => {
            let workspace_id = match workspace {
                None => Tenant::dev().workspace_id,
                Some(w) => state
                    .services
                    .workspaces
                    .id_by_name(account, &w)
                    .await?
                    .ok_or_else(|| {
                        AppError::Unauthenticated(format!("unknown workspace {w:?} in token"))
                    })?,
            };
            let tenant = Tenant {
                account_id: account,
                workspace_id,
            };
            Ok(Principal::new(name, tenant, external))
        }
    }
}

async fn extract(parts: &Parts, state: &AppState, iceberg: bool) -> Result<Principal, Response> {
    let header = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let token = parse_token(header).map_err(|m| unauthenticated(iceberg, m))?;
    resolve(state, token).await.map_err(|e| match e {
        AppError::Unauthenticated(m) => unauthenticated(iceberg, &m),
        other => internal_response(iceberg, other),
    })
}

/// The caller on the UC, lake and SCIM surfaces.
pub struct Caller(pub Principal);

impl FromRequestParts<AppState> for Caller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        extract(parts, state, false).await.map(Caller)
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
        extract(parts, state, true).await.map(IcebergCaller)
    }
}

/// The caller of resolvePolicies: the query gateway, presenting the data
/// token a browser got from createDataToken. Accepted on that operation only;
/// every other route takes a platform token (`Caller`), which a data token
/// never parses as.
pub struct DataCaller {
    pub tenant: Tenant,
    /// The token's subject, a principal id; its name comes from the directory.
    pub principal_id: uuid::Uuid,
}

impl FromRequestParts<AppState> for DataCaller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .map(str::trim)
            .ok_or_else(|| unauthenticated(false, "a data token is required"))?;
        let claims = state
            .tokens
            .verify_data(token, chrono::Utc::now())
            .map_err(|e| match e {
                AppError::Unauthenticated(m) => unauthenticated(false, &m),
                other => internal_response(false, other),
            })?;
        // One account until ADR-016 (as for development tokens above).
        let tenant = Tenant {
            account_id: Tenant::dev().account_id,
            workspace_id: claims.ws,
        };
        Ok(DataCaller {
            tenant,
            principal_id: claims.sub,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_tokens() {
        let dev = |name: &str, workspace: Option<&str>, external| Token::Dev {
            name: name.into(),
            workspace: workspace.map(String::from),
            external,
        };
        assert_eq!(
            parse_token(Some("Bearer dev:alice")),
            Ok(dev("alice", None, true))
        );
        assert_eq!(
            parse_token(Some("Bearer devjob:alice@sales")),
            Ok(dev("alice", Some("sales"), false))
        );
        assert_eq!(
            parse_token(Some("Bearer job:abc.def")),
            Ok(Token::Job("abc.def".into()))
        );
        assert!(parse_token(Some("Bearer alice")).is_err());
        assert!(parse_token(None).is_err());
        assert!(parse_token(Some("Bearer dev:")).is_err());
        assert!(parse_token(Some("Bearer dev:alice@")).is_err());
        assert!(parse_token(Some("Bearer dev:*")).is_err());
        assert!(parse_token(Some("Bearer dev:a#member")).is_err());
    }
}
