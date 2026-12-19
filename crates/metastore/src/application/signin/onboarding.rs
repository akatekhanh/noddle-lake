//! Keeping the identity provider in step with the directory
//! (business-spec identity.onboarding): every account has its
//! Organization; a user added by email is invited to it; a user deactivated
//! or deleted leaves it. The directory is the source of truth and changes
//! first: a provider that does not answer is logged, never undoes the
//! directory change (the next sign-in of a deactivated user is refused by
//! the exchange anyway). An account that brokers its own IdP is left alone
//! by the adapter (Invitation::Brokered).

use std::sync::Arc;

use uuid::Uuid;

use super::super::Core;
use super::super::tenancy::load;
use super::super::tenancy::provisioning::tenant_of;
use crate::domain::Account;
use crate::domain::identity::ScimUser;
use crate::ports::Invitation;
use lake_auth::domain::normalize_email;
use lake_kernel::application::AppResult;

async fn account_name(core: &Core, account: Uuid) -> Option<String> {
    match load(core, account).await {
        Ok(a) => Some(a.name),
        Err(e) => {
            tracing::warn!(error = %e, %account, "identity provider sync: account not found");
            None
        }
    }
}

/// Invite an active user with an email to the account's Organization.
pub(crate) async fn invite(core: &Core, account: Uuid, user: &ScimUser) {
    let idp = &core.deps.auth.idp;
    let Some(email) = user
        .sign_in_email()
        .filter(|_| user.active && idp.enabled())
    else {
        return;
    };
    let Some(name) = account_name(core, account).await else {
        return;
    };
    let sent = idp
        .invite(&name, &email, user.display_name.as_deref())
        .await;
    log_invitation(&name, user, sent);
}

/// A failed invitation is logged, never undoes the directory change.
fn log_invitation(account: &str, user: &ScimUser, sent: AppResult<Invitation>) {
    if let Err(e) = sent {
        tracing::warn!(error = %e, account, user = %user.id, "invitation failed");
    }
}

/// Remove a deactivated or deleted user from the account's Organization.
pub(crate) async fn remove(core: &Core, account: Uuid, user: &ScimUser) {
    let idp = &core.deps.auth.idp;
    let Some(email) = user.sign_in_email().filter(|_| idp.enabled()) else {
        return;
    };
    let Some(name) = account_name(core, account).await else {
        return;
    };
    if let Err(e) = idp.remove(&name, &email).await {
        tracing::warn!(error = %e, account = %name, user = %user.id, "Organization removal failed");
    }
}

/// A new account: its Organization, and its first admin when that is an
/// email - the principal in its directory, then the invitation. A first
/// admin named otherwise (dev fixtures) gets no user row and no invitation.
pub(crate) async fn onboard_account(core: &Arc<Core>, account: &Account) -> AppResult<()> {
    let idp = &core.deps.auth.idp;
    if idp.enabled()
        && let Err(e) = idp.ensure_organization(&account.name).await
    {
        tracing::warn!(error = %e, account = %account.name, "Organization not created");
    }
    let Some(email) = account.first_admin.as_deref().and_then(normalize_email) else {
        return Ok(());
    };
    let user = first_admin_user(core, account, &email).await?;
    invite(core, account.id, &user).await;
    Ok(())
}

/// The first admin's user row, created when missing (userName = email).
async fn first_admin_user(core: &Arc<Core>, account: &Account, email: &str) -> AppResult<ScimUser> {
    let tenant = tenant_of(account);
    let mut uow = core.begin(tenant).await?;
    let name = account
        .first_admin
        .clone()
        .unwrap_or_else(|| email.to_string());
    if let Some(u) = uow.identity().user_by_name(&name).await? {
        return Ok(u);
    }
    let user = ScimUser {
        id: core.new_id(),
        user_name: name,
        display_name: None,
        email: None,
        active: true,
        created_at: core.now(),
    };
    uow.identity().insert_user(&user).await?;
    core.commit(uow, tenant).await?;
    Ok(user)
}
