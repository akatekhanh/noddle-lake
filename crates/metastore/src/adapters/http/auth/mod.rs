//! Authentication at the edge. Tokens identify a principal, its account and
//! its calling workspace; they never carry authorization (P-AUTHZ-03).
//!
//! ADR-016 default, static development tokens (loopback listener only):
//!   `dev:<name>`                       an external engine, bootstrap account,
//!                                      its default workspace
//!   `dev:<name>@<workspace>`           the same, in that workspace
//!   `dev:<name>@<account>/<workspace>` in that account and workspace (phase
//!                                      5); `@<account>/` is the account's
//!                                      default workspace
//!   `devjob:...`                       the same shapes, a platform worker
//!                                      acting for <name> (internal)
//!   `devplatform:<name>`               a platform admin: the /1.0/platform
//!                                      operations only (PlatformCaller)
//!   `devsupport:<name>@<grant>[/<ws>]` a staff member under an approved
//!                                      support access grant: the account's
//!                                      read-only operations as
//!                                      `support:<name>` (support_reads)
//! Signed tokens:
//!   `<platform token>`                 ADR-016: an ES256 JWT from
//!                                      exchangeToken; audience noddle-lake
//!                                      here (its principal, account and
//!                                      workspace), noddle-lake-platform on
//!                                      the /1.0/platform operations only
//!   `<data token>`                     resolvePolicies only (DataCaller)
//!   `job:<token>`                      a worker running a claimed job, for
//!                                      its run-as principal in the job's
//!                                      account and workspace (internal)
//!   `oauth:<token>`                    a service principal's access token
//!                                      (issueOAuthToken), its workspace
//!   `pat:<account>.<id>.<random>`      a personal access token (createToken),
//!                                      its owner in its workspace
//!   `deployment:<token>`               a byoc deployment pulling its record
//!                                      (DeploymentCaller; the token is
//!                                      checked against its account's hash)
//!
//! The tenant is resolved here, once, from the token - never from forwarded
//! headers (P-TENANT-01). An account this process does not serve, a
//! workspace of another account and any other token kind are
//! UNAUTHENTICATED; a suspended account is PERMISSION_DENIED (AC-TEN-03),
//! audited like any call - except, for one suspended by billing or at trial
//! end, its ACCOUNT_ADMINs' x-while-suspended operations
//! (application::platform::billing::suspension).
//!
//! The principal name `system` is reserved (business-spec identity): a
//! development token naming it is UNAUTHENTICATED; only the signed job
//! token of a system_export job carries it.
//!
//! Each extractor also tells the audit layer who called (`AuditSlot`).

use axum::extract::{FromRequestParts, MatchedPath};
use axum::http::request::Parts;
use axum::response::Response;
use uuid::Uuid;

mod special;

pub use special::{DataCaller, DeploymentCaller, PlatformCaller};

use super::AppState;
use super::audit::{AuditCaller, AuditSlot, operation_at};
use super::error::{internal_response, unauthenticated};
use crate::application::tenancy::provisioning::tenant_of;
use crate::domain::Account;
use crate::domain::tenancy::validate_account_name;
use lake_auth::domain::jws::looks_like_jws;
use lake_kernel::application::AppError;
use lake_kernel::domain::principal::is_reserved_principal;
use lake_kernel::domain::{Name, Principal, PrincipalName, Tenant};

/// A bearer token, parsed but not yet resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Dev {
        name: String,
        /// None: the bootstrap account.
        account: Option<String>,
        /// None: the account's default workspace.
        workspace: Option<String>,
        external: bool,
    },
    Job(String),
    /// `devplatform:<name>`.
    Platform(String),
    /// `devsupport:<staff>@<grant id>[/<workspace>]`.
    Support {
        staff: String,
        grant: String,
        workspace: Option<String>,
    },
    /// `deployment:<token>`.
    Deployment(String),
    /// `compute:<client_id>:<secret>` of an attached engine, prefix removed.
    Compute(String),
    /// `oauth:<token>`, prefix removed.
    Access(String),
    /// `pat:<value>`, prefix removed.
    Pat(String),
    /// A platform token (compact JWS) from exchangeToken (ADR-016).
    Signed(String),
}

fn bearer(header: Option<&str>) -> Result<&str, &'static str> {
    header
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .map(str::trim)
        .ok_or("missing bearer token")
}

fn principal(name: &str) -> Result<String, &'static str> {
    if is_reserved_principal(name) {
        return Err("the principal name system is reserved for the platform's own jobs");
    }
    PrincipalName::parse(name)
        .map(|n| n.to_string())
        .map_err(|_| "invalid principal name in token")
}

/// `<account>/<workspace>` or `<workspace>` after the `@`.
fn target(raw: &str) -> Result<(Option<String>, Option<String>), &'static str> {
    let (account, workspace) = match raw.split_once('/') {
        Some((a, w)) => {
            validate_account_name(a).map_err(|_| "invalid account name in token")?;
            (Some(a.to_string()), (!w.is_empty()).then_some(w))
        }
        None => (None, Some(raw)),
    };
    let workspace = workspace
        .map(|w| Name::parse(w).map(|w| w.to_string()))
        .transpose()
        .map_err(|_| "invalid workspace name in token")?;
    Ok((account, workspace))
}

/// `<staff>@<grant>` or `<staff>@<grant>/<workspace>` after `devsupport:`.
fn support_token(rest: &str) -> Result<Token, &'static str> {
    let (staff, target) = rest
        .split_once('@')
        .ok_or("a support token is devsupport:<name>@<support access id>")?;
    let (grant, workspace) = match target.split_once('/') {
        Some((g, w)) if !w.is_empty() => (g, Some(w)),
        Some((g, _)) => (g, None),
        None => (target, None),
    };
    if grant.is_empty() {
        return Err("a support token names its support access id");
    }
    let workspace = workspace
        .map(|w| Name::parse(w).map(|w| w.to_string()))
        .transpose()
        .map_err(|_| "invalid workspace name in token")?;
    Ok(Token::Support {
        staff: principal(staff)?,
        grant: grant.to_string(),
        workspace,
    })
}

/// Parse an Authorization header value.
pub fn parse_token(header: Option<&str>) -> Result<Token, &'static str> {
    let token = bearer(header)?;
    if let Some(signed) = token.strip_prefix("job:") {
        return Ok(Token::Job(signed.to_string()));
    }
    if let Some(credential) = token.strip_prefix("compute:") {
        return Ok(Token::Compute(credential.to_string()));
    }
    if let Some(signed) = token.strip_prefix("oauth:") {
        return Ok(Token::Access(signed.to_string()));
    }
    if let Some(value) = token.strip_prefix("pat:") {
        return Ok(Token::Pat(value.to_string()));
    }
    if looks_like_jws(token) {
        return Ok(Token::Signed(token.to_string()));
    }
    if let Some(name) = token.strip_prefix("devplatform:") {
        return Ok(Token::Platform(principal(name)?));
    }
    if let Some(rest) = token.strip_prefix("devsupport:") {
        return support_token(rest);
    }
    if let Some(secret) = token.strip_prefix("deployment:") {
        if secret.is_empty() {
            return Err("empty deployment token");
        }
        return Ok(Token::Deployment(secret.to_string()));
    }
    let (external, rest) = if let Some(r) = token.strip_prefix("dev:") {
        (true, r)
    } else if let Some(r) = token.strip_prefix("devjob:") {
        (false, r)
    } else {
        return Err("unrecognised token");
    };
    let (name, (account, workspace)) = match rest.split_once('@') {
        Some((n, t)) => (n, target(t)?),
        None => (rest, (None, None)),
    };
    Ok(Token::Dev {
        name: principal(name)?,
        account,
        workspace,
        external,
    })
}

/// A resolved caller: who, where, and the account to check.
struct Resolved {
    principal: Principal,
    job: Option<Uuid>,
    account: Account,
    /// The support access grant a `devsupport:` token acts under.
    support: Option<Uuid>,
}

async fn dev_tenant(
    state: &AppState,
    account: Option<&str>,
    workspace: Option<&str>,
) -> Result<(Tenant, Account), AppError> {
    let account = state.services.tenancy.resolve(account).await?;
    let tenant = match workspace {
        None => tenant_of(&account),
        Some(w) => Tenant {
            account_id: account.id,
            workspace_id: state
                .services
                .workspaces
                .id_by_name(account.id, w)
                .await?
                .ok_or_else(|| {
                    AppError::Unauthenticated(format!("unknown workspace {w:?} in token"))
                })?,
        },
    };
    Ok((tenant, account))
}

impl Resolved {
    /// A principal's own call: no job, no support grant.
    fn caller(principal: Principal, account: Account) -> Self {
        Resolved {
            principal,
            job: None,
            account,
            support: None,
        }
    }
}

/// Resolve a token to a principal, its tenant and account, and the job a
/// job token belongs to.
async fn resolve(state: &AppState, token: Token) -> Result<Resolved, AppError> {
    match token {
        Token::Job(signed) => {
            let c = state.tokens.verify_job(&signed, chrono::Utc::now())?;
            let account = state.services.tenancy.served(c.acc).await?;
            let tenant = Tenant {
                account_id: c.acc,
                workspace_id: c.ws,
            };
            Ok(Resolved {
                principal: Principal::new(c.sub, tenant, false),
                job: Some(c.job),
                account,
                support: None,
            })
        }
        Token::Access(_) | Token::Pat(_) => identity_token(state, token).await,
        Token::Signed(raw) => {
            let (principal, account) = state.services.sign_in.authenticate(&raw).await?;
            Ok(Resolved::caller(principal, account))
        }
        Token::Compute(credential) => {
            let principal = state.services.compute.authenticate(&credential).await?;
            let account = state
                .services
                .tenancy
                .served(principal.tenant.account_id)
                .await?;
            Ok(Resolved::caller(principal, account))
        }
        Token::Support {
            staff,
            grant,
            workspace,
        } => support_caller(state, &staff, &grant, workspace.as_deref()).await,
        Token::Platform(_) | Token::Deployment(_) => Err(AppError::Unauthenticated(
            "platform and deployment tokens are accepted by the /1.0/platform operations only"
                .into(),
        )),
        Token::Dev { .. } if !state.dev_auth => Err(AppError::Unauthenticated(
            "development tokens are disabled".into(),
        )),
        Token::Dev {
            name,
            account,
            workspace,
            external,
        } => {
            let (tenant, account) =
                dev_tenant(state, account.as_deref(), workspace.as_deref()).await?;
            Ok(Resolved {
                principal: Principal::new(name, tenant, external),
                job: None,
                account,
                support: None,
            })
        }
    }
}

/// A `devsupport:` token: the grant (checked on every call), its account and
/// the calling workspace (the account's default one unless named).
async fn support_caller(
    state: &AppState,
    staff: &str,
    grant: &str,
    workspace: Option<&str>,
) -> Result<Resolved, AppError> {
    if !state.dev_auth || !state.services.platform.serves_platform() {
        return Err(AppError::Unauthenticated(
            "support tokens need the platform plane and development tokens".into(),
        ));
    }
    let access = state.services.ops.support.admit(staff, grant).await?;
    let account = state.services.tenancy.served(access.account_id).await?;
    let tenant = match workspace {
        None => tenant_of(&account),
        Some(w) => Tenant {
            account_id: account.id,
            workspace_id: state
                .services
                .workspaces
                .id_by_name(account.id, w)
                .await?
                .ok_or_else(|| {
                    AppError::Unauthenticated(format!("unknown workspace {w:?} in token"))
                })?,
        },
    };
    Ok(Resolved {
        principal: Principal::support(staff, tenant),
        job: None,
        account,
        support: Some(access.id),
    })
}

/// An `oauth:` or `pat:` token: its principal (refused once deactivated).
async fn identity_token(state: &AppState, token: Token) -> Result<Resolved, AppError> {
    let identity = &state.services.identity;
    let principal = match token {
        Token::Access(signed) => identity.authenticate_access(&signed).await?,
        Token::Pat(value) => identity.authenticate_pat(&value).await?,
        _ => return Err(AppError::Unauthenticated("unrecognised token".into())),
    };
    let account = state
        .services
        .tenancy
        .served(principal.tenant.account_id)
        .await?;
    Ok(Resolved {
        principal,
        job: None,
        account,
        support: None,
    })
}

fn header(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
}

fn fill(parts: &Parts, caller: AuditCaller) {
    if let Some(slot) = parts.extensions.get::<AuditSlot>() {
        slot.fill(caller);
    }
}

async fn extract(parts: &Parts, state: &AppState, iceberg: bool) -> Result<Principal, Response> {
    let token = parse_token(header(parts)).map_err(|m| unauthenticated(iceberg, m))?;
    let r = resolve(state, token).await.map_err(|e| match e {
        AppError::Unauthenticated(m) => unauthenticated(iceberg, &m),
        other => internal_response(iceberg, other),
    })?;
    fill(
        parts,
        AuditCaller {
            principal: r.principal.name.clone(),
            tenant: r.principal.tenant,
            internal: !r.principal.external,
            job: r.job,
            support_access: r.support,
        },
    );
    let operation = operation_at(parts.extensions.get::<MatchedPath>(), &parts.method);
    state
        .services
        .ops
        .billing
        .account
        .admit_while_suspended(&r.principal, &r.account, operation, r.job.is_some())
        .await
        .map_err(|e| internal_response(iceberg, e))?;
    super::gate::admit(state, parts, &r.principal, &r.account)
        .await
        .map_err(|e| match e {
            AppError::Unauthenticated(m) => unauthenticated(iceberg, &m),
            other => internal_response(iceberg, other),
        })?;
    Ok(r.principal)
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

#[cfg(test)]
mod tests;
