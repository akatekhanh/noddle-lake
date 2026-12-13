//! Phase 11, business-spec platform_operations: metering and
//! system.billing.usage (ADR-034's default), staff roles and the platform
//! audit log, support access, account lifecycle, notices and fleet records.
//!
//! Staff operations (`devplatform:` tokens) check a staff role from the
//! staff lists and never ask an authorization store; account operations
//! (the account console) check ACCOUNT_ADMIN like any account operation.
//! Every staff action is recorded in the platform audit log and, when it
//! acts on an account, in that account's audit log too.

pub mod billing;
pub mod fleet;
pub mod lifecycle;
pub mod notices;
pub mod purge;
pub mod purge_planes;
mod purge_steps;
pub mod staff;
pub mod support;
pub mod support_reads;
pub mod usage;
mod usage_sources;

use std::sync::Arc;

use lake_kernel::application::AppResult;
use lake_kernel::application::authz::OperationChecks;

use super::Core;

/// Phase 11's platform operations and the staff role each needs.
pub const STAFF_OPERATION_CHECKS: OperationChecks = &[
    ("getPlatformUsage", &["check platform VIEWER"]),
    ("runUsageRollup", &["check platform PLATFORM_ADMIN"]),
    ("listStaff", &["check platform VIEWER"]),
    ("listPlatformAuditEvents", &["check platform VIEWER"]),
    ("listSupportAccess", &["check platform VIEWER"]),
    ("requestSupportAccess", &["check platform SUPPORT"]),
    ("withdrawSupportAccess", &["check platform SUPPORT"]),
    ("getSupportAccountView", &["check platform SUPPORT"]),
    ("listAccountClosures", &["check platform VIEWER"]),
    ("confirmAccountClosure", &["check platform PLATFORM_ADMIN"]),
    ("cancelAccountClosure", &["check platform PLATFORM_ADMIN"]),
    ("listNotices", &["check platform VIEWER"]),
    ("publishNotice", &["check platform SUPPORT"]),
    ("withdrawNotice", &["check platform SUPPORT"]),
    ("getFleet", &["check platform VIEWER"]),
    ("createRelease", &["check platform PLATFORM_ADMIN"]),
    ("promoteRelease", &["check platform PLATFORM_ADMIN"]),
    (
        "updateAccountFleetSettings",
        &["check platform PLATFORM_ADMIN"],
    ),
    ("setFeatureFlag", &["check platform PLATFORM_ADMIN"]),
];

/// Phase 11's account-console operations.
pub const ACCOUNT_OPERATION_CHECKS: OperationChecks = &[
    ("getAccountUsage", &["check account ACCOUNT_ADMIN"]),
    ("listAccountSupportAccess", &["check account ACCOUNT_ADMIN"]),
    ("approveSupportAccess", &["check account ACCOUNT_ADMIN"]),
    ("denySupportAccess", &["check account ACCOUNT_ADMIN"]),
    ("revokeSupportAccess", &["check account ACCOUNT_ADMIN"]),
    ("getAccountClosure", &["check account ACCOUNT_ADMIN"]),
    ("requestAccountClosure", &["check account ACCOUNT_ADMIN"]),
    ("withdrawAccountClosure", &["check account ACCOUNT_ADMIN"]),
    ("listActiveNotices", &["authenticated"]),
];

/// What one periodic pass did: usage records written, the agent snapshot,
/// accounts purged and deleted.
pub struct TickReport {
    pub rollup: AppResult<u64>,
    pub snapshot: AppResult<()>,
    pub deleted: AppResult<usize>,
}

/// The phase 11 services, one per area.
#[derive(Clone)]
pub struct PlatformOps {
    pub usage: usage::UsageService,
    pub staff: staff::StaffService,
    pub support: support::SupportService,
    pub lifecycle: lifecycle::LifecycleService,
    pub notices: notices::NoticeService,
    pub fleet: fleet::FleetService,
    /// Billing (ADR-034): price books, rating, invoices, dunning.
    pub billing: billing::BillingOps,
    /// The account purge (ADR-039); None without a lake_purger login.
    pub purge: Option<purge::PurgeService>,
}

impl PlatformOps {
    pub(super) fn new(core: Arc<Core>) -> Self {
        PlatformOps {
            usage: usage::UsageService::new(core.clone()),
            staff: staff::StaffService::new(core.clone()),
            support: support::SupportService::new(core.clone()),
            lifecycle: lifecycle::LifecycleService::new(core.clone()),
            notices: notices::NoticeService::new(core.clone()),
            purge: purge::PurgeService::of_core(&core),
            billing: billing::BillingOps::new(core.clone()),
            fleet: fleet::FleetService::new(core),
        }
    }

    /// One periodic pass: the usage rollup, the agents' status snapshot and
    /// closures past their export window; the caller logs the outcome.
    pub async fn tick(&self) -> TickReport {
        TickReport {
            rollup: self.usage.rollup().await,
            snapshot: self.fleet.snapshot_agents().await,
            deleted: self.lifecycle.delete_due(self.purge.as_ref()).await,
        }
    }
}
