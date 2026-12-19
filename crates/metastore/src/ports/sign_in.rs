//! Sign-in (ADR-016, migration 0036): users by email, subject bindings,
//! the cross-account email index of the account picker, and the identity
//! provider's admin API (Organizations and members).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use lake_kernel::application::AppResult;
use uuid::Uuid;

use crate::domain::identity::ScimUser;

/// The account's users by email and their subject bindings.
#[async_trait]
pub trait SignInRepository: Send {
    /// Users whose userName or email equals `email` (lower-cased).
    async fn users_by_email(&mut self, email: &str) -> AppResult<Vec<ScimUser>>;
    /// The user an (issuer, subject) is bound to.
    async fn bound_user(&mut self, issuer: &str, subject: &str) -> AppResult<Option<ScimUser>>;
    /// The subject `user` is bound to for `issuer`.
    async fn subject_of(&mut self, user: Uuid, issuer: &str) -> AppResult<Option<String>>;
    /// Bind for good; AlreadyExists when either side is bound already.
    async fn bind(
        &mut self,
        user: Uuid,
        (issuer, subject): (&str, &str),
        at: DateTime<Utc>,
    ) -> AppResult<()>;
}

/// Every account's directory, read for one email (lake_scheduler).
#[async_trait]
pub trait SignInIndex: Send + Sync {
    /// Accounts with an active user whose userName or email is `email`.
    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<Uuid>>;
}

/// What happened to an invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invitation {
    /// Added to the Organization; the provider emailed the user.
    Sent,
    /// Added to the Organization; the user already had a way to sign in.
    Member,
    /// The account brokers its own IdP: users arrive by SCIM from it and
    /// sign in through it; nothing was changed.
    Brokered,
}

/// The identity provider's admin API (Keycloak: one Organization per
/// account, named by the account name). Says who signs in, never what they
/// may do. An unreachable provider is TEMPORARILY_UNAVAILABLE.
#[async_trait]
pub trait IdentityProviderAdmin: Send + Sync {
    /// Whether an identity provider is configured at all.
    fn enabled(&self) -> bool;
    /// Create the account's Organization when it does not exist.
    async fn ensure_organization(&self, account: &str) -> AppResult<()>;
    /// Make `email` a member of the account's Organization and send the
    /// invitation (set a password, verify the email) to a new user.
    async fn invite(
        &self,
        account: &str,
        email: &str,
        display_name: Option<&str>,
    ) -> AppResult<Invitation>;
    /// Remove `email` from the account's Organization (the user stays in
    /// the provider: one person may belong to several accounts).
    async fn remove(&self, account: &str, email: &str) -> AppResult<()>;
}

/// No identity provider (dev tokens only, tests).
pub struct NoIdentityProvider;

#[async_trait]
impl IdentityProviderAdmin for NoIdentityProvider {
    fn enabled(&self) -> bool {
        false
    }
    async fn ensure_organization(&self, _account: &str) -> AppResult<()> {
        Ok(())
    }
    async fn invite(&self, _: &str, _: &str, _: Option<&str>) -> AppResult<Invitation> {
        Ok(Invitation::Brokered)
    }
    async fn remove(&self, _account: &str, _email: &str) -> AppResult<()> {
        Ok(())
    }
}
