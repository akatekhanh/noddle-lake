//! exchangeToken and listSignInAccounts (openapi, ADR-016; RFC 8693 as
//! Unity Catalog's /auth/tokens): an identity-provider ID token becomes a
//! platform token of one account and workspace for the principal the
//! account's directory holds; a platform token is re-scoped to another
//! workspace of the same account and principal; a staff-realm token becomes
//! a staff token for the platform console.

use lake_kernel::application::{AppError, AppResult};

use super::keys::IdTokenVerifier;
use super::signer::{PlatformTokens, Subject};
use crate::domain::AuthError;
use crate::domain::claims::{TrustedIssuer, VerifiedIdentity};
use crate::domain::exchange::{DirectoryUser, Lookup, Resolution, resolve, staff_name};
use crate::domain::platform::{PlatformClaims, TokenAudience};
use crate::ports::{AccountRef, Binding, ExchangeDirectory};

/// The token being exchanged (`subject_token_type`).
#[derive(Clone, Copy, Debug)]
pub enum SubjectToken<'a> {
    /// `urn:ietf:params:oauth:token-type:id_token`.
    IdToken(&'a str),
    /// `urn:ietf:params:oauth:token-type:access_token`: a platform token.
    PlatformToken(&'a str),
}

/// One exchangeToken request.
#[derive(Clone, Copy, Debug)]
pub struct ExchangeRequest<'a> {
    pub subject: SubjectToken<'a>,
    /// Account name; required with an ID token, ignored with a platform token.
    pub account: Option<&'a str>,
    /// Workspace name; None: the account's default workspace.
    pub workspace: Option<&'a str>,
    pub audience: TokenAudience,
}

/// A platform token just issued.
#[derive(Clone, Debug)]
pub struct Issued {
    pub access_token: String,
    pub expires_in: i64,
    pub claims: PlatformClaims,
}

fn denied(m: &str) -> AppError {
    AuthError::Denied(m.to_string()).into()
}

/// The exchange: verifier, signer and the staff realm's issuer.
pub struct TokenExchange {
    verifier: IdTokenVerifier,
    tokens: PlatformTokens,
    staff_issuer: Option<TrustedIssuer>,
}

impl TokenExchange {
    pub fn new(
        verifier: IdTokenVerifier,
        tokens: PlatformTokens,
        staff_issuer: Option<TrustedIssuer>,
    ) -> Self {
        TokenExchange {
            verifier,
            tokens,
            staff_issuer,
        }
    }

    pub fn tokens(&self) -> &PlatformTokens {
        &self.tokens
    }

    /// exchangeToken.
    pub async fn exchange(
        &self,
        dir: &dyn ExchangeDirectory,
        req: ExchangeRequest<'_>,
    ) -> AppResult<Issued> {
        match (req.audience, req.subject) {
            (TokenAudience::Staff, SubjectToken::IdToken(raw)) => self.staff(dir, raw).await,
            (TokenAudience::Staff, SubjectToken::PlatformToken(_)) => Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: a staff token is exchanged from a staff-realm id_token only",
            )),
            (TokenAudience::Account, SubjectToken::IdToken(raw)) => {
                let account = req.account.filter(|a| !a.is_empty()).ok_or_else(|| {
                    AppError::invalid(
                        "INVALID_PARAMETER_VALUE: account is required with an id_token",
                    )
                })?;
                self.sign_in(dir, raw, account, req.workspace).await
            }
            (TokenAudience::Account, SubjectToken::PlatformToken(raw)) => {
                self.rescope(dir, raw, req.workspace).await
            }
        }
    }

    /// An ID token of a user of `account`.
    async fn sign_in(
        &self,
        dir: &dyn ExchangeDirectory,
        raw: &str,
        account: &str,
        workspace: Option<&str>,
    ) -> AppResult<Issued> {
        let found = dir.account(account).await?;
        // An unknown account is checked against the platform's own issuers,
        // then refused like a user it does not hold (names stay private).
        let trusted = dir.trusted_issuers(found.as_ref()).await?;
        let identity = self.verifier.verify(raw, &trusted).await?;
        let account = found.ok_or_else(|| denied("no user of this account has this email"))?;
        let user = self.principal(dir, &account, &identity).await?;
        let ws = enter(dir, &account, &user, workspace).await?;
        self.issue(&account, &user, ws, identity.amr)
    }

    /// The principal of a verified sign-in; binds the subject on the first.
    async fn principal(
        &self,
        dir: &dyn ExchangeDirectory,
        account: &AccountRef,
        identity: &VerifiedIdentity,
    ) -> AppResult<DirectoryUser> {
        let bound = dir
            .bound_user(account.id, &identity.issuer, &identity.subject)
            .await?;
        let by_email = match identity.verified_email() {
            Some(email) => dir.users_by_email(account.id, email).await?,
            None => Vec::new(),
        };
        let email_user_subject = match by_email.as_slice() {
            [one] => dir.subject_of(account.id, one.id, &identity.issuer).await?,
            _ => None,
        };
        let lookup = Lookup {
            bound: bound.as_ref(),
            by_email: &by_email,
            email_user_subject: email_user_subject.as_deref(),
        };
        match resolve(identity, lookup).map_err(AppError::from)? {
            Resolution::Bound(user) => Ok(user),
            Resolution::Bind(user) => {
                let binding = Binding {
                    user: user.id,
                    issuer: identity.issuer.clone(),
                    subject: identity.subject.clone(),
                };
                match dir.bind(account.id, &binding).await {
                    Ok(()) => Ok(user),
                    Err(AppError::AlreadyExists(_)) => {
                        Err(denied("this sign-in is bound to another principal"))
                    }
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// A platform token re-scoped to another workspace.
    async fn rescope(
        &self,
        dir: &dyn ExchangeDirectory,
        raw: &str,
        workspace: Option<&str>,
    ) -> AppResult<Issued> {
        let claims = self.tokens.verify(TokenAudience::Account, raw)?;
        let unknown = || {
            AppError::Unauthenticated("the platform token's account or principal is unknown".into())
        };
        let (acct, id) = claims.acct.zip(claims.principal_id()).ok_or_else(unknown)?;
        let account = dir.account_by_id(acct).await?.ok_or_else(unknown)?;
        let user = dir.user(acct, id).await?.ok_or_else(unknown)?;
        if !user.active {
            return Err(denied("the user is deactivated in this account"));
        }
        let ws = enter(dir, &account, &user, workspace).await?;
        self.issue(&account, &user, ws, claims.amr)
    }

    fn issue(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        ws: uuid::Uuid,
        amr: Vec<String>,
    ) -> AppResult<Issued> {
        let (access_token, claims) = self.tokens.sign(Subject {
            audience: TokenAudience::Account,
            sub: user.id.to_string(),
            acct: Some(account.id),
            ws: Some(ws),
            amr,
        })?;
        Ok(Issued {
            access_token,
            expires_in: self.tokens.ttl_secs(),
            claims,
        })
    }

    /// A staff-realm ID token: a staff token for its staff member.
    async fn staff(&self, dir: &dyn ExchangeDirectory, raw: &str) -> AppResult<Issued> {
        let trusted = self
            .staff_issuer
            .clone()
            .ok_or_else(|| AppError::Unauthenticated("staff sign-in is not configured".into()))?;
        let identity = self.verifier.verify(raw, &[trusted]).await?;
        let name = staff_name(&identity).map_err(AppError::from)?;
        if !dir.is_staff(&name) {
            return Err(denied("this person holds no staff role"));
        }
        let (access_token, claims) = self.tokens.sign(Subject {
            audience: TokenAudience::Staff,
            sub: name,
            acct: None,
            ws: None,
            amr: identity.amr,
        })?;
        Ok(Issued {
            access_token,
            expires_in: self.tokens.ttl_secs(),
            claims,
        })
    }

    /// listSignInAccounts: the accounts whose directory holds the verified
    /// email of `raw` as an active user. Never answers without one.
    pub async fn accounts(
        &self,
        dir: &dyn ExchangeDirectory,
        raw: &str,
    ) -> AppResult<Vec<AccountRef>> {
        let trusted = dir.trusted_issuers(None).await?;
        let identity = self.verifier.verify(raw, &trusted).await?;
        let email = identity
            .verified_email()
            .ok_or_else(|| AppError::from(AuthError::UnverifiedEmail))?;
        dir.accounts_with_email(email).await
    }
}

/// The workspace a sign-in acts in, after the membership and suspension
/// rules.
async fn enter(
    dir: &dyn ExchangeDirectory,
    account: &AccountRef,
    user: &DirectoryUser,
    workspace: Option<&str>,
) -> AppResult<uuid::Uuid> {
    let not_assigned = || denied("the user is not assigned to this workspace");
    let ws = dir
        .workspace(account, workspace)
        .await?
        .ok_or_else(not_assigned)?;
    if !dir.may_enter(account, user, ws).await? {
        return Err(not_assigned());
    }
    if !account.serves_calls && !dir.may_use_while_suspended(account, user, ws).await? {
        return Err(denied("this account is suspended"));
    }
    Ok(ws)
}
