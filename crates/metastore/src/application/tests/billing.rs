//! Billing through the metastore (ADR-034): the fakes' billing ports, the
//! account console's billing operations for the recording test, and the
//! staff checks and account lifecycle effects of the platform side.

use std::sync::Arc;

use chrono::{Duration, DurationRound, Utc};
use serde_json::Map;
use uuid::Uuid;

use lake_billing::adapters::fake_provider::{FakeProvider, FakeSettlement};
use lake_billing::adapters::memory::MemBillingStore;
use lake_billing::application::{BillingPorts, BillingSettings};
use lake_billing::domain::budgets::BudgetDraft;
use lake_billing::domain::rating::UsageLine;
use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

use super::fakes::Harness;
use crate::domain::AccountStatus;

/// The fakes' billing: an in-memory store holding one compute hour of the
/// dev account 45 days ago (so a closed cycle has an invoice to draft),
/// and the fake provider, which settles every invoice.
pub(super) fn billing_ports() -> BillingPorts {
    let store = MemBillingStore::new();
    let hour = (Utc::now() - Duration::days(45))
        .duration_trunc(Duration::hours(1))
        .unwrap_or_else(|_| Utc::now());
    store.push_usage(&[UsageLine {
        record_id: Uuid::from_u128(0xb111),
        seq: 1,
        usage_hour: hour,
        account_id: Tenant::dev().account_id,
        workspace_id: Some(Tenant::dev().workspace_id),
        meter: "compute".into(),
        unit: "NU".into(),
        quantity: 4.0,
        product: Some("lakehouse".into()),
        keys: Map::new(),
        tags: Map::new(),
    }]);
    BillingPorts {
        store: Arc::new(store),
        provider: Arc::new(FakeProvider::new(
            FakeSettlement::Always,
            Some("fake-webhook-secret".into()),
        )),
        settings: BillingSettings::default(),
    }
}

fn budget_draft() -> BudgetDraft {
    BudgetDraft {
        name: "monthly".into(),
        scope_kind: "account".into(),
        scope_value: None,
        amount_micros: 50_000_000,
        thresholds: None,
        hard_cap: false,
    }
}

/// The dev account's first invoice (placeholder prices, one closed cycle).
async fn invoice_id(h: &Harness) -> String {
    let engine = h.services.ops.billing.engine();
    engine.prices.seed_dev().await.expect("seed");
    let _ = engine.tick().await;
    let invoices = engine
        .invoices
        .list(Some(Tenant::dev().account_id), None)
        .await;
    invoices.expect("invoices")[0].id.to_string()
}

async fn budget_id(h: &Harness, p: &Principal) -> String {
    let b = h
        .services
        .ops
        .billing
        .account
        .create_budget(p, &budget_draft())
        .await;
    b.expect("budget").budget.id.to_string()
}

/// Drivers of billing operations that need a record first (made before
/// the recorded calls are cleared).
async fn drive_with_setup(h: &Harness, op: &str, p: &Principal) -> Option<Result<(), AppError>> {
    let s = &h.services.ops.billing.account;
    Some(match op {
        "getAccountInvoice" => {
            let id = invoice_id(h).await;
            h.authz.take();
            s.invoice(p, &id).await.map(drop)
        }
        "updateBudget" => {
            let id = budget_id(h, p).await;
            h.authz.take();
            s.update_budget(p, &id, &budget_draft()).await.map(drop)
        }
        "deleteBudget" => {
            let id = budget_id(h, p).await;
            h.authz.take();
            s.delete_budget(p, &id).await
        }
        "selectAccountPlan" => {
            let _ = h.services.ops.billing.engine().prices.seed_dev().await;
            let _ = s.payment_method(p).await;
            h.authz.take();
            s.select_plan(p, "pay_as_you_go").await.map(drop)
        }
        _ => return None,
    })
}

/// Drivers of the account console's billing operations.
pub(super) async fn drive_billing_ops(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    if let Some(r) = drive_with_setup(h, op, p).await {
        return Some(r);
    }
    let s = &h.services.ops.billing.account;
    Some(match op {
        "getAccountBilling" => s.overview(p).await.map(drop),
        "listAccountInvoices" => s.invoices(p).await.map(drop),
        "listAccountCredits" => s.credits(p).await.map(drop),
        "listBudgets" => s.budgets(p).await.map(drop),
        "createBudget" => s.create_budget(p, &budget_draft()).await.map(drop),
        "createPaymentMethodSession" => s.payment_method(p).await.map(drop),
        "getAccountRatedUsage" => s.rated(p, &Default::default()).await.map(drop),
        _ => return None,
    })
}

#[tokio::test]
async fn staff_billing_operations_check_the_billing_admin_role() {
    let h = super::fakes::harness();
    let ops = &h.services.ops.billing;
    assert!(ops.price_books("nobody").await.is_err());
    let account = Tenant::dev().account_id.to_string();
    let refused = ops
        .set_plan("nobody", &account, ("pay_as_you_go", None))
        .await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    ops.engine().prices.seed_dev().await.unwrap();
    assert_eq!(ops.price_books("root").await.unwrap().len(), 9);
    let plan = ops
        .set_plan("root", &account, ("committed", None))
        .await
        .unwrap();
    assert_eq!(plan.plan.as_str(), "committed");
}

// covers("AC-BILL-03")
#[tokio::test]
async fn billing_suspends_and_reinstates_through_the_account_lifecycle() {
    let h = super::fakes::harness();
    let engine = h.services.ops.billing.engine();
    let dev = Tenant::dev().account_id;
    let status = |h: &Harness| {
        let reg = h.tenancy.reg.lock().unwrap();
        reg.accounts
            .iter()
            .find(|(a, _)| a.id == dev)
            .unwrap()
            .0
            .status
    };
    assert!(
        engine
            .dunning
            .suspend(dev, lake_billing::domain::dunning::SuspendReason::Billing)
            .await
            .unwrap()
    );
    assert_eq!(status(&h), AccountStatus::Suspended);
    let until = Utc::now() + Duration::days(3);
    let account = dev.to_string();
    h.services
        .ops
        .billing
        .hold("root", &account, (until, "paid by wire"))
        .await
        .unwrap();
    assert_eq!(status(&h), AccountStatus::Active);
}

#[tokio::test]
async fn a_webhook_for_another_provider_is_not_found() {
    let h = super::fakes::harness();
    let ops = &h.services.ops.billing;
    let r = ops.webhook("stripe", b"{}", "t=1,v1=00").await;
    assert!(matches!(r, Err(AppError::NotFound(..))));
    let refused = ops.webhook("fake", b"{}", "Fake wrong").await;
    assert!(matches!(refused, Err(AppError::Unauthenticated(_))));
}

/// A reached hard cap refuses starting a stopped managed compute, by hand
/// or by a queued job, and leaves the default compute alone; raising the
/// budget lets the next start through (platform_operations.billing).
#[tokio::test]
async fn a_reached_hard_cap_refuses_compute_starts_but_not_the_default_compute() {
    use super::super::jobs::SubmitJob;
    use super::{ext, int, seed};
    let h = super::fakes::harness();
    let c = seed(&h).await.compute;
    let hour = (Utc::now() - Duration::days(45))
        .duration_trunc(Duration::hours(1))
        .unwrap();
    *h.clock.0.lock().unwrap() = hour + Duration::minutes(30);
    let engine = h.services.ops.billing.engine();
    engine.prices.seed_dev().await.unwrap();
    engine.rating.run().await.unwrap();
    let dev = Tenant::dev().account_id;
    let capped = BudgetDraft {
        name: "tight".into(),
        amount_micros: 1,
        hard_cap: true,
        ..budget_draft()
    };
    let b = engine.budgets.create(dev, &capped, "admin").await.unwrap();
    assert!(b.capped);
    let refused = h.services.compute.start(&int("admin"), &c.managed).await;
    assert!(
        matches!(&refused, Err(AppError::ResourceExhausted(m)) if m.contains("\"tight\"")),
        "{refused:?}"
    );
    let job = SubmitJob {
        kind: "sql".into(),
        max_attempts: None,
        payload: serde_json::json!({"catalog": "c", "sql": "SELECT 1"}),
    };
    let on_named = h
        .services
        .jobs
        .submit_on(&ext("eve"), job.clone(), Some(&c.managed))
        .await;
    assert!(matches!(on_named, Err(AppError::ResourceExhausted(_))));
    h.services.jobs.submit(&ext("eve"), job).await.unwrap();
    let raised = BudgetDraft {
        amount_micros: 1_000_000_000,
        ..capped
    };
    engine
        .budgets
        .update(dev, b.budget.id, &raised)
        .await
        .unwrap();
    h.services
        .compute
        .start(&int("admin"), &c.managed)
        .await
        .unwrap();
}

/// The dev account after billing suspended it at its trial's end.
async fn suspended_by_trial_end(h: &Harness) -> crate::domain::Account {
    use lake_billing::domain::dunning::SuspendReason;
    let dev = Tenant::dev().account_id;
    let engine = h.services.ops.billing.engine();
    let suspended = engine.dunning.suspend(dev, SuspendReason::TrialEnded);
    assert!(suspended.await.unwrap());
    let reg = h.tenancy.reg.lock().unwrap();
    let found = reg.accounts.iter().find(|(a, _)| a.id == dev);
    let account = found.unwrap().0.clone();
    assert_eq!(account.status, AccountStatus::Suspended);
    account
}

// covers("AC-TEN-03")
/// An account suspended by billing admits its ACCOUNT_ADMINs'
/// x-while-suspended calls and nothing else; a suspension without a
/// billing reason (or with a leftover one) admits nothing.
#[tokio::test]
async fn a_billing_suspension_admits_only_its_admins_billing_calls() {
    use super::{ext, int};
    let h = super::fakes::harness();
    let account = suspended_by_trial_end(&h).await;
    let ops = &h.services.ops.billing.account;
    let admin = ext("ann");
    let admit = |p: Principal, op: Option<&'static str>, job: bool| {
        let account = account.clone();
        async move { ops.admit_while_suspended(&p, &account, op, job).await }
    };
    for op in [
        "getAccountBilling",
        "selectAccountPlan",
        "getCurrentPrincipal",
    ] {
        admit(admin.clone(), Some(op), false).await.unwrap();
    }
    let denied = |r: Result<(), AppError>| matches!(r, Err(AppError::PermissionDenied(_)));
    let billing = Some("getAccountBilling");
    assert!(denied(
        admit(admin.clone(), Some("listBudgets"), false).await
    ));
    assert!(denied(admit(admin.clone(), None, false).await));
    assert!(denied(admit(int("ann"), billing, true).await));
    let support = Principal::support("sam", Tenant::dev());
    assert!(denied(admit(support, billing, false).await));
    let relation = h.authz.take().last().unwrap().relation.clone();
    h.authz.denied.lock().unwrap().push(relation);
    assert!(denied(admit(ext("bob"), billing, false).await));
    h.authz.denied.lock().unwrap().clear();
    let mut later = account.clone();
    later.suspended_at = account.suspended_at.map(|at| at + Duration::hours(1));
    let r = ops
        .admit_while_suspended(&admin, &later, billing, false)
        .await;
    assert!(
        denied(r),
        "a reason older than the suspension is a leftover"
    );
}
