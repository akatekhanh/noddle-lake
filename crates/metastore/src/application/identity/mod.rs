//! Account identities (business-spec identity_objects, AC-ID-01, AC-ID-02,
//! AC-ID-03): SCIM users and service principals, client secrets and the
//! OAuth token endpoint, rule sets, the account_admin role, workspace
//! assignments with entitlements and the entitlement gate, and personal
//! access tokens.

mod account_admins;
mod assignments;
mod principals;
mod roles;
mod tokens;

pub(crate) use account_admins::drop_role;
pub use account_admins::{AdminSet, AdminTarget};
pub use assignments::Admission;
pub(crate) use assignments::{entitlements, principal_type};
pub use principals::{AccessToken, NewSecret};
pub use roles::etag;
pub use roles::{RuleSet, RunAs, check_run_as};
pub(crate) use roles::{link_group, unlink_group};
pub use tokens::NewToken;

use std::sync::Arc;

use uuid::Uuid;

use super::{Core, signin};
use crate::domain::account_admin::AccountAdmin;
use crate::domain::identity::ScimUser;
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal, PrincipalName};

#[derive(Clone)]
pub struct IdentityService {
    core: Arc<Core>,
}

/// createUser / patchUser fields (SCIM User).
#[derive(Clone, Debug, Default)]
pub struct UserChange {
    pub user_name: Option<String>,
    pub display_name: Option<String>,
    pub active: Option<bool>,
    /// SCIM emails[primary]; Some("") clears it (migration 0036).
    pub email: Option<String>,
}

/// A SCIM email: None for empty, lower-cased, INVALID_PARAMETER_VALUE when
/// it is not an email.
fn parse_email(raw: &str) -> AppResult<Option<String>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    lake_auth::domain::normalize_email(raw)
        .map(Some)
        .ok_or_else(|| {
            AppError::invalid(format!("INVALID_PARAMETER_VALUE: {raw:?} is not an email"))
        })
}

fn missing(what: &'static str, id: &str) -> AppError {
    AppError::not_found(Missing::Object(what), id)
}

fn parse_id(what: &'static str, raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| missing(what, raw))
}

async fn load_user(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<ScimUser> {
    let uuid = parse_id("user", id)?;
    uow.identity()
        .user(uuid)
        .await?
        .ok_or_else(|| missing("user", id))
}

impl IdentityService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        IdentityService { core }
    }

    async fn account_admin(&self, op: &'static str, p: &Principal) -> AppResult<()> {
        let g = self.core.guard(op, p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await
    }

    /// Every user of the account (SCIM filter `userName eq "..."` narrows it).
    pub async fn list_users(&self, p: &Principal, name: Option<&str>) -> AppResult<Vec<ScimUser>> {
        self.core.guard("listUsers", p).await?.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let all = uow.identity().users().await?;
        Ok(all
            .into_iter()
            .filter(|u| name.is_none_or(|n| u.user_name == n))
            .collect())
    }

    pub async fn get_user(&self, p: &Principal, id: &str) -> AppResult<ScimUser> {
        self.core.guard("getUser", p).await?.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        load_user(uow.as_mut(), id).await
    }

    /// An account user; its user_name is its principal name.
    pub async fn create_user(&self, p: &Principal, req: UserChange) -> AppResult<ScimUser> {
        self.account_admin("createUser", p).await?;
        let raw = req.user_name.as_deref().unwrap_or_default();
        let user_name = PrincipalName::parse(raw)?.into_string();
        let user = ScimUser {
            id: self.core.new_id(),
            user_name,
            display_name: req.display_name,
            email: req.email.as_deref().map(parse_email).transpose()?.flatten(),
            active: req.active.unwrap_or(true),
            created_at: self.core.now(),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        if uow.directory().id_by_name(&user.user_name).await?.is_some() {
            return Err(AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: {} is the name of a group",
                user.user_name
            )));
        }
        uow.identity().insert_user(&user).await?;
        self.core.commit(uow, p.tenant).await?;
        // identity.onboarding: an account without its own IdP invites the user.
        signin::onboarding::invite(&self.core, p.tenant.account_id, &user).await;
        Ok(user)
    }

    /// Display name and active (deactivating refuses its tokens at once).
    pub async fn patch_user(
        &self,
        p: &Principal,
        id: &str,
        req: UserChange,
    ) -> AppResult<ScimUser> {
        self.account_admin("patchUser", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut user = load_user(uow.as_mut(), id).await?;
        if req
            .user_name
            .as_deref()
            .is_some_and(|n| n != user.user_name)
        {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: userName cannot be changed",
            ));
        }
        if let Some(d) = req.display_name {
            user.display_name = Some(d);
        }
        if let Some(e) = req.email.as_deref() {
            user.email = parse_email(e)?;
        }
        let was_active = user.active;
        if let Some(a) = req.active {
            user.active = a;
        }
        uow.identity().update_user(&user).await?;
        self.core.commit(uow, p.tenant).await?;
        // Deactivating (SCIM active=false) leaves the Organization; the
        // exchange refuses the user's next sign-in either way (AC-AUTH-03).
        match (was_active, user.active) {
            (true, false) => {
                signin::onboarding::remove(&self.core, p.tenant.account_id, &user).await
            }
            (false, true) => {
                signin::onboarding::invite(&self.core, p.tenant.account_id, &user).await
            }
            _ => {}
        }
        Ok(user)
    }

    /// Removes the account user and its account_admin role (not the last
    /// one); grants and ownerships stay until reassigned.
    pub async fn delete_user(&self, p: &Principal, id: &str) -> AppResult<()> {
        self.account_admin("deleteUser", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let user = load_user(uow.as_mut(), id).await?;
        let holder = AccountAdmin::user(&user.user_name);
        if let Some(op) = drop_role(uow.as_mut(), p, &holder).await? {
            uow.outbox().enqueue(&[op]).await?;
        }
        uow.identity().delete_user(user.id).await?;
        self.core.commit(uow, p.tenant).await?;
        signin::onboarding::remove(&self.core, p.tenant.account_id, &user).await;
        Ok(())
    }
}
