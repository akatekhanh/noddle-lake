//! Sign-in routes (ADR-016, phase 12): exchangeToken (RFC 8693, as Unity
//! Catalog's /auth/tokens) and listSignInAccounts. Neither takes a bearer
//! token: the identity-provider or platform token in the form is the
//! credential. Their bodies are never audited (they carry tokens).

use axum::extract::State;
use axum::routing::on;
use axum::{Form, Json};
use serde::Deserialize;
use serde_json::{Value, json};

use super::error::UcError;
use super::{AppState, Route, route};
use lake_auth::application::{ExchangeRequest, SubjectToken};
use lake_auth::domain::platform::TokenAudience;
use lake_kernel::application::AppError;

const GRANT: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ID_TOKEN: &str = "urn:ietf:params:oauth:token-type:id_token";
const ACCESS_TOKEN: &str = "urn:ietf:params:oauth:token-type:access_token";

/// operationId -> first openapi tag.
pub const SERVICES_SIGNIN: &[(&str, &str)] = &[
    ("exchangeToken", "identity"),
    ("listSignInAccounts", "identity"),
];

pub const ROUTES_SIGNIN: &[Route] = &[
    route(
        "exchangeToken",
        "post",
        "/1.0/unity-control/auth/tokens",
        |f| on(f, exchange_token),
    ),
    route(
        "listSignInAccounts",
        "post",
        "/1.0/unity-control/auth/accounts",
        |f| on(f, list_accounts),
    ),
];

#[derive(Deserialize)]
pub struct ExchangeForm {
    grant_type: String,
    subject_token: String,
    subject_token_type: String,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    audience: Option<String>,
}

fn invalid(m: &str) -> UcError {
    UcError(AppError::invalid(format!("INVALID_PARAMETER_VALUE: {m}")))
}

fn non_empty(v: Option<&String>) -> Option<&str> {
    v.map(String::as_str).filter(|s| !s.is_empty())
}

/// exchangeToken: a platform token for an identity-provider or platform token.
pub async fn exchange_token(
    State(s): State<AppState>,
    Form(f): Form<ExchangeForm>,
) -> Result<Json<Value>, UcError> {
    if f.grant_type != GRANT {
        return Err(invalid("grant_type must be token-exchange"));
    }
    let subject = match f.subject_token_type.as_str() {
        ID_TOKEN => SubjectToken::IdToken(&f.subject_token),
        ACCESS_TOKEN => SubjectToken::PlatformToken(&f.subject_token),
        _ => {
            return Err(invalid(
                "subject_token_type must be id_token or access_token",
            ));
        }
    };
    let audience = TokenAudience::parse(non_empty(f.audience.as_ref()))
        .ok_or_else(|| invalid("audience must be noddle-lake or noddle-lake-platform"))?;
    let req = ExchangeRequest {
        subject,
        account: non_empty(f.account.as_ref()),
        workspace: non_empty(f.workspace.as_ref()),
        audience,
    };
    let t = s.services.sign_in.exchange(req).await?;
    Ok(Json(json!({
        "access_token": t.access_token,
        "issued_token_type": ACCESS_TOKEN,
        "token_type": "Bearer",
        "expires_in": t.expires_in,
    })))
}

#[derive(Deserialize)]
pub struct AccountsForm {
    id_token: String,
}

/// listSignInAccounts: the account picker after a sign-in on the bare domain.
pub async fn list_accounts(
    State(s): State<AppState>,
    Form(f): Form<AccountsForm>,
) -> Result<Json<Value>, UcError> {
    let accounts = s.services.sign_in.accounts(&f.id_token).await?;
    let items: Vec<Value> = accounts
        .iter()
        .map(|a| json!({ "name": a.name, "deployment_mode": a.deployment_mode }))
        .collect();
    Ok(Json(json!({ "accounts": items })))
}
