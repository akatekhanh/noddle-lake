//! Phase 11's account-console operations for the recording test (staff
//! operations run no workspace gate and are covered by their own checks).

use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

use super::fakes::Harness;
use crate::application::platform::usage::UsageQuery;

/// A pending support request from the harness's platform admin ("root").
async fn support_request(h: &Harness) -> String {
    let account = Tenant::dev().account_id.to_string();
    let a = h
        .services
        .ops
        .support
        .request("root", &account, ("ticket 42", 2))
        .await;
    a.expect("support request").id.to_string()
}

/// approve and deny decide a pending request; revoke one approved first.
async fn drive_decision(h: &Harness, op: &str, p: &Principal) -> Result<(), AppError> {
    let s = &h.services.ops.support;
    let id = support_request(h).await;
    if op == "revokeSupportAccess" {
        s.decide(p, &id, "approveSupportAccess")
            .await
            .expect("approve");
        h.authz.take();
        return s.decide(p, &id, "revokeSupportAccess").await.map(drop);
    }
    let op = if op == "denySupportAccess" {
        "denySupportAccess"
    } else {
        "approveSupportAccess"
    };
    s.decide(p, &id, op).await.map(drop)
}

pub(super) async fn drive_platform_ops(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    let s = &h.services.ops;
    Some(match op {
        "getAccountUsage" => s.usage.account(p, &UsageQuery::default()).await.map(drop),
        "listAccountSupportAccess" => s.support.list_account(p).await.map(drop),
        "approveSupportAccess" | "denySupportAccess" | "revokeSupportAccess" => {
            drive_decision(h, op, p).await
        }
        "getAccountClosure" => s.lifecycle.get(p).await.map(drop),
        "requestAccountClosure" => {
            let _ = s.lifecycle.withdraw(p).await;
            h.authz.take();
            s.lifecycle.request(p, "moving on").await.map(drop)
        }
        "withdrawAccountClosure" => {
            let _ = s.lifecycle.request(p, "moving on").await;
            h.authz.take();
            s.lifecycle.withdraw(p).await.map(drop)
        }
        "listActiveNotices" => s.notices.active(p).await.map(drop),
        // Billing (ADR-034): the account console's billing operations.
        _ => return super::billing::drive_billing_ops(h, op, p).await,
    })
}

// covers("AC-PLAT-02")
#[tokio::test]
async fn support_tokens_resolve_only_an_approved_unexpired_grant_of_the_caller() {
    let h = super::fakes::harness();
    let s = &h.services.ops.support;
    let admin = Principal::new("admin", Tenant::dev(), true);
    let id = support_request(&h).await;
    let denied = |r: Result<_, AppError>| matches!(r, Err(AppError::PermissionDenied(_)));
    assert!(
        denied(s.admit("root", &id).await),
        "a pending request admits nothing"
    );
    s.decide(&admin, &id, "approveSupportAccess")
        .await
        .expect("approve");
    let access = s.admit("root", &id).await.expect("approved grant");
    assert_eq!(access.account_id, Tenant::dev().account_id);
    assert!(denied(s.admit("eve", &id).await), "no SUPPORT role");
    assert!(matches!(
        s.admit("root", &uuid::Uuid::nil().to_string()).await,
        Err(AppError::Unauthenticated(_))
    ));
    *h.clock.0.lock().unwrap() += chrono::Duration::hours(3);
    assert!(denied(s.admit("root", &id).await), "expired");

    let id = support_request(&h).await;
    s.decide(&admin, &id, "approveSupportAccess")
        .await
        .expect("approve");
    s.decide(&admin, &id, "revokeSupportAccess")
        .await
        .expect("revoke");
    assert!(denied(s.admit("root", &id).await), "revoked");
}
