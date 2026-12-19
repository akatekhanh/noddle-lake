//! What authentication needs from outside: an identity provider's keys and
//! the directory of the accounts (both implemented by the metastore).

use async_trait::async_trait;
use lake_kernel::application::AppResult;
use uuid::Uuid;

use crate::domain::claims::TrustedIssuer;
use crate::domain::exchange::DirectoryUser;
use crate::domain::jwk::JwkSet;

/// OIDC discovery and the JWKS fetch of an issuer (an HTTP adapter). The
/// cache in front of it is application::keys::JwksCache.
#[async_trait]
pub trait KeyFetcher: Send + Sync {
    /// The issuer's current JWKS: `{issuer}/.well-known/openid-configuration`,
    /// then its `jwks_uri`. An unreachable provider is TEMPORARILY_UNAVAILABLE.
    async fn jwks(&self, issuer: &str) -> AppResult<JwkSet>;
}

/// An account, as the exchange sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRef {
    pub id: Uuid,
    pub name: String,
    /// saas, hybrid or byoc (listSignInAccounts shows it).
    pub deployment_mode: String,
    /// Whether the account serves calls (not suspended, closing or deleted).
    pub serves_calls: bool,
}

/// A subject binding to write (migration principal_logins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub user: Uuid,
    pub issuer: String,
    pub subject: String,
}

/// The accounts' directories, subject bindings and workspaces.
#[async_trait]
pub trait ExchangeDirectory: Send + Sync {
    /// An account this process serves, by name.
    async fn account(&self, name: &str) -> AppResult<Option<AccountRef>>;
    async fn account_by_id(&self, id: Uuid) -> AppResult<Option<AccountRef>>;
    /// The issuers `account` trusts; None: before any account is chosen
    /// (listSignInAccounts, an unknown account) - the platform's own.
    async fn trusted_issuers(&self, account: Option<&AccountRef>) -> AppResult<Vec<TrustedIssuer>>;
    /// The user an (issuer, subject) is bound to in the account.
    async fn bound_user(
        &self,
        account: Uuid,
        issuer: &str,
        subject: &str,
    ) -> AppResult<Option<DirectoryUser>>;
    /// Users whose userName or email equals `email` (lower-cased).
    async fn users_by_email(&self, account: Uuid, email: &str) -> AppResult<Vec<DirectoryUser>>;
    /// The subject `user` is bound to for `issuer`.
    async fn subject_of(
        &self,
        account: Uuid,
        user: Uuid,
        issuer: &str,
    ) -> AppResult<Option<String>>;
    async fn user(&self, account: Uuid, id: Uuid) -> AppResult<Option<DirectoryUser>>;
    /// Bind for good; AlreadyExists when the subject or the user's issuer
    /// is bound already (a race with another first sign-in).
    async fn bind(&self, account: Uuid, binding: &Binding) -> AppResult<()>;
    /// A workspace of the account by name; None: the default workspace.
    async fn workspace(&self, account: &AccountRef, name: Option<&str>) -> AppResult<Option<Uuid>>;
    /// Whether the user may act in the workspace (its MEMBER).
    async fn may_enter(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        workspace: Uuid,
    ) -> AppResult<bool>;
    /// For an account that does not serve calls: whether the user still
    /// may sign in to reach its x-while-suspended operations.
    async fn may_use_while_suspended(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        workspace: Uuid,
    ) -> AppResult<bool>;
    /// Accounts with an active user of this email (the account picker).
    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<AccountRef>>;
    /// Whether `name` holds a staff role (the platform console).
    fn is_staff(&self, name: &str) -> bool;
}
