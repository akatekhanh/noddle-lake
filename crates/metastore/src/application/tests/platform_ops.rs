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
        _ => return None,
    })
}
