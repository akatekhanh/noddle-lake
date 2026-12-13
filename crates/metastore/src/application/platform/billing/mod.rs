//! Billing (ADR-034, business-spec platform_operations.pricing): the
//! metastore's face of crates/billing. crates/billing owns the rules -
//! price books, rating, plans, credits, invoices, budgets, dunning - over
//! its own ports; this module wires those ports (the platform store, the
//! payment provider, the account registry as its AccountDirectory, the
//! clock) and puts the platform's checks in front: staff roles on the
//! platform API (BILLING_ADMIN to change anything, VIEWER to read) and
//! ACCOUNT_ADMIN on the account console.

mod account;
mod directory;
mod staff_ops;
mod suspension;

use std::sync::Arc;

use lake_billing::application::{Billing, BillingDeps};
use lake_kernel::application::authz::OperationChecks;

use super::super::Core;

pub use account::AccountBillingOps;
pub use staff_ops::{CommitmentRequest, CycleSummary};
pub use suspension::{WHILE_SUSPENDED_OPERATIONS, suspended_by_billing};

/// The platform API's billing operations and the staff role each needs.
pub const BILLING_STAFF_OPERATION_CHECKS: OperationChecks = &[
    ("listPriceBooks", &["check platform VIEWER"]),
    ("createPriceVersion", &["check platform BILLING_ADMIN"]),
    ("listBillingAccounts", &["check platform VIEWER"]),
    ("getBillingAccount", &["check platform VIEWER"]),
    ("setAccountPlan", &["check platform BILLING_ADMIN"]),
    ("createCommitment", &["check platform BILLING_ADMIN"]),
    ("setDunningHold", &["check platform BILLING_ADMIN"]),
    ("listCredits", &["check platform VIEWER"]),
    ("grantCredit", &["check platform BILLING_ADMIN"]),
    ("listInvoices", &["check platform VIEWER"]),
    ("getInvoice", &["check platform VIEWER"]),
    ("adjustInvoice", &["check platform BILLING_ADMIN"]),
    ("finalizeInvoice", &["check platform BILLING_ADMIN"]),
    ("issueCreditNote", &["check platform BILLING_ADMIN"]),
    ("markInvoicePaid", &["check platform BILLING_ADMIN"]),
    ("getDunningQueue", &["check platform VIEWER"]),
    ("runBillingCycle", &["check platform BILLING_ADMIN"]),
    ("rerateUsage", &["check platform BILLING_ADMIN"]),
    ("getRatedUsage", &["check platform VIEWER"]),
    // The payment provider calls it; its signature is the authentication.
    ("receiveBillingWebhook", &["authenticated"]),
];

/// The account console's billing operations.
pub const BILLING_ACCOUNT_OPERATION_CHECKS: OperationChecks = &[
    ("getAccountBilling", &["check account ACCOUNT_ADMIN"]),
    ("listAccountInvoices", &["check account ACCOUNT_ADMIN"]),
    ("getAccountInvoice", &["check account ACCOUNT_ADMIN"]),
    ("listAccountCredits", &["check account ACCOUNT_ADMIN"]),
    ("listBudgets", &["check account ACCOUNT_ADMIN"]),
    ("createBudget", &["check account ACCOUNT_ADMIN"]),
    ("updateBudget", &["check account ACCOUNT_ADMIN"]),
    ("deleteBudget", &["check account ACCOUNT_ADMIN"]),
    (
        "createPaymentMethodSession",
        &["check account ACCOUNT_ADMIN"],
    ),
    ("getAccountRatedUsage", &["check account ACCOUNT_ADMIN"]),
    ("selectAccountPlan", &["check account ACCOUNT_ADMIN"]),
];

/// The billing operations of the platform API and the account console.
#[derive(Clone)]
pub struct BillingOps {
    core: Arc<Core>,
    engine: Arc<Billing>,
    /// The account console's side.
    pub account: AccountBillingOps,
}

impl BillingOps {
    pub(super) fn new(core: Arc<Core>) -> Self {
        let ports = core.deps.platform.billing.clone();
        let engine = Arc::new(Billing::new(BillingDeps {
            ports,
            accounts: Arc::new(directory::Directory { core: core.clone() }),
            clock: core.deps.clock.clone(),
            ids: core.deps.ids.clone(),
        }));
        BillingOps {
            account: AccountBillingOps::new(core.clone(), engine.clone()),
            core,
            engine,
        }
    }

    /// The billing engine (the periodic pass, the dev seed).
    pub fn engine(&self) -> &Billing {
        &self.engine
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::platform_ops::usage::Meter;

    /// Rating prices what metering records: the same meters and units.
    #[test]
    fn billing_meters_are_the_metered_ones() {
        let metered: Vec<(&str, &str)> =
            Meter::ALL.iter().map(|m| (m.as_str(), m.unit())).collect();
        let billed: Vec<(&str, &str)> = lake_billing::domain::meters::METERS.to_vec();
        assert_eq!(metered, billed);
    }
}
