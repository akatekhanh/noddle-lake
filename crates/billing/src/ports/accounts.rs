//! The account registry as billing sees it: who is billable, in which
//! mode, and the one lifecycle change billing makes - suspending an
//! account for non-payment or a finished trial, and lifting what it set.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::meters::Mode;
use lake_kernel::application::AppResult;

/// An account's lifecycle state (business-spec platform_operations.lifecycle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountState {
    Trial,
    Active,
    Suspended,
    Closing,
    Deleted,
}

impl AccountState {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountState::Trial => "trial",
            AccountState::Active => "active",
            AccountState::Suspended => "suspended",
            AccountState::Closing => "closing",
            AccountState::Deleted => "deleted",
        }
    }
}

/// One account as billing needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BillableAccount {
    pub id: Uuid,
    pub name: String,
    pub mode: Mode,
    pub state: AccountState,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait AccountDirectory: Send + Sync {
    /// Every account, deleted ones included (their last usage still bills).
    async fn accounts(&self) -> AppResult<Vec<BillableAccount>>;
    /// One account, deleted or not.
    async fn account(&self, id: Uuid) -> AppResult<Option<BillableAccount>>;
    /// Suspend a trial or active account through the account lifecycle,
    /// recorded as a platform action with `reason`; false when it was not
    /// trial or active.
    async fn suspend(&self, id: Uuid, reason: &str) -> AppResult<bool>;
    /// Move a suspended account to `to` (Active or Trial); false when it was
    /// not suspended.
    async fn reinstate(&self, id: Uuid, to: AccountState, reason: &str) -> AppResult<bool>;
    /// A trial account becomes active (it picked a paid plan); false when it
    /// was not in trial.
    async fn end_trial(&self, id: Uuid) -> AppResult<bool>;
}
