//! The callers of the operations that take another token than a principal's:
//! the platform plane (`devplatform:`), byoc deployments (`deployment:`)
//! and resolvePolicies (a data token).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::Response;

use super::super::AppState;
use super::super::audit::AuditCaller;
use super::super::error::{internal_response, unauthenticated};
use super::{Token, bearer, fill, header, parse_token};
use crate::application::tenancy::require_active;
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;

/// A platform admin's token (`devplatform:<name>`) on the /1.0/platform
/// operations; nothing else is accepted there. A byoc deployment has no
/// platform plane: every such call is UNAUTHENTICATED.
pub struct PlatformCaller(pub String);

impl FromRequestParts<AppState> for PlatformCaller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parse_token(header(parts)).map_err(|m| unauthenticated(false, m))?;
        let Token::Platform(name) = token else {
            return Err(unauthenticated(
                false,
                "the platform operations take a devplatform token",
            ));
        };
        if !state.dev_auth || !state.services.platform.serves_platform() {
            return Err(unauthenticated(
                false,
                "this deployment has no platform plane",
            ));
        }
        fill(
            parts,
            AuditCaller {
                principal: name.clone(),
                tenant: state.services.tenancy.bootstrap(),
                internal: false,
                job: None,
                support_access: None,
            },
        );
        Ok(PlatformCaller(name))
    }
}

/// A byoc deployment's token (`deployment:<token>`) on the deployments
/// operations; the handler checks it against the account in the path.
pub struct DeploymentCaller(pub String);

impl FromRequestParts<AppState> for DeploymentCaller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parse_token(header(parts)).map_err(|m| unauthenticated(false, m))?;
        let Token::Deployment(secret) = token else {
            return Err(unauthenticated(
                false,
                "the deployments operations take a deployment token",
            ));
        };
        if !state.services.platform.serves_platform() {
            return Err(unauthenticated(
                false,
                "this deployment has no platform plane",
            ));
        }
        fill(
            parts,
            AuditCaller {
                principal: "deployment".into(),
                tenant: state.services.tenancy.bootstrap(),
                internal: true,
                job: None,
                support_access: None,
            },
        );
        Ok(DeploymentCaller(secret))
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
        let token = bearer(header(parts))
            .map_err(|_| unauthenticated(false, "a data token is required"))?;
        let rejected = |e: AppError| match e {
            AppError::Unauthenticated(m) => unauthenticated(false, &m),
            other => internal_response(false, other),
        };
        let claims = state
            .tokens
            .verify_data(token, chrono::Utc::now())
            .map_err(rejected)?;
        // A token minted before phase 5 has no account: the bootstrap one.
        let account_id = claims
            .acc
            .unwrap_or_else(|| state.services.tenancy.bootstrap().account_id);
        let account = state
            .services
            .tenancy
            .served(account_id)
            .await
            .map_err(rejected)?;
        let tenant = Tenant {
            account_id,
            workspace_id: claims.ws,
        };
        // The gateway forwards a browser's token: the audit names the
        // token's subject id (the name lives in the directory).
        fill(
            parts,
            AuditCaller {
                principal: claims.sub.to_string(),
                tenant,
                internal: true,
                job: None,
                support_access: None,
            },
        );
        require_active(&account).map_err(|e| internal_response(false, e))?;
        Ok(DataCaller {
            tenant,
            principal_id: claims.sub,
        })
    }
}
