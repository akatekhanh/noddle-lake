//! The account_admin role of users, service principals and groups
//! (business-spec actors.account_admin, identity_objects; AC-ID-03).
//!
//! Only an ACCOUNT_ADMIN changes it (the patch operations declare `check
//! account ACCOUNT_ADMIN`). The row and its `account#admin` tuple commit
//! together; the commit applies the tuple before the answer and the next
//! checks run with HIGHER_CONSISTENCY (R-09), so the change applies at once.
//! Removing the last holder is FAILED_PRECONDITION, whether by a roles
//! patch or by deleting the identity that holds it.

use super::{IdentityService, load_user, missing, parse_id};
use crate::domain::account_admin::AccountAdmin;
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

/// The identity a roles change is about, as its SCIM resource id names it.
#[derive(Clone, Copy, Debug)]
pub enum AdminTarget<'a> {
    User(&'a str),
    ServicePrincipal(&'a str),
    Group(&'a str),
}

impl AdminTarget<'_> {
    /// The operation whose declaration covers the change.
    fn operation(self) -> &'static str {
        match self {
            AdminTarget::User(_) => "patchUser",
            AdminTarget::ServicePrincipal(_) => "patchServicePrincipal",
            AdminTarget::Group(_) => "patchGroup",
        }
    }
}

/// Who holds account_admin, to show it on SCIM resources.
#[derive(Clone, Debug, Default)]
pub struct AdminSet(Vec<AccountAdmin>);

impl AdminSet {
    pub fn holds(&self, admin: &AccountAdmin) -> bool {
        self.0.contains(admin)
    }
}

const LAST_ADMIN: &str = "FAILED_PRECONDITION: this is the account's last account admin; make another identity account admin first.";

/// The holder a SCIM resource id names; NOT_FOUND when there is none.
async fn resolve(uow: &mut dyn UnitOfWork, target: AdminTarget<'_>) -> AppResult<AccountAdmin> {
    match target {
        AdminTarget::User(id) => Ok(AccountAdmin::user(&load_user(uow, id).await?.user_name)),
        AdminTarget::ServicePrincipal(id) => {
            let uuid = parse_id("service_principal", id)?;
            let sp = uow.identity().service_principal(uuid).await?;
            let sp = sp.ok_or_else(|| missing("service_principal", id))?;
            Ok(AccountAdmin::service_principal(sp.application_id))
        }
        AdminTarget::Group(id) => {
            let uuid = parse_id("group", id)?;
            uow.groups()
                .get(uuid)
                .await?
                .ok_or_else(|| missing("group", id))?;
            Ok(AccountAdmin::group(uuid))
        }
    }
}

fn admin_tuple(p: &Principal, admin: &AccountAdmin) -> AppResult<RelationTuple> {
    Ok(RelationTuple::new(
        admin.subject()?,
        "admin",
        object(AuthzKind::Account, p.tenant.account_id),
    ))
}

/// Take the role from `admin` if it holds it, unless it is the last holder;
/// the tuple delete to enqueue, if any.
pub(crate) async fn drop_role(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    admin: &AccountAdmin,
) -> AppResult<Option<TupleOp>> {
    let repo = uow.account_admins();
    repo.lock_account_admins().await?;
    let held = repo.account_admins().await?;
    if !held.contains(admin) {
        return Ok(None);
    }
    if held.len() == 1 {
        return Err(AppError::FailedPrecondition(LAST_ADMIN.into()));
    }
    repo.remove_account_admin(admin, &p.name).await?;
    Ok(Some(TupleOp::Delete(admin_tuple(p, admin)?)))
}

impl IdentityService {
    /// Who holds account_admin, to show on SCIM resources: whoever may
    /// list the identities (listUsers: authenticated) may see their roles.
    pub async fn admin_set(&self, p: &Principal) -> AppResult<AdminSet> {
        self.core.guard("listUsers", p).await?.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        Ok(AdminSet(uow.account_admins().account_admins().await?))
    }

    /// Give (`admin` true) or take away account_admin; ACCOUNT_ADMIN only.
    pub async fn set_account_admin(
        &self,
        p: &Principal,
        target: AdminTarget<'_>,
        admin: bool,
    ) -> AppResult<()> {
        self.account_admin(target.operation(), p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let holder = resolve(uow.as_mut(), target).await?;
        let op = if admin {
            let added = uow
                .account_admins()
                .add_account_admin(&holder, &p.name)
                .await?;
            added
                .then(|| admin_tuple(p, &holder))
                .transpose()?
                .map(TupleOp::Write)
        } else {
            drop_role(uow.as_mut(), p, &holder).await?
        };
        let Some(op) = op else {
            return Ok(());
        };
        uow.outbox().enqueue(&[op]).await?;
        tracing::info!(
            by = %p.name,
            kind = holder.kind.as_str(),
            principal = %holder.principal,
            admin,
            "account_admin role changed"
        );
        self.core.commit(uow, p.tenant).await
    }
}
