//! Account lifecycle (platform_operations.lifecycle, AC-PLAT-03): an
//! account admin requests closure, a PLATFORM_ADMIN confirms it, the
//! account is closing - read-only for its export window (enforced at the
//! HTTP edge, tenancy::require_writable) - and the periodic pass deletes
//! it afterwards: a status change plus a purge stub; no data is deleted in
//! this phase. Usage records are kept.

use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::super::Core;
use super::super::tenancy::load;
use super::staff::{Change, guard, record};
use crate::domain::AccountStatus;
use crate::domain::platform_ops::lifecycle::Closure;
use crate::domain::platform_ops::staff::StaffAction;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

fn no_closure(account: Uuid) -> AppError {
    AppError::not_found(Missing::Object("closure request of account"), account)
}

#[derive(Clone)]
pub struct LifecycleService {
    core: Arc<Core>,
}

impl LifecycleService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        LifecycleService { core }
    }

    async fn admin(&self, p: &Principal, op: &'static str) -> AppResult<()> {
        let g = self.core.guard(op, p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await
    }

    /// An account-side decision in the platform audit log (the account's
    /// own log has the call from the HTTP edge).
    async fn note(
        &self,
        actor: String,
        action: &str,
        closure: &Closure,
        before: Option<&str>,
    ) -> AppResult<()> {
        let entry = StaffAction {
            id: self.core.new_id(),
            at: self.core.now(),
            actor,
            roles: Vec::new(),
            action: action.to_string(),
            account_id: Some(closure.account_id),
            target: None,
            before: before.map(|s| json!({ "closure": s })),
            after: Some(json!({ "closure": closure.state.as_str() })),
        };
        self.core.deps.platform.staff.record_action(&entry).await
    }

    /// getAccountClosure: the calling account's closure record, if any.
    pub async fn get(&self, p: &Principal) -> AppResult<Option<Closure>> {
        self.admin(p, "getAccountClosure").await?;
        self.core
            .deps
            .platform
            .staff
            .closure(p.tenant.account_id)
            .await
    }

    /// requestAccountClosure.
    pub async fn request(&self, p: &Principal, reason: &str) -> AppResult<Closure> {
        self.admin(p, "requestAccountClosure").await?;
        let account = p.tenant.account_id;
        let previous = self.core.deps.platform.staff.closure(account).await?;
        let closure =
            Closure::request(previous.as_ref(), account, &p.name, reason, self.core.now())?;
        self.core.deps.platform.staff.save_closure(&closure).await?;
        self.note(
            format!("account:{}", p.name),
            "requestAccountClosure",
            &closure,
            None,
        )
        .await?;
        Ok(closure)
    }

    /// withdrawAccountClosure: before a platform admin confirms it.
    pub async fn withdraw(&self, p: &Principal) -> AppResult<Closure> {
        self.admin(p, "withdrawAccountClosure").await?;
        let account = p.tenant.account_id;
        let mut closure = self
            .core
            .deps
            .platform
            .staff
            .closure(account)
            .await?
            .ok_or_else(|| no_closure(account))?;
        closure.withdraw(self.core.now())?;
        self.core.deps.platform.staff.save_closure(&closure).await?;
        self.note(
            format!("account:{}", p.name),
            "withdrawAccountClosure",
            &closure,
            Some("requested"),
        )
        .await?;
        Ok(closure)
    }

    /// listAccountClosures (staff): requests and closures in their window.
    pub async fn list_open(&self, caller: &str) -> AppResult<Vec<Closure>> {
        guard(&self.core, "listAccountClosures", caller)?;
        self.core.deps.platform.staff.open_closures().await
    }

    async fn closure_of(&self, account_id: &str) -> AppResult<(Uuid, Closure)> {
        let account = Uuid::parse_str(account_id)
            .map_err(|_| AppError::not_found(Missing::Account, account_id))?;
        let closure = self
            .core
            .deps
            .platform
            .staff
            .closure(account)
            .await?
            .ok_or_else(|| no_closure(account))?;
        Ok((account, closure))
    }

    /// confirmAccountClosure: the account becomes closing, read-only for
    /// its export window.
    pub async fn confirm(&self, caller: &str, account_id: &str) -> AppResult<Closure> {
        let roles = guard(&self.core, "confirmAccountClosure", caller)?;
        let (id, mut closure) = self.closure_of(account_id).await?;
        let mut account = load(&self.core, id).await?;
        let before = account.status.as_str();
        let now = self.core.now();
        closure.confirm(caller, now)?;
        account.set_status(AccountStatus::Closing, now);
        self.core.deps.tenancy.accounts.update(&account).await?;
        self.core.deps.platform.staff.save_closure(&closure).await?;
        let change = Change {
            account: Some(id),
            target: None,
            before: Some(json!({ "status": before, "closure": "requested" })),
            after: Some(
                json!({ "status": "closing", "closure": "confirmed", "export_ends_at": closure.export_ends_at }),
            ),
        };
        record(
            &self.core,
            (caller, &roles),
            "confirmAccountClosure",
            change,
        )
        .await?;
        Ok(closure)
    }

    /// cancelAccountClosure: a request or a closure in its window; a
    /// closing account becomes active again.
    pub async fn cancel(&self, caller: &str, account_id: &str) -> AppResult<Closure> {
        let roles = guard(&self.core, "cancelAccountClosure", caller)?;
        let (id, mut closure) = self.closure_of(account_id).await?;
        let mut account = load(&self.core, id).await?;
        let before = (account.status.as_str(), closure.state.as_str());
        let now = self.core.now();
        closure.cancel(now)?;
        if account.status == AccountStatus::Closing {
            account.set_status(AccountStatus::Active, now);
            self.core.deps.tenancy.accounts.update(&account).await?;
        }
        self.core.deps.platform.staff.save_closure(&closure).await?;
        let change = Change {
            account: Some(id),
            target: None,
            before: Some(json!({ "status": before.0, "closure": before.1 })),
            after: Some(json!({ "status": account.status.as_str(), "closure": "cancelled" })),
        };
        record(&self.core, (caller, &roles), "cancelAccountClosure", change).await?;
        Ok(closure)
    }

    /// The periodic pass: closing accounts past their export window become
    /// deleted, with the purge stub recorded. Returns how many.
    pub async fn delete_due(&self) -> AppResult<usize> {
        let now = self.core.now();
        let mut done = 0;
        for mut closure in self.core.deps.platform.staff.open_closures().await? {
            if !closure.due(now) {
                continue;
            }
            let mut account = load(&self.core, closure.account_id).await?;
            closure.mark_deleted(now)?;
            account.set_status(AccountStatus::Deleted, now);
            self.core.deps.tenancy.accounts.update(&account).await?;
            self.core.deps.platform.staff.save_closure(&closure).await?;
            // Purge stub: this phase deletes nothing; the record says the
            // purge would run now (usage records are kept regardless).
            tracing::info!(account = %account.name, "account deleted; data purge is a stub in this phase");
            let change = Change {
                account: Some(account.id),
                target: None,
                before: Some(json!({ "status": "closing" })),
                after: Some(json!({ "status": "deleted", "purge": "stub_recorded" })),
            };
            record(&self.core, ("system", &[]), "deleteClosedAccount", change).await?;
            done += 1;
        }
        Ok(done)
    }
}
