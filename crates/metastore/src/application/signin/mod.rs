//! Sign-in (ADR-016, architecture.yaml web_app.auth): exchangeToken and
//! listSignInAccounts over lake-auth's exchange, the platform tokens every
//! Caller may present, and keeping each account's Organization in the
//! identity provider in step with its directory (`onboarding`).
//!
//! lake-auth holds the rules; this module is its directory (`directory`):
//! accounts, users, subject bindings, workspaces and the billing
//! suspension, all read through the metastore's own ports.

mod directory;
pub(crate) mod onboarding;

use std::sync::Arc;

use async_trait::async_trait;
use lake_auth::application::{ExchangeRequest, Issued, TokenExchange};
use lake_auth::domain::claims::TrustedIssuer;
use lake_auth::domain::platform::TokenAudience;
use lake_auth::ports::AccountRef;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{Principal, Tenant};
use uuid::Uuid;

use super::Core;
use super::platform::billing::AccountBillingOps;
use super::platform::staff;
use super::tenancy::TenancyService;
use crate::domain::Account;
use crate::ports::{IdentityProviderAdmin, NoIdentityProvider, SignInIndex};

pub use directory::CoreDirectory;

/// The sign-in ports (ADR-016).
pub struct AuthPorts {
    /// The exchange and platform token keys; None: sign-in is not
    /// configured (dev tokens only) and every platform token is refused.
    pub exchange: Option<Arc<TokenExchange>>,
    /// The issuers every account trusts (the platform's accounts realm);
    /// per-account issuers (brokered or byoc IdPs) come later in phase 12.
    pub trusted: Vec<TrustedIssuer>,
    pub idp: Arc<dyn IdentityProviderAdmin>,
    pub index: Arc<dyn SignInIndex>,
}

/// No accounts by email (sign-in not configured).
struct NoIndex;

#[async_trait]
impl SignInIndex for NoIndex {
    async fn accounts_with_email(&self, _email: &str) -> AppResult<Vec<Uuid>> {
        Ok(Vec::new())
    }
}

impl AuthPorts {
    /// Sign-in not configured: no exchange, no identity provider.
    pub fn disabled() -> Self {
        AuthPorts {
            exchange: None,
            trusted: Vec::new(),
            idp: Arc::new(NoIdentityProvider),
            index: Arc::new(NoIndex),
        }
    }
}

fn not_configured() -> AppError {
    AppError::Unauthenticated("sign-in is not configured on this deployment (ADR-016)".into())
}

/// exchangeToken, listSignInAccounts and platform token authentication.
#[derive(Clone)]
pub struct SignInService {
    core: Arc<Core>,
    billing: AccountBillingOps,
}

impl SignInService {
    pub(super) fn new(core: Arc<Core>, billing: AccountBillingOps) -> Self {
        SignInService { core, billing }
    }

    fn engine(&self) -> AppResult<&TokenExchange> {
        self.core
            .deps
            .auth
            .exchange
            .as_deref()
            .ok_or_else(not_configured)
    }

    fn directory(&self) -> CoreDirectory<'_> {
        CoreDirectory::new(&self.core, &self.billing)
    }

    /// Whether this process accepts platform tokens.
    pub fn enabled(&self) -> bool {
        self.core.deps.auth.exchange.is_some()
    }

    /// exchangeToken (no caller: the subject token is the credential).
    pub async fn exchange(&self, req: ExchangeRequest<'_>) -> AppResult<Issued> {
        let engine = self.engine()?;
        engine.exchange(&self.directory(), req).await
    }

    /// listSignInAccounts: names and modes only.
    pub async fn accounts(&self, id_token: &str) -> AppResult<Vec<AccountRef>> {
        let engine = self.engine()?;
        engine.accounts(&self.directory(), id_token).await
    }

    /// The principal and account of an account platform token. A user
    /// deactivated or deleted since it was issued is refused at once.
    pub async fn authenticate(&self, raw: &str) -> AppResult<(Principal, Account)> {
        let claims = self
            .engine()?
            .tokens()
            .verify(TokenAudience::Account, raw)?;
        let unknown = || AppError::Unauthenticated("unknown principal in token".into());
        let (acct, ws) = claims.acct.zip(claims.ws).ok_or_else(unknown)?;
        let id = claims.principal_id().ok_or_else(unknown)?;
        let account = TenancyService::new(self.core.clone()).served(acct).await?;
        let tenant = Tenant {
            account_id: acct,
            workspace_id: ws,
        };
        let mut uow = self.core.begin(tenant).await?;
        let user = uow.identity().user(id).await?.ok_or_else(unknown)?;
        if !user.active {
            return Err(AppError::Unauthenticated("the user is deactivated".into()));
        }
        Ok((Principal::new(user.user_name, tenant, true), account))
    }

    /// The staff member of a staff platform token, while they hold a role.
    pub fn authenticate_staff(&self, raw: &str) -> AppResult<String> {
        let claims = self.engine()?.tokens().verify(TokenAudience::Staff, raw)?;
        if staff::directory(&self.core)
            .roles_of(&claims.sub)
            .is_empty()
        {
            return Err(AppError::Unauthenticated(
                "the staff member holds no staff role".into(),
            ));
        }
        Ok(claims.sub)
    }
}
