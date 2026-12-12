//! Staff roles on the platform API (platform_operations.staff_roles) and
//! the platform audit log (platform_operations.audit): the role check every
//! platform operation runs, and the record every staff action leaves - in
//! the platform audit log and, for an action on an account, in that
//! account's audit log.

use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;

use super::super::Core;
use super::super::authz::platform_operations;
use crate::domain::AuditEvent;
use crate::domain::platform_ops::staff::{StaffAction, StaffDirectory, StaffRole};
use lake_kernel::application::{AppError, AppResult};

/// Most entries on one page of listPlatformAuditEvents.
pub const MAX_AUDIT_PAGE: usize = 200;

/// The staff lists: LAKE_PLATFORM_ADMINS plus phase 11's role lists.
pub(crate) fn directory(core: &Core) -> StaffDirectory {
    let t = &core.deps.settings.tenancy;
    StaffDirectory {
        platform_admins: t.platform_admins.clone(),
        ..t.staff.clone()
    }
}

/// The staff role platform operation `op` declares, None for
/// `authenticated`.
pub fn required_role(op: &str) -> AppResult<Option<StaffRole>> {
    let (_, checks) = platform_operations()
        .find(|(o, _)| *o == op)
        .ok_or_else(|| AppError::internal(format!("{op} is not a platform operation")))?;
    for c in *checks {
        if let Some(role) = c.strip_prefix("check platform ") {
            return Ok(Some(StaffRole::parse(role)?));
        }
    }
    Ok(None)
}

/// The caller's staff roles, after the declared check of `op`
/// (PERMISSION_DENIED when none of them passes it).
pub(crate) fn guard(core: &Core, op: &'static str, caller: &str) -> AppResult<Vec<StaffRole>> {
    let roles = directory(core).roles_of(caller);
    if let Some(needed) = required_role(op)?
        && !roles.iter().any(|r| r.satisfies(needed))
    {
        return Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: {caller} does not hold the {} staff role.",
            needed.as_str()
        )));
    }
    Ok(roles)
}

/// What a staff action changed: the account it acted on (if any), the
/// object (when not the account) and the record before and after.
#[derive(Default)]
pub(crate) struct Change {
    pub account: Option<Uuid>,
    pub target: Option<String>,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// Record a staff action: platform audit log always, the account's audit
/// log when it acted on one (principal `staff:<name>`).
pub(crate) async fn record(
    core: &Core,
    (actor, roles): (&str, &[StaffRole]),
    action: &str,
    change: Change,
) -> AppResult<()> {
    let entry = StaffAction {
        id: core.new_id(),
        at: core.now(),
        actor: actor.to_string(),
        roles: roles.to_vec(),
        action: action.to_string(),
        account_id: change.account,
        target: change.target.clone(),
        before: change.before.clone(),
        after: change.after.clone(),
    };
    core.deps.platform.staff.record_action(&entry).await?;
    if let Some(account) = change.account {
        account_event(
            core,
            account,
            &format!("staff:{actor}"),
            action,
            Some(json!({
                "target": change.target,
                "before": change.before,
                "after": change.after,
            })),
        )
        .await;
    }
    Ok(())
}

/// One event in `account`'s audit log for a call made from the platform
/// (a staff action or a support-access read). A failed write is logged,
/// like the HTTP edge's (R-13).
pub(crate) async fn account_event(
    core: &Core,
    account: Uuid,
    principal: &str,
    action: &str,
    params: Option<Value>,
) {
    let event = AuditEvent {
        event_id: core.new_id(),
        event_time: core.now(),
        account_id: account,
        workspace_id: None,
        principal: Some(principal.to_string()),
        internal: false,
        job_id: None,
        source_address: None,
        user_agent: None,
        service: "platform".into(),
        action: action.to_string(),
        method: "PLATFORM".into(),
        path: format!("/api/1.0/platform#{action}"),
        status_code: 200,
        error_code: None,
        request_params: params,
    };
    if let Err(e) = core.deps.audit.record(&event).await {
        tracing::warn!(error = %e, %account, action, "account audit event for a platform call not recorded");
    }
}

/// One staff member as listStaff shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaffMember {
    pub name: String,
    pub roles: Vec<StaffRole>,
}

#[derive(Clone)]
pub struct StaffService {
    core: Arc<Core>,
}

impl StaffService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        StaffService { core }
    }

    /// The caller's staff roles (getPlatformPrincipal).
    pub fn roles_of(&self, caller: &str) -> Vec<StaffRole> {
        directory(&self.core).roles_of(caller)
    }

    /// listStaff: everyone holding a staff role.
    pub fn list(&self, caller: &str) -> AppResult<Vec<StaffMember>> {
        guard(&self.core, "listStaff", caller)?;
        Ok(directory(&self.core)
            .members()
            .into_iter()
            .map(|(name, roles)| StaffMember { name, roles })
            .collect())
    }

    /// listPlatformAuditEvents: newest first; `page_token` is the last seq seen.
    pub async fn audit(
        &self,
        caller: &str,
        account: Option<&str>,
        actor: Option<&str>,
        page: (Option<i64>, Option<&str>),
    ) -> AppResult<(Vec<StaffAction>, Option<String>)> {
        guard(&self.core, "listPlatformAuditEvents", caller)?;
        let account = account
            .filter(|a| !a.is_empty())
            .map(|a| {
                Uuid::parse_str(a).map_err(|_| {
                    AppError::invalid("INVALID_PARAMETER_VALUE: account_id must be a uuid")
                })
            })
            .transpose()?;
        let size = page
            .0
            .map_or(50, |n| usize::try_from(n).unwrap_or(1))
            .clamp(1, MAX_AUDIT_PAGE);
        let before = page
            .1
            .filter(|t| !t.is_empty())
            .map(|t| {
                t.parse::<i64>().map_err(|_| {
                    AppError::invalid("INVALID_PARAMETER_VALUE: page_token is not valid")
                })
            })
            .transpose()?;
        let actor = actor.filter(|a| !a.is_empty());
        let rows = self
            .core
            .deps
            .platform
            .staff
            .actions(account, actor, before, size + 1)
            .await?;
        let more = rows.len() > size;
        let rows: Vec<(i64, StaffAction)> = rows.into_iter().take(size).collect();
        let next = more
            .then(|| rows.last().map(|(seq, _)| seq.to_string()))
            .flatten();
        Ok((rows.into_iter().map(|(_, a)| a).collect(), next))
    }
}
