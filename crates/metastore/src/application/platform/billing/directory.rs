//! crates/billing's AccountDirectory over the account registry: dunning
//! and trial ends suspend and reinstate accounts through the account
//! lifecycle (status on the account record), and every change it makes is a
//! platform audit entry by actor `billing` (and one in the account's log).

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;
use uuid::Uuid;

use super::super::super::Core;
use super::super::staff::{Change, record};
use crate::domain::{Account, AccountStatus, DeploymentMode};
use lake_billing::domain::meters::Mode;
use lake_billing::ports::{AccountDirectory, AccountState, BillableAccount};
use lake_kernel::application::AppResult;

/// Accounts read per page of the registry.
const PAGE: usize = 500;

pub(super) struct Directory {
    pub(super) core: Arc<Core>,
}

fn state_of(s: AccountStatus) -> AccountState {
    match s {
        AccountStatus::Trial => AccountState::Trial,
        AccountStatus::Active => AccountState::Active,
        AccountStatus::Suspended => AccountState::Suspended,
        AccountStatus::Closing => AccountState::Closing,
        AccountStatus::Deleted => AccountState::Deleted,
    }
}

fn status_of(s: AccountState) -> AccountStatus {
    match s {
        AccountState::Trial => AccountStatus::Trial,
        AccountState::Active => AccountStatus::Active,
        AccountState::Suspended => AccountStatus::Suspended,
        AccountState::Closing => AccountStatus::Closing,
        AccountState::Deleted => AccountStatus::Deleted,
    }
}

fn billable(a: &Account) -> BillableAccount {
    BillableAccount {
        id: a.id,
        name: a.name.clone(),
        mode: match a.mode {
            DeploymentMode::Saas => Mode::Saas,
            DeploymentMode::Hybrid => Mode::Hybrid,
            DeploymentMode::Byoc => Mode::Byoc,
        },
        state: state_of(a.status),
        created_at: a.created_at,
    }
}

impl Directory {
    /// Move `id` from one of `from` to `to`; false when it is elsewhere.
    async fn moved(
        &self,
        id: Uuid,
        from: &[AccountStatus],
        to: AccountStatus,
        reason: &str,
    ) -> AppResult<bool> {
        let accounts = &self.core.deps.tenancy.accounts;
        let Some(mut account) = accounts.get(id).await? else {
            return Ok(false);
        };
        if !from.contains(&account.status) {
            return Ok(false);
        }
        let before = account.status;
        account.set_status(to, self.core.now());
        accounts.update(&account).await?;
        let change = Change {
            account: Some(id),
            target: None,
            before: Some(json!({ "status": before.as_str() })),
            after: Some(json!({ "status": to.as_str(), "reason": reason })),
        };
        record(
            &self.core,
            ("billing", &[]),
            "billingSetAccountStatus",
            change,
        )
        .await?;
        Ok(true)
    }
}

#[async_trait]
impl AccountDirectory for Directory {
    async fn accounts(&self) -> AppResult<Vec<BillableAccount>> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = self
                .core
                .deps
                .tenancy
                .accounts
                .list(None, after.as_deref(), PAGE)
                .await?;
            let done = page.len() < PAGE;
            after = page.last().map(|r| r.account.name.clone());
            out.extend(page.iter().map(|r| billable(&r.account)));
            if done {
                return Ok(out);
            }
        }
    }

    async fn account(&self, id: Uuid) -> AppResult<Option<BillableAccount>> {
        let account = self.core.deps.tenancy.accounts.get(id).await?;
        Ok(account.as_ref().map(billable))
    }

    async fn suspend(&self, id: Uuid, reason: &str) -> AppResult<bool> {
        let from = [AccountStatus::Trial, AccountStatus::Active];
        self.moved(id, &from, AccountStatus::Suspended, reason)
            .await
    }

    async fn reinstate(&self, id: Uuid, to: AccountState, reason: &str) -> AppResult<bool> {
        let to = match status_of(to) {
            AccountStatus::Trial => AccountStatus::Trial,
            _ => AccountStatus::Active,
        };
        self.moved(id, &[AccountStatus::Suspended], to, reason)
            .await
    }

    async fn end_trial(&self, id: Uuid) -> AppResult<bool> {
        let to = AccountStatus::Active;
        self.moved(id, &[AccountStatus::Trial], to, "a paid plan was chosen")
            .await
    }
}
