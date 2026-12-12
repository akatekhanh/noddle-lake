//! Support access (platform_operations.support_access, AC-PLAT-02): staff
//! request read-only access to an account; its admins approve, deny or
//! revoke it in the account console; while approved and unexpired the
//! requester reads the account's records - workspaces and job metadata,
//! never table data - through getSupportAccountView, and every such read
//! lands in the account's audit log.

use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::super::Core;
use super::super::tenancy::{AccountView, load, usage};
use super::staff::{Change, account_event, guard, record};
use crate::domain::platform_ops::support::SupportAccess;
use crate::domain::{Job, JobQuery, Workspace};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

/// Most requests one listing returns.
pub const MAX_REQUESTS: usize = 200;
/// Workspaces and jobs per workspace a support view shows.
const VIEW_WORKSPACES: usize = 20;
const VIEW_JOBS: usize = 20;

/// What a staff member with active support access sees of an account:
/// records and metadata only.
#[derive(Clone, Debug, PartialEq)]
pub struct SupportView {
    pub access: SupportAccess,
    pub account: AccountView,
    pub workspaces: Vec<Workspace>,
    /// Recent jobs per workspace: kind, status, owner and times only.
    pub jobs: Vec<Job>,
}

fn missing(id: &str) -> AppError {
    AppError::not_found(Missing::Object("support access"), id)
}

fn parse_id(id: &str) -> AppResult<Uuid> {
    Uuid::parse_str(id).map_err(|_| missing(id))
}

#[derive(Clone)]
pub struct SupportService {
    core: Arc<Core>,
}

impl SupportService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        SupportService { core }
    }

    pub(super) fn core(&self) -> &Core {
        &self.core
    }

    async fn get(&self, id: &str) -> AppResult<SupportAccess> {
        let uuid = parse_id(id)?;
        self.core
            .deps
            .platform
            .staff
            .support(uuid)
            .await?
            .ok_or_else(|| missing(id))
    }

    /// listSupportAccess (staff): every request, optionally of one account.
    pub async fn list_platform(
        &self,
        caller: &str,
        account: Option<&str>,
    ) -> AppResult<Vec<SupportAccess>> {
        guard(&self.core, "listSupportAccess", caller)?;
        let account = account
            .filter(|a| !a.is_empty())
            .map(|a| Uuid::parse_str(a).map_err(|_| AppError::not_found(Missing::Account, a)))
            .transpose()?;
        self.core
            .deps
            .platform
            .staff
            .support_list(account, MAX_REQUESTS)
            .await
    }

    /// requestSupportAccess: a pending request, shown to the account's admins.
    pub async fn request(
        &self,
        caller: &str,
        account_id: &str,
        (reason, hours): (&str, i32),
    ) -> AppResult<SupportAccess> {
        let roles = guard(&self.core, "requestSupportAccess", caller)?;
        let account = Uuid::parse_str(account_id)
            .map_err(|_| AppError::not_found(Missing::Account, account_id))?;
        load(&self.core, account).await?;
        let access = SupportAccess::request(
            self.core.new_id(),
            account,
            caller,
            (reason, hours),
            self.core.now(),
        )?;
        self.core
            .deps
            .platform
            .staff
            .insert_support(&access)
            .await?;
        let change = Change {
            account: Some(account),
            target: Some(access.id.to_string()),
            after: Some(
                json!({ "reason": access.reason, "duration_hours": hours, "state": "pending" }),
            ),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "requestSupportAccess", change).await?;
        Ok(access)
    }

    /// withdrawSupportAccess: the requester takes back a pending request or
    /// ends their own access.
    pub async fn withdraw(&self, caller: &str, id: &str) -> AppResult<SupportAccess> {
        let roles = guard(&self.core, "withdrawSupportAccess", caller)?;
        let mut access = self.get(id).await?;
        if access.requested_by != caller {
            return Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: only the requester withdraws a support access request.".into(),
            ));
        }
        let before = access.state.as_str();
        access.withdraw(caller, self.core.now())?;
        self.core.deps.platform.staff.save_support(&access).await?;
        let change = Change {
            account: Some(access.account_id),
            target: Some(access.id.to_string()),
            before: Some(json!({ "state": before })),
            after: Some(json!({ "state": access.state.as_str() })),
        };
        record(
            &self.core,
            (caller, &roles),
            "withdrawSupportAccess",
            change,
        )
        .await?;
        Ok(access)
    }

    /// getSupportAccountView: the account's records, only through the
    /// caller's own approved, unexpired access; audited in the account.
    pub async fn view(&self, caller: &str, id: &str) -> AppResult<SupportView> {
        guard(&self.core, "getSupportAccountView", caller)?;
        let access = self.get(id).await?;
        let now = self.core.now();
        if access.requested_by != caller || !access.is_active(now) {
            return Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: no approved, unexpired support access of yours covers this account.".into(),
            ));
        }
        let account = load(&self.core, access.account_id).await?;
        let used = usage(&self.core, account.id).await?;
        let lookup = Tenant {
            account_id: account.id,
            workspace_id: Uuid::nil(),
        };
        let mut uow = self.core.begin(lookup).await?;
        let workspaces = uow.workspaces().list(None, VIEW_WORKSPACES).await?;
        drop(uow);
        let mut jobs = Vec::new();
        for ws in &workspaces {
            let tenant = Tenant {
                account_id: account.id,
                workspace_id: ws.id,
            };
            let mut uow = self.core.begin(tenant).await?;
            let q = JobQuery {
                status: None,
                after: None,
                limit: VIEW_JOBS,
            };
            jobs.extend(uow.jobs().list(ws.id, &q).await?.into_iter().map(redact));
        }
        account_event(
            &self.core,
            account.id,
            &format!("support:{caller}"),
            "getSupportAccountView",
            Some(json!({ "support_access_id": access.id.to_string() })),
        )
        .await;
        Ok(SupportView {
            access,
            account: AccountView {
                workspace_count: used.workspaces,
                usage: Some(used),
                account,
            },
            workspaces,
            jobs,
        })
    }

    /// listAccountSupportAccess: the calling account's requests.
    pub async fn list_account(&self, p: &Principal) -> AppResult<Vec<SupportAccess>> {
        self.admin(p, "listAccountSupportAccess").await?;
        self.core
            .deps
            .platform
            .staff
            .support_list(Some(p.tenant.account_id), MAX_REQUESTS)
            .await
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

    /// approveSupportAccess, denySupportAccess, revokeSupportAccess.
    pub async fn decide(
        &self,
        p: &Principal,
        id: &str,
        op: &'static str,
    ) -> AppResult<SupportAccess> {
        self.admin(p, op).await?;
        let mut access = self.get(id).await?;
        if access.account_id != p.tenant.account_id {
            return Err(missing(id));
        }
        let now = self.core.now();
        let before = access.state.as_str();
        match op {
            "approveSupportAccess" => access.approve(&p.name, now)?,
            "denySupportAccess" => access.deny(&p.name, now)?,
            "revokeSupportAccess" => access.revoke(&p.name, now)?,
            other => return Err(AppError::internal(format!("{other} is not a decision"))),
        }
        self.core.deps.platform.staff.save_support(&access).await?;
        let entry = crate::domain::platform_ops::staff::StaffAction {
            id: self.core.new_id(),
            at: now,
            actor: format!("account:{}", p.name),
            roles: Vec::new(),
            action: op.to_string(),
            account_id: Some(access.account_id),
            target: Some(access.id.to_string()),
            before: Some(json!({ "state": before })),
            after: Some(json!({ "state": access.state.as_str(), "expires_at": access.expires_at })),
        };
        // The platform's log shows the decision too; the account's own log
        // has the call from the HTTP edge.
        self.core.deps.platform.staff.record_action(&entry).await?;
        Ok(access)
    }
}

/// A job as support sees it: no payload, result or error (M2 may hide there).
fn redact(mut job: Job) -> Job {
    job.payload = serde_json::Value::Null;
    job.result = None;
    job.error = None;
    job
}
