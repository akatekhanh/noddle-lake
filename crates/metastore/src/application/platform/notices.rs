//! Notices (platform_operations.notices): staff publish and withdraw
//! banners to every account or chosen ones; the account and workspace
//! consoles show the ones in force for the caller's account.

use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::super::Core;
use super::staff::{Change, guard, record};
use crate::domain::platform_ops::notices::{Notice, NoticeDraft};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Principal;

#[derive(Clone)]
pub struct NoticeService {
    core: Arc<Core>,
}

impl NoticeService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        NoticeService { core }
    }

    /// listNotices (staff): every notice, newest first.
    pub async fn list(&self, caller: &str) -> AppResult<Vec<Notice>> {
        guard(&self.core, "listNotices", caller)?;
        self.core
            .deps
            .platform
            .staff
            .notices(true, self.core.now())
            .await
    }

    /// publishNotice.
    pub async fn publish(&self, caller: &str, draft: &NoticeDraft) -> AppResult<Notice> {
        let roles = guard(&self.core, "publishNotice", caller)?;
        for id in &draft.account_ids {
            if self.core.deps.tenancy.accounts.get(*id).await?.is_none() {
                return Err(AppError::invalid(format!(
                    "INVALID_PARAMETER_VALUE: account {id} does not exist"
                )));
            }
        }
        let notice = Notice::publish(self.core.new_id(), draft, caller, self.core.now())?;
        self.core.deps.platform.staff.insert_notice(&notice).await?;
        let change = Change {
            target: Some(notice.id.to_string()),
            after: Some(json!({
                "kind": notice.kind.as_str(),
                "title": notice.title,
                "accounts": notice.account_ids.iter().map(Uuid::to_string).collect::<Vec<_>>(),
            })),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "publishNotice", change).await?;
        Ok(notice)
    }

    /// withdrawNotice.
    pub async fn withdraw(&self, caller: &str, id: &str) -> AppResult<()> {
        let roles = guard(&self.core, "withdrawNotice", caller)?;
        let missing = || AppError::not_found(Missing::Object("notice"), id);
        let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
        if !self
            .core
            .deps
            .platform
            .staff
            .withdraw_notice(uuid, self.core.now())
            .await?
        {
            return Err(missing());
        }
        let change = Change {
            target: Some(id.to_string()),
            after: Some(json!({ "withdrawn": true })),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "withdrawNotice", change).await
    }

    /// listActiveNotices: the notices in force for the caller's account.
    pub async fn active(&self, p: &Principal) -> AppResult<Vec<Notice>> {
        self.core
            .guard("listActiveNotices", p)
            .await?
            .authenticated()?;
        let now = self.core.now();
        let account = p.tenant.account_id;
        Ok(self
            .core
            .deps
            .platform
            .staff
            .notices(false, now)
            .await?
            .into_iter()
            .filter(|n| n.shown_to(account, now))
            .collect())
    }
}
