//! lake-auth's ExchangeDirectory over the metastore: accounts this process
//! serves, the account's users and subject bindings (migration 0036), its
//! workspaces with the workspace gate (AC-WS-01), the billing suspension
//! (x-while-suspended) and the staff lists.

use std::sync::Arc;

use async_trait::async_trait;
use lake_auth::domain::claims::TrustedIssuer;
use lake_auth::domain::exchange::DirectoryUser;
use lake_auth::ports::{AccountRef, Binding, ExchangeDirectory};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{Principal, Tenant};
use uuid::Uuid;

use super::super::Core;
use super::super::platform::billing::{AccountBillingOps, WHILE_SUSPENDED_OPERATIONS};
use super::super::platform::staff;
use super::super::tenancy::provisioning::tenant_of;
use super::super::tenancy::serves;
use crate::domain::identity::ScimUser;
use crate::domain::{Account, AccountStatus};

/// The directory of every account this process serves.
pub struct CoreDirectory<'a> {
    core: &'a Arc<Core>,
    billing: &'a AccountBillingOps,
}

fn reference(a: &Account) -> AccountRef {
    AccountRef {
        id: a.id,
        name: a.name.clone(),
        deployment_mode: a.mode.as_str().to_string(),
        serves_calls: a.is_active(),
    }
}

fn directory_user(u: ScimUser) -> DirectoryUser {
    DirectoryUser {
        id: u.id,
        name: u.user_name,
        active: u.active,
    }
}

/// Account-scoped rows (users, bindings) need no workspace.
fn account_tenant(account: Uuid) -> Tenant {
    Tenant {
        account_id: account,
        workspace_id: Uuid::nil(),
    }
}

impl<'a> CoreDirectory<'a> {
    pub fn new(core: &'a Arc<Core>, billing: &'a AccountBillingOps) -> Self {
        CoreDirectory { core, billing }
    }

    fn served(&self, found: Option<Account>) -> Option<Account> {
        found.filter(|a| serves(self.core, a))
    }

    async fn load(&self, id: Uuid) -> AppResult<Account> {
        let found = self.core.deps.tenancy.accounts.get(id).await?;
        self.served(found)
            .ok_or_else(|| AppError::Unauthenticated("unknown account".into()))
    }
}

#[async_trait]
impl ExchangeDirectory for CoreDirectory<'_> {
    async fn account(&self, name: &str) -> AppResult<Option<AccountRef>> {
        let found = self.core.deps.tenancy.accounts.by_name(name).await?;
        Ok(self.served(found).as_ref().map(reference))
    }

    async fn account_by_id(&self, id: Uuid) -> AppResult<Option<AccountRef>> {
        let found = self.core.deps.tenancy.accounts.get(id).await?;
        Ok(self.served(found).as_ref().map(reference))
    }

    async fn trusted_issuers(
        &self,
        _account: Option<&AccountRef>,
    ) -> AppResult<Vec<TrustedIssuer>> {
        Ok(self.core.deps.auth.trusted.clone())
    }

    async fn bound_user(
        &self,
        account: Uuid,
        issuer: &str,
        subject: &str,
    ) -> AppResult<Option<DirectoryUser>> {
        let mut uow = self.core.begin(account_tenant(account)).await?;
        let user = uow.sign_in().bound_user(issuer, subject).await?;
        Ok(user.map(directory_user))
    }

    async fn users_by_email(&self, account: Uuid, email: &str) -> AppResult<Vec<DirectoryUser>> {
        let mut uow = self.core.begin(account_tenant(account)).await?;
        let users = uow.sign_in().users_by_email(email).await?;
        Ok(users.into_iter().map(directory_user).collect())
    }

    async fn subject_of(
        &self,
        account: Uuid,
        user: Uuid,
        issuer: &str,
    ) -> AppResult<Option<String>> {
        let mut uow = self.core.begin(account_tenant(account)).await?;
        uow.sign_in().subject_of(user, issuer).await
    }

    async fn user(&self, account: Uuid, id: Uuid) -> AppResult<Option<DirectoryUser>> {
        let mut uow = self.core.begin(account_tenant(account)).await?;
        Ok(uow.identity().user(id).await?.map(directory_user))
    }

    async fn bind(&self, account: Uuid, b: &Binding) -> AppResult<()> {
        let tenant = account_tenant(account);
        let mut uow = self.core.begin(tenant).await?;
        uow.sign_in()
            .bind(b.user, (&b.issuer, &b.subject), self.core.now())
            .await?;
        self.core.commit(uow, tenant).await
    }

    async fn workspace(&self, account: &AccountRef, name: Option<&str>) -> AppResult<Option<Uuid>> {
        let Some(name) = name else {
            return Ok(Some(tenant_of(&self.load(account.id).await?).workspace_id));
        };
        let mut uow = self.core.begin(account_tenant(account.id)).await?;
        Ok(uow.workspaces().by_name(name).await?.map(|w| w.id))
    }

    /// The workspace gate of getCurrentPrincipal: MEMBER of the workspace.
    async fn may_enter(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        ws: Uuid,
    ) -> AppResult<bool> {
        let tenant = Tenant {
            account_id: account.id,
            workspace_id: ws,
        };
        let p = Principal::new(user.name.clone(), tenant, true);
        match self.core.guard("getCurrentPrincipal", &p).await {
            Ok(_) => Ok(true),
            Err(AppError::PermissionDenied(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// An ACCOUNT_ADMIN of an account suspended by billing may still sign
    /// in, for its x-while-suspended operations (each call is checked again).
    async fn may_use_while_suspended(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        ws: Uuid,
    ) -> AppResult<bool> {
        let full = self.load(account.id).await?;
        let tenant = Tenant {
            account_id: account.id,
            workspace_id: ws,
        };
        let p = Principal::new(user.name.clone(), tenant, true);
        let op = WHILE_SUSPENDED_OPERATIONS.first().copied();
        match self
            .billing
            .admit_while_suspended(&p, &full, op, false)
            .await
        {
            Ok(()) => Ok(true),
            Err(AppError::PermissionDenied(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<AccountRef>> {
        let ids = self.core.deps.auth.index.accounts_with_email(email).await?;
        let mut out = Vec::new();
        for id in ids {
            let found = self.core.deps.tenancy.accounts.get(id).await?;
            let listed = self
                .served(found)
                .filter(|a| a.status != AccountStatus::Deleted);
            if let Some(a) = listed {
                out.push(reference(&a));
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn is_staff(&self, name: &str) -> bool {
        self.core
            .deps
            .settings
            .tenancy
            .platform_admins
            .iter()
            .any(|n| n == name)
            || !staff::directory(self.core).roles_of(name).is_empty()
    }
}
