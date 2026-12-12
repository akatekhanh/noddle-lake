//! The policy layer over the fakes: writes need MANAGE, resolvePolicies
//! compiles per principal from the directory and sees every change, and
//! storage credentials follow the inert rule.

use super::fakes::{Harness, harness};
use super::{ext, int, path, seed};
use lake_catalog::application::credentials::TableOperation;
use lake_catalog::application::policies::{EXTERNAL_DENIED, NOT_INERT_DENIED};
use lake_catalog::domain::PolicyExpr;
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;
use lake_kernel::domain::principal::principal_id;

fn table_id(h: &Harness, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    mem.tables
        .iter()
        .find(|t| t.name == name)
        .unwrap()
        .id
        .to_string()
}

fn denied_with(outcome: Result<impl std::fmt::Debug, AppError>, message: &str) -> bool {
    matches!(outcome, Err(AppError::PermissionDenied(m)) if m == message)
}

// covers("AC-POL-03")
#[tokio::test]
async fn storage_credentials_go_only_to_callers_no_policy_restricts() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    s.policies
        .set_row_filter(&admin, "c.s.t", "is_account_group_member('eng') OR id > 10")
        .await
        .unwrap();
    let t = table_id(&h, "t");
    let eve = s.iceberg.load_table(&int("eve"), &path("t"), true).await;
    assert!(denied_with(eve, NOT_INERT_DENIED), "eve is not in eng");
    let admin_load = s.iceberg.load_table(&admin, &path("t"), false).await;
    assert!(
        denied_with(admin_load, NOT_INERT_DENIED),
        "no role is exempt"
    );
    // bob is a member of eng (seed), so the filter is inert for him.
    assert!(
        s.iceberg
            .load_table(&int("bob"), &path("t"), true)
            .await
            .is_ok()
    );
    let (read, bob, ext_bob) = (TableOperation::Read, int("bob"), ext("bob"));
    let creds = s.credentials.temporary_table_credentials(&bob, &t, read);
    assert!(creds.await.is_ok());
    let external = s.iceberg.load_table(&ext("bob"), &path("t"), true).await;
    assert!(denied_with(external, EXTERNAL_DENIED));
    let external = s
        .credentials
        .temporary_table_credentials(&ext_bob, &t, read);
    assert!(denied_with(external.await, EXTERNAL_DENIED));
    assert!(
        s.iceberg
            .load_table(&int("eve"), &path("t2"), true)
            .await
            .is_ok()
    );
    s.policies.remove_row_filter(&admin, "c.s.t").await.unwrap();
    assert!(
        s.iceberg
            .load_table(&int("eve"), &path("t"), true)
            .await
            .is_ok()
    );
}

// covers("AC-POL-04")
#[tokio::test]
async fn resolve_compiles_for_the_token_principal_and_sees_every_change() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    // Minting a data token records the principal's name in the directory.
    s.serving
        .create_data_token(&ext("eve"), None)
        .await
        .unwrap();
    let t = table_id(&h, "t");
    let resolve = || {
        s.policies
            .resolve(Tenant::dev(), principal_id("eve"), std::slice::from_ref(&t))
    };
    let before = resolve().await.unwrap();
    assert!(before[0].select && before[0].policies.is_inert());
    let mask = "CASE WHEN current_user() = 'eve' THEN 0 ELSE id END";
    s.policies
        .set_column_mask(&admin, "c.s.t", ("id", mask))
        .await
        .unwrap();
    let after = resolve().await.unwrap();
    let zero = PolicyExpr::Number { value: "0".into() };
    assert_eq!(after[0].policies.column_masks["id"], zero);

    h.authz.denied.lock().unwrap().push("can_manage".into());
    let refused = s
        .policies
        .remove_column_mask(&ext("eve"), "c.s.t", "id")
        .await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    h.authz.denied.lock().unwrap().clear();
    s.policies
        .remove_column_mask(&admin, "c.s.t", "id")
        .await
        .unwrap();
    assert!(resolve().await.unwrap()[0].policies.is_inert());

    let bad = s
        .policies
        .set_row_filter(&admin, "c.s.t", "id IN (SELECT 1)")
        .await;
    assert!(matches!(bad, Err(AppError::InvalidParameter(_))));
    let unknown = s
        .policies
        .resolve(Tenant::dev(), principal_id("zed"), std::slice::from_ref(&t))
        .await;
    assert!(matches!(unknown, Err(AppError::Unauthenticated(_))));
    h.authz.denied.lock().unwrap().push("can_select".into());
    let hidden = resolve().await.unwrap();
    assert!(!hidden[0].select && hidden[0].policies.is_inert());
}
